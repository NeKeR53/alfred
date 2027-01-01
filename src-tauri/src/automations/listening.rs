//! Déclencheur « En continu » (A-35, `docs/automatisations.md`) : tant qu’Alfred est ouvert et l’automatisation active,
//! l’action repart dès que le passage d’avant finit. Jamais deux passages à la fois.
//!
//! Fait pour écouter un service qui garde la connexion ouverte (attente longue) : l’action attend, traite ce qui
//! arrive, puis repart. Un passage vide (`{ "idle": true }`) ne laisse aucune trace. Une panne espace les essais, se dit
//! une fois, et l’écoute reprend seule. Arrêtée (pause, retrait, autre espace, fermeture), elle emporte le programme
//! qui attend.

use crate::agents::api::Runs;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use super::adapters::store::{clear_unseen_failure, load, load_all, lock_db, record_run, store};
use super::definition::{Automation, Trigger};
use super::execution::{Ended, perform, write_end};
use super::journal::log_line;
use super::origin::Origin;
use super::slot::{Passage, STOP_EVENT, Slot, passage_key};
use super::reports;
use super::slot;
use super::stuck;
use super::supervision;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::kernel::parts::Listening;
use crate::kernel::listening_pass::ListeningPass;

/// Temps au moins entre deux départs : une action qui rend la main aussitôt ne tourne pas à vide.
const MIN_GAP: Duration = Duration::from_secs(1);
/// Un passage vide plus court n’a pas vraiment attendu : les départs s’espacent.
const REAL_WAIT: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });
/// Pause la plus longue entre deux départs.
const MAX_PAUSE: Duration = Duration::from_secs(60);
/// Passages qui agissent en moins de `MIN_GAP`, d’affilée, avant que les départs s’espacent : un script qui ne dit
/// jamais `idle` remplirait le Journal.
const RAPID: u32 = 10;
/// Leur pause la plus longue : une discussion animée garde des réponses rapides.
const RAPID_PAUSE: Duration = Duration::from_secs(5);
/// Une panne plus courte reste sur la ligne de l’automatisation : ni carte, ni cloche, ni agent réveillé.
const OUTAGE_SHOWN: Duration = Duration::from_millis(if cfg!(test) { 1_500 } else { 60_000 });
/// Attente quand un autre passage tient la place, ou que l’automatisation est à corriger.
const TAKEN: Duration = Duration::from_millis(500);
/// Attente de la fin des programmes arrêtés.
const STOPPED: Duration = Duration::from_secs(3);

/// Le poste a-t-il dormi entre deux instants ? L’horloge du mur a avancé, pas le temps d’éveil. Un passage d’écoute qui
/// échoue alors attendait une connexion que la veille a coupée : rien à signaler, il repart. Une vraie panne échoue
/// encore au passage suivant, et se dit (AP-185).
fn slept(wall: Duration, awake: Duration) -> bool {
    wall.saturating_sub(awake) >= Duration::from_secs(10)
}

// ---------------------------------------------------------------------------------------------------------------
// Rythme
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Idle,
    Acted,
    Failed,
}

/// Le temps à attendre avant le départ suivant.
#[derive(Debug, Default)]
struct Pace {
    /// Passages sans attente réelle, d’affilée.
    hasty: u32,
    rapid: u32,
}

impl Pace {
    fn after(&mut self, outcome: Outcome, lasted: Duration) -> Duration {
        self.rapid = if outcome == Outcome::Acted && lasted < MIN_GAP { self.rapid + 1 } else { 0 };
        let hasty = match outcome {
            Outcome::Failed => true,
            Outcome::Idle => lasted < REAL_WAIT,
            Outcome::Acted => self.rapid > RAPID,
        };
        if !hasty {
            self.hasty = 0;
            return MIN_GAP.saturating_sub(lasted);
        }
        // 1, 2, 4… jusqu’à la pause la plus longue.
        self.hasty = (self.hasty + 1).min(7);
        let longest = if outcome == Outcome::Acted { RAPID_PAUSE } else { MAX_PAUSE };
        Duration::from_secs(1 << (self.hasty - 1)).min(longest)
    }
}

