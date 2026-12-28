//! Réponse vocale d’Alfred : seulement si nécessaire (AP-11, AP-134, `docs/agents-et-pastille.md`).
//!
//! La fin d’un tour se dit selon l’origine de la demande ([`Origin`]) :
//!
//! - **Voix** (pastille, dictée de la page Agent) : le résultat, en une phrase courte, distincte du texte affiché.
//! - **Clavier** : rien, sauf la question qui bloque ce travail, si l’utilisateur n’a pas le fil sous les yeux.
//! - **Fond** (automatisation, autre agent) : rien.
//! - Partout : ce que l’utilisateur a demandé à entendre (`alfred say … --aloud`).
//!
//! D’où vient la phrase (AP-145) :
//!
//! - **Marque** `<say>…</say>` : l’agent entoure, dans sa réponse, la phrase à dire. Elle reste affichée, et la
//!   conversation la montre comme dite. Ce qui est lu à voix haute est donc écrit.
//! - **Filet** sans marque, à la voix seulement : [`fallback`] garde la première phrase courte de la réponse. Un
//!   brouillon, un texte long, un tableau, une liste ou du code se lisent à l’écran : rien ne se dit. Seule la
//!   conversation vocale, où rien d’autre ne signale la réponse, dit alors qu’elle est là ([`signal`]).
//! - **Outil `say --aloud`** : seulement ce que l’utilisateur a demandé à entendre. [`MAX_SPOKEN`] caractères au plus,
//!   sans Markdown, code, lien ni chemin. Un dépassement est refusé avec la raison : rien n’est coupé.
//! - **Question `ask_user`** posée pendant le tour : dite après la phrase, sauf si l’une contient déjà l’autre.
//!   Le contenu montré (« Montre-moi ») n’est jamais lu.
//!
//! Le texte complet reste dans la conversation et la pastille. Échap, une nouvelle dictée ou « Arrêter la voix »
//! coupent la lecture (`stop`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

/// Longueur maximale de la phrase dite.
pub const MAX_SPOKEN: usize = 200;
/// Phrases dites, au plus, dans la phrase de `say`.
const MAX_SENTENCES: usize = 2;

/// Attente au plus que le micro se ferme avant de dire une réponse.
const MAX_WAIT_FOR_SILENCE: std::time::Duration = std::time::Duration::from_secs(60);

/// Consigne jointe à une demande faite à la voix (pastille ; la page Agent a la même, `spokenRequest.ts`).
pub const SPOKEN_CONTEXT_TITLE: &str = "Demande vocale";
pub fn spoken_context_text() -> String {
    format!(
        "Demande faite à la voix : dans ta réponse finale, entoure de `<say>…</say>` la seule phrase qu’Alfred dira à voix haute (une phrase courte, {MAX_SPOKEN} caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, lien ni chemin) : « <say>Le chargeur est dans le panier.</say> » Elle fait partie de ta réponse : il la lit aussi, écris-la bien. Marque seulement ce qu’il attend. Pas encore de résultat : aucune marque. Jamais « je m’en occupe », « je confie à… » ni le récit de tes étapes. Jamais un brouillon (mail, message), un contenu montré, du code, un tableau, une liste ou un lien : il les lit. Avec `ask_user`, la question est dite après ta phrase et Alfred l’écrit dans la conversation : ne la répète pas."
    )
}

/// Ce que dit la conversation vocale quand la réponse est un brouillon à montrer.
fn draft_phrase() -> String {
    crate::i18n::tr("J’ai préparé une réponse : elle est dans la conversation.")
}

/// Ce que dit la conversation vocale quand la réponse ne se dit pas en une phrase courte.
fn long_phrase() -> String {
    crate::i18n::tr("J’ai répondu dans la conversation.")
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Une phrase donnée par l’agent pendant son tour.
struct Given {
    phrase: String,
    at: i64,
    /// L’utilisateur a demandé à l’entendre : elle se dit même s’il a écrit sa demande.
    aloud: bool,
}

fn said() -> std::sync::MutexGuard<'static, HashMap<String, Given>> {
    static SAID: OnceLock<Mutex<HashMap<String, Given>>> = OnceLock::new();
    SAID.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Garde la phrase à dire de cette conversation ; une nouvelle remplace la précédente.
fn record(conversation: &str, phrase: String, at: i64, aloud: bool) {
    said().insert(conversation.to_string(), Given { phrase, at, aloud });
}

/// Garde une phrase, déjà vérifiée, que l’utilisateur a demandé à entendre : elle se dit à la fin du tour.
pub fn say_at_the_end(conversation: &str, phrase: String, voice: Option<&str>) {
    if let Some(voice) = voice {
        super::library::remember(conversation, &phrase, voice);
    }
    record(conversation, phrase, now_ms(), true);
}

/// La phrase donnée par `say` depuis `since` (début du tour), retirée : elle n’est dite qu’une fois.
fn take(conversation: &str, since: i64) -> Option<Given> {
    said().remove(conversation).filter(|given| given.at >= since)
}

/// Un mot qui ne se dit pas : lien ou chemin.
pub(crate) fn unspeakable_word(word: &str) -> bool {
    let word = word.trim_matches(|c: char| matches!(c, '(' | ')' | '«' | '»' | '"' | ',' | ';' | '.' | '!' | '?' | ':'));
    let lower = word.to_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("www.")
        || word.starts_with('/')
        || word.starts_with("~/")
        || word.starts_with("./")
        || word.starts_with("../")
        || word.matches('/').count() >= 2
        || word.contains('\\')
}

/// Nombre de phrases : une fin de phrase suivie d’un blanc puis d’une majuscule en ouvre une autre.
pub(crate) fn sentences(text: &str) -> usize {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut count = 1;
    for (index, c) in chars.iter().enumerate() {
        if !matches!(c, '.' | '!' | '?' | '…') {
            continue;
        }
        let mut next = index + 1;
        if chars.get(next).is_none_or(|c| !c.is_whitespace()) {
            continue;
        }
        while chars.get(next).is_some_and(|c| c.is_whitespace() || matches!(c, '«' | '"' | '“')) {
            next += 1;
        }
        if chars.get(next).is_some_and(|c| c.is_uppercase()) {
            count += 1;
        }
    }
    count
}

/// Où finit la première phrase de `text`, si une autre la suit (même règle que [`sentences`]).
fn first_sentence_end(text: &str) -> Option<usize> {
    text.char_indices().filter(|(_, c)| matches!(c, '.' | '!' | '?' | '…')).map(|(at, c)| at + c.len_utf8()).find(|end| {
        let rest = &text[*end..];
        rest.starts_with(char::is_whitespace)
            && rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '«' | '"' | '“')).starts_with(char::is_uppercase)
    })
}

