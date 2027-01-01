//! Les scripts en cours : leurs droits, leur échéance, et la table où leurs requêtes les retrouvent.

use std::sync::Mutex;
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{AppError, AppResult, arg};
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::Instant;

/// Durée maximale d’une exécution, comptée depuis que la page l’a commencée.
pub const MAX_DURATION: Duration = Duration::from_secs(60);

/// Pas de la minuterie d’une exécution en cours.
const TICK: Duration = Duration::from_secs(2);

/// Retard de cette minuterie à partir duquel le Mac a figé : ce temps n’est pas compté au script.
const FROZEN: Duration = Duration::from_secs(2);

/// Temps figé rendu à une exécution, au plus.
const FROZEN_MAX: Duration = Duration::from_secs(60);

/// Exécution en cours : ce que ses requêtes peuvent faire, et ce qu’elles ont fait.
pub(super) struct Run {
    pub(super) conversation: String,
    /// Agent dont une automatisation lance le script gardé (AP-97) : ses droits se lisent sur sa fiche, sans conversation
    /// ouverte. `None` : ceux de la conversation.
    pub(super) owner: Option<String>,
    pub(super) scope: Option<AgentScope>,
    pub(super) js: String,
    /// Échéance : celle du départ, puis de l’exécution ; repoussée du temps passé à attendre un accord.
    pub(super) deadline: Arc<Deadline>,
    /// Durée laissée à l’exécution une fois commencée.
    pub(super) limit: Duration,
    /// La page a commencé le script.
    pub(super) started: AtomicBool,
    pub(super) calls: Mutex<Vec<String>>,
    /// Les fonctions rendent leurs données d’exemple, sans joindre aucun service.
    pub(super) examples: bool,
    /// Conversation au nom de laquelle partent ses commandes `alfred` (AP-113).
    pub(super) thread: String,
    /// Passage d’automatisation que mène le script : `thread` y est rattachée à la première commande.
    pub(super) passage: Option<AgentScope>,
    /// Script dont une commande `alfred run` ou `alfred call` a lancé celle-ci : même échéance, et ses appels comptent
    /// aussi pour lui.
    pub(super) parent: Option<Arc<Run>>,
    /// Le script est coupé avant sa fin : ce qu’il a lancé s’arrête avec lui.
    pub(super) cut: tokio::sync::watch::Sender<bool>,
    /// Passage « En continu » qui l’a lancé (A-35) : ses commandes y retiennent leurs lignes de Journal.
    pub(super) pass: Option<Arc<crate::kernel::listening_pass::ListeningPass>>,
}

impl Run {
    /// Un module secret ne s’ouvre qu’à un modèle secret ; tous les autres sont ouverts à tous les agents (AP-101).
    pub(super) fn reaches_module(&self, state: &AppState, module: &str) -> AppResult<()> {
        match &self.owner {
            Some(agent) => state.port::<dyn crate::ai::api::Secrecy>().guard_module_for_agent(state, agent, module),
            None => state.port::<dyn crate::ai::api::Secrecy>().guard_module(state, &self.conversation, module),
        }
    }

    /// La page commence le script : ses 60 s partent de là, une seule fois.
    pub(super) fn begin(&self) {
        if self.parent.is_none() && !self.started.swap(true, Ordering::SeqCst) {
            self.set_deadline(Instant::now() + self.limit);
        }
    }

    /// Ce que dit une échéance passée : le script a trop duré, ou n’est jamais parti.
    pub(super) fn expired(&self) -> AppError {
        if self.parent.is_some() || self.started.load(Ordering::SeqCst) {
            too_long()
        } else {
            AppError::new("Le script n’a pas pu démarrer.")
        }
    }

    pub(super) fn deadline_at(&self) -> Instant {
        *self.deadline.at.borrow()
    }

    pub(super) fn set_deadline(&self, at: Instant) {
        self.deadline.at.send_replace(at);
    }
}

/// L’échéance d’un script. Qui l’attend dort jusqu’à elle, se réveille si elle bouge, et tous les [`TICK`] pour voir si
/// le Mac a figé : aucun réveil hors d’une exécution.
pub(super) struct Deadline {
    at: tokio::sync::watch::Sender<Instant>,
    /// Dernier passage de la minuterie, et temps figé déjà rendu. Partagés : un même arrêt ne se rend qu’une fois.
    clock: Mutex<(Instant, Duration)>,
}

impl Deadline {
    pub(super) fn new(at: Instant) -> Arc<Self> {
        Arc::new(Self { at: tokio::sync::watch::Sender::new(at), clock: Mutex::new((Instant::now(), Duration::ZERO)) })
    }

    pub(super) async fn passed(&self) {
        let mut moved = self.at.subscribe();
        loop {
            let at = *moved.borrow_and_update();
            tokio::select! {
                _ = tokio::time::sleep_until(at.min(Instant::now() + TICK)) => {}
                // L’émetteur vit autant que `self` : l’attente ne finit que par un changement.
                _ = moved.changed() => {}
            }
            self.forgive();
            if Instant::now() >= *self.at.borrow() {
                return;
            }
        }
    }

    /// La minuterie passe en retard : le Mac n’a rien fait tourner, le script non plus. L’échéance recule d’autant.
    pub(super) fn forgive(&self) {
        let Ok(mut clock) = self.clock.lock() else { return };
        let now = Instant::now();
        let gap = now.saturating_duration_since(clock.0);
        clock.0 = now;
        if gap <= TICK + FROZEN {
            return;
        }
        let lost = (gap - TICK).min(FROZEN_MAX.saturating_sub(clock.1));
        clock.1 += lost;
        self.at.send_modify(|at| *at += lost);
    }
}

