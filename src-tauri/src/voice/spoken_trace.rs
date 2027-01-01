//! Ce qui se fait entendre : gardé au journal, écrit dans le fil d’Alfred quand il ne le porte pas, montré à l’écran.

use std::sync::Arc;

use serde_json::json;

use super::api::spoken::{first_sentence_end, speakable};
use super::api::{Cast, Speaker, ALFRED};
use crate::kernel::state::AppState;

/// Les mots entiers d’un texte, sans casse ni ponctuation.
fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Les phrases d’un texte, découpées comme [`sentences`] les compte.
fn split_sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text.trim();
    while let Some(end) = first_sentence_end(rest) {
        found.push(rest[..end].trim());
        rest = rest[end..].trim_start();
    }
    if !rest.is_empty() {
        found.push(rest);
    }
    found
}

/// La forme de `sentence` écrite dans l’un des `texts`, mot pour mot : telle quelle, ou sans le nom de l’agent qui
/// l’ouvre (« T3 Code : … », AP-64).
fn found_in<'a>(sentence: &'a str, name: Option<&str>, texts: &[Vec<String>]) -> Option<&'a str> {
    let holds = |said: &str| {
        let said = tokens(said);
        said.is_empty() || texts.iter().any(|text| text.windows(said.len()).any(|window| window == said))
    };
    let bare = name.and_then(|name| sentence.strip_prefix(name)).and_then(|rest| rest.trim_start().strip_prefix(':')).map(str::trim_start);
    std::iter::once(sentence).chain(bare).find(|said| holds(said))
}

/// Les phrases de `phrase` qu’aucun de ces textes n’écrit, ou rien (AP-159). `name` : l’agent qui parle.
pub(crate) fn unwritten(phrase: &str, name: Option<&str>, texts: &[String]) -> Option<String> {
    let texts: Vec<Vec<String>> = texts.iter().map(|text| tokens(text)).collect();
    let left: Vec<&str> = split_sentences(phrase).into_iter().filter(|sentence| found_in(sentence, name, &texts).is_none()).collect();
    (!left.is_empty()).then(|| left.join(" "))
}

/// Ce que `text` écrit de `phrase` : ses dernières phrases qui s’y suivent.
pub(super) fn said_within(phrase: &str, name: Option<&str>, text: &str) -> Option<String> {
    let text = [tokens(text)];
    let mut found: Vec<&str> = split_sentences(phrase)
        .into_iter()
        .rev()
        .map(|sentence| found_in(sentence, name, &text))
        .skip_while(Option::is_none)
        .map_while(|sentence| sentence)
        .collect();
    found.reverse();
    (!found.is_empty()).then(|| found.join(" "))
}

/// Ce que le fil d’Alfred n’écrit pas de `phrase`. Les questions du tour qu’elle dit sont notées dites (AP-159).
fn not_in_thread(state: &AppState, phrase: &str, speaker: &Speaker) -> Option<String> {
    let name = (speaker.agent != ALFRED)
        .then(|| state.port::<dyn Cast>().name_of(state, &speaker.agent))
        .flatten();
    let mut texts: Vec<String> = speaker.shown.iter().cloned().collect();
    if speaker.since > 0 {
        match state.port::<dyn Cast>().asked_since(state, speaker.since) {
            Ok(asked) => {
                for (id, text) in asked {
                    let text = speakable(&text);
                    if let Some(said) = said_within(phrase, name.as_deref(), &text) {
                        if let Err(error) = state.port::<dyn Cast>().mark_said(state, &id, &said) {
                            log::warn!("Question dite non notée : {}", error.message);
                        }
                    }
                    texts.push(text);
                }
            }
            Err(error) => log::warn!("Questions du fil non relues : {}", error.message),
        }
    }
    unwritten(phrase, name.as_deref(), &texts)
}

/// Ce qui se fait entendre se garde au journal (AP-153). Les phrases que le fil d’Alfred ne porte pas s’y écrivent,
/// avec qui parle et pourquoi (AP-66, AP-159). La voix n’attend pas la base, et une panne ne la coupe pas.
pub(super) fn keep_spoken(state: &Arc<AppState>, phrase: &str, speaker: &Speaker) {
    if speaker.replay {
        return;
    }
    let (state, phrase, speaker) = (state.clone(), phrase.trim().to_string(), speaker.clone());
    std::mem::drop(tokio::task::spawn_blocking(move || {
        let conversation = speaker.reply.as_deref().unwrap_or_default();
        if let Err(error) = super::said::record(&state, conversation, &speaker.agent, &phrase) {
            log::warn!("Phrase dite non gardée au journal : {}", error.message);
        }
        if speaker.written {
            return;
        }
        if let Some(left) = not_in_thread(&state, &phrase, &speaker) {
            state.port::<dyn Cast>().write_spoken(&state, &speaker.agent, &left, speaker.source.as_deref());
        }
    }));
}

/// Événement : la phrase d’une réponse se fait entendre, ou s’est tue. `{ "conversation", "phrase", "speaking" }`.
pub const SAID_EVENT: &str = "voice:said";

pub(super) fn show_said(state: &AppState, phrase: &str, speaker: &Speaker, speaking: bool) {
    // Sans conversation, la ligne du fil d’Alfred montre quand même qu’elle se dit.
    let conversation = speaker.reply.as_deref().unwrap_or_default();
    state.emit(SAID_EVENT, json!({ "conversation": conversation, "phrase": phrase, "speaking": speaking }));
}
