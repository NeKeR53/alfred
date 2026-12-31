//! Capacités d’Alfred offertes aux agents (AP-14, `docs/agents-et-pastille.md`) : ce que le SDK donne aux modules
//! (réunions, documents, recherche, notifications, tâches de fond…), un agent s’en sert sans module.
//!
//! - **Une seule source** : le catalogue des fonctionnalités (`features.json`, lu aussi par `module_features.rs` et le
//!   front). Pour chaque capacité, `agent.tools` nomme les outils et commandes `alfred …` qui la portent, ou
//!   `agentExcluded` dit pourquoi elle ne sert pas aux agents. `tests/agentCapabilities.test.ts` le contrôle.
//! - **Aucun double** : chaque outil appelle la commande du cœur que le SDK appelle déjà (`meetings.record.start`,
//!   `documents::extract_text`, `module_search::query`, `frame.jobs.start`…). Seule la désignation change : un chemin
//!   au lieu d’un fichier du module, toutes les tables de l’espace au lieu de celles d’un module.
//! - **Aucune clôture** (AP-101) : toutes les capacités sont à tous les agents. Seule `meeting_start` se refuse, quand la
//!   case « Accès au micro » de la fiche est décochée : elle allume le micro.
//! - **Accords** : une fonction qui écrit, lancée en tâche de fond, suit la règle de Code Mode (carte en « Accord à chaque action » seulement) ; l’écoute du micro
//!   et du son du système suit la case « Accès au micro » de la fiche (AP-95) : cochée, sans carte ; décochée, refusée. En
//!   « Accord à chaque action », un autre agent qu’Alfred montre une carte, doublée dans la pastille.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;

use crate::agents::adapters::conversation_files as files;
use crate::agents::agent_roster::ALFRED;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

type Shared = Arc<AppState>;

/// Groupe des outils dans l’aide courte de la CLI : une seule ligne.
const GROUP: &str = "capacites";
/// Outils écrits ici : tous cités par le catalogue (test).
pub const TOOL_NAMES: [&str; 23] = [
    "meeting_start",
    "meeting_stop",
    "meetings",
    "meeting_read",
    "meeting_show",
    "meeting_voices",
    "meeting_name",
    "meeting_join",
    "meeting_undo",
    "meeting_play",
    "meeting_people",
    "meeting_summary",
    "voice_rename",
    "voice_forget",
    "transcribe_audio",
    "read_document",
    "document_pages",
    "search",
    "semantic_search",
    "notify",
    "job_start",
    "jobs",
    "job_cancel",
];
/// Texte d’une transcription ou d’un document rendu en une fois ; la suite par `offset`.
const PART: usize = 30_000;
/// Un document plus gros n’est pas lu : il viendrait par morceaux sans fin.
const MAX_DOCUMENT: u64 = 100 * 1024 * 1024;
/// Attente de la coquille pour une notification.
const NOTIFY_WAIT: Duration = Duration::from_secs(10);