/// Vérifie la phrase de `say`. Rien n’est coupé : tout écart est refusé avec sa raison.
pub fn check(text: &str) -> AppResult<String> {
    let phrase = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if phrase.is_empty() {
        return Err(AppError::new("La phrase à dire est vide : dis en une phrase ce que tu as fait ou trouvé."));
    }
    let count = phrase.chars().count();
    if count > MAX_SPOKEN {
        return Err(AppError::new(format!(
            "Phrase à dire trop longue ({count} caractères, {MAX_SPOKEN} au plus) : reformule en une ou deux phrases courtes, sans couper. Le détail reste dans ta réponse écrite."
        )));
    }
    let markup = text.contains('\n')
        || text.contains('`')
        || text.contains('|')
        || text.contains("](")
        || text.contains("**")
        || ["- ", "* ", "# ", "> "].iter().any(|start| phrase.starts_with(start))
        || phrase.split(' ').any(unspeakable_word);
    if markup {
        return Err(AppError::new(
            "La phrase à dire se lit à voix haute : sans Markdown, code, lien, chemin ni liste. Dis seulement l’utile, en mots simples.",
        ));
    }
    let count = sentences(&phrase);
    if count > MAX_SENTENCES {
        return Err(AppError::new(format!(
            "La phrase à dire tient en une ou deux phrases ({count} ici) : reformule plus court."
        )));
    }
    Ok(phrase)
}

/// Une ligne mise à plat pour la reconnaître : sans citation, emphase ni casse.
fn bare(line: &str) -> String {
    line.trim()
        .trim_start_matches(|c: char| c == '>' || c.is_whitespace())
        .trim_start_matches(['*', '_'])
        .to_lowercase()
}

const DRAFT_FIELDS: &[&str] = &[
    "objet :", "objet:", "à :", "a :", "cc :", "subject:", "to:", "cc:", "betreff:", "an:", "asunto:", "para:",
    "oggetto:", "a:",
];
const GREETINGS: &[&str] = &[
    "bonjour", "bonsoir", "salut", "cher ", "chère ", "madame", "monsieur", "hello", "hi ", "dear ", "hallo", "liebe",
    "lieber", "sehr geehrte", "hola", "estimad", "buongiorno", "ciao", "gentile",
];
const CLOSINGS: &[&str] = &[
    "cordialement", "bien à vous", "bien à toi", "bonne journée", "bonne soirée", "à bientôt", "merci d’avance",
    "merci d'avance", "bises", "best regards", "kind regards", "regards", "cheers", "sincerely", "best,", "thanks,",
    "mit freundlichen", "viele grüße", "beste grüße", "saludos", "atentamente", "un saludo", "cordiali saluti",
    "distinti saluti", "un saluto",
];

/// La réponse contient-elle un brouillon (mail, message) : des champs « Objet : », ou une formule d’appel suivie d’une
/// formule de politesse ? Les blocs de code et les citations comptent : un brouillon s’y range souvent.
fn has_draft(markdown: &str) -> bool {
    let lines: Vec<String> = markdown.lines().map(bare).filter(|line| !line.starts_with("```")).collect();
    if lines.iter().any(|line| DRAFT_FIELDS.iter().any(|field| line.starts_with(field) && line.len() > field.len())) {
        return true;
    }
    let Some(greeting) = lines.iter().position(|line| GREETINGS.iter().any(|word| line.starts_with(word))) else {
        return false;
    };
    lines[greeting + 1..].iter().any(|line| CLOSINGS.iter().any(|word| line.starts_with(word)))
}

/// Une ligne qui n’est pas de la prose : titre, liste, tableau, citation, séparateur, image.
fn structured(line: &str) -> bool {
    let line = line.trim_start();
    let numbered = {
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
    };
    numbered
        || ["#", "|", ">", "- ", "* ", "+ ", "---", "***", "![", "<"].iter().any(|start| line.starts_with(start))
}

/// Retire les blocs de code (```…``` et ~~~…~~~), questions comprises.
fn without_fences(markdown: &str) -> String {
    let mut kept = Vec::new();
    let mut fence: Option<&str> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        match fence {
            Some(mark) if trimmed.starts_with(mark) => fence = None,
            Some(_) => {}
            None if trimmed.starts_with("```") => fence = Some("```"),
            None if trimmed.starts_with("~~~") => fence = Some("~~~"),
            None => kept.push(line),
        }
    }
    kept.join("\n")
}

/// Met une ligne de prose en texte à dire : liens réduits à leur texte, adresses et chemins retirés, emphase ôtée.
pub(crate) fn speakable(prose: &str) -> String {
    let mut text = String::with_capacity(prose.len());
    let mut rest = prose;
    // [texte](adresse) → texte.
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|at| open + at) else { break };
        let Some(end) = rest[close..].find(')').map(|at| close + at) else { break };
        text.push_str(&rest[..open]);
        text.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    text.push_str(rest);
    // `code` : un mot simple reste, du code ou un chemin part.
    let mut spoken = String::new();
    for (index, part) in text.split('`').enumerate() {
        if index % 2 == 0 || (!part.contains(['/', '\\', '.', '(', '=', '_', '{']) && part.split_whitespace().count() <= 2) {
            spoken.push_str(part);
        }
    }
    let spoken = spoken.replace("**", "").replace("__", "").replace("~~", "").replace('*', "");
    let words: Vec<&str> = spoken.split_whitespace().filter(|word| !unspeakable_word(word)).collect();
    let mut joined = words.join(" ");
    for (gap, fixed) in [(" ,", ","), (" .", "."), ("( )", ""), (" )", ")")] {
        joined = joined.replace(gap, fixed);
    }
    joined.trim().to_string()
}

