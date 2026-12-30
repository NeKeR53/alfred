use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use rusqlite::Connection;
use serde_json::Value;
use tokio::sync::{broadcast, oneshot};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::events::AppEvent;
use crate::kernel::space::Space;

/// Port fixe du serveur local en développement, pour que le navigateur de test retrouve le pont HTTP.
pub const DEV_PORT: u16 = 14731;
/// Port de l’application publiée : fixe, pour que l’adresse d’une automatisation ou d’un webhook reste la même
/// d’un lancement à l’autre. Pris par un autre programme, Alfred en prend un libre (l’adresse change alors).
pub const RELEASE_PORT: u16 = 14732;

pub struct ServerInfo {
    pub port: u16,
}

/// Réponse attendue de l’interface (exécution d’une fonction, carte de placement, accord de permission).
pub type Pending = oneshot::Sender<Result<Value, String>>;

/// L’Alfred qui tourne dans ce programme (`AppState::running`). Un essai en ouvre plusieurs et n’en désigne aucun.
static RUNNING: OnceLock<Weak<AppState>> = OnceLock::new();

pub struct AppState {
    /// Données d’Alfred hors de l’espace : réglages, accords, journal, index des conversations, marketplaces.
    pub data_dir: PathBuf,
    pub events: broadcast::Sender<AppEvent>,
    space: RwLock<Option<Space>>,
    pub app_db: crate::kernel::held::Mutex<Connection>,
    /// Où est gardée la base du poste trouvée abîmée à ce lancement : l’utilisateur en est prévenu.
    pub damaged_db: Option<crate::kernel::app_db::Damaged>,
    pub server: OnceLock<ServerInfo>,
    pub pending: Mutex<HashMap<String, Pending>>,
    /// Demandes déjà prises en charge par une interface (`ui.claim`) : chacune ne s’exécute qu’une fois, même si
    /// plusieurs interfaces écoutent (fenêtre et navigateur de test en développement).
    claimed: Mutex<HashSet<String>>,
    /// Demandes encore en attente, avec leur nom : une fenêtre ouverte après coup montre les accords, et une interface
    /// qui a perdu des événements les reprend toutes.
    asked: Mutex<Vec<AppEvent>>,
    /// Conversations qui tournent (tour ou file), par interface ouverte : une demande pour une conversation au repos
    /// partout part tout de suite, sans laisser à une autre interface le temps de la réserver.
    running: Mutex<HashMap<String, HashSet<String>>>,
    pub watcher: Mutex<Option<notify::RecommendedWatcher>>,
    /// Jeton des outils d’Alfred remis à chaque processus d’agent → conversation qui l’a lancé.
    pub agent_tokens: Mutex<HashMap<String, String>>,
    /// Session de délégué fermée à la demande d’une interface → cette interface : sa tâche y reprendra
    /// (`delegation::closing`). Propre à cette instance d’Alfred, jamais partagé avec une autre.
    pub delegate_closers: Mutex<HashMap<String, String>>,
    /// Secret tiré à chaque lancement : il signe la clé qui ouvre le code d’un module à son seul cadre.
    pub frame_secret: [u8; 32],
    /// Écoutes « En continu » (A-35).
    pub listening: crate::kernel::parts::Listening,
    /// Le reste de ce que les domaines gardent (`part`).
    parts: crate::kernel::parts::Parts,
    /// Ce que chaque domaine offre aux autres (`port`).
    pub ports: crate::kernel::ports::Ports,
    /// Nombre de changements d’espace : un changement se voit même si son événement est perdu (`SpaceSwitches`).
    switches: AtomicU64,
}

/// Demande posée à l’interface : tranchée, expirée ou abandonnée, elle part des listes et des écrans.
struct Question<'a> {
    state: &'a AppState,
    id: String,
}

impl Drop for Question<'_> {
    fn drop(&mut self) {
        let Self { state, id } = self;
        if let Ok(mut pending) = state.pending.lock() {
            pending.remove(id);
        }
        if let Ok(mut asked) = state.asked.lock() {
            asked.retain(|event| event.payload.get("requestId").and_then(Value::as_str) != Some(id.as_str()));
        }
        if let Ok(mut claimed) = state.claimed.lock() {
            claimed.remove(id);
        }
        // Les interfaces qui l’affichent encore la retirent (accord, question d’agent).
        state.emit("ui:resolved", serde_json::json!({ "requestId": id }));
    }
}