/// Refus de l’écoute quand la case « Accès au micro » est décochée : le seul refus d’Alfred à un agent (AP-101).
fn microphone_off(state: &AppState, conversation: &str) -> Option<AppError> {
    let agent = crate::agents::agent_roster::agent_of(state, conversation);
    (!crate::agents::agent_roster::microphone(state, &agent)).then(|| {
        AppError::new(
            "L’écoute du micro (« meeting_start ») est coupée pour cet agent : la case « Accès au micro » de sa fiche est décochée. L’utilisateur la coche dans Réglages › Agents. Dis-le-lui, ou confie la demande à Alfred.",
        )
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Outils
// ---------------------------------------------------------------------------------------------------------------

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": GROUP,
            "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false } })
}

/// Définitions des outils, pour la CLI `alfred` (aide et lecture des options).
pub fn tools() -> Vec<Value> {
    let mut list = own_tools();
    // Avec les autres outils de réunion.
    let after = list.iter().rposition(|tool| tool["name"].as_str().is_some_and(|name| name.starts_with("meeting"))).map_or(0, |at| at + 1);
    list.splice(after..after, meeting_tools::tools());
    list
}

fn own_tools() -> Vec<Value> {
    vec![
        tool(
            "meeting_start",
            "Lance l’écoute d’une réunion : Alfred enregistre le micro et le son du système, et transcrit en direct, comme la page Réunions. Seulement si l’utilisateur le demande. Sans carte, sauf pour un autre agent qu’Alfred en « Accord à chaque action » (carte, une fois par conversation). Rend la main en 5 s : l’écoute démarre alors seule, dès l’accord s’il en faut un. La pastille montre « J’écoute la réunion » tant que l’écoute tourne : dis-le en une phrase et termine ton tour, sans surveiller la transcription. Lire en cours : `meeting_read` ; arrêter : `meeting_stop`. Guide : `alfred guide capacites`.",
            json!({
                "title": { "type": "string", "description": "Titre de la réunion ; omis, « Réunion » et la date." },
                "people": { "type": "array", "items": { "type": "string" }, "description": "Voix connues des personnes présentes (identifiants des voix nommées) : seules elles sont reconnues." },
            }),
            &[],
        ),
        tool("meeting_stop", "Arrête l’écoute de la réunion en cours. La transcription se termine, puis la séparation des voix.", json!({}), &[]),
        tool(
            "meetings",
            "Réunions enregistrées ou importées, de la plus récente à la plus ancienne : identifiant, titre, état, date, durée. Avec `text` : les passages qui le contiennent.",
            json!({
                "text": { "type": "string", "description": "Mots cherchés dans les titres, les transcriptions et les comptes rendus." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "description": "20 par défaut." },
            }),
            &[],
        ),
        tool(
            "meeting_read",
            "Lit une réunion : état, compte rendu s’il y en a un, et transcription avec le nom des voix. Sans `id` : celle qui s’enregistre, sinon la plus récente. Pendant l’écoute, elle rend ce qui est déjà transcrit : lis une fois, à la demande de l’utilisateur, jamais en boucle. Long texte : par morceaux de 30 000 caractères (`offset`, `next`).",
            json!({
                "id": { "type": "string", "description": "Identifiant de la réunion (`meetings`)." },
                "offset": { "type": "integer", "minimum": 0, "description": "Caractère de départ dans la transcription." },
            }),
            &[],
        ),
        tool(
            "transcribe_audio",
            "Transcrit un fichier audio ou vidéo (mp3, m4a, wav, mp4…) de l’ordinateur : il devient une réunion importée, transcrite en arrière-plan avec la séparation des voix. Lire le résultat : `meeting_read <id>`. Pour un vocal ou un mémo, `textOnly: true` rend le texte tout de suite, sans créer de réunion.",
            json!({
                "path": { "type": "string", "description": "Chemin absolu du fichier." },
                "title": { "type": "string", "description": "Titre ; omis, le nom du fichier." },
                "textOnly": { "type": "boolean", "description": "Rend seulement `{ text, durationMs }`, avec le modèle de cet ordinateur : ni réunion, ni séparation des voix." },
            }),
            &["path"],
        ),
        tool(
            "read_document",
            "Lit le texte d’un fichier de l’ordinateur : PDF (pages scannées lues par l’OCR local), Word (.docx), PowerPoint (.pptx), classeur (xlsx, xls, ods), image (OCR, puis description si elle n’a presque pas de texte) ou texte. Pages séparées par un saut de page. `ocr: true` relit tout par l’OCR (PDF ou image), avec chaque ligne et sa certitude pour une image.",
            json!({
                "path": { "type": "string", "description": "Chemin absolu du fichier." },
                "ocr": { "type": "boolean", "description": "Tout lire par l’OCR, même les pages qui ont du texte." },
                "offset": { "type": "integer", "minimum": 0, "description": "Caractère de départ, pour la suite d’un long texte." },
            }),
            &["path"],
        ),
        tool(
            "document_pages",
            "Rend les pages d’un PDF ou d’une présentation (pptx, pptm, ppt, odp, key) en images, pour les regarder ou en montrer quelques-unes (`ask_user`, une page par élément, `show.image`). Pour montrer le document entier, son chemin suffit : `alfred ask_user \"Revue\" --show revue.pptx`. 50 pages au plus par appel (`from` pour la suite). Une présentation passe par son PDF voisin du même nom, LibreOffice ou PowerPoint ; sans eux, un pptx rend le texte de chaque diapositive.",
            json!({
                "path": { "type": "string", "description": "Chemin absolu du fichier." },
                "from": { "type": "integer", "minimum": 1, "description": "Première page rendue ; 1 par défaut." },
            }),
            &["path"],
        ),
        tool(
            "search",
            "Recherche plein texte dans les index des modules de l’espace (mots sans accents, début de mot), du plus pertinent au moins pertinent : module, index, clé de la ligne, extrait. Sans `module` : tous les modules. La ligne se lit ensuite par `db_query` ou `alfred run`.",
            json!({
                "text": { "type": "string", "description": "Mots cherchés." },
                "module": { "type": "string", "description": "Un seul module." },
                "index": { "type": "string", "description": "Un seul index du module (`search` de son module.json)." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "10 par défaut." },
            }),
            &["text"],
        ),
        tool(
            "semantic_search",
            "Recherche par le sens dans les index sémantiques des modules (`semantic` de module.json) : les lignes les plus proches d’une question, même sans les mêmes mots. Sans `module` : tous les modules. Modèle à installer dans Réglages › Modèles › Voir, entendre, chercher, sinon l’erreur le dit.",
            json!({
                "text": { "type": "string", "description": "Question ou idée cherchée." },
                "module": { "type": "string", "description": "Un seul module." },
                "index": { "type": "string", "description": "Un seul index du module." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "10 par défaut." },
            }),
            &["text"],
        ),
        tool(
            "notify",
            &format!("Prévient l’utilisateur d’un fait (une tâche finie, une alerte) par une carte courte, et par le système quand Alfred est caché. {} Une annonce qui a un contenu à lire le joint dans `show` : « Ouvrir » le montre en grand. Sans voix, sauf avec `say`. Une question passe par `ask_user`. Dans un script : `await api.alfred.notify({{ title, body, show }})`.", crate::agents::api::WHICH),
            json!({
                "title": { "type": "string", "description": "Titre court (120 caractères au plus)." },
                "body": { "type": "string", "description": "Détail en une ou deux phrases. Trop long pour une carte, il se lit en grand par « Ouvrir »." },
                "show": { "oneOf": [{ "type": "string" }, { "type": "object" }, { "type": "array" }], "description": "Le contenu que « Ouvrir » montre en grand, comme `show` de `ask_user` : le texte entier en Markdown, le chemin d’un fichier `.md` ou d’une image, ou `{ label, caption, fields, body, image }` ; une liste en montre plusieurs." },
                "openNow": { "type": "boolean", "description": "Il vient de demander à voir `show` : il s’ouvre en grand tout de suite (`opened` le dit). Sans demande de sa part, l’annonce seule." },
                "say": { "type": "string", "maxLength": crate::voice::api::spoken::MAX_SPOKEN, "description": "Seulement si l’utilisateur a demandé à l’entendre à voix haute : la phrase qu’Alfred dit, sans lien ni liste. Omise : Alfred montre sans parler." },
                "voice": { "type": "string", "description": "Avec `say` ou `show` : nom d’une voix de la bibliothèque, pour cette fois seulement." },
                "tone": { "enum": ["info", "success", "warning", "error"], "description": "`info` par défaut." },
                "failed": { "type": "boolean", "description": "Tu n’as pas pu faire ton travail ; `title` dit la cause. Dans un passage, il est noté en échec et montré comme une erreur, sans voix. Jamais pour une mauvaise nouvelle trouvée en travaillant." },
            }),
            &["title"],
        ),
        tool(
            "job_start",
            "Lance une fonction de l’espace en tâche de fond (`module/fonction`, une fonction faite pour les tâches de fond : elle rend `{ state, done }` à chaque étape). Une fonction qui écrit attend une carte en « Accord à chaque action » seulement, comme `alfred run`. Suivre : `jobs` ; arrêter : `job_cancel`.",
            json!({
                "function": { "type": "string", "description": "« module/fonction »." },
                "input": { "type": "object", "description": "Entrée de la fonction." },
                "title": { "type": "string", "description": "Titre montré dans Activité ; omis, la description de la fonction." },
            }),
            &["function"],
        ),
        tool(
            "jobs",
            "Tâches de fond de l’espace : état, avancement, résultat ou erreur. Avec `id` : une seule.",
            json!({
                "id": { "type": "string" },
                "status": { "enum": ["queued", "running", "done", "failed", "cancelled"] },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "description": "20 par défaut." },
            }),
            &[],
        ),
        tool("job_cancel", "Arrête une tâche de fond.", json!({ "id": { "type": "string" } }), &["id"]),
    ]
}

/// Appel d’un outil de capacité ; `None` si ce n’en est pas un.
pub async fn call(state: &Shared, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    if !TOOL_NAMES.contains(&name) {
        return None;
    }
    Some(match name {
        "meeting_start" => meeting_start(state, conversation, args).await,
        "meeting_stop" => core(state, "meetings.record.stop", json!({})).await.map(|meeting| {
            json!({ "meeting": brief(&meeting), "next": "La transcription se termine en arrière-plan : `alfred meeting_read` la lit." })
        }),
        "meetings" => meetings(state, args).await,
        "meeting_read" => meeting_read(state, args).await,
        "transcribe_audio" => transcribe_audio(state, args).await,
        "meeting_show" | "meeting_voices" | "meeting_name" | "meeting_join" | "meeting_undo" | "meeting_play" | "meeting_people" | "meeting_summary" | "voice_rename" | "voice_forget" => {
            meeting_tools::call(state, conversation, name, args).await
        }
        "read_document" => read_document(state, args).await,
        "document_pages" => document_pages(state, args).await,
        "search" => search(state, args, false).await,
        "semantic_search" => search(state, args, true).await,
        "notify" => notify(state, conversation, args).await,
        "job_start" => job_start(state, conversation, args).await,
        "jobs" => jobs(state, args).await,
        _ => core(state, "jobs.cancel", json!({ "id": arg::<String>(args, "id").unwrap_or_default() })).await,
    })
}

/// Une commande du cœur, celle que le SDK appelle déjà. Les tests remplacent l’enregistreur (micro et son du système).
async fn core(state: &Shared, command: &str, args: Value) -> AppResult<Value> {
    #[cfg(test)]
    if let Some(answer) = tests::fake_core(state, command, &args).await {
        return answer;
    }
    state.port::<dyn crate::kernel::contracts::app::Commands>().command(state, command, args).await
}

/// Ce qu’un agent lit d’une réunion, sans ses passages ni ses voix.
fn brief(meeting: &Value) -> Value {
    let mut shown = serde_json::Map::new();
    for key in ["id", "title", "status", "createdAt", "durationMs", "source", "progress", "notice", "error"] {
        if let Some(value) = meeting.get(key).filter(|value| !value.is_null()) {
            shown.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(shown)
}

// --- Réunions ----------------------------------------------------------------------------------------------------

/// Conversations où l’utilisateur a déjà accepté l’écoute : en mémoire, jamais au-delà de la vie d’Alfred.
fn listening_granted() -> &'static Mutex<BTreeSet<String>> {
    static GRANTED: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    GRANTED.get_or_init(Default::default)
}

/// Réponse à la demande d’écoute.
enum Consent {
    Given,
    Refused,
    /// Personne n’a répondu à la carte.
    Silent,
}

/// L’écoute du micro et du son du système. La case « Accès au micro » de la fiche vaut accord (AP-95) ; sans elle,
/// `meeting_start` a déjà refusé. Une tâche déléguée suit la case de son agent. « Accord à chaque action » : une carte la première
/// fois dans la conversation, sauf pour Alfred, à qui l’utilisateur le demande.
async fn consent_to_listen(state: &AppState, conversation: &str, progress: &watch::Sender<Starting>) -> Consent {
    if listening_granted().lock().is_ok_and(|granted| granted.contains(conversation)) {
        return Consent::Given;
    }
    let alfred = crate::agents::agent_roster::agent_of(state, conversation) == ALFRED;
    #[cfg(test)]
    tests::step(conversation, "agent lu");
    if alfred || !crate::agents::consents::strict(state, conversation) {
        let reason = if alfred { "Écoute : lancée par Alfred dans la conversation, sans carte d’accord" } else { "Écoute : case « Accès au micro » de la fiche de l’agent" };
        crate::agents::consents::record(state, conversation, "meeting_start", reason);
        #[cfg(test)]
        tests::step(conversation, "journal écrit");
        return Consent::Given;
    }
    let title = crate::kernel::i18n::tr("Je lance l’écoute de la réunion ?");
    let detail = crate::kernel::i18n::tr("Alfred enregistre le micro et le son de l’ordinateur, et transcrit la réunion. La pastille le montre tant que l’écoute tourne.");
    let _ = progress.send(Starting::Asking);
    match crate::agents::consents::ask_beyond_turn(state, conversation, &title, &detail, Some(PILL_AFTER)).await.as_deref() {
        Some("once") => {
            crate::agents::consents::record(state, conversation, "meeting_start", "Écoute : accord de l’utilisateur pour cette conversation");
            if let Ok(mut granted) = listening_granted().lock() {
                granted.insert(conversation.to_string());
            }
            Consent::Given
        }
        Some(_) => Consent::Refused,
        None => Consent::Silent,
    }
}

/// `meeting_start` rend la main au plus tard après ce délai. Codex tue (ou laisse derrière lui) une commande de plus
/// de 10 s, lancement du shell et de la CLI compris ; l’accord, lui, peut prendre 90 s.
const START_WAIT: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(5) };
/// La carte d’accord va dans la pastille avant que la commande rende la main : la fin du tour retire celle de la
/// conversation.
const PILL_AFTER: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(4) };

