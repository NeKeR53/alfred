//! Montrer l’état de la pastille : la publication, les réglages gardés d’un lancement à l’autre, et les délais qui
//! retirent ce qui a été montré.
//!
//! `publish` lit l’état sous le verrou de la pastille ; ce qui touche la base, l’icône ou le clavier se fait hors verrou.

use std::sync::Arc;
use super::narrate::follow;
use super::speak_later::say_later;
use super::sound;
use super::meeting_session;
use super::home_place;
use super::held_back;
use super::dismissed;
pub(super) use super::effect::Hooks;
use super::adapters::journal;
use super::presence::{stays};
use super::adapters::window;
use super::activities::live_view;
use super::adapters::tasks;
use crate::kernel::state::AppState;
use serde_json::Value;
use std::sync::Mutex;
use std::time::Duration;
use super::{APP, Agents, Passing, Phase, QUESTIONS_SETTING, STATE_EVENT, View, background, contents, icon, kept, now_ms, panels, pill, settled, shared, shortcut, shortcut_text, stage, AGENTS_AFTER};

/// La page replie la pastille, puis le dit ; sans nouvelles, la fenêtre se cache quand même.
const REST_AFTER: Duration = Duration::from_millis(2_500);

/// Montre l’état : événement vers les fenêtres, fenêtres ouvertes ou fermées, questions gardées.
///
/// L’état se lit et part sous le même verrou : sans lui, un appelant retardé (Échap pris au système, base) envoyait son
/// ancien état après le nouveau, et la barre disait « Alfred réfléchit… » pendant qu’elle écoutait (AP-64).
pub(super) fn publish(state: &AppState, focus: bool) {
    static ORDER: Mutex<()> = Mutex::new(());
    let (view, kept, cards, marks, passing) = {
        let _order = ORDER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (view, (pill_window, overlay), kept, cards, marks, passing, quiet) = {
            let mut pill = pill();
            pill.follow_tale();
            pill.follow_media();
            // La vidéo part : la voix se tait avec elle (AP-179).
            if sound::mirror(&pill) {
                super::ties::hush_now();
            }
            pill.follow_opening();
            pill.pop_due();
            pill.prune_later();
            pill.settle_stack();
            pill.hover &= !pill.speaks() && !pill.stack_seen() && pill.agents == Agents::Closed;
            (pill.view(&shortcut_text(&pill)), pill.windows(), pill.persisted(), pill.saved_cards(), serde_json::json!(pill.saved_settled()), pill.passing(), pill.quiet_preview)
        };
        state.emit(STATE_EVENT, serde_json::to_value(&view).unwrap_or(Value::Null));
        // Alfred parle de lui-même : la notification posée dans son coin passe avant lui. Une pop-up n’attend pas (AP-150).
        let unasked = matches!(view.phase, Phase::Report { .. }) && view.stack.is_none();
        show_windows(panels::Change { shown: Some((pill_window, overlay)), focus, patient: unasked && !focus && !stage::shown(), quiet });
        (view, kept, cards, marks, passing)
    };
    refresh_icon();
    if !matches!(view.phase, Phase::Typing { .. }) && view.question.is_none() && view.stack.is_none() {
        if let Some(app) = APP.get() {
            window::release_keyboard(app);
        }
    }
    pass_later(&view, passing);
    leave_later();
    rest_later();
    held_back::release(state, publish);
    if let Some(state) = shared() {
        follow(&state, publish);
    }
    sync_escape(view.hands_free);
    persist(&KEPT_QUESTIONS, serde_json::to_value(&kept).unwrap_or(Value::Null));
    persist(&KEPT_CARDS, cards);
    persist(&KEPT_SETTLED, marks);
    contents::save_later();
    dismissed::dismiss_later(state);
}

/// L’icône dit où en est Alfred, sans la page.
pub(crate) fn refresh_icon() {
    let running = live_view::running();
    // Barrée aussi pendant un silence demandé (AP-175).
    let muted = super::ties::muted().is_some() || super::ties::silenced();
    let (look, count) = {
        let pill = pill();
        (pill.look(running.alfred, running.listens, muted), pill.count())
    };
    icon::show(look, count);
}

