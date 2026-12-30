//! Le filet des passages (AP-185, `docs/automatisations.md`) : un passage qui n’avance plus se voit et se libère seul.
//!
//! Chaque passage porte une échéance, comptée en temps d’éveil (`awake.rs`), reculée à chaque chose qu’il entreprend,
//! toujours au-delà de la limite que cette chose a déjà. La boucle des plannings la contrôle de l’extérieur, sans
//! toucher à la pastille : un fil arrêté sur un verrou ne se coupe pas, sa place se rend quand même.

use std::sync::atomic::Ordering;

use super::*;

/// Marge après la limite de ce que fait le passage, et temps laissé à ce qui l’entoure (préparer, écrire sa fin).
pub(super) const MARGIN: Duration = Duration::from_secs(5 * 60);
/// Refus « le passage précédent n’est pas fini » d’affilée avant d’en prévenir.
const REFUSALS_TOLD: u32 = 3;

tokio::task_local! {
    static PASSAGE: Arc<Passage>;
}

/// Mène `work` au nom de ce passage : ce qu’il entreprend recule son échéance.
pub(super) async fn within<F: std::future::Future>(passage: Arc<Passage>, work: F) -> F::Output {
    PASSAGE.scope(passage, work).await
}

pub(super) fn current() -> Option<Arc<Passage>> {
    PASSAGE.try_with(Clone::clone).ok()
}

/// Le passage de cette tâche entreprend quelque chose qui dure `limit` au plus.
pub(super) fn expect(limit: Duration) {
    if let Some(passage) = current() {
        passage.expect(limit);
    }
}

/// Le passage de cette tâche a été libéré : il n’entreprend plus rien et n’écrit plus rien.
pub(super) fn dead() -> bool {
    current().is_some_and(|passage| passage.is_dead())
}

/// Limite d’un appel de fonction ou de script, telle que le cœur l’applique déjà.
pub(super) fn function_limit(space: &Space, reference: &str) -> Duration {
    // Script gardé d’un agent (Code Mode) : départ, puis quinze minutes au plus, accords compris.
    if crate::agents::api::parse(reference).is_some() {
        return Duration::from_secs(17 * 60);
    }
    let runtime = reference.split_once('/').and_then(|(module, id)| {
        space.module(module).ok().and_then(|manifest| manifest.functions.iter().find(|function| function.id == id).map(|function| function.runtime))
    });
    match runtime {
        // Le premier appel peut installer ses paquets (quinze minutes au plus).
        Some(crate::space::api::Runtime::Python) => Duration::from_secs(15 * 60) + crate::functions::api::TIMEOUT,
        // Une fonction TypeScript : la page a trois minutes pour répondre.
        _ => Duration::from_secs(180),
    }
}

/// Limite d’une étape.
pub(super) fn step_limit(space: &Space, step: &Step) -> Duration {
    if let Some(ask) = &step.ask {
        Duration::from_secs(u64::from(ask.max_minutes) * 60)
    } else if step.capability.is_some() {
        ONE_SHOT_WAIT
    } else {
        function_limit(space, &step.function)
    }
}

/// Refus d’affilée, par automatisation.
fn refusals() -> &'static Mutex<HashMap<String, u32>> {
    static REFUSALS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    REFUSALS.get_or_init(Default::default)
}

/// Un passage a sa place : la série de refus est finie.
pub(super) fn taken(key: &str) {
    if let Ok(mut refusals) = refusals().lock() {
        refusals.remove(key);
    }
}

/// La place est prise : au troisième refus d’affilée, l’utilisateur est prévenu, une fois. Un agent au travail ne compte
/// pas : il a sa propre durée, et son échéance le libère.
pub(super) fn refused(state: &Arc<AppState>, space: &str, automation: &Automation) {
    let holder = passage(space, &automation.id);
    if holder.as_ref().is_some_and(|holder| holder.conversation.lock().is_ok_and(|known| known.is_some())) {
        return;
    }
    let key = passage_key(space, &automation.id);
    let count = refusals().lock().ok().map(|mut refusals| {
        let count = refusals.entry(key).or_default();
        *count += 1;
        *count
    });
    if count != Some(REFUSALS_TOLD) {
        return;
    }
    let since = holder.map_or_else(crate::kernel::app_db::now, |holder| holder.since.clone());
    let (state, space, automation) = (state.clone(), space.to_string(), automation.clone());
    // Hors du fil appelant : la pastille, que ce message touche à la fin, peut ne pas répondre.
    std::thread::spawn(move || {
        if let Some(told) = stuck(&state, &space, &automation, &since, None) {
            told.tell(&state);
        }
    });
}