/// Où en est un démarrage de l’écoute.
#[derive(Clone)]
enum Starting {
    /// Rien n’est encore demandé ni ouvert. Un poste chargé peut y rester plus longtemps que la commande.
    Preparing,
    /// La carte d’accord est demandée.
    Asking,
    Opening,
    Done(AppResult<Value>),
}

/// Démarrages en cours, par conversation : une commande relancée rejoint le sien, sans seconde carte.
fn starts() -> std::sync::MutexGuard<'static, HashMap<String, watch::Receiver<Starting>>> {
    static STARTS: OnceLock<Mutex<HashMap<String, watch::Receiver<Starting>>>> = OnceLock::new();
    STARTS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// L’accord, puis l’enregistreur, sur une tâche à part : la fin de la commande ou du tour ne les coupe pas. Une panne se
/// dit toujours dans la pastille : l’agent peut l’avoir reçue et ne pas la dire. Celle que plus aucune commande n’attend
/// va aussi au journal.
/// Type de retour écrit : `core` peut rappeler cet outil, et le compilateur ne sait pas déduire `Send` d’une boucle.
fn start_listening(state: Shared, conversation: String, fields: Value, progress: watch::Sender<Starting>) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(listen(state, conversation, fields, progress))
}

async fn listen(state: Shared, conversation: String, fields: Value, progress: watch::Sender<Starting>) {
    #[cfg(test)]
    {
        tests::step(&conversation, "tâche partie");
        tests::slow_start(&conversation).await;
    }
    let consent = consent_to_listen(&state, &conversation, &progress).await;
    let refused = matches!(consent, Consent::Refused);
    let outcome = match consent {
        Consent::Given => {
            let _ = progress.send(Starting::Opening);
            core(&state, "meetings.record.start", fields).await.inspect(|started| {
                // « Ouvrir » de l’activité « J’écoute la réunion » (créée par l’enregistreur) mène à cette conversation.
                if let Some(id) = started["id"].as_str() {
                    state.port::<dyn crate::kernel::contracts::user::Activity>().meeting(&state, id, crate::kernel::contracts::user::MeetingSign::Conversation(&conversation));
                }
            })
        }
        Consent::Refused => Err(AppError::new("L’utilisateur a refusé l’écoute : rien n’est enregistré.")),
        Consent::Silent => Err(AppError::new("Pas de réponse à la demande d’écoute : rien n’est enregistré. Le dire à l’utilisateur.")),
    };
    let unheard = {
        let mut starts = starts();
        starts.remove(&conversation);
        // La liste vient de lâcher son exemplaire : ceux qui restent sont des commandes qui attendent.
        let unheard = progress.receiver_count() == 0;
        progress.send_replace(Starting::Done(outcome.clone()));
        unheard
    };
    let Err(error) = outcome else { return };
    if unheard && !refused {
        state.port::<dyn crate::functions::api::Functions>().record(&state, crate::functions::api::Line { kind: "agent", subject: "meeting_start", ok: false, duration_ms: None, summary: &error.message, detail: error.detail.as_ref() });
    }
    // Déjà une écoute, ou un non de l’utilisateur : rien n’est en panne.
    if refused || error.detail.as_ref().is_some_and(|detail| detail.get("id").is_some()) {
        return;
    }
    log::warn!("Écoute non démarrée : {}", error.message);
    state.port::<dyn crate::kernel::contracts::user::Attention>().listening_refused(&state, &conversation, &crate::kernel::i18n::translate(&error.message));
}

