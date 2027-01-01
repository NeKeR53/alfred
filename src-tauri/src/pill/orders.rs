//! Les ordres d’affichage (AP-171) : « va à la diapo 4 », « ferme ça », « arrête le récit », « écoute la réunion ».
//!
//! Une seule liste ([`Order`]), une seule lecture ([`read`], pure, sans modèle) et une seule exécution
//! ([`Pill::apply`], puis les effets). Les mots dits ou tapés à la pastille, la saisie du fil d’Alfred et l’outil
//! `screen` passent tous par là.
//!
//! La lecture a un vocabulaire fermé : **chaque mot de la phrase doit être expliqué**, sinon ce n’est pas un ordre et la
//! phrase part au modèle. Une négation, une question, une condition, une heure ou un tiers nommé sont des mots que le
//! vocabulaire n’a pas. Les règles existantes (`gestures::ruled`, accords, noms de voix) passent d’abord.

mod reading;
pub(super) mod carry;
pub(super) mod decide;
mod apply;
pub(super) use super::orders::decide::{decide, learn_voices};
pub(super) use super::orders::carry::{carry_out};

pub(crate) use super::orders::carry::{told, said_aloud};
use super::announcing;

pub use super::order::{Front, Order, Read};



pub use reading::read;

use std::sync::Arc;
use serde_json::{json, Value};
use super::consent;
use super::answer::{Browse, SpokenPreview};
use super::question::{Question};
use super::questions::{self};
use super::{contents, media_words, Effect, Phase, Pill, Surface};
pub(super) use crate::ai::api::{bare_words, COURTESIES};
pub(crate) use crate::ai::api::{bare};
use crate::kernel::error::{AppError, AppResult};
use crate::desk::api::Desk;
use super::ties::laya;
use crate::ai::api::{Source};
use crate::kernel::state::AppState;
use crate::voice::api::LibraryVoice;
use crate::voice::api as library;
use super::shown_file::Kind;