/// Ce qui reste à dire dans la pastille, après l’alerte.
struct Told {
    owner: String,
    title: String,
}

impl Told {
    fn tell(&self, state: &Arc<AppState>) {
        let title = crate::kernel::i18n::translate(&self.title);
        state.port::<dyn crate::pill::api::Attention>().tell(state, crate::pill::api::News { agent: &self.owner, title: &title, failed: true, ..Default::default() });
    }
}

/// L’heure de `since` (ISO), telle qu’on la dit : avec le jour s’il n’est pas d’aujourd’hui.
fn clock(since: &str) -> String {
    let Ok(at) = DateTime::parse_from_rfc3339(since) else { return since.to_string() };
    let at = at.with_timezone(&Local);
    at.format(if at.date_naive() == Local::now().date_naive() { "%H:%M" } else { "%d/%m %H:%M" }).to_string()
}

/// Note que l’automatisation n’avance plus depuis `since`, et le dit par le chemin des alertes (A-32). Une seule fois
/// tant que rien n’a réussi.
fn stuck(state: &Arc<AppState>, space: &str, automation: &Automation, since: &str, report: Option<i64>) -> Option<Told> {
    let owner = supervision::owner_of(automation, &supervision::trigger_owners(state));
    let first = lock_db(state).and_then(|db| {
        Ok(db.execute(
            "UPDATE automations SET stuck = ?3, unseen_failure = '1' WHERE space = ?1 AND id = ?2 AND stuck IS NULL",
            params![space, automation.id, since],
        )? == 1)
    });
    if !first.unwrap_or(false) {
        return None;
    }
    let title = crate::kernel::i18n::fr(format!("« {} » n’a pas été fait depuis {}.", automation.name, clock(since)));
    state.emit(
        "automation:alert",
        json!({
            "kind": "stuck",
            "automation": automation.id,
            "name": automation.name,
            "owner": owner,
            "ownerName": supervision::owner_name(state, &owner),
            "since": since,
            "report": report,
        }),
    );
    state.emit(crate::agents::api::CHANGED, Value::Null);
    Some(Told { owner, title })
}

/// Un passage a réussi : vrai si l’utilisateur avait été prévenu que rien n’avançait.
pub(super) fn mended(state: &AppState, space: &str, id: &str) -> bool {
    lock_db(state)
        .and_then(|db| Ok(db.execute("UPDATE automations SET stuck = NULL WHERE space = ?1 AND id = ?2 AND stuck IS NOT NULL", params![space, id])? == 1))
        .unwrap_or(false)
}

/// Libère chaque passage dont l’échéance est passée (`now` : temps d’éveil), et remplace les écoutes qui ne répondent
/// plus. Rend les fils qui écrivent la suite : la boucle des plannings ne les attend pas.
pub(super) fn reap(state: &Arc<AppState>, now: Duration) -> Vec<std::thread::JoinHandle<()>> {
    reap_where(state, now, |_| true)
}