async fn meeting_start(state: &Shared, conversation: &str, args: &Value) -> AppResult<Value> {
    if let Some(refused) = microphone_off(state, conversation) {
        return Err(refused);
    }
    #[cfg(test)]
    tests::step(conversation, "micro permis");
    let mut fields = serde_json::Map::new();
    if let Some(title) = opt_arg::<String>(args, "title")? {
        fields.insert("title".into(), json!(title));
    }
    if let Some(people) = opt_arg::<Vec<String>>(args, "people")? {
        fields.insert("people".into(), json!(people));
    }
    let mut following = {
        let mut starts = starts();
        match starts.get(conversation) {
            Some(running) => running.clone(),
            None => {
                let (progress, following) = watch::channel(Starting::Preparing);
                starts.insert(conversation.to_string(), following.clone());
                crate::kernel::blocking::spawn(start_listening(state.clone(), conversation.to_string(), Value::Object(fields), progress));
                following
            }
        }
    };
    let _ = tokio::time::timeout(START_WAIT, following.wait_for(|now| matches!(now, Starting::Done(_)))).await;
    // Sous le verrou : soit la fin est là, soit la tâche verra que plus personne n’attend et préviendra l’utilisateur.
    let now = {
        let _starts = starts();
        let now = following.borrow().clone();
        drop(following);
        now
    };
    let started = match now {
        Starting::Done(outcome) => outcome?,
        Starting::Preparing => {
            return Ok(json!({
                "status": "starting",
                "next": "L’écoute se prépare : elle ne tourne pas encore. La pastille montrera « J’écoute la réunion », la panne, ou une demande d’accord s’il en faut une. Dis seulement que tu prépares l’écoute, jamais que tu écoutes, et termine ton tour ; ne relance pas la commande.",
            }))
        }
        Starting::Asking => {
            return Ok(json!({
                "status": "waiting_for_consent",
                "next": "La demande d’accord est affichée dans la pastille. L’écoute démarre toute seule dès que l’utilisateur accepte (90 s au plus). Dis-le-lui en une phrase et termine ton tour ; ne relance pas la commande.",
            }))
        }
        Starting::Opening => {
            return Ok(json!({
                "status": "starting",
                "next": "Le micro s’ouvre : l’écoute ne tourne pas encore. La pastille montrera « J’écoute la réunion », ou la panne. Dis seulement que tu ouvres le micro, jamais que tu écoutes, et termine ton tour ; ne relance pas la commande.",
            }))
        }
    };
    let next = "L’écoute tourne ; la pastille le montre. Dis-le à l’utilisateur en une phrase et termine ton tour : la transcription s’écrit sans toi. Ne la lis pas en boucle ; `alfred meeting_read` la lit quand l’utilisateur te pose une question sur la réunion, `alfred meeting_stop` arrête à sa demande.";
    Ok(json!({
        "meeting": brief(&started),
        "next": match started["notice"].as_str() {
            Some(_) => format!("{next} Dis à l’utilisateur ce que signale `notice`, avec le geste à faire."),
            None => next.to_string(),
        },
    }))
}