/// Ce qui se lit d’un coup d’œil s’en va de lui-même, une fois vu. Le pointeur dessus, ou la voix, le retient, au plus
/// [`held_back::LONGEST`] après son apparition (AP-157).
fn pass_later(view: &View, passing: Option<(Passing, u64)>) {
    /// Ce qui passe en ce moment : un état remontré sans changement ne relance pas son temps.
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    let Some((what, wait)) = passing else {
        *LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        return;
    };
    let said = match what {
        Passing::Message | Passing::News => format!("{:?}", view.phase),
        Passing::Sent => format!("{:?}", view.sent),
        Passing::Hearing => format!("{:?}", view.hearing),
        Passing::Done => format!("{:?}", view.done),
    };
    let key = format!("{what:?} {said}");
    if LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).replace(key.clone()) == Some(key.clone()) {
        return;
    }
    let Some(state) = shared() else { return };
    background(async move {
        const STEP: u64 = 250;
        let (mut seen, mut late, mut since) = (0, 0, None);
        loop {
            tokio::time::sleep(Duration::from_millis(STEP)).await;
            if LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() != Some(&key) {
                return;
            }
            // Une fenêtre qui attend son tour, ou qui se charge, n’a encore rien montré.
            if since.is_none() && APP.get().is_some() && !stage::shown() && (passes_seen(what) || late < 60) {
                late += 1;
                continue;
            }
            let since = *since.get_or_insert_with(|| pill().appeared(std::time::Instant::now()));
            let voiced = matches!(what, Passing::Message | Passing::News) && super::ties::speaking();
            let away = passes_seen(what) && stage::idle() >= held_back::AWAY;
            seen = held_back::counted(seen, STEP, voiced || stage::pointed_at(), away);
            if held_back::leaves(seen, wait, since.elapsed(), voiced) {
                break;
            }
        }
        {
            let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if last.as_ref() != Some(&key) {
                return;
            }
            *last = None;
        }
        pill().expire(what, std::time::Instant::now());
        publish(&state, false);
    });
}

/// La prochaine notification quitte la liste à son heure, même si rien ne bouge (AP-176). Un seul réveil prévu.
fn leave_later() {
    static NEXT: Mutex<Option<i64>> = Mutex::new(None);
    let next = pill().next_leaving();
    {
        let mut known = NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *known == next {
            return;
        }
        *known = next;
    }
    let (Some(at), Some(state)) = (next, shared()) else { return };
    background(async move {
        tokio::time::sleep(Duration::from_millis(u64::try_from(at - now_ms()).unwrap_or(0)) + Duration::from_secs(1)).await;
        {
            let mut known = NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *known != Some(at) {
                return;
            }
            // Encore sous ses yeux : le changement qui la referme la retire.
            if pill().card_read().is_none() {
                *known = None;
            }
        }
        publish(&state, false);
    });
}

/// La durée des notifications dans la liste a changé : celles qui l’ont dépassée partent tout de suite.
pub(crate) fn keep_changed(state: &AppState, value: &Value) {
    kept::set_keep(Some(value));
    publish(state, false);
}

/// Une nouvelle passe seulement si l’utilisateur a pu la voir.
fn passes_seen(what: Passing) -> bool {
    matches!(what, Passing::News)
}

/// Plus rien à montrer : la page replie la pastille et le dit (`pill.rest`). Si elle ne répond pas, la fenêtre se cache
/// quand même.
fn rest_later() {
    if !stage::shown() || stays() {
        return;
    }
    background(async {
        tokio::time::sleep(REST_AFTER).await;
        rest();
    });
}

/// Il parle, une phrase est affichée ou la souris est sur lui : sa place dans la barre ne bouge pas (AP-126).
pub(super) fn holds_still() -> bool {
    let says = {
        let pill = pill();
        pill.speaks() || pill.stack_seen() || pill.agents != Agents::Closed || pill.hover
    };
    says || stage::pointed_at()
}

/// La fenêtre se cache, si rien n’est revenu entre-temps.
pub(super) fn rest() {
    if let Some(app) = APP.get().filter(|_| !stays()) {
        stage::hide(app);
    }
}

/// Un réglage que la pastille garde d’un lancement à l’autre.
struct Stored {
    key: &'static str,
    last: Mutex<Option<Value>>,
}

static KEPT_QUESTIONS: Stored = Stored { key: QUESTIONS_SETTING, last: Mutex::new(None) };
static KEPT_CARDS: Stored = Stored { key: kept::CARDS_SETTING, last: Mutex::new(None) };
static KEPT_SETTLED: Stored = Stored { key: settled::SETTING, last: Mutex::new(None) };

