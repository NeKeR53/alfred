//! Ce qu’un ordre fait hors de la pastille.


use super::super::activities::live_view;
use super::super::targets;
use super::super::order::{Order};
use std::sync::Arc;
use serde_json::{json, Value};
use super::super::{hearing, live, player, tell};
use super::super::effect::Run;
use crate::desk::api::Desk;
use crate::kernel::state::AppState;
use crate::voice::api as library;

/// Ce qu’un ordre fait hors de la pastille.
pub(in crate::pill) fn carry_out(state: &Arc<AppState>, order: Order, run: Run) {
    match order {
        Order::Hush => super::super::background(async { super::super::ties::hush().await }),
        Order::StartConversation => live::alfred::start(state, run),
        Order::Retell(voice) => {
            // Sans nom : la voix de la bibliothèque qui suit celle du récit.
            let voice = if voice.is_empty() { super::super::pill().next_voice() } else { voice };
            let wanted = crate::kernel::blocking::run(|| state.port::<dyn library::Voices>().wanted(state, &voice));
            super::super::pill().retell(&wanted);
            super::super::publish(state, false);
        }
        Order::ListenStart => {
            let state = state.clone();
            super::super::background(async move {
                if let Err(error) = state.port::<dyn crate::kernel::contracts::app::Commands>().command(&state, "meetings.record.start", json!({})).await {
                    hearing::failed(&state, targets::MEETING_TARGET, &crate::kernel::i18n::translate(&error.message));
                }
            });
        }
        Order::ListenStop | Order::StopConversation => {
            if !live::alfred::stop() {
                if let Err(error) = crate::kernel::blocking::run(|| state.port::<dyn crate::meetings::api::Recording>().stop(state)) {
                    log::info!("Écoute arrêtée : {}", error.message);
                }
            }
        }
        Order::ShowMeeting => {
            let meeting = super::super::pill().meeting.as_ref().map(|big| big.id.clone());
            if let Some(meeting) = meeting {
                super::super::voices::follow(state, &meeting);
            }
        }
        Order::Desk(order) => desk(state, order),
        Order::Undo => {
            let undo = super::super::pill().undo.take();
            if let Some(order) = undo {
                desk(state, order);
            }
        }
        Order::Replay => {
            let said = super::super::pill().last_said.clone();
            if let Some(said) = said {
                say(state, said);
            }
        }
        Order::Running => {
            let running = activities();
            let said = if running.is_empty() {
                crate::kernel::i18n::tr("Rien ne tourne.")
            } else {
                running.iter().map(|(_, label)| label.as_str()).collect::<Vec<_>>().join(", ")
            };
            told(state, &said, true);
        }
        Order::StopWork => stop_work(state),
        Order::Settings => command(state, "app.open", json!({ "settings": "premiers" })),
        Order::Notice(said) => tell::card(state, &said, false),
        Order::LinkedVideo => {
            let state = state.clone();
            super::super::background(async move { player::open_linked(&state, None).await });
        }
        _ => {}
    }
}

/// Une commande du cœur, comme la fenêtre la lance.
pub(super) fn command(state: &Arc<AppState>, name: &'static str, args: Value) {
    let state = state.clone();
    super::super::background(async move {
        if let Err(error) = state.port::<dyn crate::kernel::contracts::app::Commands>().command(&state, name, args).await {
            tell::card(&state, &crate::kernel::i18n::translate(&error.message), true);
        }
    });
}

/// La commande de l’ordinateur : sa réponse se montre, et se dit si c’était une question.
pub(super) fn desk(state: &Arc<AppState>, order: Desk) {
    let order = match order {
        // « Rappelle-moi ça » : ce qui est devant lui.
        Desk::Alarm { kind, when, subject: None } => {
            let pill = super::super::pill();
            let front = pill.preview.as_ref().and_then(|(id, _)| pill.question(id).ok()).map(|question| question.question.clone());
            Desk::Alarm { kind, when, subject: front }
        }
        other => other,
    };
    let state = state.clone();
    super::super::background(async move {
        match state.port::<dyn crate::desk::api::Computer>().make(&state, order).await {
            Ok(done) => {
                if done.undo.is_some() {
                    super::super::pill().undo = done.undo.clone();
                }
                told(&state, &done.said, done.aloud);
            }
            Err(error) => tell::card(&state, &crate::kernel::i18n::translate(&error.message), true),
        }
    });
}

/// La réponse d’une commande : montrée près de l’heure, dite si `aloud`.
pub(crate) fn told(state: &Arc<AppState>, said: &str, aloud: bool) {
    tell::card(state, said, false);
    if aloud {
        say(state, said.to_string());
    }
}

/// Gardée pour « répète ».
pub(crate) fn said_aloud(phrase: &str) {
    super::super::pill().last_said = Some(phrase.to_string());
}

pub(super) fn say(state: &Arc<AppState>, phrase: String) {
    let state = state.clone();
    super::super::background(async move {
        if let Err(error) = state.port::<dyn library::Speech>().say_in_turn(&state, &phrase, true, &library::Speaker::default()).await {
            log::warn!("Réponse non dite : {}", error.message);
        }
    });
}

/// Ce qui travaille : (identifiant, libellé).
pub(super) fn activities() -> Vec<(String, String)> {
    let view = live_view::view_value();
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_string();
    view["activities"].as_array().map(|list| list.iter().map(|one| (text(one, "id"), text(one, "label"))).collect()).unwrap_or_default()
}

/// Un seul travail : il s’arrête. Plusieurs : leurs noms, il dit lequel.
pub(super) fn stop_work(state: &Arc<AppState>) {
    let running = activities();
    match running.as_slice() {
        [] => told(state, &crate::kernel::i18n::tr("Rien ne tourne."), true),
        [(id, _)] => command(state, "pill.activities.stop", json!({ "id": id })),
        several => {
            let names = several.iter().map(|(_, label)| label.as_str()).collect::<Vec<_>>().join(", ");
            told(state, &format!("{} {names}", crate::kernel::i18n::tr("Plusieurs travaux, dites lequel arrêter :")), true);
        }
    }
}