async fn meetings(state: &Shared, args: &Value) -> AppResult<Value> {
    let limit = opt_arg::<usize>(args, "limit")?.unwrap_or(20).clamp(1, 100);
    match opt_arg::<String>(args, "text")?.filter(|text| !text.trim().is_empty()) {
        Some(text) => core(state, "meetings.search", json!({ "text": text, "limit": limit })).await,
        None => {
            let listed = core(state, "meetings.list", json!({})).await?;
            let rows: Vec<Value> = listed.as_array().map(|rows| rows.iter().take(limit).map(brief).collect()).unwrap_or_default();
            let recording = core(state, "meetings.recording", json!({})).await?;
            Ok(json!({ "meetings": rows, "recording": recording }))
        }
    }
}

/// Morceau d’un long texte à partir du caractère `offset`, coupé sur un caractère entier.
fn part(text: &str, offset: usize) -> (String, Option<usize>) {
    let total = text.chars().count();
    let shown: String = text.chars().skip(offset).take(PART).collect();
    let next = (offset + PART < total).then_some(offset + PART);
    (shown, next)
}

async fn meeting_read(state: &Shared, args: &Value) -> AppResult<Value> {
    let recording = core(state, "meetings.recording", json!({})).await?;
    let id = meeting_tools::wanted(state, args).await?;
    let meeting = core(state, "meetings.get", json!({ "id": id })).await?;
    let transcript = core(state, "meetings.transcript", json!({ "id": id })).await?;
    let offset = opt_arg::<usize>(args, "offset")?.unwrap_or(0);
    let (text, next) = part(transcript["text"].as_str().unwrap_or_default(), offset);
    let mut read = brief(&meeting);
    read["recording"] = json!(recording.as_str() == Some(id.as_str()));
    if !meeting["summary"].is_null() {
        read["summary"] = meeting["summary"].clone();
    }
    read["transcript"] = json!(text);
    if let Some(next) = next {
        read["next"] = json!(format!("Suite : `alfred meeting_read {id} --offset {next}`."));
    } else if read["recording"] == json!(true) {
        read["next"] = json!("La réunion continue. Réponds à l’utilisateur avec ce qui est déjà transcrit et termine ton tour ; n’attends pas la suite et ne relis pas en boucle.");
    }
    Ok(read)
}