/// La même cause, d’un essai à l’autre : les durées et les numéros qu’elle porte changent.
fn cause(message: &str) -> String {
    message.chars().take(300).filter(|character| !character.is_ascii_digit()).collect()
}

/// Une panne en cours : chaque cause s’écrit une fois.
struct Outage {
    since: Instant,
    causes: HashSet<String>,
    /// L’utilisateur a été prévenu.
    told: bool,
    report: Option<reports::Report>,
}

impl Outage {
    fn new() -> Self {
        Self { since: Instant::now(), causes: HashSet::new(), told: false, report: None }
    }

    /// La panne d’avant la fermeture d’Alfred : la même cause ne se réécrit pas à chaque lancement.
    fn before(automation: &Automation) -> Option<Self> {
        (automation.last_status.as_deref() == Some("error")).then(|| Self {
            causes: automation.last_error.as_deref().map(cause).into_iter().collect(),
            told: automation.unseen_failure,
            ..Self::new()
        })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Une écoute
// ---------------------------------------------------------------------------------------------------------------

type Current = (Arc<Passage>, Arc<ListeningPass>);

struct Listener {
    /// Identifiant de l’écoute : le cadre de ses fonctions TypeScript le garde d’un passage à l’autre.
    id: String,
    space: String,
    automation: String,
    /// Ce qu’elle lance : modifié, l’écoute repart avec la nouvelle version.
    definition: String,
    over: AtomicBool,
    /// Coupe une pause : l’écoute finit, ou le poste sort de veille.
    wake: Notify,
    awake: AtomicBool,
    /// Depuis quand l’écoute marche ; rien pendant une panne.
    since: Mutex<Option<String>>,
    current: Mutex<Option<Current>>,
    /// Hors d’un passage (qui a sa propre échéance) : le temps d’éveil, en millisecondes, avant lequel son fil doit
    /// avoir avancé (AP-185). 0 : un passage est en cours.
    due: AtomicU64,
}

fn locked<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Listener {
    fn expect(&self, limit: Duration) {
        self.due.store((crate::kernel::awake::now() + limit + slot::MARGIN).as_millis() as u64, Ordering::SeqCst);
    }

    fn is_over(&self) -> bool {
        self.over.load(Ordering::SeqCst)
    }

    /// Finit l’écoute, et coupe son passage avec tout ce qu’il a lancé.
    fn end(&self, state: &AppState) {
        self.over.store(true, Ordering::SeqCst);
        if let Some((passage, pass)) = locked(&self.current).as_ref() {
            if let Some(conversation) = passage.conversation.lock().ok().and_then(|known| known.clone()) {
                state.emit(STOP_EVENT, json!({ "automation": self.automation, "conversation": conversation }));
            }
            passage.stopped.store(true, Ordering::SeqCst);
            pass.stop();
            passage.cut.notify_one();
        }
        self.wake.notify_one();
    }

    async fn rest(&self, pause: Duration) {
        if self.is_over() || pause.is_zero() {
            return;
        }
        self.expect(pause);
        tokio::select! {
            () = tokio::time::sleep(pause) => {}
            () = self.wake.notified() => {}
        }
    }

    /// L’écoute marche (`Some`) ou est en panne ; vrai si cela change.
    fn works(&self, works: bool) -> bool {
        let mut since = locked(&self.since);
        let changed = since.is_some() != works;
        if changed {
            *since = works.then(crate::kernel::app_db::now);
        }
        changed
    }
}

/// Les écoutes d’une instance d’Alfred (`parts::Listening::held`).
type All = Mutex<HashMap<String, (Arc<Listener>, JoinHandle<()>)>>;

impl Listening {
    fn all(&self) -> Arc<All> {
        self.held.get()
    }

    pub(super) async fn wait(&self) {
        self.changed.notified().await;
    }

    /// Une écoute de cette automatisation est-elle en place ? Et depuis quand marche-t-elle ?
    pub(super) fn of(&self, space: &str, id: &str) -> Option<Option<String>> {
        locked(&self.all()).get(&passage_key(space, id)).map(|(listener, _)| locked(&listener.since).clone())
    }

    /// Le poste sort de veille : une pause en cours finit, les essais repartent tout de suite.
    pub(super) fn wake(&self) {
        for (listener, _) in locked(&self.all()).values() {
            listener.awake.store(true, Ordering::SeqCst);
            listener.wake.notify_one();
        }
    }

    /// Le fil d’une écoute ne répond plus (AP-185) : elle finit, et une neuve la remplace. L’ancienne, finie, ne fait
    /// plus rien si elle se réveille.
    pub(super) fn reap(&self, state: &AppState, now: Duration, dead: &[Arc<Passage>]) {
        let gone: Vec<_> = {
            let held = self.all();
            let mut all = locked(&held);
            let late: Vec<String> = all
                .iter()
                .filter(|(_, (listener, _))| {
                    let due = listener.due.load(Ordering::SeqCst);
                    due != 0 && u128::from(due) <= now.as_millis()
                        || locked(&listener.current).as_ref().is_some_and(|(passage, _)| dead.iter().any(|gone| Arc::ptr_eq(gone, passage)))
                })
                .map(|(key, _)| key.clone())
                .collect();
            late.iter().filter_map(|key| all.remove(key)).collect()
        };
        for (listener, _) in &gone {
            log::warn!("écoute {} : son fil ne répond plus, une neuve la remplace", listener.automation);
            listener.end(state);
        }
        if !gone.is_empty() {
            self.changed();
        }
    }

    /// Alfred se ferme : toutes les écoutes finissent, avec leurs programmes. Attend leur fin, `STOPPED` au plus.
    pub(super) fn close(&self, state: &AppState) {
        self.closing.store(true, Ordering::SeqCst);
        let ending: Vec<_> = locked(&self.all()).drain().map(|(_, entry)| entry).collect();
        for (listener, _) in &ending {
            listener.end(state);
        }
        let started = Instant::now();
        while ending.iter().any(|(_, task)| !task.is_finished()) && started.elapsed() < STOPPED {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn definition(automation: &Automation) -> String {
    json!({ "action": automation.action, "trigger": automation.trigger }).to_string()
}

/// Met les écoutes en accord avec les automatisations de l’espace ouvert : lance celles qui manquent, finit celles qui
/// n’ont plus lieu d’être, relance celles dont l’action a changé.
pub(super) fn sync(state: &Arc<AppState>) {
    let space = state.try_space();
    let wanted = match &space {
        // Base illisible : les écoutes restent telles quelles, le prochain passage de la boucle revérifie.
        Some(space) => match lock_db(state).and_then(|db| load_all(&db, &space.key())) {
            Ok(all) => all,
            Err(_) => return,
        },
        None => Vec::new(),
    };
    let key = space.as_ref().map(Space::key).unwrap_or_default();
    let wanted: HashMap<String, Automation> = wanted
        .into_iter()
        .filter(|automation| automation.trigger == Trigger::Continuous && automation.is_active())
        .map(|automation| (passage_key(&key, &automation.id), automation))
        .collect();
    let held = state.listening.all();
    let mut all = locked(&held);
    if state.listening.closing.load(Ordering::SeqCst) {
        return;
    }
    let before = all.len();
    all.retain(|key, (listener, task)| {
        let kept = !task.is_finished() && wanted.get(key).is_some_and(|automation| definition(automation) == listener.definition);
        if !kept {
            listener.end(state);
        }
        kept
    });
    let mut changed = all.len() != before;
    for (place, automation) in wanted {
        if all.contains_key(&place) {
            continue;
        }
        let listener = Arc::new(Listener {
            id: uuid::Uuid::new_v4().simple().to_string(),
            space: key.clone(),
            automation: automation.id.clone(),
            definition: definition(&automation),
            over: AtomicBool::new(false),
            wake: Notify::new(),
            awake: AtomicBool::new(false),
            since: Mutex::new(Some(crate::kernel::app_db::now())),
            current: Mutex::new(None),
            due: AtomicU64::new(0),
        });
        let task = crate::kernel::blocking::spawn(listen(state.clone(), listener.clone()));
        all.insert(place, (listener, task));
        changed = true;
    }
    drop(all);
    if changed {
        state.emit("automations:changed", Value::Null);
    }
}

/// L’automatisation telle qu’elle est maintenant, si l’écoute doit continuer.
fn read(state: &AppState, listener: &Listener) -> AppResult<Option<(Space, Automation)>> {
    let Some(space) = state.try_space().filter(|space| space.key() == listener.space) else { return Ok(None) };
    let found = load(&*lock_db(state)?, &listener.space, &listener.automation)?;
    Ok(found.filter(|automation| automation.is_active() && automation.trigger == Trigger::Continuous).map(|automation| (space, automation)))
}

async fn listen(state: Arc<AppState>, listener: Arc<Listener>) {
    let mut pace = Pace::default();
    let mut outage = None;
    let mut first = true;
    while !listener.is_over() {
        listener.expect(Duration::ZERO);
        let (space, automation) = match read(&state, &listener) {
            Ok(Some(found)) => found,
            Ok(None) => break,
            Err(error) => {
                log::warn!("écoute {} : {}", listener.automation, error.message);
                listener.rest(MAX_PAUSE).await;
                continue;
            }
        };
        if std::mem::take(&mut first) {
            outage = Outage::before(&automation);
        }
        let started = Instant::now();
        let pause = match pass(&state, &listener, &space, &automation, &mut outage).await {
            Some(outcome) => pace.after(outcome, started.elapsed()),
            None => TAKEN,
        };
        listener.rest(pause).await;
        if listener.awake.swap(false, Ordering::SeqCst) {
            pace = Pace::default();
        }
    }
}

/// Les lignes que le passage retenait, écrites au Journal. L’écoute tourne hors des fils d’exécution (`blocking::spawn`).
fn write_lines(state: &AppState, pass: &ListeningPass) {
    if let Ok(db) = lock_db(state) {
        pass.write(&db);
    }
}

/// Un passage de l’écoute. `None` : il n’a pas eu lieu (un passage lancé à la main tient la place) ou il a été coupé.
async fn pass(state: &Arc<AppState>, listener: &Listener, space: &Space, automation: &Automation, outage: &mut Option<Outage>) -> Option<Outcome> {
    let slot = Slot::take(&state, &listener.space, &automation.id)?;
    let quiet = ListeningPass::open(&listener.id);
    *locked(&listener.current) = Some((slot.1.clone(), quiet.clone()));
    listener.due.store(0, Ordering::SeqCst);
    // L’arrêt a pu être demandé avant que ce passage soit connu.
    if listener.is_over() {
        slot.1.stopped.store(true, Ordering::SeqCst);
        slot.1.cut.notify_one();
    }
    let (wall, awake) = (std::time::SystemTime::now(), crate::kernel::awake::now());
    let ended = crate::kernel::listening_pass::within(Some(quiet.clone()), perform(state, space, automation, Value::Null, &slot.1, None)).await;
    // Coupé ou en échec, il ne laisse rien derrière lui : le suivant n’attend pas à côté d’un programme d’avant.
    if ended.trace.stopped || ended.result.is_err() {
        quiet.stop();
        quiet.ended(STOPPED).await;
    }
    // Libéré par le filet : une autre écoute a pris la suite.
    if slot.1.is_dead() {
        return None;
    }
    listener.expect(Duration::ZERO);
    *locked(&listener.current) = None;
    let origin = Origin::Continuous;
    let write = || {
        write_lines(state, &quiet);
        record_run(state, &listener.space, &automation.id, "running", None, Some(&origin.label()));
        write_end(state, &listener.space, space, automation, &origin, &ended)
    };
    if ended.trace.stopped {
        // Coupé en pleine attente, il n’a rien fait. Sinon, ce qu’il a fait reste écrit.
        if quiet.has_lines() {
            if state.try_space().is_some_and(|open| open.key() == listener.space) {
                write();
            } else {
                write_lines(state, &quiet);
            }
        }
        drop(slot);
        state.emit("automations:changed", Value::Null);
        return None;
    }
    if let Err(error) = &ended.result {
        if ended.conversation.is_none() && slept(wall.elapsed().unwrap_or_default(), crate::kernel::awake::now().saturating_sub(awake)) {
            drop(slot);
            return Some(Outcome::Idle);
        }
        let outage = outage.get_or_insert_with(Outage::new);
        let mut changed = listener.works(false);
        if outage.causes.insert(cause(&error.message)) {
            let report = write();
            outage.report = outage.report.take().or(report);
            changed = true;
        }
        drop(slot);
        if changed {
            state.emit("automations:changed", Value::Null);
        }
        if !outage.told && outage.since.elapsed() >= OUTAGE_SHOWN {
            outage.told = true;
            let report = outage.report.take().or_else(|| {
                reports::report(state, space, automation, &origin.label(), &ended.result, &ended.trace, ended.conversation.as_deref(), ended.duration)
            });
            if let Some(report) = report {
                supervision::after_run(state, space, automation, &ended.result, &ended.trace, report);
            }
        }
        return Some(Outcome::Failed);
    }
    let idle = ended.trace.idle;
    let recovered = outage.take();
    let mut report = if idle { None } else { write() };
    if let Some(outage) = &recovered {
        recover(state, listener, space, automation, outage, &ended, &mut report);
    }
    drop(slot);
    if listener.works(true) || !idle || recovered.is_some() {
        state.emit("automations:changed", Value::Null);
    }
    if let Some(report) = report.filter(|_| !idle) {
        supervision::after_run(state, space, automation, &ended.result, &ended.trace, report);
    }
    Some(if idle { Outcome::Idle } else { Outcome::Acted })
}

/// L’écoute remarche : cela s’écrit une fois, et se dit à l’utilisateur s’il avait été prévenu de la panne.
fn recover(state: &AppState, listener: &Listener, space: &Space, automation: &Automation, outage: &Outage, ended: &Ended, report: &mut Option<reports::Report>) {
    let origin = Origin::Continuous;
    record_run(state, &listener.space, &automation.id, "ok", None, None);
    if report.is_none() {
        // Sans lui, la panne suivante passerait pour la même : le dernier compte rendu dirait encore « échec ».
        *report = reports::report(state, space, automation, &origin.label(), &ended.result, &ended.trace, None, ended.duration);
    }
    let summary = crate::kernel::i18n::fr(format!("{} → {} : l’écoute a repris", origin.label(), automation.action.label()));
    let detail = json!({ "trigger": origin.label(), "outageMs": outage.since.elapsed().as_millis() as u64 });
    log_line(state, "automation", &automation.id, true, None, &summary, Some(&detail));
    if stuck::mended(state, &listener.space, &automation.id) || outage.told {
        if let Some(report) = report {
            supervision::alert(state, automation, report, "recovered", None);
        }
    } else if let Ok(db) = lock_db(state) {
        // Une coupure brève, déjà finie : rien à voir.
        let _ = clear_unseen_failure(&db, &listener.space, &automation.id);
    }
}

/// « Arrêter » une écoute (AP-66) : elle se met en pause, sinon elle repartirait aussitôt. `false` : ce n’est pas une
/// écoute active.
pub(super) fn pause(state: &AppState, space: &str, id: &str) -> AppResult<bool> {
    let db = lock_db(state)?;
    let Some(mut automation) = load(&db, space, id)?.filter(|found| found.trigger == Trigger::Continuous && found.enabled) else {
        return Ok(false);
    };
    automation.enabled = false;
    store(&db, space, &automation)?;
    drop(db);
    if let Some((listener, _)) = locked(&state.listening.all()).get(&passage_key(space, id)) {
        listener.end(state);
    }
    state.listening.changed();
    state.emit("automations:changed", Value::Null);
    Ok(true)
}

/// Ce qu’il faut savoir en créant une écoute ; rien si le script dit ses passages vides.
pub(super) fn hint(kept: &dyn Runs, space: &Space, automation: &Automation) -> Option<String> {
    if automation.trigger != Trigger::Continuous {
        return None;
    }
    let says = automation.action.sources(kept, space).iter().any(|code| code.contains("idle"));
    (!says).then(|| "Aucun script ne rend `idle` : chaque passage, même vide, s’écrira au Journal et dans l’Historique. Quand il n’a rien reçu, le script finit par `return { idle: true }`.".to_string())
}

#[cfg(test)]
#[path = "listening_tests.rs"]
mod tests;
