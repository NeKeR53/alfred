//! Ce que le serveur envoie : le direct, les sessions des sous-agents, et le rattrapage après une coupure.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;

use super::conversation::OpenCode;
use super::enclosed::give_environment;
use super::generated::types;
use super::mapping::{self, ExecutionEnd, ServerEvent, SseDecoder};
use super::protocol::{tolerant, unavailable};
use crate::agents::adapters::app_runtime;
use crate::agents::event::{DeliveryState, HarnessEvent, SessionStatus};
use crate::kernel::error::AppResult;

impl OpenCode {
    pub(super) fn handle_event(self: &Arc<Self>, event: &ServerEvent) {
        let mut gap = false;
        let mapped = {
            let Ok(mut state) = self.state.lock() else { return };
            if let Some(seq) = event.seq {
                gap = state.last_seq.is_some_and(|last| seq > last + 1);
                state.last_seq = Some(state.last_seq.map_or(seq, |last| last.max(seq)));
            }
            if event.kind == "permission.asked" {
                Vec::new()
            } else {
                state.mapper.map(event)
            }
        };
        // Exécution qu’OpenCode lance lui-même, au retour d’un sous-agent : sans cela, `finish` ignorait sa fin et la
        // réponse restait « en cours » (AP-138).
        if event.kind == "session.execution.started" && !self.running.send_replace(true) {
            if let Ok(mut state) = self.state.lock() {
                state.user_message_id = None;
            }
            self.emit(HarnessEvent::status(SessionStatus::Responding));
        }
        for mapped in mapped {
            self.emit(mapped);
        }
        if event.kind == "permission.asked" {
            self.on_permission(&event.data);
        } else if event.kind == "permission.replied" {
            if let (Ok(mut state), Some(id)) = (self.state.lock(), event.data["requestID"].as_str()) {
                if state.permissions.remove(id).is_some() {
                    self.emit(HarnessEvent::ApprovalClosed { id: id.to_owned() });
                }
            }
        } else if let Some(end) = ExecutionEnd::from_event(&event.kind, &event.data) {
            self.finish(end);
        }
        if gap {
            app_runtime::spawn(crate::kernel::blocking::off_workers(resync(self.clone())));
        }
    }

    /// Événement hors de la conversation : session d’un sous-agent, commande de fond.
    pub(super) fn handle_side_event(self: &Arc<Self>, event: &ServerEvent) {
        let (events, child) = match self.state.lock() {
            Ok(mut state) => {
                let events = state.tasks.map(&self.id, event);
                (events, event.session_id.as_deref().is_some_and(|session| state.tasks.owns(session)))
            }
            Err(_) => return,
        };
        for event in events {
            self.emit(event);
        }
        // Une session fille n’hérite pas de l’environnement : sans lui, la CLI `alfred` de ce sous-agent n’aurait pas
        // de jeton. Sa première commande attend la réponse du modèle, donc arrive après.
        if event.kind == "session.created" {
            if let Some(child) = event.data["sessionID"].as_str().filter(|child| self.owns(child)).map(str::to_owned) {
                let session = self.clone();
                crate::kernel::blocking::spawn(async move {
                    if let Err(error) = give_environment(&session.server, &child, &session.environment).await {
                        log::warn!("environnement d’un sous-agent OpenCode : {}", error.message);
                    }
                });
            }
        }
        // La demande d’accord d’un sous-agent attend une réponse comme celles de la conversation.
        if child && event.kind == "permission.asked" {
            self.on_permission(&event.data);
        } else if child && event.kind == "permission.replied" {
            if let (Ok(mut state), Some(id)) = (self.state.lock(), event.data["requestID"].as_str()) {
                if state.permissions.remove(id).is_some() {
                    self.emit(HarnessEvent::ApprovalClosed { id: id.to_owned() });
                }
            }
        }
    }

    /// Fin de l’exécution en cours : une seule fois, même si le direct et un rattrapage la voient.
    pub(super) fn finish(&self, end: ExecutionEnd) {
        if !self.running.send_replace(false) {
            return;
        }
        let pending: Vec<String> =
            // Un sous-agent de fond survit au tour : ses demandes attendent encore.
            self.state
                .lock()
                .map(|mut state| state.permissions.extract_if(|_, asker| *asker == self.id).map(|(id, _)| id).collect())
                .unwrap_or_default();
        for id in pending {
            self.emit(HarnessEvent::ApprovalClosed { id });
        }
        if let ExecutionEnd::Failed(message) = end {
            self.emit(HarnessEvent::error(crate::agents::event::with_reason("OpenCode n’a pas pu terminer sa réponse", Some(&message))));
        }
        self.emit(HarnessEvent::status(SessionStatus::Idle));
    }
}