async fn transcribe_audio(state: &Shared, args: &Value) -> AppResult<Value> {
    let path: String = arg(args, "path")?;
    if opt_arg::<bool>(args, "textOnly")?.unwrap_or(false) {
        return core(state, "voice.transcribe", json!({ "path": path })).await;
    }
    let mut fields = json!({ "path": path });
    if let Some(title) = opt_arg::<String>(args, "title")? {
        fields["title"] = json!(title);
    }
    let imported = core(state, "meetings.import", fields).await?;
    Ok(json!({
        "meeting": brief(&imported),
        "next": "La transcription avance en arrière-plan : `alfred meeting_read <id>` la lit, `alfred meetings` montre son état.",
    }))
}

// --- Documents ---------------------------------------------------------------------------------------------------

/// Le fichier, sous la forme qu’attend la lecture des documents des modules.
fn document_file(path: &Path) -> AppResult<(String, &'static str, String, Vec<u8>)> {
    use sha2::{Digest, Sha256};
    let found = files::found(path).map_err(|error| AppError::new(format!("Fichier introuvable ({}) : {error}", path.display())))?;
    if !found.file {
        return Err(AppError::new(format!("« {} » n’est pas un fichier.", path.display())));
    }
    if found.size > MAX_DOCUMENT {
        return Err(AppError::new("Fichier trop gros pour être lu d’un coup (100 Mo au plus)."));
    }
    let bytes = files::contents(path)?;
    let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    let sha256 = crate::kernel::hex::encode(&Sha256::digest(&bytes));
    let mime = crate::functions::api::mime_for(&name);
    Ok((name, mime, sha256, bytes))
}

async fn read_document(state: &Shared, args: &Value) -> AppResult<Value> {
    let path: String = arg(args, "path")?;
    let ocr_only = opt_arg::<bool>(args, "ocr")?.unwrap_or(false);
    let offset = opt_arg::<usize>(args, "offset")?.unwrap_or(0);
    let worker = state.clone();
    // Un gros PDF, l’OCR ou la description d’une image prennent des secondes : hors des fils d’exécution.
    let mut read = tokio::task::spawn_blocking(move || -> AppResult<Value> {
        let path = Path::new(&path);
        if !path.is_absolute() {
            return Err(AppError::new("Donne le chemin absolu du fichier."));
        }
        let (name, mime, sha256, bytes) = document_file(path)?;
        let source = crate::documents::api::Source { name: &name, mime, sha256: &sha256, bytes: &bytes };
        worker.port::<dyn crate::documents::api::Reading>().read(&worker, &source, ocr_only)
    })
    .await
    .unwrap_or_else(|_| Err(AppError::new("Le document n’a pas pu être lu.")))?;
    let (text, next) = part(read["text"].as_str().unwrap_or_default(), offset);
    read["text"] = json!(text);
    if let Some(next) = next {
        read["next"] = json!(format!("Suite : `--offset {next}`."));
    }
    Ok(read)
}

/// Pages en images (`document_pages::pages`) : rendu et conversion prennent des secondes, hors des fils d’exécution.
async fn document_pages(state: &Shared, args: &Value) -> AppResult<Value> {
    let path: String = arg(args, "path")?;
    let from = opt_arg::<usize>(args, "from")?.unwrap_or(1).max(1) - 1;
    let shown = state.port::<dyn crate::documents::api::Showing>();
    let mut found = tokio::task::spawn_blocking(move || shown.pages(Path::new(&path), from, &Default::default()))
        .await
        .unwrap_or_else(|_| Err(AppError::new("Les pages n’ont pas pu être rendues.")))?;
    let images = found["pages"].as_array().is_some_and(|pages| pages.iter().all(|page| page.get("image").is_some()));
    found["show"] = json!(if images {
        "À montrer par `ask_user` : un élément par page, sans action, `show.image` = `image`, `show.label` = « Page n » ou le titre de la diapositive."
    } else {
        "À montrer par `ask_user` : un élément par diapositive, sans action, `show.label` = « Diapositive n », `show.body` = `text`."
    });
    Ok(found)
}

// --- Recherche ---------------------------------------------------------------------------------------------------

async fn search(state: &Shared, args: &Value, semantic: bool) -> AppResult<Value> {
    let text: String = arg(args, "text")?;
    let module: Option<String> = opt_arg(args, "module")?;
    let index: Option<String> = opt_arg(args, "index")?;
    let limit = opt_arg::<usize>(args, "limit")?.unwrap_or(10).clamp(1, 50);
    let worker = state.clone();
    tokio::task::spawn_blocking(move || search_blocking(&worker, &text, module.as_deref(), index.as_deref(), limit, semantic))
        .await
        .unwrap_or_else(|_| Err(AppError::new("La recherche a échoué.")))
}

