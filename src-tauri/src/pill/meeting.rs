//! Alfred répond en réunion (AP-13, `docs/agents-et-pastille.md`) : une question posée en réunion, une réponse courte
//! préparée par Alfred, dite en son nom dans la réunion quand l’utilisateur appuie sur « Dire ».
//!
//! - **Lancement** : le raccourci « Répondre en réunion » (Alt+Maj+Espace par défaut), ou `pill.meeting.start`. Un
//!   second appui annule tout, comme Échap (pris pour tout le système pendant le parcours) et « Annuler ».
//! - **Recherche** : la pastille montre « Je cherche… » tout de suite. Le morceau en cours de la réunion est coupé et
//!   transcrit (10 s au plus), puis les 90 dernières secondes partent à l’agent Alfred, dans la conversation
//!   « Pastille », avec la consigne « Question en réunion ».
//! - **Réponse** : l’agent la donne par l’outil `meeting_reply` (question repérée, réponse de trois phrases au plus).
//!   Un dépassement est refusé avec la raison : l’agent reformule, rien n’est coupé. Le cœur ajoute « Ici Alfred. »
//!   si la réponse ne s’annonce pas : Alfred ne parle jamais à la place de l’utilisateur.
//! - **Voix** : sur « Dire », la voix Qwen d’Alfred part dans le casque et dans le micro de réunion (`route`), calculée
//!   au fil de l’eau. L’enregistreur de la réunion écrit du silence pendant ce temps, et la réponse entre au compte
//!   rendu au nom d’Alfred (`meetings::api`).
//!
//! La boucle ([`answer`]) ne connaît que le trait [`Io`] : les tests la font tourner en temps virtuel, avec un faux
//! agent, une fausse voix et un faux micro de réunion.

use super::{meeting, pill, shortcut};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use crate::meetings::api::AlfredInMeeting;
use crate::voice::api::Speech;
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Fenêtre de la réunion relue pour trouver la question.
pub const WINDOW: Duration = Duration::from_secs(90);
/// Attente au plus de la transcription du morceau en cours.
pub const TRANSCRIPT_WAIT: Duration = Duration::from_secs(10);
/// Attente au plus de la réponse de l’agent.
pub const AGENT_WAIT: Duration = Duration::from_secs(90);
/// La carte prête se ferme seule après ce temps sans « Dire ».
pub const READY_WAIT: Duration = Duration::from_secs(180);
/// La carte « C’est dit » se ferme seule après ce temps.
const DONE_WAIT: Duration = Duration::from_secs(4);
/// Longueur maximale de la question repérée.
pub const MAX_QUESTION: usize = 120;
/// Longueur maximale de la réponse donnée par l’agent (l’annonce « Ici Alfred. » ajoutée tient dans 300 caractères).
pub const MAX_ANSWER: usize = 280;
/// Phrases au plus dans la réponse de l’agent.
const MAX_SENTENCES: usize = 3;
/// Titre de la consigne jointe à la demande.
pub const CONTEXT_TITLE: &str = "Question en réunion";

/// Ce que montre la pastille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// « Je cherche… ».
    Searching,
    /// La question et la réponse, avec « Dire » et « Annuler ».
    Ready,
    /// Alfred parle dans la réunion.
    Speaking,
    /// C’est dit.
    Done,
    /// Rien à proposer : pourquoi.
    Failed,
}

/// L’état montré par la pastille (phase `meeting`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub stage: Option<Stage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// La réponse telle qu’elle sera dite (annonce comprise).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// Panne ou refus, montré sous la carte : le texte reste lisible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Conversation où lire la réponse de l’agent (« Ouvrir »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

impl View {
    fn stage(stage: Stage) -> Self {
        Self { stage: Some(stage), ..Self::default() }
    }

    fn failed(message: impl Into<String>, conversation: Option<String>) -> Self {
        Self { stage: Some(Stage::Failed), message: Some(message.into()), conversation, ..Self::default() }
    }
}

/// La question repérée et la réponse préparée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub question: String,
    pub answer: String,
}

/// Les dernières secondes de la réunion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub title: String,
    pub transcript: String,
}

/// Le geste de l’utilisateur sur la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Say,
    Cancel,
}

/// Comment le parcours a fini.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Échap, raccourci, « Annuler ».
    Cancelled,
    /// La réponse a été dite dans la réunion.
    Said,
    /// Carte laissée sans réponse.
    Expired,
    /// Rien à proposer (pas de réunion, agent muet…) : dit dans la pastille.
    Failed(String),
}

/// Temps mesurés, en millisecondes : de l’appui au texte prêt, de « Dire » au début de la voix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latency {
    pub text_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_ms: Option<u64>,
}