#[cfg(test)]
thread_local! {
    /// La mesure « avant » : les mêmes phrases, sans les ordres.
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Pill {
    /// La situation que Laya lit avec la phrase.
    fn situation(&self) -> String {
        let tale = match self.telling().map(|telling| telling.state) {
            Some("done") => Some("finie"),
            Some("paused") => Some("en pause"),
            Some(_) => Some("en cours"),
            None => (self.preview.is_none() && self.waiting_contents().iter().any(|question| question.is_told())).then_some("prête"),
        };
        let shown = self.preview.is_some() || self.meeting.is_some();
        let video = self.media_front().map(|_| self.media_playing());
        laya().action_situation(tale, shown, video, self.recording_meeting().is_some(), self.live_since.is_some())
    }
}

/// Fait un ordre venu d’ailleurs que des mots de la pastille (outil `screen`, fil d’Alfred).
pub(super) async fn make(state: &Arc<AppState>, order: &Order) {
    let effect = {
        let mut pill = super::pill();
        let phase = pill.phase.clone();
        let busy = pill.is_taken() || phase == Phase::Thinking;
        let effect = pill.apply(order);
        // La dictée, la saisie ou la réponse attendue continuent.
        if busy {
            pill.phase = phase;
        }
        effect
    };
    super::run(state, effect).await;
}

const ACTIONS: &[&str] = &[
    "next", "previous", "first", "last", "page", "show", "pause", "resume", "replay", "restart", "stop_tale", "open", "reopen", "close", "close_all",
    "show_stack", "hush", "listen_start", "listen_stop", "show_meeting", "start_conversation", "stop_conversation", "open_app", "state",
    "video_play", "video_pause", "video_seek", "video_skip",
];

/// Outil `screen`.
pub fn tool() -> Value {
    json!({
        "name": "screen",
        "group": "pastille",
        "description": "Fait tout de suite un geste à l’écran que l’utilisateur demande, comme lui : diapo ou page (`next`, `previous`, `first`, `last`, `page`), contenu par nom (`show`), récit (`pause`, `resume` là où il s’est arrêté, `replay` la diapo, `restart` tout, `stop_tale`), annonce (`open`, `reopen`), fermer (`close`, `close_all`), pile (`show_stack`), voix (`hush`), écoute de réunion (`listen_start`, `listen_stop`, `show_meeting`), conversation vocale continue (`start_conversation`, `stop_conversation` : sur sa demande seulement), application (`open_app`), son ou vidéo affiché (`video_play`, `video_pause`, `video_seek` avec `at`, `video_skip` avec `by` ; la réponse donne `video` : position, durée, en lecture). `state` rend ce qui est affiché et ce qui attend. Appelle-le d’abord, sans enquête, puis au plus une phrase courte.",
        "inputSchema": { "type": "object", "required": ["action"], "additionalProperties": false, "properties": {
            "action": { "enum": ACTIONS, "description": "Le geste." },
            "at": { "type": "string", "description": "`video_seek` : l’instant, « 2:00 », des secondes, ou « end »." },
            "by": { "type": "integer", "description": "`video_skip` : secondes, négatives pour reculer." },
            "target": { "type": "string", "description": "`page` : le numéro. `show`, `open` : le nom ou l’identifiant du contenu. `restart` : le nom d’une voix de la bibliothèque, pour redire le récit avec elle." } } },
    })
}

/// L’agent fait un geste. La réponse dit ce qui est à l’écran ensuite.
pub async fn agent_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    let action: String = crate::kernel::error::arg(args, "action")?;
    let target = match &args["target"] {
        Value::Number(number) => Some(number.to_string()),
        value => value.as_str().map(|target| target.trim().to_string()).filter(|target| !target.is_empty()),
    };
    let named = || target.clone().ok_or_else(|| AppError::new("`target` manque : le nom ou l’identifiant du contenu (`state` les donne)."));
    let order = match action.as_str() {
        "next" => Some(Order::Next),
        "previous" => Some(Order::Previous),
        "first" => Some(Order::First),
        "last" => Some(Order::Last),
        "page" => Some(Order::Page(
            target.as_deref().and_then(|target| target.parse().ok()).filter(|page| *page > 0).ok_or_else(|| AppError::new("`target` manque : le numéro de la page."))?,
        )),
        "show" => Some(Order::Show(named()?)),
        "open" => Some(target.clone().map_or(Order::Open, Order::Show)),
        "pause" => Some(Order::Pause),
        "resume" => Some(Order::Resume),
        "replay" => Some(Order::Replay),
        "restart" => Some(target.clone().map_or(Order::Restart, Order::Retell)),
        "stop_tale" => Some(Order::StopTale),
        "reopen" => Some(Order::Reopen),
        "close" => Some(Order::Close(Front::Any)),
        "close_all" => Some(Order::CloseAll),
        "show_stack" => Some(Order::ShowStack),
        "hush" => Some(Order::Hush),
        // Par le chemin de `meeting_start` : sa case « Accès au micro » et sa carte valent ici aussi.
        "listen_start" => return state.port::<dyn crate::kernel::contracts::app::Commands>().tool(state, conversation, "meeting_start", &json!({})).await,
        "listen_stop" => Some(Order::ListenStop),
        "show_meeting" => Some(Order::ShowMeeting),
        "start_conversation" => Some(Order::StartConversation),
        "stop_conversation" => Some(Order::StopConversation),
        "open_app" => Some(Order::OpenApp { conversation: false }),
        "state" => None,
        "video_play" => Some(Order::Play),
        "video_pause" => Some(Order::Pause),
        "video_seek" => {
            let at = args["at"].as_u64().map(|at| at.to_string()).or_else(|| args["at"].as_str().map(str::to_string)).or_else(|| target.clone());
            let at = at.ok_or_else(|| AppError::new("`at` manque : l’instant, « 2:00 », des secondes, ou « end »."))?;
            Some(match at.trim() {
                "end" => Order::SeekEnd,
                at => Order::SeekTo(media_words::instant(at).ok_or_else(|| AppError::new("`at` n’est pas un instant : « 2:00 », des secondes, ou « end »."))?),
            })
        }
        "video_skip" => {
            let by = args["by"].as_i64().or_else(|| args["by"].as_str().and_then(|by| by.trim().parse().ok())).and_then(|by| i32::try_from(by).ok());
            Some(Order::Skip(by.ok_or_else(|| AppError::new("`by` manque : les secondes, négatives pour reculer."))?))
        }
        other => return Err(AppError::new(format!("Action inconnue : « {other} » ({}).", ACTIONS.join(", ")))),
    };
    // La demande qu’Alfred n’avait pas lue : son geste en devient un exemple.
    let missed = super::pill().unseen.take();
    let action = match action.as_str() {
        "page" => "play",
        "close_all" | "replay" | "restart" | "next" | "previous" | "pause" | "resume" | "open" | "reopen" | "hush" => action.as_str(),
        "close" | "stop_tale" => "close",
        "video_play" => "start",
        "video_pause" => "pause",
        "show_stack" => "stack",
        "listen_start" | "listen_stop" => action.as_str(),
        "start_conversation" => "live_start",
        "stop_conversation" => "live_stop",
        _ => "",
    };
    if let Some(text) = missed.filter(|_| !action.is_empty()) {
        if let Err(error) = crate::kernel::blocking::run(|| state.port::<dyn crate::ai::api::Decisions>().learn(state, laya().action_id(&text), &text, action, Source::Alfred)) {
            log::warn!("Action à la voix : exemple non gardé ({})", error.message);
        }
    }
    let speaking = super::ties::speaking();
    learn_voices(state);
    if let Some(order) = &order {
        // Fermer et couper la voix marchent toujours : sans rien devant, il n’y a rien à faire.
        let always = matches!(order, Order::Close(_) | Order::CloseAll | Order::Hush);
        // Nommé par l’agent, un contenu gardé en base se relit.
        if let Order::Show(id) = order {
            if id.starts_with(announcing::PREFIX) && contents::open(state, id)? {
                super::run(state, Effect::None).await;
                return Ok(super::pill().screen_state(speaking));
            }
        }
        let applies = match order {
            // Une vidéo en pause se « met en pause » sans erreur ; sans vidéo, c’est un fait à dire.
            Order::Pause if action.starts_with("video_") => super::pill().media_front().is_some(),
            _ => super::pill().applies(order, speaking),
        };
        if applies || *order == Order::Hush {
            make(state, order).await;
        } else if !always {
            return Err(AppError::new(missing(order)));
        }
    }
    Ok(super::pill().screen_state(super::ties::speaking()))
}