/// Les index visés (`module`, `index`), cherchés un à un avec la même requête que le SDK, puis fondus par score.
fn search_blocking(state: &AppState, text: &str, module: Option<&str>, index: Option<&str>, limit: usize, semantic: bool) -> AppResult<Value> {
    let space = state.space()?;
    let modules = match module {
        Some(module) => vec![module.to_string()],
        None => space.module_ids(),
    };
    let embeddings = state.port::<dyn crate::functions::api::Embeddings>();
    let data = state.port::<dyn crate::functions::api::ModuleData>();
    let skipped = if semantic { embeddings.excluded(state)? } else { Default::default() };
    let embedder = if semantic { Some(embeddings.embedder(state)?.ok_or_else(|| embeddings.missing_model())?) } else { None };
    let mut results: Vec<Value> = Vec::new();
    let mut problems: Vec<Value> = Vec::new();
    let mut searched = 0;
    for id in modules {
        let Ok(manifest) = space.module(&id) else {
            if module.is_some() {
                return Err(AppError::new(format!("Le module « {id} » n’existe pas.")));
            }
            continue;
        };
        if skipped.contains(&id) {
            continue;
        }
        let indexes = if semantic { &manifest.semantic } else { &manifest.search };
        for declared in indexes.iter().filter(|declared| index.is_none_or(|wanted| wanted == declared.id)) {
            searched += 1;
            let found = match &embedder {
                Some(model) => data.search_by_meaning(&space, &id, &declared.id, text, limit, model.as_ref()),
                None => data.search(&space, &id, &declared.id, text, limit),
            };
            match found {
                Ok(found) => {
                    for mut row in found["results"].as_array().cloned().unwrap_or_default() {
                        row["module"] = json!(id);
                        row["index"] = json!(declared.id);
                        row.as_object_mut().map(|object| object.remove("parts"));
                        results.push(row);
                    }
                }
                // Un index en panne se dit, sans cacher les résultats des autres.
                Err(error) => problems.push(json!({ "module": id, "index": declared.id, "error": error.message })),
            }
        }
    }
    if searched == 0 {
        return Err(AppError::new(if semantic {
            "Aucun index sémantique ne correspond : un module le déclare dans son module.json (`semantic`)."
        } else {
            "Aucun index de recherche ne correspond : un module le déclare dans son module.json (`search`)."
        }));
    }
    results.sort_by(|a, b| b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));
    results.truncate(limit);
    let mut answer = json!({ "results": results });
    if !problems.is_empty() {
        answer["problems"] = json!(problems);
    }
    Ok(answer)
}

// --- Notifications -----------------------------------------------------------------------------------------------

/// Une ligne de carte.
const MAX_NOTIFY_TITLE: usize = 120;