/// Suit les changements d’espace sans dépendre de leur événement.
pub struct SpaceSwitches(u64);

impl SpaceSwitches {
    pub fn new(state: &AppState) -> Self {
        Self(state.switches.load(Ordering::SeqCst))
    }

    /// L’espace a-t-il changé depuis le dernier appel ?
    pub fn happened(&mut self, state: &AppState) -> bool {
        let now = state.switches.load(Ordering::SeqCst);
        std::mem::replace(&mut self.0, now) != now
    }
}

/// Deux UUID v4, soit 244 bits tirés du générateur du système.
fn random_secret() -> [u8; 32] {
    let mut secret = [0u8; 32];
    secret[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    secret[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    secret
}

impl AppState {
    /// L’état d’une base ouverte : le reste part vide. `AppState::new` est dans `assembly.rs`.
    pub(crate) fn opened(data_dir: PathBuf, app_db: Connection, damaged_db: Option<crate::kernel::app_db::Damaged>) -> Arc<Self> {
        let (events, _) = broadcast::channel(1024);
        Arc::new(Self {
            data_dir,
            events,
            space: RwLock::new(None),
            app_db: crate::kernel::held::Mutex::new("base d’Alfred", app_db),
            damaged_db,
            server: OnceLock::new(),
            pending: Mutex::new(HashMap::new()),
            claimed: Mutex::new(HashSet::new()),
            asked: Mutex::new(Vec::new()),
            watcher: Mutex::new(None),
            agent_tokens: Mutex::new(HashMap::new()),
            delegate_closers: Mutex::new(HashMap::new()),
            running: Mutex::new(HashMap::new()),
            parts: Default::default(),
            ports: Default::default(),
            frame_secret: random_secret(),
            listening: Default::default(),
            switches: AtomicU64::new(0),
        })
    }

    /// Celui-ci est l’Alfred de l’utilisateur : dit une fois, au démarrage.
    pub fn runs(self: &Arc<Self>) {
        let _ = RUNNING.set(Arc::downgrade(self));
    }

    pub fn running() -> Option<Arc<Self>> {
        RUNNING.get().and_then(Weak::upgrade)
    }

    /// Ce qu’un domaine garde dans cette instance.
    pub fn part<T: std::any::Any + Default + Send + Sync>(&self) -> Arc<T> {
        self.parts.get()
    }

    /// Ce qu’un autre domaine offre, par son contrat (`docs/domaines.md`).
    pub fn port<T: ?Sized + Send + Sync + 'static>(&self) -> Arc<T> {
        self.ports.get()
    }

    pub fn emit(&self, name: &str, payload: Value) {
        if name == "space:switched" {
            self.switches.fetch_add(1, Ordering::SeqCst);
        }
        // Aucun abonné : l’événement est simplement perdu.
        let _ = self.events.send(AppEvent { name: name.to_string(), payload });
    }

    /// La base d’Alfred, tenue tant que la garde vit. Le verrou retient le lieu de l’appelant.
    #[track_caller]
    pub fn app_db(&self) -> AppResult<crate::kernel::held::Guard<'_, rusqlite::Connection>> {
        self.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
    }

    pub fn space(&self) -> AppResult<Space> {
        self.space
            .read()
            .ok()
            .and_then(|space| space.clone())
            .ok_or_else(|| AppError::new("Aucun espace de travail n’est ouvert."))
    }

    pub fn try_space(&self) -> Option<Space> {
        self.space.read().ok().and_then(|space| space.clone())
    }

    /// Remplace l’espace ouvert, sans rien d’autre : `set_space` (`assembly.rs`) fait ce qui va avec.
    pub(crate) fn replace_space(&self, space: Option<Space>) {
        if let Ok(mut current) = self.space.write() {
            *current = space;
        }
    }

    pub fn server(&self) -> AppResult<&ServerInfo> {
        self.server.get().ok_or_else(|| AppError::new("Le serveur local d’Alfred n’a pas démarré."))
    }

    /// Demande quelque chose à l’interface et attend sa réponse (`ui.resolve`).
    pub async fn ask_ui(&self, name: &str, payload: Value, timeout: std::time::Duration) -> AppResult<Value> {
        self.ask_ui_as(uuid::Uuid::new_v4().to_string(), name, payload, timeout).await
    }

    /// [`Self::ask_ui`], sous un identifiant déjà connu de l’appelant.
    pub async fn ask_ui_as(&self, id: String, name: &str, mut payload: Value, timeout: std::time::Duration) -> AppResult<Value> {
        // La page travaille pour le cœur : elle reste au premier plan jusqu’à sa réponse (AP-148).
        let _busy = crate::kernel::busy::hold();
        let (sender, receiver) = oneshot::channel();
        if let Ok(mut pending) = self.pending.lock() {
            pending.insert(id.clone(), sender);
        }
        if let Some(object) = payload.as_object_mut() {
            object.insert("requestId".to_string(), Value::String(id.clone()));
        }
        // Une interface ouverte plus tard, ou qui a perdu l’annonce, doit retrouver la demande (`ui.waiting`).
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(AppEvent { name: name.to_string(), payload: payload.clone() });
        }
        // Retirée quoi qu’il arrive, même si l’appelant est annulé (script arrêté, connexion fermée) : la question
        // resterait sinon affichée pour toujours.
        let question = Question { state: self, id };
        self.emit(name, payload);
        let answer = tokio::time::timeout(timeout, receiver).await;
        drop(question);
        match answer {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(message))) => Err(AppError::new(message)),
            Ok(Err(_)) => Err(AppError::new("L’interface d’Alfred n’a pas répondu.")),
            Err(_) => Err(AppError::new("Délai dépassé : l’interface d’Alfred n’a pas répondu à temps.")),
        }
    }

    /// Réserve une demande en attente à l’interface qui la prend la première ; `false` pour les suivantes et pour
    /// une demande qui n’attend plus. Le backend diffuse ses demandes à toutes les interfaces connectées : sans
    /// cette réservation, une fonction s’exécutait une fois par interface, écritures comprises.
    pub fn claim_ui(&self, id: &str) -> bool {
        let waiting = self.pending.lock().is_ok_and(|pending| pending.contains_key(id));
        waiting && self.claimed.lock().is_ok_and(|mut claimed| claimed.insert(id.to_string()))
    }

    /// Une interface donne la liste entière de ses conversations qui tournent, à chaque changement.
    pub fn set_running(&self, interface: String, conversations: HashSet<String>) {
        if let Ok(mut running) = self.running.lock() {
            if conversations.is_empty() {
                running.remove(&interface);
            } else {
                running.insert(interface, conversations);
            }
        }
    }

    /// La conversation est-elle au repos dans toutes les interfaces ? Une interface fermée pendant un tour y reste : la
    /// demande attend alors un peu, comme si elle tournait.
    pub fn is_idle(&self, conversation: &str) -> bool {
        self.running.lock().is_ok_and(|running| !running.values().any(|list| list.contains(conversation)))
    }

    /// Questions `name` encore en attente, dans l’ordre où elles ont été posées.
    pub fn waiting_ui(&self, name: &str) -> Vec<Value> {
        self.asked
            .lock()
            .map(|asked| asked.iter().filter(|event| event.name == name).map(|event| event.payload.clone()).collect())
            .unwrap_or_default()
    }

    /// Toutes les demandes encore en attente, telles qu’annoncées (nom et contenu).
    pub fn all_waiting_ui(&self) -> Vec<AppEvent> {
        self.asked.lock().map(|asked| asked.clone()).unwrap_or_default()
    }

    pub fn resolve_ui(&self, id: &str, result: Result<Value, String>) -> AppResult<()> {
        let sender = self.pending.lock().ok().and_then(|mut pending| pending.remove(id));
        match sender {
            Some(sender) => {
                let _ = sender.send(result);
                Ok(())
            }
            None => Err(AppError::new("Cette demande n’attend plus de réponse.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une fenêtre relit l’espace dès l’annonce : annoncé avant d’être fermé, elle retrouvait l’ancien et le gardait à
    /// l’écran. Le verrou tenu ici retient la fermeture : rien ne doit être annoncé tant qu’elle n’est pas faite.
    #[test]
    fn closing_a_space_is_announced_once_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        state.set_space(Some(Space::open_or_create(&dir.path().join("espace"), Some("Essai")).unwrap()));
        let mut events = state.events.subscribe();
        let reading = state.space.read().unwrap();
        let closing = state.clone();
        let close = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(crate::entry::dispatch::dispatch(closing, "space.close", Value::Null)).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(events.try_recv().is_err(), "annoncé alors que l’espace est encore ouvert");
        drop(reading);
        close.join().unwrap();
        assert_eq!(events.try_recv().unwrap().name, "space:switched");
        assert!(state.try_space().is_none());
    }

    /// Au repos partout : aucune interface n’a la conversation. Chacune ne change que sa liste.
    #[tokio::test]
    async fn a_conversation_is_idle_when_no_window_runs_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(dir.path()).unwrap();
        let running = |interface: &str, conversations: serde_json::Value| {
            crate::entry::dispatch::dispatch(state.clone(), "ui.running", serde_json::json!({ "interface": interface, "conversations": conversations }))
        };
        let idle = |id: &str| crate::entry::dispatch::dispatch(state.clone(), "ui.idle", serde_json::json!({ "conversation": id }));
        assert_eq!(idle("alfred").await.unwrap(), true);
        running("principale", serde_json::json!(["alfred"])).await.unwrap();
        running("agents", serde_json::json!(["builder"])).await.unwrap();
        assert_eq!(idle("alfred").await.unwrap(), false);
        running("agents", serde_json::json!([])).await.unwrap();
        assert_eq!(idle("alfred").await.unwrap(), false, "la liste d’une autre fenêtre ne compte pas");
        assert_eq!(idle("builder").await.unwrap(), true);
        running("principale", serde_json::json!([])).await.unwrap();
        assert_eq!(idle("alfred").await.unwrap(), true);
    }

    /// Une fenêtre ouverte pendant qu’une question attend la retrouve, et elle disparaît une fois tranchée.
    #[tokio::test]
    async fn a_waiting_question_is_shown_to_a_window_opened_later() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(dir.path()).unwrap();
        let mut events = state.events.subscribe();
        let asking = state.clone();
        let question = tokio::spawn(async move {
            asking
                .ask_ui("permission:ask", serde_json::json!({ "resource": "client:jira" }), std::time::Duration::from_secs(5))
                .await
        });
        let id = loop {
            let event = events.recv().await.unwrap();
            if event.name == "permission:ask" {
                break event.payload["requestId"].as_str().unwrap().to_string();
            }
        };
        let waiting = state.waiting_ui("permission:ask");
        assert_eq!((waiting.len(), waiting[0]["resource"].as_str()), (1, Some("client:jira")));
        assert!(state.waiting_ui("function:call").is_empty());
        state.resolve_ui(&id, Ok(serde_json::json!({ "granted": true }))).unwrap();
        question.await.unwrap().unwrap();
        assert!(state.waiting_ui("permission:ask").is_empty());

        // Le demandeur est annulé avant la réponse : la question ne reste pas affichée.
        let asking = state.clone();
        let abandoned = tokio::spawn(async move {
            asking.ask_ui("permission:ask", serde_json::json!({}), std::time::Duration::from_secs(60)).await
        });
        while state.waiting_ui("permission:ask").is_empty() {
            tokio::task::yield_now().await;
        }
        abandoned.abort();
        let _ = abandoned.await;
        assert!(state.waiting_ui("permission:ask").is_empty());
        assert!(state.pending.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_request_is_claimed_by_a_single_interface() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let mut events = state.events.subscribe();
        let asking = state.clone();
        let answer = tokio::spawn(async move {
            asking.ask_ui("function:call", serde_json::json!({}), std::time::Duration::from_secs(5)).await
        });
        let event = events.recv().await.unwrap();
        let id = event.payload["requestId"].as_str().unwrap().to_string();

        assert!(state.claim_ui(&id), "la première interface obtient la demande");
        assert!(!state.claim_ui(&id), "les suivantes ne l’exécutent pas");
        assert!(!state.claim_ui("inconnue"), "une demande qui n’attend rien ne se réserve pas");

        state.resolve_ui(&id, Ok(Value::Bool(true))).unwrap();
        assert_eq!(answer.await.unwrap().unwrap(), Value::Bool(true));
        assert!(!state.claim_ui(&id), "une demande terminée ne se réserve plus");
        let resolved = events.recv().await.unwrap();
        assert_eq!((resolved.name.as_str(), resolved.payload["requestId"].as_str()), ("ui:resolved", Some(id.as_str())));
    }
}
