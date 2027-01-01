//! Appeler la pastille : un contenu à ouvrir, Échap, la réunion, les raccourcis de parole.

use super::held_back;
pub(super) use super::meeting_shown::{meeting_show, meeting_ended, meeting_close};

use crate::kernel::state::AppState;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use super::Agents;
use super::{Effect, cancel_listening, live, meeting, pill, request, run, shared, write, publish};

/// La demande part à la voix (ou tapée, si le réglage le veut) : l’agent apprend qu’il doit donner sa phrase à dire
/// (`alfred say`), et sa réponse sera dite.
/// Le contenu annoncé `id` s’ouvre s’il vient de le demander (AP-171). Sans demande, ou devant un appel, une réunion ou
/// des mots en cours, il reste annoncé.
pub(crate) async fn open_if_asked(state: &Arc<AppState>, conversation: &str, id: &str, told: bool, now: bool) -> bool {
    let opened = match request::take(state, conversation, told, now) {
        Some(request::Asked::Launch) => pill().open_launched(id),
        Some(request::Asked::See) => held_back::may_come().await && pill().open_asked(id),
        None => false,
    };
    if opened {
        run(state, Effect::None).await;
    }
    opened
}

/// Une présentation est ouverte : Laya reste chaude.
pub(crate) fn has_tale() -> bool {
    pill().tale.is_some()
}

/// Échap pris pour tout le système (AP-13, AP-34) : la réponse en réunion ou la dictée mains libres s’arrête.
pub fn on_escape() {
    meeting::stop();
    let Some(state) = shared() else { return };
    let dictating = {
        let mut pill = pill();
        let dictating = pill.is_hands_free();
        if dictating {
            pill.dismiss();
        }
        dictating
    };
    if dictating {
        publish(&state, false);
        cancel_listening(&state);
    }
}

/// « Parler en continu » (menu de l’icône, AP-146) : la conversation commence.
pub fn talk_live() {
    if let Some(state) = shared() {
        live::alfred::start(&state, super::effects::run);
    }
}

/// Un clic sur une notification du système : la pile s’ouvre sur sa carte la plus récente, sinon les agents (AP-149).
#[cfg(target_os = "macos")]
pub fn show_news() {
    let Some(state) = shared() else { return };
    {
        let mut pill = pill();
        if !pill.stack_seen() && !pill.holds_nothing() {
            pill.open_kept();
            pill.uncover_stack();
        } else if !pill.stack.open {
            pill.agents = Agents::Pointed;
        }
    }
    publish(&state, false);
}

/// « Parler à Alfred » (menu de l’icône) : la pastille s’ouvre en saisie au clavier.
pub fn talk() {
    let Some(state) = shared() else { return };
    write(&state);
}
