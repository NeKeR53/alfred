//! La liaison avec un `app-server` : requêtes numérotées et leurs réponses.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::config::imposed;
use super::generated as g;
use super::protocol::{protocol_error, typed, CLIENT, REQUEST_TIMEOUT};
use crate::agents::adapters::process::LineProcess;
use crate::agents::program::{command, unavailable};
use crate::kernel::error::{AppError, AppResult};

pub(super) type Pending = Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>;

/// Liaison JSON-RPC avec un `codex app-server`.
pub(super) struct Rpc {
    pub(super) process: Mutex<Option<Arc<LineProcess>>>,
    pub(super) next: AtomicI64,
    pub(super) pending: Pending,
}

impl Rpc {
    pub(super) fn process(&self) -> AppResult<Arc<LineProcess>> {
        self.process.lock().ok().and_then(|process| process.clone()).ok_or_else(unavailable)
    }

    pub(super) fn write(&self, message: &Value) -> AppResult<()> {
        Ok(self.process()?.write(message)?)
    }

    pub(super) async fn request(&self, method: &str, params: Value) -> AppResult<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (sender, receiver) = oneshot::channel();
        self.pending.lock().map_err(|_| unavailable())?.insert(id, sender);
        if self.write(&json!({ "method": method, "id": id, "params": params })).is_err() {
            self.pending.lock().map_err(|_| unavailable())?.remove(&id);
            return Err(protocol_error("communiquer avec le processus"));
        }
        match tokio::time::timeout(REQUEST_TIMEOUT, receiver).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(detail))) => Err(imposed(&detail).unwrap_or_else(|| {
                AppError::new(format!(
                    "Codex CLI n’a pas pu traiter la requête ({}). Fermez la conversation puis réessayez.",
                    crate::agents::event::redacted(&detail)
                ))
            })),
            Ok(Err(_)) => Err(AppError::new("Codex s’est arrêté.")),
            Err(_) => {
                if let Ok(mut pending) = self.pending.lock() {
                    pending.remove(&id);
                }
                Err(protocol_error("obtenir une réponse du processus"))
            }
        }
    }

    pub(super) fn notify(&self, method: &str, params: Value) -> AppResult<()> {
        self.write(&json!({ "method": method, "params": params }))
    }

    /// Range une réponse ; rend le message s’il n’en est pas une.
    pub(super) fn route(&self, message: Value) -> Option<Value> {
        if message.get("method").is_some() {
            return Some(message);
        }
        let id = message["id"].as_i64()?;
        let sender = self.pending.lock().ok()?.remove(&id)?;
        let outcome = match message.get("error") {
            Some(error) => Err(error["message"].as_str().unwrap_or("erreur").to_owned()),
            None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = sender.send(outcome);
        None
    }

    pub(super) fn fail_pending(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    pub(super) fn terminate(&self) {
        self.fail_pending();
        if let Some(process) = self.process.lock().ok().and_then(|mut process| process.take()) {
            process.terminate();
        }
    }
}

/// Lance `codex app-server` et fait la poignée de main.
pub(super) async fn connect(
    program: &Path,
    cwd: &str,
    config: Vec<String>,
    env: Vec<(&'static str, String)>,
    on_message: impl Fn(&Arc<Rpc>, Value) + Send + Sync + 'static,
    on_exit: impl FnOnce(Option<String>) + Send + 'static,
) -> AppResult<Arc<Rpc>> {
    let rpc = Arc::new(Rpc { process: Mutex::new(None), next: AtomicI64::new(0), pending: Mutex::new(HashMap::new()) });
    let mut command = command(program, Some(cwd));
    command.arg("app-server").args(config);
    command.envs(env);
    let (reader, exiting) = (Arc::downgrade(&rpc), Arc::downgrade(&rpc));
    let process = LineProcess::spawn(
        &mut command,
        move |line| {
            let (Some(rpc), Ok(message)) = (reader.upgrade(), serde_json::from_str::<Value>(line)) else { return };
            if let Some(message) = rpc.route(message) {
                on_message(&rpc, message);
            }
        },
        move |_| {
            let reason = exiting.upgrade().and_then(|rpc| {
                rpc.fail_pending();
                rpc.process.lock().ok().and_then(|process| process.clone()).and_then(|process| process.stderr_reason())
            });
            on_exit(reason);
        },
    )
        .map_err(|error| crate::agents::program::not_launched("codex", error))?;
    if let Ok(mut slot) = rpc.process.lock() {
        *slot = Some(process);
    }
    let params = typed::<g::InitializeParams>(json!({
        "clientInfo": { "name": CLIENT.0, "title": CLIENT.1, "version": env!("CARGO_PKG_VERSION") },
        // `thread/backgroundTerminals/*`, sans quoi une commande survit à l’arrêt de son tour (AP-81).
        "capabilities": { "experimentalApi": true },
    }))?;
    if let Err(error) = rpc.request("initialize", params).await {
        rpc.terminate();
        return Err(error);
    }
    rpc.notify("initialized", json!({}))?;
    Ok(rpc)
}