/// Comme [`reap`], pour les passages dont la clé est retenue (les essais partagent la table des passages).
pub(super) fn reap_where(state: &Arc<AppState>, now: Duration, mine: impl Fn(&str) -> bool) -> Vec<std::thread::JoinHandle<()>> {
    let activity = state.port::<dyn crate::pill::api::Activity>();
    let dead: Vec<(String, Arc<Passage>, Duration)> = {
        let Ok(mut running) = running().lock() else { return Vec::new() };
        let late: Vec<String> = running.iter().filter(|(key, passage)| mine(key) && passage.due() <= now).map(|(key, _)| key.clone()).collect();
        late.into_iter()
            .filter_map(|key| {
                let passage = running.get(&key)?.clone();
                passage.dead.store(true, Ordering::SeqCst);
                passage.stopped.store(true, Ordering::SeqCst);
                passage.halt.store(true, Ordering::SeqCst);
                passage.cut.notify_one();
                // Avant de rendre la place : le passage suivant fait sa propre nouvelle.
                activity.passage_ended(key.split('\u{0}').next_back().unwrap_or_default());
                running.remove(&key);
                let silent = now.saturating_sub(passage.beat());
                Some((key, passage, silent))
            })
            .collect()
    };
    state.listening.reap(state, now, &[]);
    dead.into_iter()
        .map(|(key, passage, silent)| {
            let state = state.clone();
            std::thread::spawn(move || bury(&state, &key, &passage, silent))
        })
        .collect()
}

/// Écrit la fin d’un passage libéré, prévient, et arrête ce qu’il avait ouvert. La pastille vient en dernier : c’est
/// elle qui peut ne pas répondre.
fn bury(state: &Arc<AppState>, key: &str, passage: &Arc<Passage>, silent: Duration) {
    let Some((space, id)) = key.split_once('\u{0}') else { return };
    let (id, supervising) = id.strip_suffix(":superviser").map_or((id, false), |id| (id, true));
    let minutes = silent.as_secs() / 60;
    let error = AppError::new(crate::kernel::i18n::fr(format!("Passage interrompu : il n’avançait plus depuis {minutes} min.")));
    log::warn!("automatisation {id} : passage libéré, sans progrès depuis {minutes} min");
    let conversation = passage.conversation.lock().ok().and_then(|known| known.clone());
    let automation = lock_db(state).and_then(|db| existing(&db, space, id)).ok();
    let opened = state.try_space().filter(|open| open.key() == space);
    let mut told = None;
    // Un suivant déjà parti garde son état.
    if !supervising && !is_running(space, id) {
        record_run(state, space, id, "error", Some(&error.message), None);
        if let Ok(db) = lock_db(state) {
            let _ = db.execute("UPDATE automations SET done_status = 'error' WHERE space = ?1 AND id = ?2 AND done_status = 'running'", params![space, id]);
        }
    }
    if let (Some(automation), Some(opened)) = (&automation, &opened) {
        let origin = automation.last_trigger.clone().unwrap_or_default();
        let trace = Trace::default();
        let result = Err(error.clone());
        let report = (!supervising)
            .then(|| supervision::report(state, opened, automation, &origin, &result, &trace, conversation.as_deref(), None))
            .flatten();
        let mut detail = json!({ "trigger": origin, "error": error.message });
        if let Some(conversation) = &conversation {
            detail["conversation"] = json!(conversation);
        }
        if let Some(report) = &report {
            detail["report"] = json!(report.id);
        }
        let summary = format!("{origin} → {}", automation.action.label());
        log_line(state, "automation", id, false, None, &summary, Some(&detail));
        if !supervising {
            told = stuck(state, space, automation, &passage.since, report.as_ref().map(|report| report.id));
            if let Some(report) = report {
                supervision::after_death(state, automation, report, &error);
            }
        }
    }
    // Son écoute, s’il en avait une : remplacée une fois l’échec écrit, pour que la neuve sache qu’il y a une panne.
    state.listening.reap(state, Duration::ZERO, std::slice::from_ref(passage));
    state.emit("automations:changed", Value::Null);
    if let Some(conversation) = &conversation {
        state.emit(STOP_EVENT, json!({ "automation": id, "conversation": conversation }));
        state.port::<dyn crate::agents::api::Delegations>().passage_ended(state, conversation);
        state.port::<dyn crate::pill::api::Activity>().turn_ended(state, conversation);
    }
    state.port::<dyn crate::pill::api::Attention>().withdraw(state, crate::pill::api::Gone::Automation(id));
    if let Some(told) = told {
        told.tell(state);
    }
}

#[cfg(all(test, unix))]
#[path = "net_tests.rs"]
mod tests;