/// Filet sans `say` : la phrase à dire tirée de la réponse écrite (Markdown), ou `None` si elle est vide ou se lit à l’écran.
pub fn fallback(markdown: &str) -> Option<String> {
    if has_draft(markdown) {
        return None;
    }
    let text = without_fences(markdown);
    let mut lines = text.lines().map(str::trim).skip_while(|line| line.is_empty());
    // Le premier paragraphe, tant qu’il est de la prose.
    let mut prose = Vec::new();
    let mut more = false;
    for line in lines.by_ref() {
        if line.is_empty() {
            break;
        }
        if structured(line) {
            more = true;
            break;
        }
        prose.push(line);
    }
    more = more || lines.any(|line| !line.is_empty());
    let mut phrase = speakable(&prose.join(" "));
    // La première phrase seulement : le reste se lit.
    if let Some(end) = first_sentence_end(&phrase) {
        phrase.truncate(end);
        more = true;
    }
    // Rien à dire, une annonce de ce qui suit (« Voici les tickets : »), ou trop long : la réponse est à lire.
    if phrase.is_empty() || (more && phrase.ends_with(':')) || phrase.chars().count() > MAX_SPOKEN {
        return None;
    }
    Some(phrase)
}

/// Rien à dire de cette réponse, et rien d’autre ne la signale (conversation vocale) : Alfred dit qu’elle est là.
pub fn signal(markdown: &str) -> Option<String> {
    (!markdown.trim().is_empty()).then(|| if has_draft(markdown) { draft_phrase() } else { long_phrase() })
}

/// D’où vient la demande à laquelle un tour répond (AP-134).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// L’utilisateur a parlé : il attend sa réponse à voix haute.
    Voice,
    /// L’utilisateur a écrit : sa réponse se lit.
    Typed,
    /// Personne ne l’attend : automatisation, message d’un autre agent.
    Background,
}

/// La phrase à dire à la fin d’un tour commencé à `since`, ou rien (AP-134) : celle de `say`, la question qui attend
/// l’utilisateur, ou, pour une demande faite à la voix, le filet tiré de la réponse écrite.
pub fn phrase(conversation: &str, since: i64, reply: &str, question: Option<&str>, origin: Origin) -> Option<String> {
    let given = take(conversation, since).filter(|given| given.aloud).map(|given| given.phrase);
    let marked = |marked: Option<String>| marked.and_then(|marked| check(&speakable(&marked)).ok());
    // Ce que l’utilisateur a demandé à entendre ; sinon, à la voix, la phrase marquée de la réponse.
    let said = given.or_else(|| marked(crate::pill::subject::said_aloud(reply))).or_else(|| {
        (origin == Origin::Voice).then(|| marked(crate::pill::subject::said(reply))).flatten()
    });
    match (said, question.filter(|_| origin != Origin::Background)) {
        // Une seule phrase pour la même chose.
        (Some(said), Some(question)) if letters(question).contains(&letters(&said)) => Some(question.to_string()),
        (Some(said), Some(question)) if !said.trim_end().ends_with('?') => Some(format!("{said} {question}")),
        (Some(said), _) => Some(said),
        (None, Some(question)) => Some(question.to_string()),
        (None, None) if origin == Origin::Voice => fallback(reply),
        (None, None) => None,
    }
}

/// Qui parle, et d’où vient la phrase (AP-66).
#[derive(Debug, Clone, PartialEq)]
pub struct Speaker {
    /// Agent qui parle (identifiant) ; Alfred par défaut.
    pub agent: String,
    /// Ce qui l’a déclenchée : une automatisation, une page, une notification, une réunion.
    pub source: Option<String>,
    /// La conversation qui répond : elle montre la phrase comme dite (AP-145).
    pub reply: Option<String>,
    /// La phrase est déjà écrite là où l’utilisateur la lit : aucune trace dans le fil d’Alfred (AP-153).
    pub written: bool,
    /// La réponse de ce tour, quand le fil d’Alfred la montre : ses phrases n’ont pas de trace (AP-159).
    pub shown: Option<String>,
    /// Début du tour : les questions posées depuis se lisent dans le fil (AP-159) ; `0` : aucun tour.
    pub since: i64,
    /// Une réécoute : ni trace ni ligne de journal.
    pub replay: bool,
    /// La voix demandée pour cette phrase (`library`) ; absente : la principale.
    pub voice: Option<String>,
    /// Il a demandé à l’entendre : un récit se dit même pendant une réunion (AP-171).
    pub aloud: bool,
}

impl Default for Speaker {
    fn default() -> Self {
        Self { agent: crate::agent_roster::ALFRED.to_string(), source: None, reply: None, written: false, shown: None, since: 0, replay: false, voice: None, aloud: false }
    }
}

impl Speaker {
    /// Celui qui a répondu dans `conversation`.
    pub fn of_reply(state: &AppState, conversation: &str) -> Self {
        let agent = conversation
            .strip_prefix(crate::pill::tell::AGENT_TARGET)
            .map(str::to_string)
            .unwrap_or_else(|| crate::agent_roster::agent_of(state, conversation));
        Self { agent, reply: Some(conversation.to_string()), ..Self::default() }
    }

    /// Le tour commencé à `since` a répondu `reply`. Seul le fil d’Alfred montre sa réponse à la place d’une trace :
    /// celle d’un autre agent ou d’un délégué s’écrit à part (AP-153).
    pub fn written_in(mut self, state: &AppState, reply: &str, since: i64) -> Self {
        let alfred = self.reply.as_deref().is_some_and(|conversation| {
            !conversation.is_empty() && crate::blocking::run(|| crate::pill::in_alfred_thread(state, conversation))
        });
        self.shown = alfred.then(|| speakable(&crate::pill::subject::strip(reply).0));
        // `<say voice="…">` : la voix de cette réponse seulement (AP-169).
        if let Some(said) = crate::pill::subject::said_voice(reply) {
            self.voice = crate::voice::library::wanted(state, &said).id;
        }
        self.since = since;
        self
    }

    /// Une page ou une fonction fait parler Alfred.
    pub fn of_module(state: &AppState, subject: &Value) -> Self {
        let reference = subject["reference"].as_str().unwrap_or_default();
        let title = reference.split_once('/').and_then(|(module, page)| {
            let manifest = state.try_space()?.module(module).ok()?;
            let page = page.split('@').next().unwrap_or(page);
            manifest.pages.iter().find(|declared| declared.id == page).map(|declared| declared.title.clone())
        });
        let source = match title.filter(|title| !title.is_empty()) {
            Some(title) => crate::i18n::tr(&crate::i18n::fr(format!("Page « {title} »"))),
            None => crate::i18n::tr(&crate::i18n::fr(format!("Module : {reference}"))),
        };
        Self { source: Some(source), ..Self::default() }
    }
}