async fn notify(state: &Shared, conversation: &str, args: &Value) -> AppResult<Value> {
    let title: String = arg(args, "title")?;
    if title.trim().is_empty() {
        return Err(AppError::new("`title` est vide : donne le titre de l’annonce."));
    }
    let failed = opt_arg::<bool>(args, "failed")?.unwrap_or(false);
    let tone = opt_arg::<String>(args, "tone")?.unwrap_or_else(|| if failed { "error" } else { "info" }.into());
    if !["info", "success", "warning", "error"].contains(&tone.as_str()) {
        return Err(AppError::new("Ton inconnu : info, success, warning ou error."));
    }
    let agent = crate::agents::agent_roster::agent_of(state, conversation);
    let source = crate::agents::agent_roster::find(state, &agent).ok().flatten().map(|found| found.definition.name).unwrap_or_else(|| "Alfred".into());
    let mut body = opt_arg::<String>(args, "body")?.filter(|body| !body.trim().is_empty());
    // Un titre trop long se raccourcit sur la carte ; il se lit entier avec le détail.
    let whole = title.trim().to_string();
    let title = if whole.chars().count() > MAX_NOTIFY_TITLE {
        body = Some(body.map_or_else(|| whole.clone(), |body| format!("{whole}\n\n{body}")));
        format!("{}…", whole.chars().take(MAX_NOTIFY_TITLE - 1).collect::<String>().trim_end())
    } else {
        whole
    };
    let shows = args.get("show").is_some_and(|show| !show.is_null());
    let passage = state.port::<dyn crate::kernel::contracts::user::Activity>().passage_of(state, conversation);
    let target = if passage.is_some() { format!("{}{agent}", crate::kernel::contracts::user::AGENT_TARGET) } else { conversation.to_string() };
    let voice = state.port::<dyn crate::voice::api::Voices>().wanted(state, &opt_arg::<String>(args, "voice")?.unwrap_or_default());
    let teller = crate::kernel::contracts::user::Teller { id: voice.id.as_deref(), name: voice.name.as_deref() };
    let show = if shows { Some(state.port::<dyn crate::kernel::contracts::user::Showing>().prepare(state, &target, &source, &title, args, Some(teller))?) } else { None };
    let say = opt_arg::<String>(args, "say")?.map(|say| crate::voice::api::spoken::check(&say)).transpose()?;
    // Un travail de fond ne parle pas à l’utilisateur : Alfred vient le montrer (AP-51), et le dit s’il l’a demandé (AP-134).
    if let Some(passage) = passage {
        // Le travail n’a pas pu se faire : le passage échoue avec cette cause, et l’alerte d’échec la montre (AP-63).
        if failed {
            let cause = body.as_deref().map(str::trim).map_or_else(|| title.trim().to_string(), |body| format!("{}\n\n{body}", title.trim()));
            state.port::<dyn crate::kernel::contracts::user::Activity>().declare_failure(conversation, cause);
            return Ok(crate::agents::api::failure_answer());
        }
        let content = state.port::<dyn crate::kernel::contracts::user::Attention>().tell(
            state,
            crate::kernel::contracts::user::News {
                agent: &agent,
                title: title.trim(),
                body: body.as_deref().map(str::trim),
                say: say.as_deref(),
                voice: voice.id.as_deref(),
                run: Some(&passage),
                failed: false,
                open: None,
                bell: true,
                show,
            },
        );
        let mut answer = crate::agents::api::told_answer(content.is_some());
        if let Some(hint) = voice.hint {
            answer["hint"] = json!(hint);
        }
        return Ok(answer);
    }
    // « Préviens-moi à voix haute » : la phrase se dit à la fin du tour.
    if let Some(say) = say.filter(|_| !failed) {
        state.port::<dyn crate::voice::api::Speech>().say_at_the_end(conversation, say, voice.id.as_deref());
    }
    // Un contenu : « Ouvrir » le montre en grand (AP-113).
    // La suite d’une question répondue (AP-182) : dite comme avant, sans ligne dans la cloche. Il vient de demander à le
    // voir : il s’ouvre seul (AP-171).
    let announced = state
        .port::<dyn crate::kernel::contracts::user::Attention>()
        .announce(state, crate::kernel::contracts::user::Announcement { conversation, name: &source, title: &title, body: body.as_deref(), show, failed, open_now: args["openNow"] == true })
        .await;
    let crate::kernel::contracts::user::Announced { content, told, settled: over, opened } = announced;
    // La coquille montre la notification (et l’envoie au système si Alfred est caché), comme `shell.notify`.
    let shown = state
        .ask_ui("agent:notify", json!({ "title": title.trim(), "body": body, "tone": tone, "source": source, "conversation": conversation, "content": content, "told": told, "settled": over }), NOTIFY_WAIT)
        .await?;
    // Une panne de la notification du système garde sa raison (`systemError`), jamais un simple « non reçue ».
    let mut result = json!({ "shown": true, "system": shown["system"].as_bool().unwrap_or(false) });
    if shows {
        result["opened"] = json!(opened);
    }
    if let Some(error) = shown["systemError"].as_str() {
        result["systemError"] = json!(error);
    }
    if content.is_some() {
        result["hint"] = json!("« Ouvrir » montre le contenu en grand. Il l’ouvre quand il veut : ne dis pas que c’est ouvert.");
    }
    if let Some(hint) = voice.hint {
        result["hint"] = json!(result["hint"].as_str().map_or_else(|| hint.clone(), |known| format!("{known} {hint}")));
    }
    Ok(result)
}

// --- Tâches de fond ----------------------------------------------------------------------------------------------

async fn job_start(state: &Shared, conversation: &str, args: &Value) -> AppResult<Value> {
    let reference: String = arg(args, "function")?;
    let Some((module, _)) = reference.split_once('/') else {
        return Err(AppError::new("Désigne la fonction par « module/fonction »."));
    };
    let function = state
        .space()?
        .snapshot()?
        .functions
        .into_iter()
        .find(|function| function.reference == reference)
        .ok_or_else(|| AppError::new(format!("La fonction « {reference} » n’existe pas : `alfred api` liste les fonctions.")))?;
    state.port::<dyn crate::ai::api::Secrecy>().guard_reference(state, conversation, &reference)?;
    let input = args.get("input").cloned().filter(|input| !input.is_null()).unwrap_or_else(|| json!({}));
    // Une fonction qui écrit suit la même règle que dans `alfred run` : une carte en « Accord à chaque action » seulement.
    if function.effect != Some(crate::space::api::Effect::Read) {
        state.port::<dyn crate::skills::api::CodeMode>().approve_write(state, conversation, &function.reference, &function.description, &input).await?;
    }
    let subject = crate::accounts::api::Subject {
        kind: "agent".into(),
        module: module.to_string(),
        reference: format!("agent/{conversation}"),
        ..Default::default()
    };
    let mut request = json!({ "subject": subject, "function": reference, "input": input });
    if let Some(title) = opt_arg::<String>(args, "title")? {
        request["title"] = json!(title);
    }
    let job = core(state, "frame.jobs.start", request).await?;
    Ok(json!({ "job": job, "next": "La tâche tourne en arrière-plan (Activité la montre) : `alfred jobs <id>` suit son avancement." }))
}

async fn jobs(state: &Shared, args: &Value) -> AppResult<Value> {
    if let Some(id) = opt_arg::<String>(args, "id")? {
        return core(state, "jobs.get", json!({ "id": id })).await;
    }
    let mut request = json!({ "limit": opt_arg::<usize>(args, "limit")?.unwrap_or(20).clamp(1, 100) });
    if let Some(status) = opt_arg::<String>(args, "status")? {
        request["status"] = json!(status);
    }
    core(state, "jobs.list", request).await
}

mod meeting_tools;
#[cfg(test)]
mod tests;