/// Suit `/api/event` du serveur de la session ; rend la main une fois le premier abonnement établi.
pub(super) async fn watch_events(session: Weak<OpenCode>, on_exit: impl FnOnce() + Send + 'static) -> AppResult<()> {
    let first = {
        let session = session.upgrade().ok_or_else(unavailable)?;
        session.server.stream.event_subscribe().await.map_err(|_| unavailable())?
    };
    app_runtime::spawn(crate::kernel::blocking::off_workers(async move {
        let mut response = Some(first);
        let mut reconnected = false;
        loop {
            if let Some(stream) = response.take() {
                if reconnected {
                    if let Some(session) = session.upgrade() {
                        app_runtime::spawn(crate::kernel::blocking::off_workers(resync(session)));
                    }
                }
                let mut stream = stream.into_inner().into_inner();
                let mut decoder = SseDecoder::default();
                while let Some(Ok(chunk)) = stream.next().await {
                    let Some(live) = session.upgrade() else { return };
                    for payload in decoder.push(&chunk) {
                        // Fermée : ses derniers événements n’intéressent plus personne.
                        if live.stopped.load(Ordering::SeqCst) {
                            continue;
                        }
                        if let Some(event) = ServerEvent::parse(&payload) {
                            if event.session_id.as_deref() == Some(live.id.as_str()) {
                                live.handle_event(&event);
                            } else {
                                live.handle_side_event(&event);
                            }
                        }
                    }
                }
            }
            let Some(live) = session.upgrade() else { return };
            if live.stopped.load(Ordering::SeqCst) {
                on_exit();
                return;
            }
            if live.server.exited() {
                live.stopped.store(true, Ordering::SeqCst);
                live.running.send_replace(false);
                live.sink.exited();
                let stopped = live.state.lock().map(|mut state| state.tasks.stop_all()).unwrap_or_default();
                for event in stopped {
                    live.emit(event);
                }
                live.emit(HarnessEvent::error("OpenCode s’est arrêté. Envoyer un message relance la conversation."));
                live.emit(HarnessEvent::status(SessionStatus::Closed));
                on_exit();
                return;
            }
            drop(live);
            tokio::time::sleep(Duration::from_millis(500)).await;
            reconnected = true;
            let Some(live) = session.upgrade() else { return };
            response = live.server.stream.event_subscribe().await.ok();
        }
    }));
    Ok(())
}

/// Rattrapage après une coupure : relit les derniers messages depuis la demande en cours, réémet leur état (mêmes
/// éléments que le direct) et la fin d’exécution manquée, puis les autorisations encore en attente.
pub(super) async fn resync(session: Arc<OpenCode>) {
    if !*session.running.borrow() {
        return;
    }
    let user_message = {
        let Ok(mut state) = session.state.lock() else { return };
        state.missed = state.user_message_id.is_none();
        state.user_message_id.clone()
    };
    let Some(user_message) = user_message else { return };
    let Ok(id) = session.opencode_id() else { return };
    let api = &session.server.api;
    let page = api.session_message_list(&id, None, Some("50"), Some(types::SessionMessageListOrder::Desc), None).await;
    let Ok(page) = tolerant(page) else { return };
    let mut messages: Vec<Value> = page["data"].as_array().cloned().unwrap_or_default();
    messages.reverse();
    let Some(start) = messages.iter().position(|message| message["id"] == user_message.as_str()) else { return };
    let mut end = None;
    for message in &messages[start..] {
        if message["type"] == "user" {
            // Un message relu est dans l’historique : reçu et pris par le modèle, même si le direct l’a manqué.
            if let Some(client) = mapping::client_id(message) {
                session.emit(HarnessEvent::delivery(client, DeliveryState::Received));
                session.emit(HarnessEvent::delivery(client, DeliveryState::Processing));
            }
        } else if message["type"] == "assistant" {
            for event in mapping::assistant_events(message) {
                session.emit(event);
            }
        } else if let Some(found) = ExecutionEnd::from_idle(message) {
            end = Some(found);
        }
    }
    if let Some(end) = end {
        // Une autre demande a pu partir pendant la lecture : cette fin n’est pas la sienne.
        if session.state.lock().is_ok_and(|state| state.user_message_id.as_deref() == Some(&user_message)) {
            session.finish(end);
        }
        return;
    }
    if let Ok(pending) = tolerant(api.session_permission_list(&id).await) {
        for request in pending["data"].as_array().into_iter().flatten() {
            session.on_permission(request);
        }
    }
}