impl Stored {
    fn forget(&self) {
        *self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// Garde une valeur, seulement quand elle change : un appui sur le raccourci (fil des événements) ne touche pas la base.
/// L’écriture part en arrière-plan : une base occupée n’arrête ni le fil principal ni l’icône.
fn persist(stored: &'static Stored, kept: Value) {
    {
        let mut last = stored.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if last.as_ref() == Some(&kept) {
            return;
        }
        *last = Some(kept);
    }
    let Some(state) = shared() else { return };
    tasks::aside(move || {
        let Ok(db) = state.app_db.lock() else { return stored.forget() };
        write(stored, &db);
    });
}

/// Écrit la dernière valeur, relue une fois la base libre : deux écritures croisées gardent la plus récente. Refusée,
/// elle n’est pas tenue pour gardée : la publication suivante la réécrit.
fn write(stored: &Stored, db: &crate::kernel::Base) {
    let last = stored.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    if let Err(error) = crate::kernel::app_db::set_setting(db, stored.key, &last.unwrap_or(Value::Null)) {
        log::warn!("Réglage « {} » de la pastille non gardé : {}", stored.key, error.message);
        stored.forget();
    }
}

/// Pendant la dictée mains libres (AP-34), Échap est pris pour tout le système ; la réponse en réunion le tient
/// elle-même. La conversation continue ne le prend jamais : il reste à l’application active.
pub(super) fn sync_escape(hands_free: bool) {
    static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if HELD.swap(hands_free, std::sync::atomic::Ordering::Relaxed) == hands_free {
        return;
    }
    if hands_free {
        shortcut::escape(true);
    } else if !meeting_session::active() {
        shortcut::escape(false);
    }
}

/// Une seule tâche touche les fenêtres, dans l’ordre des demandes. Une tâche par demande les croisait : une ancienne
/// petite taille s’appliquait après la grande et la carte restait coupée, ou une fermeture suivait l’ouverture.
pub(super) fn show_windows(change: panels::Change) {
    static WANTED: Mutex<panels::Change> = Mutex::new(panels::Change::NONE);
    static RUNNING: Mutex<bool> = Mutex::new(false);
    let Some(app) = APP.get().cloned() else { return };
    WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).merge(change);
    if std::mem::replace(&mut *RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), true) {
        return;
    }
    // Hors du fil des événements : construire une fenêtre depuis le gestionnaire du raccourci bloquerait Windows.
    background(async move {
        loop {
            let mut change = {
                // Le verrou de la tâche couvre la lecture : une demande arrivée ici est vue, ou lance la suivante.
                let mut running = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let change = std::mem::take(&mut *WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
                if change.is_empty() {
                    *running = false;
                    return;
                }
                change
            };
            // Une notification du système occupe le coin : Alfred attend qu’elle parte, dix secondes au plus.
            for _ in 0..40 {
                if !change.patient || !stage::noticed() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
                change.merge(std::mem::take(&mut *WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())));
            }
            panels::apply(&app, change, Hooks { hovered, failed: view_failed }).await;
        }
    });
}

/// Une conversation est effacée : la pastille n’en dit plus rien.
pub(crate) fn conversation_deleted(state: &AppState, conversation: &str) {
    let changed = pill().forget_source(conversation);
    if changed {
        publish(state, false);
    }
}

/// Le pointeur attend sur l’icône (`true`), ou a quitté l’icône et la pastille.
pub(super) fn hovered(over: bool) {
    let Some(state) = shared() else { return };
    let running = live_view::running();
    // Chez lui dans la barre, ses agents se voient déjà : il ne parle que de lui.
    let works = if home_place::spot().is_some() { running.alfred } else { running.anyone };
    let busy = works || running.listens || super::ties::muted().is_some();
    let (changed, says, agents) = {
        let mut pill = pill();
        (pill.point(over, busy), pill.hover, pill.agents == Agents::Pointed)
    };
    if changed {
        // Alfred le dit lui-même : le nom de l’icône ne le recouvre pas.
        state.port::<dyn crate::kernel::contracts::app::TrayMenu>().show_tooltip(!says);
        publish(&state, false);
    }
    if over || !agents {
        return;
    }
    background(async move {
        tokio::time::sleep(AGENTS_AFTER).await;
        let closes = {
            let mut pill = pill();
            let closes = pill.agents == Agents::Pointed && !stage::pointed_at();
            if closes {
                pill.agents = Agents::Closed;
            }
            closes
        };
        if closes {
            publish(&state, false);
        }
    });
}

/// La page n’a rien montré. `cause` : des mots d’Alfred ; `place` : un lieu du code, dit par la page.
pub(crate) fn view_failed(cause: &'static str, place: &str) {
    journal::view_failed(cause, place);
    log::error!("Grande vue vide : {cause}");
    let (closed, phrase) = {
        let mut pill = super::pill();
        let phrase = pill.failure_aloud();
        (pill.unshown(), phrase)
    };
    let Some(state) = super::shared().filter(|_| closed) else { return };
    super::publish(&state, false);
    if let Some(phrase) = phrase {
        say_later(state, phrase, Default::default());
    }
}

pub(super) fn show_if_ours(state: &AppState) {
    if let Some(shared) = super::shared().filter(|shared| std::ptr::eq(Arc::as_ptr(shared), state)) {
        super::publish(&shared, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_refused_write_is_tried_again() {
        let stored = Stored { key: "essai", last: Mutex::new(Some(json!(["une question"]))) };
        // Sans sa table, la base refuse l’écriture.
        let db = rusqlite::Connection::open_in_memory().unwrap();
        write(&stored, &db);
        assert_eq!(*stored.last.lock().unwrap(), None, "la même valeur repart à la publication suivante");

        db.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)").unwrap();
        *stored.last.lock().unwrap() = Some(json!(["une question"]));
        write(&stored, &db);
        assert_eq!(*stored.last.lock().unwrap(), Some(json!(["une question"])), "écrite, elle est tenue pour gardée");
    }
}