tokio::task_local! {
    /// Le script dont une commande `alfred` est en cours.
    pub(super) static CALLER: Arc<Run>;
}

pub(super) fn caller() -> Option<Arc<Run>> {
    CALLER.try_with(Arc::clone).ok()
}

/// Repousse l’échéance du script qui attend la réponse de l’utilisateur à une carte, jusqu’à la fin de l’attente : la
/// carte a tout son temps, le calcul garde ses 60 s.
pub(crate) struct Pause(Option<(Arc<Run>, Instant, Instant)>);

pub(crate) fn pause(wait: Duration) -> Pause {
    Pause(caller().map(|run| {
        let before = run.deadline_at();
        run.set_deadline(before + wait + Duration::from_secs(5));
        (run, before, Instant::now())
    }))
}

impl Drop for Pause {
    fn drop(&mut self) {
        if let Some((run, before, since)) = &self.0 {
            run.set_deadline(*before + since.elapsed());
        }
    }
}

pub(super) fn runs() -> &'static Mutex<HashMap<String, Arc<Run>>> {
    static RUNS: OnceLock<Mutex<HashMap<String, Arc<Run>>>> = OnceLock::new();
    RUNS.get_or_init(Default::default)
}

/// Retire l’exécution de la table quand elle se termine, quelle qu’en soit l’issue. Coupée avant sa réponse (arrêt,
/// durée dépassée), elle arrête ce qu’elle a lancé et ferme son cadre.
pub(super) struct Registered<'a> {
    pub(super) state: &'a AppState,
    pub(super) id: String,
    pub(super) answered: bool,
}

impl<'a> Registered<'a> {
    pub(super) fn new(state: &'a AppState, id: &str, run: Arc<Run>) -> AppResult<Self> {
        runs().lock().map_err(|_| AppError::new("Code Mode indisponible."))?.insert(id.to_string(), run);
        Ok(Self { state, id: id.to_string(), answered: false })
    }
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let run = runs().lock().ok().and_then(|mut all| all.remove(&self.id));
        if !self.answered {
            if let Some(run) = run {
                run.cut.send_replace(true);
            }
            self.state.emit("agent:codeCancel", json!({ "run": self.id }));
        }
    }
}

/// Clé qui ouvre le code d’une exécution à son cadre : signée par le secret du lancement, inconnue des pages.
pub fn frame_key(state: &AppState) -> String {
    let mac = crate::functions::api::hmac_sha256(&state.frame_secret, b"cadre:code-agent");
    crate::kernel::hex::encode(&mac[..16])
}

/// Code transpilé d’une exécution en cours, servi au cadre par `pages.rs`.
pub fn script(run: &str) -> Option<String> {
    runs().lock().ok()?.get(run).map(|run| run.js.clone())
}

/// Pour qui tourne une exécution (voir `Run`).
pub(super) struct Who {
    pub(super) conversation: String,
    pub(super) owner: Option<String>,
    pub(super) scope: Option<AgentScope>,
    pub(super) thread: String,
    pub(super) passage: Option<AgentScope>,
    pub(super) parent: Option<Arc<Run>>,
}

impl Who {
    /// La conversation ; dans un script, celle et les droits de ce script.
    pub(super) fn of(state: &AppState, conversation: &str) -> Self {
        if let Some(run) = caller() {
            return Who {
                conversation: run.conversation.clone(),
                owner: run.owner.clone(),
                scope: run.scope.clone(),
                thread: run.thread.clone(),
                passage: run.passage.clone(),
                parent: Some(run),
            };
        }
        Who {
            conversation: conversation.to_string(),
            owner: None,
            scope: crate::kernel::conversation_scope::tool_scope(state, conversation),
            thread: conversation.to_string(),
            passage: None,
            parent: None,
        }
    }

    pub(super) fn run(self, js: String, time: Duration, examples: bool) -> Arc<Run> {
        let deadline = self.parent.as_ref().map_or_else(|| Deadline::new(Instant::now() + time), |parent| parent.deadline.clone());
        Arc::new(Run {
            conversation: self.conversation,
            owner: self.owner,
            scope: self.scope,
            js,
            deadline,
            limit: time,
            started: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
            examples,
            thread: self.thread,
            passage: self.passage,
            parent: self.parent,
            cut: tokio::sync::watch::Sender::new(false),
            pass: crate::kernel::listening_pass::current(),
        })
    }
}

pub(super) fn too_long() -> AppError {
    AppError::new(format!("Durée maximale dépassée ({} s).", MAX_DURATION.as_secs()))
}

pub(super) fn active(args: &Value) -> AppResult<Arc<Run>> {
    let id: String = arg(args, "run")?;
    let run = runs()
        .lock()
        .ok()
        .and_then(|all| all.get(&id).cloned())
        .ok_or_else(|| AppError::new("Cette exécution est terminée."))?;
    // Après un arrêt du Mac, la demande du script peut passer avant la minuterie.
    run.deadline.forgive();
    if Instant::now() > run.deadline_at() {
        return Err(run.expired());
    }
    Ok(run)
}

pub(super) fn count(run: &Run, what: String) -> AppResult<()> {
    let mut counted = Some(run);
    while let Some(run) = counted {
        run.calls.lock().map_err(|_| AppError::new("Code Mode indisponible."))?.push(what.clone());
        counted = run.parent.as_deref();
    }
    Ok(())
}
