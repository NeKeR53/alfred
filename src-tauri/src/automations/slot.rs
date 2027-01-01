//! Les passages en cours : leur place, leur échéance (AP-185), leur arrêt (AP-66).

use chrono::NaiveDateTime;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use super::adapters::store::lock_db;
use super::definition::existing;

/// Un passage en cours, et de quoi l’arrêter (AP-66).
pub(super) struct Passage {
    /// Début, à l’horloge du mur : « depuis quand », pour l’utilisateur.
    pub(super) since: String,
    /// En temps d’éveil (AP-185) : dernier progrès, et échéance.
    pub(super) beat: Mutex<(Duration, Duration)>,
    /// Libéré par le filet : sa place est à un autre, il n’écrit plus rien.
    pub(super) dead: std::sync::atomic::AtomicBool,
    /// Arrête les programmes qu’il a lancés.
    pub(super) halt: Arc<std::sync::atomic::AtomicBool>,
    /// Conversation de l’agent qui y travaille, si une est lancée.
    pub(super) conversation: Mutex<Option<String>>,
    /// L’utilisateur a demandé l’arrêt.
    pub(super) stopped: std::sync::atomic::AtomicBool,
    /// Coupe le passage là où il en est.
    pub(super) cut: tokio::sync::Notify,
}

impl Default for Passage {
    fn default() -> Self {
        let now = crate::kernel::awake::now();
        Self {
            since: crate::kernel::app_db::now(),
            beat: Mutex::new((now, now + MARGIN)),
            dead: Default::default(),
            halt: Default::default(),
            conversation: Default::default(),
            stopped: Default::default(),
            cut: Default::default(),
        }
    }
}

impl Passage {
    /// Il entreprend quelque chose qui dure `limit` au plus : son échéance recule d’autant.
    pub(super) fn expect(&self, limit: Duration) {
        let now = crate::kernel::awake::now();
        if let Ok(mut beat) = self.beat.lock() {
            *beat = (now, now + limit + MARGIN);
        }
    }

    pub(super) fn beat(&self) -> Duration {
        self.beat.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0
    }

    pub(super) fn due(&self) -> Duration {
        self.beat.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1
    }

    pub(super) fn is_dead(&self) -> bool {
        self.dead.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }
}

pub(super) fn running() -> &'static Mutex<HashMap<String, Arc<Passage>>> {
    static RUNNING: OnceLock<Mutex<HashMap<String, Arc<Passage>>>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

pub(super) fn passage_key(space: &str, id: &str) -> String {
    format!("{space}\u{0}{id}")
}

pub(super) fn passage(space: &str, id: &str) -> Option<Arc<Passage>> {
    running().lock().ok()?.get(&passage_key(space, id)).cloned()
}

/// L’agent de ce passage travaille dans cette conversation : « Arrêter » sait laquelle couper.
pub(super) fn note_conversation(space: &Space, id: &str, conversation: &str) {
    // Le sien d’abord : un passage libéré qui se réveille n’écrit pas dans le suivant.
    if let Some(mut known) = current().or_else(|| passage(&space.key(), id)).as_ref().and_then(|passage| passage.conversation.lock().ok()) {
        *known = Some(conversation.to_string());
    }
}

/// Conversations dont l’utilisateur a arrêté le tour pendant un passage : le passage est arrêté, il n’a pas échoué.
pub(super) fn halted() -> &'static Mutex<HashSet<String>> {
    static HALTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    HALTED.get_or_init(Default::default)
}

/// Nom de l’automatisation dont le passage parle à l’utilisateur (AP-66) ; rien si elle n’existe plus.
pub fn name_of(state: &AppState, id: &str) -> Option<String> {
    let space = state.try_space()?;
    let db = lock_db(state).ok()?;
    existing(&db, &space.key(), id).ok().map(|automation| automation.name)
}

/// Ce que la coquille écoute pour arrêter l’agent d’un passage.
pub(super) const STOP_EVENT: &str = "automation:stop";

/// Attente au plus que l’agent d’un passage arrêté rende la main ; au-delà, le passage est coupé sans lui.
pub(super) const STOP_GRACE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 8 });