/// Le fait technique qui empêche, et quoi faire à la place.
fn missing(order: &Order) -> &'static str {
    match order {
        Order::Next | Order::Previous | Order::First | Order::Last | Order::Page(_) => {
            "Rien à tourner à l’écran : ni plusieurs contenus, ni pages. `state` dit ce qui est affiché ; `open` ouvre la dernière annonce."
        }
        Order::Show(_) => "Aucun contenu de ce nom à l’écran ni en attente : `state` donne leurs noms ; `ask_user` avec `show` en montre un nouveau.",
        Order::Pause | Order::Resume | Order::Replay | Order::Restart => "Aucun récit à l’écran : `state` dit ce qui est affiché.",
        Order::Stop | Order::StopTale => "Rien n’est affiché en grand : `hush` coupe la voix.",
        Order::Open | Order::Start => "Aucune annonce n’attend : `state` le confirme ; `ask_user` avec `show` en montre un nouveau.",
        Order::Play | Order::Rewatch | Order::SeekTo(_) | Order::Skip(_) | Order::SeekEnd => "Aucun son ni vidéo lisible à l’écran : `ask_user` avec `show` en montre un.",
        Order::Reopen => "Rien n’a été fermé depuis le démarrage d’Alfred : `show_stack` montre ce qui attend.",
        Order::ListenStop => "Aucune écoute en cours.",
        Order::ShowMeeting => "Aucune réunion en cours d’enregistrement : `meeting_show` montre une réunion gardée.",
        Order::StopConversation => "Aucune conversation continue en cours.",
        Order::StartConversation => "La conversation continue tourne déjà.",
        Order::Retell(_) => "Aucun récit à redire, ou aucune voix de ce nom dans la bibliothèque : `state` dit ce qui attend.",
        _ => "Rien à faire à l’écran.",
    }
}

#[cfg(test)]
#[path = "orders_tests.rs"]
mod tests;
