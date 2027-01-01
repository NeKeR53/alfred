//! `codex app-server` partagé entre les conversations (`agents::pool`), comme dans T3 Code : un seul processus sert
//! tous les fils Codex de mêmes réglages. Chaque message va à la conversation dont il porte le fil (`threadId`).
//!
//! Ce qui est propre à une conversation va dans la configuration de son fil, jamais dans le processus : l’environnement
//! des commandes (`shell_environment_policy.set`, avec le jeton de la CLI `alfred`), les règles d’autorisation, le
//! dossier. À la fermeture, Alfred arrête le tour en cours et décharge le fil (`thread/unsubscribe`). Codex refuse de
//! reprendre un fil qui se décharge, et garderait la configuration d’un fil encore chargé : une reprise attend donc la
//! fin du déchargement. Codex 0.178 décharge avant de répondre à `thread/unsubscribe` (état `notLoaded`, sans
//! `thread/closed`) ; une version qui décharge plus tard l’annonce par `thread/closed` ou par cet état.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;

use super::conversation::Inner;
use super::rpc::{connect, Rpc};
use crate::agents::adapters::{app_runtime, folders};
use crate::agents::pool::{Pool, Pooled};
use crate::kernel::error::AppResult;

/// Attente au plus de la fin du déchargement d’un fil.
const UNLOAD_WAIT: Duration = Duration::from_secs(10);

pub(super) type Lease = crate::agents::pool::Lease<Shared>;

static POOL: LazyLock<Pool<Shared>> = LazyLock::new(Pool::default);

/// Fils en cours de déchargement, tous serveurs confondus : `true` quand Codex l’a fini. Une conversation qui change de mode
/// reprend son fil sur un autre serveur, qui le refuse tant que le premier le tient.
static UNLOADING: LazyLock<Mutex<HashMap<String, watch::Sender<bool>>>> = LazyLock::new(Mutex::default);

pub(super) struct Shared {
    pub rpc: Arc<Rpc>,
    pub router: Arc<Router>,
}

impl Pooled for Shared {
    fn exited(&self) -> bool {
        self.router.exited.load(Ordering::SeqCst) || self.rpc.process().is_err()
    }
    fn stop(&self) {
        self.rpc.terminate();
    }
}

/// Fils d’une conversation qui se ferme.
pub(super) struct Closing {
    pub thread: Option<String>,
    pub turn: Option<String>,
    /// Fils des sous-agents, et leur tour en cours.
    pub children: Vec<String>,
    pub child_turns: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct Router {
    members: Mutex<Vec<Weak<Inner>>>,
    exited: AtomicBool,
}

impl Router {
    fn members(&self) -> Vec<Arc<Inner>> {
        let Ok(mut members) = self.members.lock() else { return Vec::new() };
        members.retain(|member| member.strong_count() > 0);
        members.iter().filter_map(Weak::upgrade).collect()
    }

    pub fn join(&self, inner: &Arc<Inner>) {
        if let Ok(mut members) = self.members.lock() {
            members.push(Arc::downgrade(inner));
        }
    }

    /// Conversation d’un fil : le sien, ou celui d’un de ses sous-agents.
    fn owner(members: &[Arc<Inner>], thread: &str) -> Option<Arc<Inner>> {
        let owns = |inner: &Arc<Inner>, child: bool| {
            inner.state.lock().is_ok_and(|state| {
                if child {
                    state.tasks.contains_key(thread)
                } else {
                    state.thread_id.as_deref() == Some(thread)
                }
            })
        };
        members.iter().find(|inner| owns(inner, false)).or_else(|| members.iter().find(|inner| owns(inner, true))).cloned()
    }

    fn dispatch(&self, rpc: &Arc<Rpc>, message: Value) {
        let method = message["method"].as_str().unwrap_or_default();
        let thread = message["params"]["threadId"].as_str().map(str::to_owned);
        let unloaded = method == "thread/closed" || message["params"]["status"]["type"] == "notLoaded";
        if let (true, Some(thread)) = (unloaded, &thread) {
            self.unloaded(thread);
        }
        if method == "thread/closed" {
            return;
        }
        let members = self.members();
        let owner = thread.as_deref().and_then(|thread| Self::owner(&members, thread));
        if message.get("id").is_some() {
            // Une requête n’a qu’une réponse : une seule conversation la reçoit.
            match owner.or_else(|| thread.is_none().then(|| members.first().cloned()).flatten()) {
                Some(inner) => inner.handle(rpc, message),
                None => {
                    let _ = rpc.write(&json!({ "id": message["id"], "error": { "code": -32601, "message": "Aucune conversation d’Alfred n’attend cette requête." } }));
                }
            }
            return;
        }
        match owner {
            Some(inner) => inner.handle(rpc, message),
            // Sans fil connu : chaque conversation trie (un sous-agent qu’elle ne suit pas encore est ignoré).
            None => {
                for inner in members {
                    inner.handle(rpc, message.clone());
                }
            }
        }
    }