/// Ce dont la boucle a besoin : la réunion, l’agent, le micro de réunion, la voix, l’affichage.
pub trait Io: Send + Sync {
    /// Les dernières secondes de la réunion en cours (panne : pas de réunion).
    fn recent(&self) -> impl Future<Output = AppResult<Recent>> + Send;
    /// Demande la réponse à l’agent ; rien s’il n’a pas donné `meeting_reply`. `conversation` : où lire son tour.
    fn ask(&self, recent: Recent) -> impl Future<Output = AppResult<(Option<Reply>, Option<String>)>> + Send;
    /// Le micro de réunion prêt à recevoir la voix : son nom, ou pourquoi il ne l’est pas.
    fn ready(&self) -> AppResult<String>;
    /// Prépare la voix : sortie en plus vers `device`, masque de l’enregistreur avec le texte dit.
    fn begin(&self, device: &str, text: &str) -> impl Future<Output = AppResult<()>> + Send;
    /// Dit le texte et rend la main à la fin (ou à la coupure) ; `started` est prévenu quand la voix se fait entendre.
    fn say(&self, text: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<()>> + Send;
    /// La voix se fait entendre : le passage d’Alfred commence au compte rendu.
    fn voiced(&self);
    /// La voix est finie, coupée ou jamais partie : sortie en plus retirée, masque fermé.
    fn end(&self) -> impl Future<Output = ()> + Send;
    /// Coupe la voix tout de suite.
    fn silence(&self) -> impl Future<Output = ()> + Send;
    fn show(&self, view: View);
    fn measured(&self, _latency: Latency) {}
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        // L’émetteur est parti : le parcours n’a plus de maître, il s’arrête.
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

/// Ce qui finit l’attente d’un geste.
enum Wait {
    Decision(Decision),
    Stopped,
    Expired,
}

async fn next_decision(decisions: &mut mpsc::UnboundedReceiver<Decision>, stop: &mut watch::Receiver<bool>, until: Instant) -> Wait {
    tokio::select! {
        biased;
        _ = stopped(stop) => Wait::Stopped,
        decision = decisions.recv() => decision.map_or(Wait::Stopped, Wait::Decision),
        _ = tokio::time::sleep_until(until) => Wait::Expired,
    }
}

/// Le parcours : recherche, carte, voix.
pub async fn answer<I: Io>(io: &I, mut decisions: mpsc::UnboundedReceiver<Decision>, mut stop: watch::Receiver<bool>) -> End {
    let pressed = Instant::now();
    io.show(View::stage(Stage::Searching));
    // 1. La réunion.
    let recent = tokio::select! {
        biased;
        _ = stopped(&mut stop) => return End::Cancelled,
        recent = io.recent() => recent,
    };
    let recent = match recent {
        Ok(recent) if recent.transcript.trim().is_empty() => {
            return fail(io, crate::kernel::i18n::tr("Je n’ai rien entendu dans la réunion ces 90 dernières secondes."), None)
        }
        Ok(recent) => recent,
        Err(error) => return fail(io, error.message, None),
    };
    // 2. L’agent.
    let asked = tokio::select! {
        biased;
        _ = stopped(&mut stop) => return End::Cancelled,
        asked = tokio::time::timeout(AGENT_WAIT, io.ask(recent)) => asked,
    };
    let reply = match asked {
        Err(_) => return fail(io, crate::kernel::i18n::tr("Alfred n’a pas répondu à temps."), None),
        Ok(Err(error)) => return fail(io, error.message, None),
        Ok(Ok((None, conversation))) => {
            return fail(io, crate::kernel::i18n::tr("Alfred n’a pas trouvé de question à laquelle répondre dans la réunion."), conversation)
        }
        Ok(Ok((Some(reply), _))) => reply,
    };
    let mut latency = Latency { text_ms: elapsed_ms(pressed), voice_ms: None };
    io.measured(latency);
    let card = |message: Option<String>| View {
        stage: Some(Stage::Ready),
        question: Some(reply.question.clone()),
        answer: Some(reply.answer.clone()),
        message,
        conversation: None,
    };
    io.show(card(None));
    // 3. La carte attend « Dire » ; une panne de la voix y revient, le texte toujours lisible.
    let until = Instant::now() + READY_WAIT;
    loop {
        match next_decision(&mut decisions, &mut stop, until).await {
            Wait::Stopped | Wait::Decision(Decision::Cancel) => return End::Cancelled,
            Wait::Expired => return End::Expired,
            Wait::Decision(Decision::Say) => {}
        }
        let device = match io.ready() {
            Ok(device) => device,
            Err(error) => {
                io.show(card(Some(error.message)));
                continue;
            }
        };
        if let Err(error) = io.begin(&device, &reply.answer).await {
            io.end().await;
            io.show(card(Some(error.message)));
            continue;
        }
        io.show(View { stage: Some(Stage::Speaking), ..card(None) });
        let said_at = Instant::now();
        let (started, mut voice) = oneshot::channel();
        let saying = io.say(reply.answer.clone(), started);
        tokio::pin!(saying);
        let mut voiced = false;
        let said = loop {
            tokio::select! {
                biased;
                _ = stopped(&mut stop) => break None,
                decision = decisions.recv() => {
                    if matches!(decision, None | Some(Decision::Cancel)) {
                        break None;
                    }
                }
                said = &mut saying => break Some(said),
                _ = &mut voice, if !voiced => {
                    voiced = true;
                    io.voiced();
                    latency.voice_ms = Some(elapsed_ms(said_at));
                    io.measured(latency);
                }
            }
        };
        match said {
            None => {
                io.silence().await;
                io.end().await;
                return End::Cancelled;
            }
            Some(Err(error)) => {
                io.end().await;
                io.show(card(Some(error.message)));
            }
            Some(Ok(())) => {
                io.end().await;
                io.show(View { stage: Some(Stage::Done), ..card(None) });
                tokio::select! {
                    biased;
                    _ = stopped(&mut stop) => {}
                    _ = tokio::time::sleep(DONE_WAIT) => {}
                }
                return End::Said;
            }
        }
    }
}

fn fail<I: Io>(io: &I, message: String, conversation: Option<String>) -> End {
    io.show(View::failed(message.clone(), conversation));
    End::Failed(message)
}

// ---------------------------------------------------------------------------------------------------------------
// Outil `meeting_reply`
// ---------------------------------------------------------------------------------------------------------------

/// L’annonce d’Alfred, dans la langue de l’utilisateur.
fn announce() -> String {
    crate::kernel::i18n::tr("Ici Alfred.")
}

/// La réponse s’annonce-t-elle déjà au nom d’Alfred ?
fn announced(answer: &str, announce: &str) -> bool {
    let start = |text: &str| text.trim_end_matches(['.', '!', ',']).to_lowercase();
    answer.to_lowercase().starts_with(&start(announce))
}

/// Ajoute l’annonce si la réponse ne la porte pas.
pub fn spoken(answer: &str, announce: &str) -> String {
    if announced(answer, announce) {
        answer.to_string()
    } else {
        format!("{announce} {answer}")
    }
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Vérifie la question et la réponse. Rien n’est coupé : tout écart est refusé avec sa raison.
pub fn check(question: &str, answer: &str) -> AppResult<Reply> {
    let (q, a) = (flat(question), flat(answer));
    if q.is_empty() {
        return Err(AppError::new("La question repérée est vide : recopie en quelques mots la question posée en réunion."));
    }
    let count = q.chars().count();
    if count > MAX_QUESTION {
        return Err(AppError::new(format!(
            "Question trop longue ({count} caractères, {MAX_QUESTION} au plus) : résume la question posée, sans couper."
        )));
    }
    if a.is_empty() {
        return Err(AppError::new("La réponse est vide : donne en deux ou trois phrases ce qu’Alfred dira en réunion."));
    }
    let count = a.chars().count();
    if count > MAX_ANSWER {
        return Err(AppError::new(format!(
            "Réponse trop longue ({count} caractères, {MAX_ANSWER} au plus) : reformule en deux ou trois phrases courtes, sans couper."
        )));
    }
    let markup = [question, answer].iter().any(|text| {
        text.contains('\n') || text.contains('`') || text.contains('|') || text.contains("](") || text.contains("**")
    }) || ["- ", "* ", "# ", "> "].iter().any(|start| a.starts_with(start))
        || a.split(' ').any(crate::voice::api::spoken::unspeakable_word);
    if markup {
        return Err(AppError::new(
            "La réponse se dit à voix haute en réunion : sans Markdown, code, lien, chemin ni liste. Des mots simples.",
        ));
    }
    let sentences = crate::voice::api::spoken::sentences(&a);
    if sentences > MAX_SENTENCES {
        return Err(AppError::new(format!(
            "La réponse tient en trois phrases au plus ({sentences} ici) : reformule plus court."
        )));
    }
    Ok(Reply { question: q, answer: spoken(&a, &announce()) })
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn replies() -> std::sync::MutexGuard<'static, HashMap<String, (Reply, i64)>> {
    static REPLIES: OnceLock<Mutex<HashMap<String, (Reply, i64)>>> = OnceLock::new();
    REPLIES.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn asking() -> std::sync::MutexGuard<'static, HashMap<String, usize>> {
    static ASKING: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    ASKING.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Une réponse est-elle attendue de cette conversation, en réunion ? Alfred cherche alors lui-même : un délégué
/// rendrait son compte rendu trop tard (AP-45).
pub fn answering(conversation: &str) -> bool {
    asking().contains_key(conversation)
}

/// Marque la conversation tant que sa réponse est attendue, quelle qu’en soit l’issue.
struct Answering(String);

impl Answering {
    fn of(conversation: &str) -> Self {
        *asking().entry(conversation.to_string()).or_default() += 1;
        Self(conversation.to_string())
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        let mut asking = asking();
        if let Some(count) = asking.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                asking.remove(&self.0);
            }
        }
    }
}

/// La réponse donnée par `meeting_reply` depuis `since`, retirée.
fn take(conversation: &str, since: i64) -> Option<Reply> {
    let (reply, at) = replies().remove(conversation)?;
    (at >= since).then_some(reply)
}

/// Définition de l’outil `meeting_reply` pour la CLI `alfred`.
pub fn tool() -> Value {
    json!({
        "name": "meeting_reply",
        "group": "pastille",
        "description": format!(
            "Seulement pour un message marqué « {CONTEXT_TITLE} » : donne la question repérée dans la réunion et la réponse qu’Alfred dira à voix haute dans la réunion, en son nom, si l’utilisateur appuie sur « Dire ». Question : {MAX_QUESTION} caractères au plus. Réponse : trois phrases au plus, {MAX_ANSWER} caractères au plus, sans Markdown, lien ni chemin, dans la langue de la réunion. Alfred parle en son nom (« je » = Alfred) : jamais à la place de l’utilisateur, jamais « je » pour lui. « Ici Alfred. » est ajouté s’il manque. Un dépassement est refusé : reformule, ne coupe pas. `alfred meeting_reply --question \"Quand livre-t-on ?\" --answer \"La livraison est prévue jeudi.\"`"
        ),
        "inputSchema": { "type": "object", "required": ["question", "answer"], "additionalProperties": false, "properties": {
            "question": { "type": "string", "maxLength": MAX_QUESTION, "description": "La question posée en réunion, en quelques mots." },
            "answer": { "type": "string", "maxLength": MAX_ANSWER, "description": "La réponse qu’Alfred dira, deux ou trois phrases." },
        } },
    })
}

/// Outil `meeting_reply` : vérifie et garde la réponse de la conversation.
pub fn agent_tool(conversation: &str, args: &Value) -> AppResult<Value> {
    let question: String = arg(args, "question")?;
    let answer: String = arg(args, "answer")?;
    let reply = check(&question, &answer)?;
    replies().insert(conversation.to_string(), (reply.clone(), now_ms()));
    Ok(json!({
        "question": reply.question,
        "answer": reply.answer,
        "next": "Réponse gardée : la pastille la montre à l’utilisateur, qui choisit de la faire dire. Termine ton tour en une phrase, sans la répéter.",
    }))
}

/// Consigne jointe à la demande : la réunion et la règle de parole.
fn context(recent: &Recent) -> Value {
    let title = if recent.title.is_empty() { String::new() } else { format!(" « {} »", recent.title) };
    json!({
        "title": CONTEXT_TITLE,
        "text": format!(
            "L’utilisateur est en réunion{title}, enregistrée par Alfred. Voici les 90 dernières secondes de la transcription (`?` : voix sans nom ; « Alfred » : toi). Repère la dernière question posée à l’utilisateur ou à Alfred, cherche la réponse toi-même, sans la confier (mémoire, `alfred api`, `alfred run`), puis donne-la par `alfred meeting_reply` : la question en quelques mots, la réponse en deux ou trois phrases ({MAX_ANSWER} caractères au plus), dans la langue de la réunion. Alfred la dira à voix haute dans la réunion, en son nom, si l’utilisateur appuie sur « Dire » : parle comme Alfred, jamais à la place de l’utilisateur. Sans question claire ou sans réponse sûre, n’appelle pas `meeting_reply` et dis pourquoi en une phrase.\n\n{}",
            recent.transcript
        ),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Dans Alfred
// ---------------------------------------------------------------------------------------------------------------

struct Running {
    stop: watch::Sender<bool>,
    decisions: mpsc::UnboundedSender<Decision>,
}

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Le parcours est-il en cours ?
pub fn active() -> bool {
    running().is_some()
}

fn last_latency() -> std::sync::MutexGuard<'static, Option<Latency>> {
    static LAST: Mutex<Option<Latency>> = Mutex::new(None);
    LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct AlfredIo {
    state: Arc<AppState>,
}

impl Io for AlfredIo {
    fn recent(&self) -> impl Future<Output = AppResult<Recent>> + Send {
        let state = self.state.clone();
        async move {
            let recent = state.port::<dyn AlfredInMeeting>().recent(&state, WINDOW, TRANSCRIPT_WAIT).await?;
            if !recent.complete {
                log::warn!("Répondre en réunion : la transcription n’a pas rattrapé la coupe ; lu ce qui est transcrit.");
            }
            Ok(Recent { title: recent.title, transcript: recent.transcript })
        }
    }

    fn ask(&self, recent: Recent) -> impl Future<Output = AppResult<(Option<Reply>, Option<String>)>> + Send {
        let state = self.state.clone();
        async move {
            let conversation = {
                let state = state.clone();
                crate::kernel::blocking::run(move || super::pill_conversation(&state))?
            };
            let started = now_ms();
            let _answering = Answering::of(&conversation);
            let text = crate::kernel::i18n::tr("Réponds à la question posée en réunion.");
            let answer = super::ask_agent(&state, uuid::Uuid::new_v4().to_string(), &conversation, true, text, vec![context(&recent)], Default::default(), None).await?;
            let used = answer["conversation"].as_str().unwrap_or(&conversation).to_string();
            if answer["status"].as_str().unwrap_or("done") != "done" {
                let message =
                    answer["error"].as_str().map(str::to_string).unwrap_or_else(|| crate::kernel::i18n::tr("L’agent n’a pas fini sa réponse."));
                return Err(AppError::new(message));
            }
            Ok((take(&used, started), Some(used)))
        }
    }

    fn ready(&self) -> AppResult<String> {
        use crate::voice::api::MeetingVoice as Voice;
        Err(AppError::new(match self.state.port::<dyn Speech>().meeting_voice() {
            Voice::Ready(device) => return Ok(device),
            Voice::Missing => crate::kernel::i18n::tr(
                "Aucun micro de réunion : installez BlackHole (macOS) ou VB-Cable (Windows), puis choisissez-le dans Réglages › Voix › En réunion.",
            ),
            Voice::Off => crate::kernel::i18n::tr(
                "Le micro de réunion est éteint : allumez-le dans Réglages › Voix › En réunion, puis choisissez-le comme micro dans l’app de réunion.",
            ),
        }))
    }

    fn begin(&self, device: &str, text: &str) -> impl Future<Output = AppResult<()>> + Send {
        let state = self.state.clone();
        let (device, text) = (device.to_string(), text.to_string());
        async move {
            state.port::<dyn AlfredInMeeting>().speech_begins(&text)?;
            state.port::<dyn Speech>().route(&state, Some(&device)).await
        }
    }

    fn say(&self, text: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<()>> + Send {
        let state = self.state.clone();
        let source = Some(crate::kernel::i18n::tr("Réponse dite en réunion"));
        self.state.port::<dyn Speech>().remember_speaker(&text, crate::voice::api::Speaker { source, ..Default::default() });
        async move { state.port::<dyn Speech>().say_live(&state, &text, started).await }
    }

    fn voiced(&self) {
        self.state.port::<dyn AlfredInMeeting>().speech_heard();
    }

    fn end(&self) -> impl Future<Output = ()> + Send {
        let state = self.state.clone();
        async move {
            self.state.port::<dyn AlfredInMeeting>().speech_ends();
            let _ = state.port::<dyn Speech>().route(&state, None).await;
        }
    }

    fn silence(&self) -> impl Future<Output = ()> + Send {
        super::ties::stop_voice()
    }

    fn show(&self, view: View) {
        super::meeting_show(&self.state, view);
    }

    fn measured(&self, latency: Latency) {
        match latency.voice_ms {
            Some(voice) => log::info!("Répondre en réunion : voix entendue {voice} ms après « Dire »"),
            None => log::info!("Répondre en réunion : texte prêt {} ms après l’appui", latency.text_ms),
        }
        *last_latency() = Some(latency);
    }
}

/// Lance le parcours ; un second lancement l’annule (second appui sur le raccourci).
pub fn toggle(state: &Arc<AppState>) {
    if !stop() {
        start(state);
    }
}

/// Lance le parcours ; sans effet s’il tourne déjà.
pub fn start(state: &Arc<AppState>) {
    // La conversation vocale (AP-12) tient le micro et Échap : elle finit d’abord.
    let (stop_sender, stop) = watch::channel(false);
    let (decisions_sender, decisions) = mpsc::unbounded_channel();
    {
        let mut slot = running();
        if slot.is_some() {
            return;
        }
        *slot = Some(Running { stop: stop_sender, decisions: decisions_sender });
    }
    super::meeting_show(state, View::stage(Stage::Searching));
    super::shortcut::escape(true);
    let state = state.clone();
    super::background(async move {
        // La voix d’Alfred se tait : la réponse en réunion prend la main.
        super::ties::stop_voice().await;
        let io = AlfredIo { state: state.clone() };
        let end = answer(&io, decisions, stop).await;
        running().take();
        super::free_escape();
        super::meeting_ended(&state, end);
    });
}

/// Annule le parcours (Échap, raccourci, fermeture). Rend `true` s’il tournait.
pub fn stop() -> bool {
    match running().as_ref() {
        Some(running) => {
            let _ = running.stop.send(true);
            true
        }
        None => false,
    }
}

fn decide(decision: Decision) -> bool {
    running().as_ref().is_some_and(|running| running.decisions.send(decision).is_ok())
}

/// Commandes `pill.meeting.*`.
pub async fn command(state: &Arc<AppState>, command: &str, _args: &Value) -> AppResult<Value> {
    match command {
        "pill.meeting.start" => {
            start(state);
            Ok(json!({ "active": true }))
        }
        "pill.meeting.say" => Ok(json!({ "active": active(), "sent": decide(Decision::Say) })),
        "pill.meeting.cancel" => {
            let stopped = decide(Decision::Cancel) || stop();
            if !stopped {
                // Carte d’une panne restée affichée : elle se ferme.
                super::meeting_close(state);
            }
            Ok(json!({ "active": false, "stopped": stopped }))
        }
        "pill.meeting.state" => Ok(json!({
            "active": active(),
            "recording": state.port::<dyn crate::meetings::api::Recording>().recording(),
            "latency": *last_latency(),
        })),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

/// La réponse en réunion est finie : Échap revient au système, sauf si une dictée mains libres commencée entre-temps
/// le tient.
pub(super) fn free_escape() {
    if !pill().is_hands_free() && !meeting::active() {
        shortcut::escape(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Faux monde : réunion, agent, micro de réunion et voix lents, en temps virtuel.
    struct Fake {
        recent: Mutex<Option<AppResult<Recent>>>,
        reply: Mutex<Option<AppResult<Option<Reply>>>>,
        recent_delay: Duration,
        ask_delay: Duration,
        /// Le micro de réunion, à chaque « Dire ».
        ready: Mutex<VecDeque<AppResult<String>>>,
        voice_delay: Duration,
        voice_length: Duration,
        voice_fails: AtomicBool,
        speaking: AtomicBool,
        silenced: AtomicUsize,
        events: Mutex<Vec<String>>,
        shown: Mutex<Vec<View>>,
        latencies: Mutex<Vec<Latency>>,
    }

    fn recent(transcript: &str) -> Recent {
        Recent { title: "Point hebdo".into(), transcript: transcript.into() }
    }

    fn reply() -> Reply {
        Reply { question: "Quand livre-t-on ?".into(), answer: "Ici Alfred. La livraison est prévue jeudi.".into() }
    }

    impl Fake {
        fn new() -> Self {
            Self {
                recent: Mutex::new(Some(Ok(recent("[12:03] Paul : Alfred, quand livre-t-on ?")))),
                reply: Mutex::new(Some(Ok(Some(reply())))),
                recent_delay: Duration::from_millis(1_400),
                ask_delay: Duration::from_millis(3_600),
                ready: Mutex::new(VecDeque::new()),
                voice_delay: Duration::from_millis(450),
                voice_length: Duration::from_millis(4_000),
                voice_fails: AtomicBool::new(false),
                speaking: AtomicBool::new(false),
                silenced: AtomicUsize::new(0),
                events: Mutex::new(Vec::new()),
                shown: Mutex::new(Vec::new()),
                latencies: Mutex::new(Vec::new()),
            }
        }

        fn event(&self, text: impl Into<String>) {
            self.events.lock().unwrap().push(text.into());
        }

        fn events(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }

        fn stages(&self) -> Vec<Stage> {
            let mut stages = Vec::new();
            for view in self.shown.lock().unwrap().iter() {
                if let Some(stage) = view.stage {
                    if stages.last() != Some(&stage) {
                        stages.push(stage);
                    }
                }
            }
            stages
        }

        fn last(&self) -> View {
            self.shown.lock().unwrap().last().cloned().unwrap_or_default()
        }
    }

    impl Io for Fake {
        fn recent(&self) -> impl Future<Output = AppResult<Recent>> + Send {
            let recent = self.recent.lock().unwrap().take().unwrap_or_else(|| Err(AppError::new("Aucune réunion.")));
            let delay = self.recent_delay;
            async move {
                tokio::time::sleep(delay).await;
                recent
            }
        }

        fn ask(&self, recent: Recent) -> impl Future<Output = AppResult<(Option<Reply>, Option<String>)>> + Send {
            self.event(format!("ask {}", recent.transcript));
            let reply = self.reply.lock().unwrap().take();
            let delay = self.ask_delay;
            async move {
                match reply {
                    // Agent muet : il ne répond jamais.
                    None => std::future::pending().await,
                    Some(reply) => {
                        tokio::time::sleep(delay).await;
                        reply.map(|reply| (reply, Some("pastille-1".into())))
                    }
                }
            }
        }

        fn ready(&self) -> AppResult<String> {
            self.ready.lock().unwrap().pop_front().unwrap_or_else(|| Ok("BlackHole 2ch".into()))
        }

        fn begin(&self, device: &str, text: &str) -> impl Future<Output = AppResult<()>> + Send {
            self.event(format!("begin {device} : {text}"));
            async { Ok(()) }
        }

        fn say(&self, text: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<()>> + Send {
            self.event(format!("say {text}"));
            let (delay, length) = (self.voice_delay, self.voice_length);
            let fails = self.voice_fails.swap(false, Ordering::SeqCst);
            self.speaking.store(true, Ordering::SeqCst);
            let speaking = &self.speaking;
            async move {
                tokio::time::sleep(delay).await;
                if fails {
                    speaking.store(false, Ordering::SeqCst);
                    return Err(AppError::new("La voix d’Alfred ne répond pas."));
                }
                let _ = started.send(());
                tokio::time::sleep(length).await;
                speaking.store(false, Ordering::SeqCst);
                Ok(())
            }
        }

        fn voiced(&self) {
            self.event("voiced");
        }

        fn end(&self) -> impl Future<Output = ()> + Send {
            self.event("end");
            async {}
        }

        fn silence(&self) -> impl Future<Output = ()> + Send {
            self.silenced.fetch_add(1, Ordering::SeqCst);
            self.speaking.store(false, Ordering::SeqCst);
            async {}
        }

        fn show(&self, view: View) {
            self.shown.lock().unwrap().push(view);
        }

        fn measured(&self, latency: Latency) {
            self.latencies.lock().unwrap().push(latency);
        }
    }

    struct Run {
        decisions: mpsc::UnboundedSender<Decision>,
        stop: watch::Sender<bool>,
    }

    fn channels() -> (Run, mpsc::UnboundedReceiver<Decision>, watch::Receiver<bool>) {
        let (decisions, decisions_rx) = mpsc::unbounded_channel();
        let (stop, stop_rx) = watch::channel(false);
        (Run { decisions, stop }, decisions_rx, stop_rx)
    }

    async fn wait_stage(fake: &Fake, stage: Stage) {
        for _ in 0..10_000 {
            if fake.last().stage == Some(stage) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("étape {stage:?} jamais montrée : {:?}", fake.stages());
    }

    #[tokio::test(start_paused = true)]
    async fn the_full_flow_shows_the_card_then_says_the_answer_in_the_meeting() {
        let fake = Arc::new(Fake::new());
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        tokio::task::yield_now().await;
        assert_eq!(fake.last().stage, Some(Stage::Searching), "« Je cherche… » tout de suite");
        wait_stage(&fake, Stage::Ready).await;
        let card = fake.last();
        assert_eq!(card.question.as_deref(), Some("Quand livre-t-on ?"));
        assert_eq!(card.answer.as_deref(), Some("Ici Alfred. La livraison est prévue jeudi."));
        run.decisions.send(Decision::Say).unwrap();
        let end = task.await.unwrap();
        assert_eq!(end, End::Said);
        assert_eq!(fake.stages(), vec![Stage::Searching, Stage::Ready, Stage::Speaking, Stage::Done]);
        assert_eq!(
            fake.events(),
            vec![
                "ask [12:03] Paul : Alfred, quand livre-t-on ?".to_string(),
                "begin BlackHole 2ch : Ici Alfred. La livraison est prévue jeudi.".into(),
                "say Ici Alfred. La livraison est prévue jeudi.".into(),
                "voiced".into(),
                "end".into(),
            ]
        );
        let latency = *fake.latencies.lock().unwrap().last().unwrap();
        // Réunion relue (1,4 s) + agent (3,6 s) ; voix entendue 450 ms après « Dire ».
        assert_eq!(latency, Latency { text_ms: 5_000, voice_ms: Some(450) });
        drop(run);
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_works_at_every_stage_and_silences_the_voice() {
        // Pendant la recherche.
        let fake = Arc::new(Fake::new());
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
        run.stop.send(true).unwrap();
        assert_eq!(task.await.unwrap(), End::Cancelled);
        assert!(fake.events().is_empty(), "l’agent n’est jamais appelé : {:?}", fake.events());

        // Pendant que l’agent réfléchit.
        let fake = Arc::new(Fake::new());
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        tokio::time::sleep(Duration::from_millis(2_000)).await;
        run.stop.send(true).unwrap();
        assert_eq!(task.await.unwrap(), End::Cancelled);

        // Sur la carte : « Annuler ».
        let fake = Arc::new(Fake::new());
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        wait_stage(&fake, Stage::Ready).await;
        run.decisions.send(Decision::Cancel).unwrap();
        assert_eq!(task.await.unwrap(), End::Cancelled);
        assert!(!fake.events().iter().any(|event| event.starts_with("say")));

        // Pendant la voix : Échap la coupe, la sortie en plus et le masque se ferment.
        let fake = Arc::new(Fake::new());
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        wait_stage(&fake, Stage::Ready).await;
        run.decisions.send(Decision::Say).unwrap();
        wait_stage(&fake, Stage::Speaking).await;
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert!(fake.speaking.load(Ordering::SeqCst));
        run.stop.send(true).unwrap();
        assert_eq!(task.await.unwrap(), End::Cancelled);
        assert_eq!(fake.silenced.load(Ordering::SeqCst), 1, "la voix se tait");
        assert!(!fake.speaking.load(Ordering::SeqCst));
        assert_eq!(fake.events().last().map(String::as_str), Some("end"), "{:?}", fake.events());

        // Pendant la voix : « Annuler » aussi.
        let fake = Arc::new(Fake::new());
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        wait_stage(&fake, Stage::Ready).await;
        run.decisions.send(Decision::Say).unwrap();
        wait_stage(&fake, Stage::Speaking).await;
        run.decisions.send(Decision::Cancel).unwrap();
        assert_eq!(task.await.unwrap(), End::Cancelled);
        assert_eq!(fake.silenced.load(Ordering::SeqCst), 1);
        drop(run);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_agent_ends_with_a_message_after_its_delay() {
        let fake = Arc::new(Fake::new());
        *fake.reply.lock().unwrap() = None;
        let (run, decisions, stop) = channels();
        let started = Instant::now();
        let end = answer(fake.as_ref(), decisions, stop).await;
        assert_eq!(end, End::Failed("Alfred n’a pas répondu à temps.".into()));
        assert_eq!(started.elapsed(), Duration::from_millis(1_400) + AGENT_WAIT, "la pastille n’attend pas plus");
        assert_eq!(fake.last().stage, Some(Stage::Failed));
        drop(run);
    }

    #[tokio::test(start_paused = true)]
    async fn no_question_no_meeting_or_an_empty_transcript_is_said_in_the_pill() {
        let fake = Fake::new();
        *fake.reply.lock().unwrap() = Some(Ok(None));
        let (run, decisions, stop) = channels();
        let end = answer(&fake, decisions, stop).await;
        assert_eq!(end, End::Failed("Alfred n’a pas trouvé de question à laquelle répondre dans la réunion.".into()));
        assert_eq!(fake.last().conversation.as_deref(), Some("pastille-1"), "« Ouvrir » montre ce qu’Alfred a dit");
        drop(run);

        let fake = Fake::new();
        *fake.recent.lock().unwrap() = Some(Err(AppError::new("Aucune réunion n’est enregistrée dans Alfred.")));
        let (run, decisions, stop) = channels();
        assert_eq!(answer(&fake, decisions, stop).await, End::Failed("Aucune réunion n’est enregistrée dans Alfred.".into()));
        assert!(fake.events().is_empty(), "sans réunion, l’agent n’est pas appelé");
        drop(run);

        let fake = Fake::new();
        *fake.recent.lock().unwrap() = Some(Ok(recent("  ")));
        let (run, decisions, stop) = channels();
        let end = answer(&fake, decisions, stop).await;
        assert_eq!(end, End::Failed("Je n’ai rien entendu dans la réunion ces 90 dernières secondes.".into()));
        assert!(fake.events().is_empty());
        drop(run);
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_meeting_mic_or_a_broken_voice_keeps_the_text_and_allows_a_retry() {
        let fake = Arc::new(Fake::new());
        fake.ready.lock().unwrap().push_back(Err(AppError::new("Aucun micro de réunion.")));
        fake.voice_fails.store(true, Ordering::SeqCst);
        let (run, decisions, stop) = channels();
        let task = {
            let fake = fake.clone();
            tokio::spawn(async move { answer(fake.as_ref(), decisions, stop).await })
        };
        wait_stage(&fake, Stage::Ready).await;
        // 1. Micro de réunion absent : refusé, la carte reste avec la raison.
        run.decisions.send(Decision::Say).unwrap();
        for _ in 0..100 {
            if fake.last().message.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let card = fake.last();
        assert_eq!(card.stage, Some(Stage::Ready));
        assert_eq!(card.message.as_deref(), Some("Aucun micro de réunion."));
        assert_eq!(card.answer.as_deref(), Some("Ici Alfred. La livraison est prévue jeudi."), "le texte reste lisible");
        assert!(!fake.events().iter().any(|event| event.starts_with("begin")), "rien ne part sans micro de réunion");
        // 2. La voix tombe en panne : la carte revient, le masque se ferme.
        run.decisions.send(Decision::Say).unwrap();
        wait_stage(&fake, Stage::Speaking).await;
        wait_stage(&fake, Stage::Ready).await;
        assert_eq!(fake.last().message.as_deref(), Some("La voix d’Alfred ne répond pas."));
        assert_eq!(fake.events().last().map(String::as_str), Some("end"));
        // 3. Nouvel essai : c’est dit.
        run.decisions.send(Decision::Say).unwrap();
        assert_eq!(task.await.unwrap(), End::Said);
        drop(run);
    }

    #[tokio::test(start_paused = true)]
    async fn a_card_left_alone_closes_after_three_minutes() {
        let fake = Fake::new();
        let (run, decisions, stop) = channels();
        let started = Instant::now();
        assert_eq!(answer(&fake, decisions, stop).await, End::Expired);
        assert_eq!(started.elapsed(), Duration::from_millis(5_000) + READY_WAIT);
        drop(run);
    }

    #[test]
    fn the_reply_is_short_spoken_and_announced_by_alfred() {
        let reply = check("  Quand livre-t-on ? ", "La livraison est prévue jeudi.").unwrap();
        assert_eq!(reply.question, "Quand livre-t-on ?");
        assert_eq!(reply.answer, "Ici Alfred. La livraison est prévue jeudi.", "Alfred s’annonce");
        assert_eq!(check("Q ?", "Ici Alfred, la livraison est jeudi.").unwrap().answer, "Ici Alfred, la livraison est jeudi.");
        assert_eq!(spoken("This is Alfred. It ships Thursday.", "This is Alfred."), "This is Alfred. It ships Thursday.");
        let exact = "a".repeat(MAX_ANSWER);
        assert!(check("Q ?", &exact).is_ok());
        let error = check("Q ?", &format!("{exact}b")).unwrap_err().message;
        assert!(error.contains("trop longue") && error.contains("280 au plus"), "{error}");
        assert!(check(&"q".repeat(MAX_QUESTION + 1), "Oui.").unwrap_err().message.contains("Question trop longue"));
        assert!(check("Q ?", "Un. Deux. Trois. Quatre.").unwrap_err().message.contains("trois phrases"));
        assert!(check("Q ?", "Un. Deux. Trois.").is_ok());
        for bad in ["Voir https://exemple.fr.", "Le fichier ~/notes.md le dit.", "**Jeudi**.", "- jeudi", "Ligne\nautre"] {
            assert!(check("Q ?", bad).is_err(), "{bad}");
        }
        assert!(check("", "Oui.").is_err() && check("Q ?", " ").is_err());
        let bound = spoken(&exact, "Hier ist Alfred.");
        assert!(bound.chars().count() <= 300, "annonce comprise, la carte tient en 300 caractères");
    }

    #[test]
    fn the_reply_is_kept_per_conversation_once() {
        replies().insert("c1".into(), (reply(), 1_000));
        assert_eq!(take("c1", 2_000), None, "une réponse d’un tour plus ancien ne compte pas");
        replies().insert("c1".into(), (reply(), 3_000));
        assert_eq!(take("c1", 2_000), Some(reply()));
        assert_eq!(take("c1", 2_000), None, "prise une seule fois");
    }

    #[test]
    fn the_context_carries_the_transcript_and_the_speaking_rule() {
        let value = context(&recent("[00:10] ? : Alfred, le budget ?"));
        assert_eq!(value["title"], CONTEXT_TITLE);
        let text = value["text"].as_str().unwrap();
        assert!(text.contains("« Point hebdo »") && text.contains("[00:10] ? : Alfred, le budget ?"));
        assert!(text.contains("jamais à la place de l’utilisateur"));
        assert_eq!(tool()["name"], "meeting_reply");
        assert_eq!(tool()["group"], "pastille");
    }
}