/// Lettres et chiffres seuls : la voix ôte la mise en forme du texte écrit.
fn letters(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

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
fn said_within(phrase: &str, name: Option<&str>, text: &str) -> Option<String> {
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
    let name = (speaker.agent != crate::agent_roster::ALFRED)
        .then(|| crate::agent_roster::find(state, &speaker.agent).ok().flatten().map(|found| found.definition.name))
        .flatten();
    let mut texts: Vec<String> = speaker.shown.iter().cloned().collect();
    if speaker.since > 0 {
        match crate::agent_traces::asked_since(state, speaker.since) {
            Ok(asked) => {
                for (id, text) in asked {
                    let text = speakable(&text);
                    if let Some(said) = said_within(phrase, name.as_deref(), &text) {
                        if let Err(error) = crate::agent_traces::mark_said(state, &id, &said) {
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
        use crate::agent_traces::{record_from, Kind, USER};
        let conversation = speaker.reply.as_deref().unwrap_or_default();
        if let Err(error) = super::said::record(&state, conversation, &speaker.agent, &phrase) {
            log::warn!("Phrase dite non gardée au journal : {}", error.message);
        }
        if speaker.written {
            return;
        }
        if let Some(left) = not_in_thread(&state, &phrase, &speaker) {
            record_from(&state, Kind::Spoken, &speaker.agent, USER, &left, speaker.source.as_deref());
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

/// Commande `voice.reply.replay` : la phrase dite se réécoute depuis la conversation. Rien pendant une dictée, une
/// réunion, la conversation vocale ou un appel.
pub async fn replay(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let (conversation, phrase): (String, String) = (arg(args, "conversation")?, arg(args, "phrase")?);
    let busy = super::owner().is_some() || crate::pill::meeting::active() || crate::pill::live::active();
    let spoken = if busy || silenced(true).await {
        false
    } else {
        let speaker = Speaker { replay: true, ..Speaker::of_reply(state, &conversation) };
        say_aloud(state, &speakable(&phrase), &speaker).await?
    };
    Ok(json!({ "spoken": spoken }))
}

/// Origine des phrases que la conversation vocale dira : elle ne garde que leur texte.
fn origins() -> std::sync::MutexGuard<'static, std::collections::VecDeque<(String, Speaker)>> {
    static ORIGINS: Mutex<std::collections::VecDeque<(String, Speaker)>> = Mutex::new(std::collections::VecDeque::new());
    ORIGINS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Retient qui dira cette phrase dans la conversation vocale (`say_live`).
pub fn remember_speaker(phrase: &str, speaker: Speaker) {
    let mut origins = origins();
    origins.push_back((phrase.to_string(), speaker));
    // Une conversation coupée ne dit pas tout ce qui l’attendait.
    while origins.len() > 50 {
        origins.pop_front();
    }
}

fn speaker_of(phrase: &str) -> Speaker {
    let mut origins = origins();
    let at = origins.iter().position(|(known, _)| known == phrase);
    at.and_then(|at| origins.remove(at)).map(|(_, speaker)| speaker).unwrap_or_default()
}

static SPEAKING: AtomicBool = AtomicBool::new(false);

/// Alfred dit une réponse en ce moment.
pub fn speaking() -> bool {
    SPEAKING.load(Ordering::Relaxed)
}

/// Lire aussi les réponses aux demandes tapées dans la pastille (réglage, éteint par défaut).
pub fn reads_typed(state: &AppState) -> bool {
    super::load_config(state).is_ok_and(|config| config.read_pill_typed)
}

/// Dit la phrase, si la voix est active et la lecture des réponses permise. Rend `false` si elle n’est pas dite, ou si un
/// appel ou un autre son l’a coupée.
pub async fn say_aloud(state: &Arc<AppState>, phrase: &str, speaker: &Speaker) -> AppResult<bool> {
    let config = super::load_config(state)?;
    if !config.enabled || !config.read_replies {
        return Ok(false);
    }
    SPEAKING.store(true, Ordering::Relaxed);
    let spoken = until_a_call(super::speak(state, phrase, speaker)).await;
    SPEAKING.store(false, Ordering::Relaxed);
    spoken.transpose().map(|said| said.is_some())
}

/// Suit la voix `speaking` : un appel ou un autre son qui commence la coupe (AP-72). `None` : elle a été coupée.
pub(super) async fn until_a_call<T>(speaking: impl std::future::Future<Output = T>) -> Option<T> {
    let found = tokio::select! {
        biased;
        said = speaking => return Some(said),
        found = super::elsewhere::begins() => found,
    };
    log_silence(found);
    let _ = super::stop_speaking().await;
    None
}

fn log_silence(found: super::elsewhere::Elsewhere) {
    log::info!("Alfred se tait : {}.", if found.mic { "une autre application utilise le micro" } else { "une autre application joue du son" });
}

/// Arrêts d’Alfred : une phrase qui attendait son tour avant l’un d’eux ne se dit plus.
static HUSHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// « Arrêter » Alfred (AP-80) : la voix se coupe, et les phrases en attente avec elle.
pub async fn hush() {
    HUSHED.fetch_add(1, Ordering::SeqCst);
    stop().await;
}

/// Une phrase à la fois.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Ce qu’est devenue une étape d’un récit (AP-129).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// Dite jusqu’au bout.
    Whole,
    /// Voix éteinte, appel, réunion, autre son, panne : ses mots se lisent.
    Silent,
    /// « Arrêter la voix », ou un micro qui s’ouvre.
    Stopped,
}

/// Dit une étape d’un récit (AP-129), sans attendre que la place se libère : ses mots avancent de toute façon. La
/// conversation vocale garde sa voix pour elle. `started` est prévenu quand la voix se fait entendre.
pub async fn tell(state: &Arc<AppState>, phrase: &str, speaker: &Speaker, started: tokio::sync::oneshot::Sender<()>) -> Told {
    let _turn = TURN.lock().await;
    let speaks = crate::blocking::run(|| super::load_config(state)).is_ok_and(|config| config.enabled && config.read_replies);
    // La conversation continue s’enregistre aussi : elle n’est pas une réunion, et le récit s’y dit (AP-171).
    let meets = || crate::pill::meeting::active() || crate::meetings::alfred::recording() && !crate::pill::live::active();
    // Même un récit demandé à voix haute : la vidéo d’abord.
    let busy = super::owner().is_some() || !speaker.aloud && meets() || crate::pill::player::playing();
    if !speaks || busy || !speaker.aloud && silenced(true).await {
        return Told::Silent;
    }
    SPEAKING.store(true, Ordering::Relaxed);
    let spoken = until_a_call(super::speak_with_start(state, phrase, Some(started), speaker)).await;
    SPEAKING.store(false, Ordering::Relaxed);
    match spoken {
        Some(Ok(said)) if said["interrupted"] == true => Told::Stopped,
        Some(Ok(_)) => Told::Whole,
        Some(Err(error)) => {
            log::warn!("Récit non dit : {}", error.message);
            Told::Silent
        }
        None => Told::Silent,
    }
}

/// Dit la phrase quand son tour vient (AP-38) : une réponse n’en coupe pas une autre et ne parle ni par-dessus une
/// dictée, ni pendant « Répondre en réunion ». La conversation vocale en cours la dit elle-même, entre deux écoutes.
///
/// `asked` : l’utilisateur vient de parler à Alfred et attend sa réponse. Le reste (une question d’un travail demandé au
/// clavier, une automatisation à qui il a demandé de parler) se tait aussi pendant une réunion qu’Alfred enregistre (AP-62). Rend `false` si rien n’est dit : le texte reste affiché.
pub async fn say_in_turn(state: &Arc<AppState>, phrase: &str, asked: bool, speaker: &Speaker) -> AppResult<bool> {
    let hushed = HUSHED.load(Ordering::SeqCst);
    let _turn = TURN.lock().await;
    crate::pill::orders::said_aloud(phrase);
    let busy = || super::owner().is_some() || crate::pill::meeting::active();
    let waiting = std::time::Instant::now();
    loop {
        if HUSHED.load(Ordering::SeqCst) != hushed {
            return Ok(false);
        }
        if crate::pill::live::announce(phrase) {
            remember_speaker(phrase, speaker.clone());
            return Ok(true);
        }
        if !busy() {
            if silenced(asked).await {
                return Ok(false);
            }
            // Le micro d’Alfred a pu s’ouvrir pendant la lecture du système.
            if busy() {
                continue;
            }
            return say_aloud(state, phrase, speaker).await;
        }
        if waiting.elapsed() >= MAX_WAIT_FOR_SILENCE {
            log::warn!("Réponse non dite : le micro ou la réunion n’a pas laissé la place à la voix.");
            return Ok(false);
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// Ce qu’Alfred est en train de dire s’arrête (un silence vient d’être demandé).
pub(crate) fn hush_now() {
    if SPEAKING.load(Ordering::Relaxed) {
        crate::blocking::spawn(stop());
    }
}

/// L’utilisateur est en appel, ou écoute autre chose : Alfred montre sans parler, même une réponse attendue (AP-72). Une réunion qu’Alfred enregistre
/// fait taire aussi ce que l’utilisateur n’attend pas, même sans application d’appel.
pub async fn silenced(asked: bool) -> bool {
    // Une vidéo passe dans la grande vue (AP-179) : Alfred se tait, ce qu’il a à dire se lit.
    if crate::pill::player::playing() {
        log::info!("Alfred se tait : une vidéo passe.");
        return true;
    }
    if !asked && crate::meetings::alfred::recording() {
        log::info!("Alfred se tait : une réunion s’enregistre.");
        return true;
    }
    let elsewhere = super::elsewhere::settled().await;
    // « Silence pendant une heure » (AP-175) : comme « Ne pas déranger ».
    if !asked && crate::desk::silence::active() {
        log::info!("Alfred se tait : silence demandé.");
        return true;
    }
    // « Ne pas déranger » : Alfred n’interrompt pas ; il répond à qui lui parle.
    if elsewhere.quiet && !asked {
        log::info!("Alfred se tait : Windows est en « Ne pas déranger ».");
        return true;
    }
    if elsewhere.silences() {
        log_silence(elsewhere);
    }
    elsewhere.silences()
}

/// Événement : une réponse attendue à la voix ne se dirait pas, et pourquoi (AP-89). `{ "reason": "call" | "mic" | "sound" | null }`.
/// Le silence normal (AP-134) n’en est pas une.
pub const MUTED_EVENT: &str = "voice:muted";
/// Écart entre deux relevés de ce qui coupe la voix.
const MUTED_EVERY: std::time::Duration = std::time::Duration::from_secs(3);
static MUTED: Mutex<Option<super::elsewhere::Hush>> = Mutex::new(None);

/// Ce qui coupe la voix d’Alfred en ce moment, d’après le dernier relevé (AP-89).
pub fn muted() -> Option<super::elsewhere::Hush> {
    *MUTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Suit ce qui coupe la voix d’Alfred, pour le montrer (AP-89) : un appel, le micro pris par une autre application,
/// du son qui sort des haut-parleurs. L’écran est prévenu à chaque changement. Rien n’est coupé tant que la voix est
/// éteinte ou que les réponses ne sont pas lues.
pub fn watch_muted(state: &Arc<AppState>) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let state = Arc::downgrade(state);
    crate::blocking::spawn(async move {
        loop {
            let Some(state) = state.upgrade() else { return };
            check_muted(&state).await;
            drop(state);
            tokio::time::sleep(MUTED_EVERY).await;
        }
    });
}

async fn check_muted(state: &Arc<AppState>) {
    let speaks = crate::blocking::run(|| super::load_config(state)).is_ok_and(|config| config.enabled && config.read_replies);
    let reason = if speaks { super::elsewhere::settled().await.hush() } else { None };
    let before = std::mem::replace(&mut *MUTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), reason);
    if before != reason {
        state.emit(MUTED_EVENT, json!({ "reason": reason }));
        crate::pill::refresh_icon();
    }
}

/// Dit la phrase de la conversation vocale continue (AP-12) : la voix active suffit, la conversation a été lancée pour
/// être dite. Rend `false` si un appel ou un autre son l’a fait taire (AP-72) : la phrase est alors à montrer.
pub async fn say_in_conversation(state: &Arc<AppState>, phrase: &str, started: tokio::sync::oneshot::Sender<()>) -> AppResult<bool> {
    // Après la phrase d’un récit, jamais par-dessus.
    let _turn = TURN.lock().await;
    if silenced(true).await {
        return Ok(false);
    }
    until_a_call(say_live(state, phrase, started)).await.transpose().map(|said| said.is_some())
}

/// Dit la phrase sans regarder les autres applications : « Dire » de « Répondre en réunion » (AP-13) parle dans l’appel,
/// c’est son but. `started` est prévenu quand la voix se fait entendre. Une coupure (interruption, « Arrêter la voix »)
/// n’est pas une panne.
pub async fn say_live(state: &Arc<AppState>, phrase: &str, started: tokio::sync::oneshot::Sender<()>) -> AppResult<()> {
    SPEAKING.store(true, Ordering::Relaxed);
    // Jamais une voix de la bibliothèque en réunion, même principale (AP-169).
    let speaker = Speaker { voice: Some(super::library::USUAL.into()), ..speaker_of(phrase) };
    let spoken = super::speak_with_start(state, phrase, Some(started), &speaker).await;
    SPEAKING.store(false, Ordering::Relaxed);
    spoken.map(|_| ())
}

/// Coupe la lecture tout de suite (Échap, nouvelle dictée, « Arrêter la voix »).
pub async fn stop() {
    SPEAKING.store(false, Ordering::Relaxed);
    crate::meetings::replay::stop();
    let _ = super::stop_speaking().await;
}

/// Commande `voice.reply.speak` : la fin d’un tour de la coquille. `origin` : d’où vient la demande. `question` : celle qui
/// finit la réponse écrite. `working` : un sous-agent du harnais travaille encore, la réponse viendra.
pub async fn speak_turn(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let conversation: String = arg(args, "conversation")?;
    let text: String = arg(args, "text")?;
    let since: i64 = arg(args, "since")?;
    let origin: Origin = arg(args, "origin")?;
    let question: Option<String> = opt_arg(args, "question")?;
    let working = opt_arg::<bool>(args, "working")?.unwrap_or(false);
    let Some(phrase) = crate::pill::end_of_turn(state, &conversation, since, &text, question.as_deref(), origin, working) else {
        return Ok(json!({ "phrase": null, "spoken": false }));
    };
    // La demande de la pastille qu’il porte a pu le dire (AP-161).
    if !crate::pill::first_aloud(&conversation, opt_arg::<String>(args, "turn")?.as_deref()) {
        return Ok(json!({ "phrase": null, "spoken": false }));
    }
    let speaker = Speaker::of_reply(state, &conversation).written_in(state, &text, since);
    let spoken = say_in_turn(state, &phrase, origin == Origin::Voice, &speaker).await?;
    Ok(json!({ "phrase": phrase, "spoken": spoken }))
}

/// Définition de l’outil `say` pour la CLI `alfred`.
pub fn tool() -> Value {
    json!({
        "name": "say",
        "group": "pastille",
        "description": format!(
            "Commande gardée pour les conversations et les scripts existants. Pour parler, n’appelle pas d’outil : marque ta réponse écrite, `<say aloud>…</say>` quand l’utilisateur a demandé à entendre (« lis-moi à voix haute »), `<say>…</say>` pour une demande faite à la voix (message marqué « {SPOKEN_CONTEXT_TITLE} »). Alfred la dit à la fin de ton tour. `alfred say \"…\" --aloud` dit encore la phrase à la fin du tour : une phrase courte, deux au plus, {MAX_SPOKEN} caractères au plus, sans Markdown, code, lien ni chemin."
        ),
        "inputSchema": { "type": "object", "required": ["text"], "additionalProperties": false, "properties": {
            "text": { "type": "string", "maxLength": MAX_SPOKEN, "description": "La phrase à dire." },
            "aloud": { "type": "boolean", "description": "L’utilisateur a demandé à l’entendre : la phrase se dit même s’il a écrit sa demande." },
        } },
    })
}

/// Outil `say` : vérifie et garde la phrase de la conversation.
pub fn agent_tool(conversation: &str, args: &Value) -> AppResult<Value> {
    let text: String = arg(args, "text")?;
    let phrase = check(&text)?;
    let aloud = opt_arg::<bool>(args, "aloud")?.unwrap_or(false);
    record(conversation, phrase.clone(), now_ms(), aloud);
    let next = if aloud {
        "Phrase gardée : elle sera dite à la fin de ton tour. Ne la répète pas ; termine ta réponse écrite."
    } else {
        "Rien ne sera dit : l’utilisateur n’a pas demandé à entendre cette phrase."
    };
    let hint = "Sans outil : entoure la phrase de `<say aloud>…</say>` dans ta réponse écrite s’il a demandé à l’entendre, de `<say>…</say>` pour une demande vocale.";
    Ok(json!({ "said": phrase, "next": next, "hint": hint }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: &str = "Voici une proposition de réponse à Paul :\n\n> Bonjour Paul,\n>\n> Merci pour ton message. Je serai là jeudi à 10 h pour la revue du budget, avec les chiffres de novembre.\n>\n> Cordialement,\n> Alexandre\n\nJe l’envoie ?";

    #[test]
    fn the_spoken_phrase_is_short_and_refused_beyond_the_limit() {
        assert_eq!(check("  J’ai préparé une réponse à Paul.  ").unwrap(), "J’ai préparé une réponse à Paul.");
        let long = "Il fait beau. ".repeat(15);
        let error = check(&long).unwrap_err().message;
        assert!(error.contains("trop longue") && error.contains("200 au plus"), "{error}");
        let exact: String = "a".repeat(MAX_SPOKEN);
        assert!(check(&exact).is_ok(), "200 caractères passent");
        assert!(check(&format!("{exact}b")).is_err(), "201 caractères sont refusés, jamais coupés");
        assert!(check("Une. Deux. Trois.").unwrap_err().message.contains("une ou deux phrases"));
        assert!(check("Il est 18 h 42. Bonne soirée !").is_ok(), "deux phrases passent");
        assert!(check("").is_err());
    }

    #[test]
    fn the_spoken_phrase_has_no_markdown_link_path_or_code() {
        for bad in [
            "Voir https://exemple.fr pour le détail.",
            "Le fichier est dans ~/Documents/notes.md.",
            "J’ai lancé `alfred verify`.",
            "- un point",
            "Le **budget** est prêt.",
            "Première ligne\nseconde ligne",
            "| a | b |",
        ] {
            assert!(check(bad).is_err(), "« {bad} » doit être refusé");
        }
    }

    /// AP-159 : les phrases absentes des textes, par mots entiers ; le nom de l’agent en tête ne compte pas.
    #[test]
    fn only_the_sentences_written_nowhere_are_left() {
        let texts = |texts: &[&str]| texts.iter().map(|text| text.to_string()).collect::<Vec<_>>();
        let reply = texts(&["Le panier est prêt.\n\nJe commande ?"]);
        assert_eq!(unwritten("Le panier est prêt. Je commande ?", None, &reply), None);
        assert_eq!(unwritten("Le panier est prêt. Il part jeudi.", None, &reply).as_deref(), Some("Il part jeudi."));
        assert_eq!(unwritten("Oui.", None, &texts(&["Jouir de la vue."])).as_deref(), Some("Oui."));
        assert_eq!(unwritten("T3 Code : J’ai fini.", Some("T3 Code"), &texts(&["J’ai fini."])), None);
        assert_eq!(unwritten("Résultat : non.", None, &texts(&["non"])).as_deref(), Some("Résultat : non."));
        assert_eq!(said_within("C’est fait. Je commande ?", None, "Je commande ?\n\n- Oui").as_deref(), Some("Je commande ?"));
        assert_eq!(said_within("C’est fait.", None, "Je commande ?"), None);
    }

    /// AP-66 : ce qui se fait entendre sans être écrit s’écrit dans le fil d’Alfred avec son origine ; la phrase d’une
    /// réponse est déjà dans son texte (AP-145).
    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_spoken_is_written_with_its_source() {
        let (state, _dir) = crate::clients::testing::test_state();
        // Un espace ouvert a déjà sa base : la créer pendant l’écriture d’une trace verrouillerait l’une des deux.
        assert!(crate::agent_traces::list(&state, 1).unwrap().is_empty());
        let reply = Speaker { reply: Some("fil".into()), written: true, ..Default::default() };
        keep_spoken(&state, "Il est 18 h 42 à Tokyo.", &reply);
        let mails = Speaker { agent: "mails".into(), source: Some("Automatisation « Relevé »".into()), ..Default::default() };
        keep_spoken(&state, "Mails : 3 mails attendent.", &mails);
        let mut traces = Vec::new();
        for _ in 0..100 {
            traces = crate::agent_traces::list(&state, 10).unwrap();
            if !traces.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(traces.len(), 1, "{traces:?}");
        assert_eq!((&traces[0]["kind"], &traces[0]["from"], &traces[0]["to"]), (&json!("spoken"), &json!("mails"), &json!("user")));
        assert_eq!((&traces[0]["text"], &traces[0]["source"]), (&json!("Mails : 3 mails attendent."), &json!("Automatisation « Relevé »")));
        // La conversation vocale garde l’origine de ce qu’elle dira plus tard.
        remember_speaker("Mails a fini.", mails.clone());
        assert_eq!(speaker_of("Mails a fini."), mails);
        assert_eq!(speaker_of("Mails a fini."), Speaker::default());
    }

    /// AP-89 : l’écran sait pourquoi Alfred se tait, et quand la raison disparaît.
    #[tokio::test(start_paused = true)]
    async fn the_screen_knows_why_alfred_is_quiet() {
        use crate::voice::elsewhere::tests::{pretend, pretend_call, ONE};
        use crate::voice::elsewhere::Hush;
        let _one = ONE.lock().await;
        let (state, _dir) = crate::clients::testing::test_state();
        let mut events = state.events.subscribe();
        let mut reasons = Vec::new();
        for step in [(false, true), (false, true), (true, false), (false, false)] {
            pretend(step.0, step.1);
            check_muted(&state).await;
            reasons.push(muted());
        }
        pretend_call();
        check_muted(&state).await;
        reasons.push(muted());
        let mut sent = Vec::new();
        while let Ok(event) = events.try_recv() {
            if event.name == MUTED_EVENT {
                sent.push(event.payload["reason"].clone());
            }
        }
        assert_eq!(reasons, [Some(Hush::Sound), Some(Hush::Sound), Some(Hush::Mic), None, Some(Hush::Call)]);
        assert_eq!(sent, [json!("sound"), json!("mic"), Value::Null, json!("call")], "un événement à chaque changement seulement");
        // Voix éteinte : rien à couper, rien à montrer.
        let mut config = super::super::load_config(&state).unwrap();
        config.enabled = false;
        super::super::save_config(&state, &config).unwrap();
        check_muted(&state).await;
        pretend(false, false);
        assert_eq!(muted(), None);
    }

    #[tokio::test]
    async fn a_call_in_another_app_silences_alfred() {
        use crate::voice::elsewhere::tests::{pretend, ONE};
        let _one = ONE.lock().await;
        pretend(false, true);
        let music = (silenced(false).await, silenced(true).await);
        pretend(true, false);
        let call = (silenced(false).await, silenced(true).await);
        pretend(false, false);
        assert_eq!(music, (true, true), "de la musique : même une réponse demandée à la voix se montre seulement");
        assert_eq!(call, (true, true), "un appel : Alfred ne parle jamais par-dessus");
        assert!(!silenced(true).await);
    }

    /// « Ne pas déranger » : seule une réponse demandée à la voix se dit. C’est le silence normal : aucune icône (AP-134).
    #[tokio::test(start_paused = true)]
    async fn do_not_disturb_silences_only_what_was_not_asked() {
        use crate::voice::elsewhere::tests::{pretend, pretend_quiet, ONE};
        let _one = ONE.lock().await;
        let (state, _dir) = crate::clients::testing::test_state();
        pretend_quiet();
        let silent = (silenced(false).await, silenced(true).await);
        check_muted(&state).await;
        let reason = muted();
        pretend(false, false);
        check_muted(&state).await;
        assert_eq!((silent, reason, muted()), ((true, false), None, None));
    }

    /// AP-72 : un appel ou un son qui commence pendant qu’Alfred parle le coupe ; un son bref, non.
    #[tokio::test(start_paused = true)]
    async fn a_call_that_starts_cuts_the_voice() {
        use crate::voice::elsewhere::tests::{pretend, ONE};
        use std::time::Duration;
        let _one = ONE.lock().await;
        let voice = || tokio::time::sleep(Duration::from_secs(20));
        for (mic, sound) in [(true, false), (false, true)] {
            pretend(false, false);
            let started = tokio::time::Instant::now();
            let (said, ()) = tokio::join!(until_a_call(voice()), async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                pretend(mic, sound);
            });
            assert!(said.is_none(), "la voix est coupée");
            assert!(started.elapsed() <= Duration::from_millis(6_100), "en une seconde environ : {:?}", started.elapsed());
        }
        pretend(false, false);
        let (said, ()) = tokio::join!(until_a_call(voice()), async {
            tokio::time::sleep(Duration::from_millis(5_100)).await;
            pretend(false, true);
            tokio::time::sleep(Duration::from_millis(500)).await;
            pretend(false, false);
        });
        assert!(said.is_some(), "un tintement ne coupe pas la phrase");
    }

    #[test]
    fn a_mail_draft_is_never_read() {
        // Des champs « À : » et « Objet : » suffisent, même dans un bloc de code.
        let fields = "Voici le mail :\n\n```\nÀ : paul@exemple.fr\nObjet : Revue du budget\n\nPaul, c’est noté pour jeudi.\n```";
        for draft in [MAIL, fields] {
            assert_eq!(fallback(draft), None, "il se lit à l’écran");
            assert_eq!(signal(draft).unwrap(), draft_phrase(), "en conversation vocale, rien d’autre ne le signale");
        }
    }

    #[test]
    fn code_tables_and_lists_are_not_read() {
        let code = "La fonction est corrigée.\n\n```rust\nfn main() { println!(\"bonjour\"); }\n```";
        assert_eq!(fallback(code).unwrap(), "La fonction est corrigée.");
        let table = "| Ticket | État |\n| --- | --- |\n| OPS-12 | Ouvert |";
        assert_eq!(fallback(table), None);
        let list = "Voici tes trois rendez-vous :\n\n- 9 h : Paul\n- 11 h : Léa\n- 15 h : Marc";
        assert_eq!(fallback(list), None, "une annonce suivie d’une liste ne se lit pas");
        assert_eq!(signal(list).unwrap(), long_phrase());
        let before_table = "Deux tickets sont ouverts depuis hier.\n\n| Ticket | État |\n| --- | --- |";
        assert_eq!(fallback(before_table).unwrap(), "Deux tickets sont ouverts depuis hier.");
    }

    #[test]
    fn the_fallback_keeps_a_short_first_paragraph_without_links_or_paths() {
        assert_eq!(fallback("Il est **18 h 42** à Tokyo.").unwrap(), "Il est 18 h 42 à Tokyo.");
        assert_eq!(fallback("La page [recettes](alfred://page/recettes) est prête.").unwrap(), "La page recettes est prête.");
        assert_eq!(
            fallback("J’ai rangé la note /Users/lea/Maison/notes.md et lu https://exemple.fr ce matin.").unwrap(),
            "J’ai rangé la note et lu ce matin."
        );
        let long = format!("{}.", "Le budget de novembre a dépassé la prévision ".repeat(6));
        assert_eq!(fallback(&long), None, "au-delà de 200 caractères, rien n’est lu");
        assert_eq!((fallback("   "), signal("   ")), (None, None));
    }

    /// AP-145 : à la voix, la phrase marquée est dite telle qu’écrite ; sans marque, la première phrase courte.
    #[test]
    fn the_marked_sentence_is_said_and_without_a_mark_the_first_one() {
        let voice = |reply: &str| phrase("c-mark", 0, reply, None, Origin::Voice);
        assert_eq!(voice("Voici. <say>Le chargeur est prêt.</say> Détail.").unwrap(), "Le chargeur est prêt.");
        assert_eq!(voice("Le chargeur est prêt. Il coûte 45 euros.").unwrap(), "Le chargeur est prêt.");
        assert_eq!(phrase("c-mark", 0, "<say>Prêt.</say>", None, Origin::Background), None);
    }

    #[test]
    fn the_phrase_of_say_wins_and_the_question_follows() {
        let voice = |conversation: &str, since: i64, reply: &str, question: Option<&str>| phrase(conversation, since, reply, question, Origin::Voice);
        record("c-say", "J’ai préparé une réponse à Paul.".into(), 1_000, true);
        assert_eq!(voice("c-say", 500, MAIL, Some("Je l’envoie ?")).unwrap(), "J’ai préparé une réponse à Paul. Je l’envoie ?");
        // Dite une fois : le tour suivant ne la redit pas.
        assert_eq!(voice("c-say", 500, "C’est fait.", None).unwrap(), "C’est fait.");
        // Une phrase d’un tour précédent ne parle pas pour ce tour.
        record("c-old", "Vieille phrase.".into(), 100, true);
        assert_eq!(voice("c-old", 500, "Nouvelle réponse.", None).unwrap(), "Nouvelle réponse.");
        // Une question posée par `ask_user`, sans `say` : seule la question est dite, jamais le contenu montré.
        let whole = "J’ai préparé une réponse à Paul. Je l’envoie ?";
        assert_eq!(voice("c-ask", 0, MAIL, Some(whole)).unwrap(), whole);
        // Une phrase de `say` qui pose déjà la question ne la répète pas ; une question qui dit déjà la phrase, non plus.
        record("c-q", "Je l’envoie à Paul ?".into(), 1_000, true);
        assert_eq!(voice("c-q", 0, "", Some("Je l’envoie ?")).unwrap(), "Je l’envoie à Paul ?");
        record("c-double", "J’ai préparé une réponse à Paul.".into(), 1_000, true);
        assert_eq!(voice("c-double", 0, "", Some(whole)).unwrap(), whole);
    }

    /// AP-134 : la même réponse se dit à qui a parlé, et se lit pour qui a écrit ; une question se dit aux deux, jamais en
    /// fond ; ce que l’utilisateur a demandé à entendre se dit toujours.
    #[test]
    fn alfred_speaks_only_when_needed() {
        let (reply, question) = ("Il est 18 h 42 à Tokyo.", "Je réserve à 14 h ?");
        let end = |origin: Origin, question: Option<&str>| phrase("c-133", 0, reply, question, origin);
        assert_eq!(end(Origin::Voice, None).as_deref(), Some(reply));
        assert_eq!((end(Origin::Typed, None), end(Origin::Background, None)), (None, None));
        assert_eq!((end(Origin::Voice, Some(question)).as_deref(), end(Origin::Typed, Some(question)).as_deref()), (Some(question), Some(question)));
        assert_eq!(end(Origin::Background, Some(question)), None);
        // `say` par habitude, à une demande écrite : rien. « Lis-le-moi à voix haute », même écrit : la phrase.
        agent_tool("c-133", &json!({ "text": "Bonjour." })).unwrap();
        assert_eq!(end(Origin::Typed, None), None);
        for origin in [Origin::Voice, Origin::Typed, Origin::Background] {
            agent_tool("c-133", &json!({ "text": "Paul arrive à 14 h.", "aloud": true })).unwrap();
            assert_eq!(end(origin, None).as_deref(), Some("Paul arrive à 14 h."));
        }
    }

    #[test]
    fn sentences_are_counted_by_their_capital() {
        assert_eq!(sentences("Il est 18 h 42 à Tokyo."), 1);
        assert_eq!(sentences("C’est fait. Je l’envoie ?"), 2);
        assert_eq!(sentences("Version 1.2 prête… à tester."), 1);
    }
}