    fn exit(&self, reason: Option<String>) {
        self.exited.store(true, Ordering::SeqCst);
        // Ses fils en déchargement se libèrent seuls : leurs requêtes échouent avec lui (`leave`).
        let members: Vec<Arc<Inner>> = self.members.lock().map(|mut members| members.drain(..).filter_map(|member| member.upgrade()).collect()).unwrap_or_default();
        for inner in members {
            inner.handle_exit(reason.clone());
            if let Some(forget) = inner.forget.lock().ok().and_then(|mut forget| forget.take()) {
                forget();
            }
        }
    }

    fn unloaded(&self, thread: &str) {
        if let Some(done) = UNLOADING.lock().ok().and_then(|mut unloading| unloading.remove(thread)) {
            let _ = done.send(true);
        }
    }

    /// Attend que Codex ait déchargé `thread`, s’il le décharge. `closing` : Codex vient de dire qu’il le décharge.
    pub async fn closed(&self, thread: &str, closing: bool) {
        let Some(mut done) = UNLOADING.lock().ok().and_then(|mut unloading| {
            if closing {
                return Some(unloading.entry(thread.to_owned()).or_insert_with(|| watch::channel(false).0).subscribe());
            }
            unloading.get(thread).map(watch::Sender::subscribe)
        }) else {
            return;
        };
        let _ = tokio::time::timeout(UNLOAD_WAIT, done.wait_for(|done| *done)).await;
    }

    /// Retire une conversation : son tour s’arrête, puis Codex décharge ses fils. Le fil est marqué « en déchargement »
    /// tout de suite : une reprise qui suit l’attend.
    pub fn leave(self: &Arc<Self>, inner: &Arc<Inner>, rpc: &Arc<Rpc>, closing: Closing) {
        if let Ok(mut members) = self.members.lock() {
            members.retain(|member| member.upgrade().is_some_and(|member| !Arc::ptr_eq(&member, inner)));
        }
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        let Some(thread) = closing.thread else { return };
        if let Ok(mut unloading) = UNLOADING.lock() {
            unloading.entry(thread.clone()).or_insert_with(|| watch::channel(false).0);
        }
        let (router, rpc) = (self.clone(), rpc.clone());
        let work = async move {
            let turns = closing.turn.map(|turn| (thread.clone(), turn)).into_iter().chain(closing.child_turns);
            for (thread, turn) in turns {
                let _ = rpc.request("turn/interrupt", json!({ "threadId": thread, "turnId": turn })).await;
            }
            // Les commandes meurent avec la conversation : le processus, partagé, les garderait (AP-81).
            for thread in std::iter::once(&thread).chain(&closing.children) {
                let _ = rpc.request("thread/backgroundTerminals/clean", json!({ "threadId": thread })).await;
            }
            for child in closing.children {
                let _ = rpc.request("thread/unsubscribe", json!({ "threadId": child })).await;
            }
            // Déchargé avant la réponse, déjà déchargé ou refusé : rien de plus à attendre. Une reprise trop tôt est
            // refusée (« is closing ») et attend `thread/closed`.
            let _ = rpc.request("thread/unsubscribe", json!({ "threadId": thread })).await;
            router.unloaded(&thread);
        };
        // Hors d’un runtime aussi : la fermeture d’Alfred ferme ses conversations.
        app_runtime::spawn(crate::kernel::blocking::off_workers(work));
    }
}

/// Emprunte le serveur de ces réglages, et le lance s’il ne tourne pas. `dir` : son dossier à lui, stable ; chaque fil
/// donne le sien.
/// `env` : le même pour toutes les conversations de ces réglages.
pub(super) async fn borrow(program: &Path, dir: &Path, config: Vec<String>, env: Vec<(&'static str, String)>) -> AppResult<Lease> {
    POOL.borrow((program.to_owned(), config.clone()), async || {
        folders::create(dir).await?;
        let router = Arc::new(Router::default());
        let (dispatching, exiting) = (router.clone(), router.clone());
        let rpc = connect(
            program,
            &dir.to_string_lossy(),
            config,
            env,
            move |rpc, message| dispatching.dispatch(rpc, message),
            move |reason| exiting.exit(reason),
        )
        .await?;
        Ok(Shared { rpc, router })
    })
    .await
}

pub(super) fn shutdown() {
    POOL.shutdown();
}