/// « Arrêter » un passage en cours (AP-66). L’agent qui y travaille est arrêté par la coquille, puis le passage finit
/// comme arrêté : ni échec, ni alerte, ni reprise par son responsable. Une fonction déjà partie peut finir ; aucune
/// étape ne part après elle. Rend `false` si rien ne tournait.
/// `aimed` : la conversation montrée à l’utilisateur ; celle d’une revue n’arrête pas le passage du moment.
pub(super) async fn stop_passage(state: &Arc<AppState>, space: &str, id: &str, aimed: Option<&str>) -> bool {
    let Some(passage) = passage(space, id) else { return false };
    let conversation = passage.conversation.lock().ok().and_then(|known| known.clone());
    if aimed.is_some() && aimed != conversation.as_deref() {
        return false;
    }
    passage.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
    let ended = || running().lock().is_ok_and(|running| !running.get(&passage_key(space, id)).is_some_and(|now| Arc::ptr_eq(now, &passage)));
    let wait = |limit: Duration| async move {
        let started = Instant::now();
        while !ended() && started.elapsed() < limit {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    if let Some(conversation) = conversation {
        state.emit(STOP_EVENT, json!({ "automation": id, "conversation": conversation }));
        wait(STOP_GRACE).await;
    }
    if !ended() {
        passage.cut.notify_one();
        wait(STOP_GRACE).await;
    }
    // Ce que ce passage demandait n’a plus d’objet (AP-158).
    state.port::<dyn crate::kernel::contracts::user::Attention>().withdraw(state, crate::kernel::contracts::user::Gone::Automation(id));
    true
}

/// Place d’une automatisation en cours : une même automatisation ne tourne jamais deux fois à la fois.
pub(super) struct Slot(pub(super) String, pub(super) Arc<Passage>, Arc<dyn crate::kernel::contracts::user::Activity>);

impl Slot {
    pub(super) fn take(state: &AppState, space: &str, id: &str) -> Option<Self> {
        let activity = state.port::<dyn crate::kernel::contracts::user::Activity>();
        let key = passage_key(space, id);
        let mut running = running().lock().ok()?;
        if running.contains_key(&key) {
            return None;
        }
        let passage = Arc::new(Passage::default());
        running.insert(key.clone(), passage.clone());
        taken(&key);
        Some(Self(key, passage, activity))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Libéré par le filet : la place est peut-être déjà à un autre.
        if self.1.is_dead() {
            return;
        }
        // Avant de rendre la place : le passage suivant fait sa propre nouvelle. Sans attendre la pastille (AP-185).
        self.2.passage_ended(self.0.split('\u{0}').next_back().unwrap_or_default());
        if let Ok(mut running) = running().lock() {
            if running.get(&self.0).is_some_and(|held| Arc::ptr_eq(held, &self.1)) {
                running.remove(&self.0);
            }
        }
    }
}

/// Automatisations de l’espace en cours, pour le redémarrage du gardien (AP-185). Sans verrou de la pastille ni base.
pub fn running_ids() -> Vec<String> {
    running()
        .lock()
        .map(|running| running.keys().filter_map(|key| key.split_once('\u{0}')).map(|(_, id)| id.to_string()).filter(|id| !id.ends_with(":superviser")).collect())
        .unwrap_or_default()
}

pub(super) fn is_running(space: &str, id: &str) -> bool {
    passage(space, id).is_some()
}

/// Marge après la limite de ce que fait le passage, et temps laissé à ce qui l’entoure (préparer, écrire sa fin).
pub(super) const MARGIN: Duration = Duration::from_secs(5 * 60);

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

/// Refus d’affilée, par automatisation.
pub(super) fn refusals() -> &'static Mutex<HashMap<String, u32>> {
    static REFUSALS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    REFUSALS.get_or_init(Default::default)
}

/// Un passage a sa place : la série de refus est finie.
pub(super) fn taken(key: &str) {
    if let Ok(mut refusals) = refusals().lock() {
        refusals.remove(key);
    }
}

/// Minute du dernier départ du planning, par automatisation : une minute ne part qu’une fois.
pub(super) fn fired() -> &'static Mutex<HashMap<String, NaiveDateTime>> {
    static FIRED: OnceLock<Mutex<HashMap<String, NaiveDateTime>>> = OnceLock::new();
    FIRED.get_or_init(|| Mutex::new(HashMap::new()))
}
