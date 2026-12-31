//! Sessions d’agent pilotées depuis Rust. L’interface n’a que des commandes fermées :
//!
//! - `agents.start` (harnais, dossier, modèle, autonomie, consignes, reprise) ouvre une session et rend sa poignée ;
//! - `agents.send`, `agents.steer`, `agents.answer`, `agents.cancel`, `agents.stopTask`, `agents.close` agissent sur cette poignée ;
//! - les événements normalisés (`HarnessEvent`) arrivent par le `Channel` de la session.
//!
//! L’interface ne choisit ni le programme, ni ses arguments, ni son environnement ; elle n’écrit jamais sur l’entrée
//! d’un CLI et ne reçoit ni ligne du protocole, ni jeton, ni mot de passe, ni sortie d’erreur brute.

use super::api::SkillWatch;
pub use super::api::{Autonomy, Harness};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use super::event::HarnessEvent;
use super::{claude, codex, opencode, Output, Provider};
use super::adapters::{instruction_files, programs};
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

mod driver;
mod options;
mod own_cards;
mod sink;

pub(in crate::agents) use driver::Driver;
pub use options::{InputFile, Model, StartOptions};
use own_cards::{own_approvals, OWN_APPROVAL};
pub use own_cards::{answer_own, ask_in_conversation, expect_own};
#[cfg(test)]
pub use own_cards::{own_waits, TEST_WAITS};
#[cfg(test)]
use sink::{is_plan_call, is_plan_command, PlanCalls};
pub use sink::Sink;

pub const MAX_SESSIONS: usize = 32;
const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
/// Consignes et historique rejoué donnés par l’interface. Garde-fou sur ce que le modèle relit à chaque tour : aucun
/// harnais ne les reçoit par sa ligne de commande (fichier pour Claude Code, protocole pour Codex et OpenCode).
/// L’interface borne l’historique à cette taille (`MAX_INSTRUCTIONS_BYTES` de `src/features/agent/model.ts`).
const MAX_INSTRUCTIONS_BYTES: usize = 200_000;
const MAX_FILES: usize = 64;

/// Texte remis au CLI pour un message qui n’a que des pièces jointes, faute de quoi Claude Code et Codex ignoraient un
/// texte vide.
pub const ATTACHMENTS_ONLY_TEXT: &str = "Analyse les fichiers joints.";

/// Attente d’une interruption, retour au repos compris ; au-delà, l’interface ferme la session. Un harnais bloqué gardait
/// jusqu’à 30 s (Codex, et autant par sous-agent) ou 120 s (OpenCode) l’arrêt, et avec lui le message suivant.
const INTERRUPT_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// Attente de la fermeture d’un harnais ; au-delà, elle finit seule et la conversation peut repartir.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Ce que chaque pilote reçoit pour démarrer.
pub struct Launch {
    pub state: Arc<AppState>,
    pub options: StartOptions,
    pub program: PathBuf,
    pub sink: Sink,
    /// Jeton des outils d’Alfred de cette session, placé dans l’environnement du CLI, jamais dans ses arguments.
    pub token: Option<String>,
    pub port: u16,
    /// Poignée de la session : nom de son fichier de consignes, clé du registre.
    pub handle: String,
}

impl Launch {
    /// Prévient le registre que le processus s’est arrêté de lui-même.
    pub fn on_exit(&self) -> impl FnOnce() + Send + 'static {
        let (state, handle) = (self.state.clone(), self.handle.clone());
        move || forget(&state, &handle)
    }
}

/// Les souvenirs donnés à une session : ils partent avec un message, une fois, puis seulement quand ils changent.
struct Memory {
    conversation: String,
    /// Source réglable de l’agent (`agent`, `agent:<id>`).
    source: String,
    given: Mutex<Option<String>>,
}

/// Temps laissé à la lecture des souvenirs : au-delà (dossier sur un partage), le message part sans eux et le suivant
/// réessaie.
const MEMORY_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

impl Memory {
    /// Le texte du message, avec les souvenirs s’ils ont changé depuis le dernier envoi. Une commande du harnais
    /// (`/compact`) reste seule.
    async fn with<F>(&self, text: String, read: F) -> String
    where
        F: FnOnce(&str) -> AppResult<String> + Send + 'static,
    {
        if text.starts_with('/') {
            return text;
        }
        let source = self.source.clone();
        let news = match tokio::time::timeout(MEMORY_WAIT, tokio::task::spawn_blocking(move || read(&source))).await {
            Ok(Ok(Ok(news))) => news,
            Ok(Ok(Err(error))) => {
                log::warn!("souvenirs non donnés à l’agent : {}", error.message);
                return text;
            }
            Ok(Err(_)) | Err(_) => {
                log::warn!("souvenirs non donnés à l’agent : lecture trop longue ou arrêtée");
                return text;
            }
        };
        let Ok(mut given) = self.given.lock() else { return text };
        if given.as_ref() == Some(&news) {
            return text;
        }
        let context = format!("{text}\n\n<contexte titre=\"Ta mémoire de l’utilisateur ; elle remplace la précédente\">\n{news}\n</contexte>");
        *given = Some(news);
        context
    }
}

/// Outil `memory_fact` : la session qui vient de retenir un fait le connaît, il ne lui est pas redonné au message suivant.
pub fn memory_fact(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let memory = state.port::<dyn crate::memory::api::Recall>();
    let source = crate::agents::agent_roster::memory_source(&crate::agents::agent_roster::agent_of(state, conversation));
    let before = memory.context(state, &source).ok();
    let answer = memory.keep_fact(state, &source, args)?;
    let live: Vec<Arc<Entry>> = sessions().lock().map(|all| all.values().cloned().collect()).unwrap_or_default();
    if let Ok(after) = memory.context(state, &source) {
        for memory in live.iter().filter_map(|entry| entry.memory.as_ref()).filter(|memory| memory.conversation == conversation) {
            if let Ok(mut given) = memory.given.lock() {
                if given.is_some() && *given == before {
                    *given = Some(after.clone());
                }
            }
        }
    }
    Ok(answer)
}

struct Entry {
    driver: Arc<dyn Driver>,
    token: Option<String>,
    /// Pour les cartes qu’Alfred ajoute lui-même au tour en cours (accord d’une écriture de Code Mode).
    sink: Sink,
    /// Autonomie donnée au harnais : les accords d’Alfred la suivent (`consents.rs`).
    autonomy: Autonomy,
    /// Dossier de travail de la conversation : celui d’une coordinatrice implicite (`delegation.rs`).
    cwd: String,
    /// Harnais, modèle et effort reçus par le CLI : ses délégués les reprennent (`delegation.rs`).
    harness: Harness,
    /// Interface qui a ouvert la session (`StartOptions::owner`).
    owner: Option<String>,
    /// Tour en cours, ou le dernier : ce que l’agent confie retient d’où vient la demande (AP-80).
    turn: Mutex<Option<String>>,
    /// Ce que l’agent sait de l’utilisateur (`memory::facts`) ; `None` : appel unique, page, passage ou tâche confiée, où
    /// l’utilisateur ne parle pas.
    memory: Option<Memory>,
    /// Dossiers de la fiche changés depuis que l’agent les a appris : dits avec le prochain message.
    folders: Mutex<Option<FolderNews>>,
}

/// Dossiers d’une fiche à dire à une session reprise : ses consignes, données à sa création, citent les anciens.
struct FolderNews {
    conversation: String,
    line: String,
}

/// Ce que chaque conversation sait de ses dossiers.
fn told_folders() -> &'static Mutex<HashMap<String, String>> {
    static TOLD: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    TOLD.get_or_init(Default::default)
}

impl FolderNews {
    /// Une session neuve a la liste dans ses consignes ; une session reprise l’apprend si elle a changé.
    fn of(options: &StartOptions) -> Option<Self> {
        let conversation = options.conversation.clone().filter(|_| options.fenced_agent.is_some())?;
        let line = crate::agents::agent_folders::granted_line(&options.agent_folders)
            .unwrap_or_else(|| "Aucun dossier de l’ordinateur n’est accordé sur ta fiche.".to_string());
        let mut told = told_folders().lock().ok()?;
        if options.resume_session_id.is_none() {
            told.insert(conversation, line);
            return None;
        }
        let news = match told.get(&conversation) {
            Some(known) => *known != line,
            None => !options.agent_folders.is_empty(),
        };
        news.then_some(Self { conversation, line })
    }

    /// Le texte du message, avec la liste ; une commande du harnais (`/compact`) reste seule.
    fn with(pending: &Mutex<Option<Self>>, text: String) -> String {
        if text.is_empty() || text.starts_with('/') {
            return text;
        }
        let Some(news) = pending.lock().ok().and_then(|mut pending| pending.take()) else { return text };
        let context = format!("{text}\n\n<contexte titre=\"Tes dossiers ; cette liste remplace la précédente\">\n{}\n</contexte>", news.line);
        if let Ok(mut told) = told_folders().lock() {
            told.insert(news.conversation, news.line);
        }
        context
    }
}

impl Entry {
    /// Conversation de la session, par le jeton de ses outils ; `None` : appel unique.
    fn conversation(&self) -> Option<String> {
        self.sink.state.agent_tokens.lock().ok()?.get(self.token.as_ref()?).cloned()
    }
}

/// Session ouverte pour `conversation`, retrouvée par le jeton de ses outils.
fn entry_of(state: &AppState, conversation: &str) -> Option<Arc<Entry>> {
    let tokens = state.agent_tokens.lock().ok()?;
    let all = sessions().lock().ok()?;
    all.values()
        .find(|entry| entry.token.as_ref().and_then(|token| tokens.get(token)).map(String::as_str) == Some(conversation))
        .cloned()
}

/// Pose le plan de l’agent dans le tour en cours de la conversation, comme une liste de tâches du harnais. `false` :
/// aucune session ouverte pour cette conversation.
pub fn post_plan(state: &AppState, conversation: &str, steps: Vec<super::event::PlanStep>) -> bool {
    let Some(entry) = entry_of(state, conversation) else { return false };
    entry.sink.emit(HarnessEvent::Plan { steps });
    true
}

/// Dossier de travail de la session ouverte pour `conversation`.
pub fn cwd_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).map(|entry| entry.cwd.clone())
}

/// Autonomie de la session ouverte pour `conversation` ; `None` sans session.
pub fn autonomy_of(state: &AppState, conversation: &str) -> Option<Autonomy> {
    entry_of(state, conversation).map(|entry| entry.autonomy)
}

/// Harnais, modèle et effort de la session ouverte pour `conversation` : ceux que son CLI a reçus. `None` sans
/// session.
pub fn harness_of(state: &AppState, conversation: &str) -> Option<Harness> {
    entry_of(state, conversation).map(|entry| entry.harness.clone())
}

/// Gardes du shell de la session ouverte pour `conversation`, pour une commande de skill lancée depuis Code Mode
/// (AP-88) : les mêmes que pour la commande lancée par l’agent. `None` sans session, ou pour une conversation que le
/// cœur ne surveille pas (page, appel unique), qui garde ses propres limites.
pub(crate) fn skill_watch(state: &AppState, conversation: &str) -> Option<SkillWatch> {
    let entry = entry_of(state, conversation)?;
    let watch = entry.sink.watch.clone()?;
    // Les skills de la fiche se relisent : un skill coché pendant la session sert tout de suite.
    let homes = crate::agents::agent_skill_fence::skill_fence(state, conversation).map(|fence| fence.allowed).unwrap_or_default();
    Some(SkillWatch { watch, homes, free: entry.autonomy == Autonomy::Auto })
}

/// Les mêmes gardes pour le script gardé d’un agent, lancé par une automatisation sans session (AP-97) : les skills de sa
/// fiche, relus à chaque passage, comme à l’ouverture d’une session dans le dossier de l’espace.
pub(crate) fn agent_skill_watch(state: &AppState, agent: &str) -> AppResult<SkillWatch> {
    crate::agents::agent_roster::usable(state, agent)?;
    let space = state.space()?;
    let root = space.root.to_string_lossy().to_string();
    let mut options = StartOptions { cwd: root.clone(), space_dir: Some(root), conversation: Some(String::new()), watched: true, ..StartOptions::default() };
    let mut homes = Vec::new();
    match crate::agents::agent_skill_fence::skill_fence_of(state, agent) {
        Some(fence) => {
            homes = fence.allowed.clone();
            close_to(state, &mut options, fence);
        }
        None => options.add_skills(state.port::<dyn crate::skills::api::SkillCatalog>().as_ref()),
    }
    let watch = Arc::new(crate::agents::agent_outside::Watch::of(state, &options).ok_or_else(|| AppError::new("Les skills de l’agent sont illisibles."))?);
    Ok(SkillWatch { watch, homes, free: crate::agents::agent_roster::passage_is_free(state, agent) })
}

/// Tour de la conversation auquel l’agent travaille (`TASK_TURN`, `MISSION_TURN`… de la coquille) ; `None` sans session.
pub fn turn_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).and_then(|entry| entry.turn.lock().ok()?.clone())
}

/// Interface qui tient la session ouverte pour `conversation` ; `None` sans session ou sans interface connue.
pub fn owner_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).and_then(|entry| entry.owner.clone())
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<Entry>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Arc<Entry>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn gone() -> AppError {
    AppError::new("La session de l’agent n’est plus disponible.")
}

fn entry(handle: &str) -> AppResult<Arc<Entry>> {
    sessions().lock().map_err(|_| gone())?.get(handle).cloned().ok_or_else(gone)
}

/// Texte remis au CLI : vide avec des pièces jointes, il devient la demande d’analyse.
pub fn message_text(text: &str, files: &[InputFile]) -> String {
    let text = text.trim();
    if text.is_empty() && !files.is_empty() {
        ATTACHMENTS_ONLY_TEXT.into()
    } else {
        text.into()
    }
}

/// Fichiers joints cités par leur chemin, pour un harnais qui les lit lui-même.
pub fn attached_list(files: &[&InputFile]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = files.iter().map(|file| format!("- {}", file.path)).collect();
    format!("\n\nFichiers joints :\n{}", lines.join("\n"))
}

pub fn prompt_file(state: &AppState, handle: &str) -> PathBuf {
    state.data_dir.join("consignes").join(format!("{handle}.md"))
}

/// Consignes du début de la session Claude Code d’une conversation ; supprimées avec la conversation.
fn first_instructions_file(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    if conversation.is_empty() || !conversation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::new("Identifiant de conversation invalide."));
    }
    Ok(state.data_dir.join("consignes").join("conversations").join(format!("{conversation}.md")))
}

/// La conversation est supprimée : ses consignes aussi.
pub fn forget_first_instructions(state: &AppState, conversation: &str) {
    if let Ok(path) = first_instructions_file(state, conversation) {
        crate::kernel::best_effort::remove_file(&path);
    }
}

pub fn write_prompt(state: &AppState, handle: &str, prompt: &str) -> AppResult<PathBuf> {
    let path = prompt_file(state, handle);
    instruction_files::keep(&path, prompt)?;
    Ok(path)
}

/// Réglages d’une session Claude Code (`--settings`), retirés avec elle.
pub fn write_settings(state: &AppState, handle: &str, settings: &str) -> AppResult<PathBuf> {
    let path = prompt_file(state, handle).with_extension("settings.json");
    instruction_files::keep(&path, settings)?;
    Ok(path)
}

fn forget(state: &AppState, handle: &str) {
    crate::kernel::best_effort::remove_file(&prompt_file(state, handle));
    crate::kernel::best_effort::remove_file(&prompt_file(state, handle).with_extension("settings.json"));
    let removed = sessions().lock().ok().and_then(|mut sessions| sessions.remove(handle));
    if let Some(entry) = &removed {
        entry.sink.end_tasks(super::watches::Fate::Lost, "closed");
    }
    let conversation = removed
        .and_then(|entry| entry.token.clone())
        .and_then(|token| state.agent_tokens.lock().ok().and_then(|mut tokens| tokens.remove(&token)));
    // La session d’un délégué fermée avant son rapport : sa tâche passe « interrompue » et sera reprise.
    if let Some(conversation) = conversation {
        super::delegation::session_closed(state, &conversation);
    }
}

/// Conversation tenue à un module (page, page agent, ou Alfred sur un module par `agentModules.bind`, `only` ou non) :
/// seuls les skills de ce module, ni ceux de l’espace ni ceux du harnais ; ses skills, ses scripts et ses dossiers
/// accordés sans demande ; et sans le guide de l’espace quand le module est bâti sur un skill. Le périmètre d’un passage
/// d’automatisation n’est pas celui d’un module (AP-68) : l’agent y garde sa fiche, Alfred ses skills.
pub(super) fn apply_scope(state: &AppState, options: &mut StartOptions, scope: Option<&crate::kernel::app_db::AgentScope>) {
    let scope = scope.filter(|scope| !super::unattended::is_run_scope(scope));
    options.given_skills_only = !options.one_shot && scope.is_some();
    options.without_space_guide = options.given_skills_only && scope.is_some_and(|scope| skill_based(state, &scope.module));
    if let (true, Some(scope)) = (options.given_skills_only, scope) {
        options.allow_page_skills(state, &scope.module);
    }
}

/// Conversation d’un agent à fiche (AP-6) : le harnais ne lui donne que les skills de sa fiche (`given_skills_only`) ;
/// leurs dossiers se lisent, leurs scripts et les CLI de leurs modules se lancent sans demande. Les autres skills sont
/// retirés et fermés par la configuration du harnais (AP-102). Relue à chaque session : un skill retiré vaut dès la suivante.
pub(super) fn apply_agent_fence(state: &AppState, options: &mut StartOptions) {
    if options.one_shot || options.given_skills_only {
        return;
    }
    let Some(fence) = options.conversation.as_deref().and_then(|conversation| crate::agents::agent_skill_fence::skill_fence(state, conversation))
    else {
        return;
    };
    close_to(state, options, fence);
}

/// Ce que la fiche d’un agent ouvre à sa session.
fn close_to(state: &AppState, options: &mut StartOptions, fence: crate::agents::agent_skill_fence::SkillFence) {
    options.given_skills_only = true;
    let text = |dirs: &[PathBuf]| dirs.iter().map(|dir| dir.to_string_lossy().to_string()).collect::<Vec<_>>();
    options.skill_dirs = text(&fence.allowed);
    options.given_skills = text(&fence.given);
    options.closed_dirs = text(&fence.closed);
    options.removed = fence.removed;
    options.fenced_agent = Some(fence.agent.clone());
    options.agent_folders = fence.folders.clone();
    options.skill_scripts = fence.scripts;
    options.skill_programs = fence.programs;
    options.skill_homes = fence.homes;
    if let Ok(space) = state.space() {
        let own = options.space_scripts(state.port::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space.root);
        options.skill_scripts.extend(own);
        options.cli_commands = fence
            .modules
            .iter()
            .filter_map(|module| space.module(module).ok())
            .flat_map(|manifest| state.port::<dyn crate::functions::api::Programs>().agent_commands(state, &space, &manifest.id))
            .collect();
    }
}

/// Ouvre une session et rend sa poignée.
pub async fn start(state: &Arc<AppState>, args: &Value, output: Output) -> AppResult<Value> {
    let mut provider: Provider = arg(args, "provider")?;
    let mut options: StartOptions = serde_json::from_value(args.clone())
        .map_err(|error| AppError::new(format!("Options d’agent invalides : {error}")))?;
    options.validate()?;
    // Module secret : ni la conversation qu’il a lancée, ni son appel unique ne s’ouvrent sur un modèle public.
    // Le périmètre compte aussi les fonctions d’autres modules accordées à la conversation.
    let scope = options.conversation.as_deref().and_then(|conversation| crate::kernel::conversation_scope::scope_of(state, conversation));
    // Conversation d’une page : ce que son module impose (autorisation, harnais, modèle, effort) passe devant le
    // choix de l’interface ; une autorisation plus large n’est prise qu’avec l’accord de l’utilisateur.
    if let (false, Some(scope)) = (options.one_shot, &scope) {
        crate::agents::module_agent::apply(
            state,
            &scope.module,
            &mut provider,
            &mut options.model,
            &mut options.effort,
            &mut options.autonomy,
        )?;
    }
    let granted = scope.iter().flat_map(|scope| {
        std::iter::once(scope.module.clone())
            .chain(scope.functions.iter().filter_map(|reference| reference.split_once('/').map(|(module, _)| module.to_string())))
    });
    let modules: Vec<String> = options.module.iter().cloned().chain(granted).collect();
    state.port::<dyn crate::ai::api::Secrecy>().check_start(state, provider.id(), options.model.as_deref(), &modules)?;
    apply_scope(state, &mut options, scope.as_ref());
    apply_agent_fence(state, &mut options);
    options.hands_off = !options.one_shot
        && options.conversation.as_deref().is_some_and(|conversation| crate::agents::agent_roster::hands_off(state, conversation));
    options.entrusts = !options.one_shot
        && options.conversation.as_deref().is_some_and(|conversation| crate::agents::agent_reserved::applies(state, conversation));
    if options.entrusts {
        options.reserved = crate::agents::agent_reserved::reserved(state);
    }
    options.watched = !options.one_shot
        && options.conversation.is_some()
        && scope.as_ref().is_none_or(super::unattended::is_run_scope);
    options.merge_history(provider);
    options.add_skills(state.port::<dyn crate::skills::api::SkillCatalog>().as_ref());
    if sessions().lock().map_err(|_| gone())?.len() >= MAX_SESSIONS {
        return Err(AppError::new("Trop d’agents sont déjà lancés. Fermer une conversation avant d’en ouvrir une autre."));
    }
    let program = super::resolve_program(provider.program()).ok_or_else(|| super::missing(provider))?;
    let port = state.server()?.port;
    let previous_instructions = match provider {
        Provider::Claude => options.keep_first_instructions(state)?,
        _ => None,
    };
    // Après celles d’une session reprise, qui peut dater d’avant la règle.
    options.add_outside_rule();
    options.add_voices(state);
    let token = options.conversation.as_ref().map(|conversation| {
        let token = uuid::Uuid::new_v4().simple().to_string();
        if let Ok(mut tokens) = state.agent_tokens.lock() {
            tokens.insert(token.clone(), conversation.clone());
        }
        token
    });
    let handle = uuid::Uuid::new_v4().to_string();
    let sink = Sink {
        state: state.clone(),
        output,
        rest: Default::default(),
        handle: handle.clone(),
        conversation: options.conversation.clone().filter(|_| !options.one_shot),
        plan_calls: Default::default(),
        watch: crate::agents::agent_outside::Watch::of(state, &options).map(Arc::new),
        workers: Default::default(),
        busy: Default::default(),
        follow: options
            .conversation
            .clone()
            .filter(|_| !options.one_shot)
            .zip(state.try_space())
            .map(|(conversation, space)| Arc::new(super::watches::Follow::new(space, conversation))),
    };
    let own_sink = sink.clone();
    let memory = options
        .conversation
        .as_deref()
        .filter(|conversation| !options.one_shot && scope.is_none() && !super::delegation::is_delegate_conversation(state, conversation))
        .map(|conversation| Memory {
            conversation: conversation.to_string(),
            source: crate::agents::agent_roster::memory_source(&crate::agents::agent_roster::agent_of(state, conversation)),
            given: Mutex::new(None),
        });
    let autonomy = options.autonomy;
    let cwd = options.cwd.clone();
    let owner = options.owner.clone();
    let started = options.clone();
    let harness =
        Harness { provider: Some(provider.id().into()), model: options.model.clone(), effort: options.effort.clone() };
    let launch = Launch { state: state.clone(), options, program, sink, token: token.clone(), port, handle: handle.clone() };
    let opened = match provider {
        Provider::Claude => claude::Claude::start(launch).map(|claude| claude as Arc<dyn Driver>),
        Provider::Codex => codex::Codex::start(launch).await.map(|codex| codex as Arc<dyn Driver>),
        Provider::Opencode => opencode::OpenCode::start(launch).await.map(|opencode| opencode as Arc<dyn Driver>),
    };
    let driver = match opened {
        Ok(driver) => driver,
        Err(error) => {
            crate::kernel::best_effort::remove_file(&prompt_file(state, &handle));
            if let Some(previous) = previous_instructions {
                previous.restore();
            }
            if let (Some(token), Ok(mut tokens)) = (&token, state.agent_tokens.lock()) {
                tokens.remove(token);
            }
            return Err(error);
        }
    };
    let session_id = driver.session_id();
    sessions()
        .lock()
        .map_err(|_| gone())?
        .insert(handle.clone(), Arc::new(Entry { driver, token, sink: own_sink, autonomy, cwd, harness, owner, turn: Mutex::new(None), memory, folders: Mutex::new(FolderNews::of(&started)) }));
    Ok(json!({ "handle": handle, "sessionId": session_id }))
}

/// Le module a au moins un skill présent dans l’espace (`skill`, `skills`).
fn skill_based(state: &AppState, module: &str) -> bool {
    state.space().ok().is_some_and(|space| {
        space.module(module).is_ok() && !state.port::<dyn crate::skills::api::ModuleSkills>().of_module(&space, module).is_empty()
    })
}

fn files_of(args: &Value) -> AppResult<Vec<InputFile>> {
    let files: Vec<InputFile> = crate::kernel::error::opt_arg(args, "files")?.unwrap_or_default();
    if files.len() > MAX_FILES {
        return Err(AppError::new("Trop de fichiers joints."));
    }
    Ok(files)
}

fn text_of(args: &Value) -> AppResult<String> {
    let text: String = crate::kernel::error::opt_arg(args, "text")?.unwrap_or_default();
    if text.len() > MAX_TEXT_BYTES {
        return Err(AppError::new("Le message envoyé à l’agent est trop volumineux."));
    }
    Ok(text)
}

async fn send(args: &Value, steer: bool) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let text = text_of(args)?;
    let files = files_of(args)?;
    let client_id: Option<String> = crate::kernel::error::opt_arg(args, "clientId")?;
    let entry = entry(&handle)?;
    // Un message glissé dans la réponse n’ouvre pas de tour : la demande d’origine reste la première.
    if !steer {
        if let Ok(mut turn) = entry.turn.lock() {
            turn.clone_from(&client_id);
        }
    }
    let text = match &entry.memory {
        Some(memory) if !steer => {
            let state = entry.sink.state.clone();
            memory.with(message_text(&text, &files), move |source| state.port::<dyn crate::memory::api::Recall>().context(&state, source)).await
        }
        _ => text,
    };
    let text = if steer { text } else { FolderNews::with(&entry.folders, message_text(&text, &files)) };
    // Ce que ces mots font des questions de la pastille : pareil pour les trois harnais (AP-130). AP-158 : un message venu
    // d’un autre agent ou d’une automatisation rappelle les questions en attente.
    let exchanges = entry.sink.state.port::<dyn crate::kernel::contracts::user::Exchanges>();
    let text = exchanges.outgoing(&entry.sink.state, entry.conversation().as_deref(), client_id.as_deref(), text);
    let driver = entry.driver.clone();
    let client_id = client_id.as_deref();
    if steer {
        driver.steer(&text, &files, client_id).await?;
    } else {
        driver.send(&text, &files, client_id).await?;
    }
    Ok(Value::Null)
}

async fn answer(state: &AppState, args: &Value) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let approval: String = arg(args, "approvalId")?;
    let option: String = arg(args, "optionId")?;
    // La suite de ce tour ne sera pas à garder (AP-182).
    state.port::<dyn crate::kernel::contracts::user::Attention>().consent_answered(&approval);
    if approval.starts_with(OWN_APPROVAL) {
        let sender = own_approvals().lock().map_err(|_| gone())?.remove(&approval);
        if let Some(sender) = sender {
            let _ = sender.send(option);
        }
        return Ok(Value::Null);
    }
    let driver = entry(&handle)?.driver.clone();
    driver.answer(&approval, &option).await?;
    Ok(Value::Null)
}

/// Interrompt la réponse en cours. `interrupted` : le harnais l’arrête et l’annoncera par un état « idle », après quoi
/// sa session prend le message suivant ; `false` : rien ne tournait, aucun état ne suivra.
/// Interrompt la réponse. `interrupted` est vrai une fois le harnais revenu au repos : la session peut alors servir au
/// message suivant. Un harnais muet rend faux au bout du délai.
async fn cancel(args: &Value) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let fate: Option<super::watches::Fate> = crate::kernel::error::opt_arg(args, "tasks")?;
    let entry = entry(&handle)?;
    // La session se ferme ensuite : un harnais qui coupe ses commandes à l’arrêt ne décide pas de leur sort.
    if let Some(fate) = fate {
        entry.sink.end_tasks(fate, "closed");
    }
    let rest = entry.sink.rest.notified();
    tokio::pin!(rest);
    // Inscrit avant la demande : un repos immédiat n’est pas manqué.
    rest.as_mut().enable();
    let limit = tokio::time::Instant::now() + INTERRUPT_WAIT;
    let driver = entry.driver.clone();
    // Sur sa tâche : la demande d’un harnais trop lent va au bout, elle arrête aussi ses commandes et ses sous-agents.
    let asked = crate::kernel::blocking::spawn(async move { driver.cancel().await });
    let accepted = match tokio::time::timeout_at(limit, asked).await {
        Ok(answer) => answer.map_err(|_| gone())??,
        Err(_) => {
            log::warn!("Agent : arrêt non confirmé après {} s, sa session se ferme.", INTERRUPT_WAIT.as_secs());
            // Codex et OpenCode ont un serveur commun aux conversations : la suivante en lance un neuf.
            entry.driver.set_aside();
            false
        }
    };
    let interrupted = accepted && tokio::time::timeout_at(limit, rest).await.is_ok();
    Ok(json!({ "interrupted": interrupted }))
}

/// Arrête une seule tâche de l’agent (commande de fond, sous-agent). Claude Code arrête les deux (`stop_task`) ;
/// Codex et OpenCode n’interrompent seuls que leurs sous-agents (`AgentTask.stoppable`).
async fn stop_task(args: &Value) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let task: String = arg(args, "taskId")?;
    super::simple_value("tâche", &task)?;
    let driver = entry(&handle)?.driver.clone();
    driver.stop_task(&task).await?;
    Ok(Value::Null)
}

/// Fin de la sortie d’une commande de fond (`AgentTask.output`), lue dans le fichier que le harnais a annoncé. Avec
/// `known` (taille déjà lue), répond quand la sortie change, ou après `task_output::WAIT` : l’interface n’a pas de
/// minuterie.
async fn task_output(args: &Value) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let task: String = arg(args, "taskId")?;
    super::simple_value("tâche", &task)?;
    let path = entry(&handle)?.driver.task_output(&task);
    let path = path.ok_or_else(|| AppError::new("La sortie de cette tâche n’est pas lisible."))?;
    let known: Option<u64> = crate::kernel::error::opt_arg(args, "known")?;
    let (text, size) = super::task_output::changed(path, known)
        .await
        .map_err(|error| AppError::new(format!("Sortie de la tâche illisible : {error}")))?;
    Ok(serde_json::json!({ "text": text, "size": size }))
}

/// Ferme la session et arrête son CLI ; une poignée inconnue est déjà fermée. `owner` : l’interface qui la ferme ;
/// si c’est la session d’un délégué au travail, sa tâche reprendra chez elle (`delegation::closing`).
async fn close(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let owner: Option<String> = crate::kernel::error::opt_arg(args, "owner")?;
    let fate: Option<super::watches::Fate> = crate::kernel::error::opt_arg(args, "tasks")?;
    let Ok(entry) = entry(&handle) else {
        return Ok(Value::Null);
    };
    // Avant l’arrêt du CLI : ce qu’il dit en mourant ne change plus leur sort.
    entry.sink.end_tasks(fate.unwrap_or(super::watches::Fate::Lost), "closed");
    let conversation = entry.token.as_ref().and_then(|token| state.agent_tokens.lock().ok()?.get(token).cloned());
    if let (Some(conversation), Some(owner)) = (conversation, owner) {
        super::delegation::closing(state, &conversation, &owner);
    }
    let driver = entry.driver.clone();
    let closing = crate::kernel::blocking::spawn(driver.close());
    match tokio::time::timeout(CLOSE_WAIT, closing).await {
        Ok(closed) => closed.map_err(|_| gone())?.map_err(|_| gone())?,
        Err(_) => log::warn!("Agent : fermeture non finie après {} s, elle continue seule.", CLOSE_WAIT.as_secs()),
    }
    forget(state, &handle);
    Ok(Value::Null)
}

/// Arrête toutes les sessions à la fermeture d’Alfred : aucun processus ne doit lui survivre.
pub fn shutdown() {
    let running: Vec<Arc<Entry>> =
        sessions().lock().map(|sessions| sessions.values().cloned().collect()).unwrap_or_default();
    let sessions = running.into_iter().map(|entry| -> Box<dyn FnOnce() + Send> {
        Box::new(move || entry.driver.stop_now())
    });
    programs::all_at_once(sessions.collect());
    programs::all_at_once(vec![Box::new(opencode::shutdown), Box::new(codex::shutdown)]);
}

/// Catalogue des modèles d’un harnais.
async fn models(args: &Value) -> AppResult<Value> {
    let provider: Provider = arg(args, "provider")?;
    let cwd: String = arg(args, "cwd")?;
    super::checked_dir(&cwd)?;
    let program = super::resolve_program(provider.program()).ok_or_else(|| super::missing(provider))?;
    let models = match provider {
        Provider::Claude => claude::models(&program, &cwd).await?,
        Provider::Codex => codex::models(&program, &cwd).await?,
        Provider::Opencode => opencode::models(&program, &cwd).await?,
    };
    Ok(serde_json::to_value(models)?)
}

/// Serveurs MCP qu’un harnais donne à un agent dans ce dossier, par leur nom : la fiche dit lesquels retirer.
async fn servers(args: &Value) -> AppResult<Value> {
    let provider: Provider = arg(args, "provider")?;
    let cwd: String = arg(args, "cwd")?;
    super::checked_dir(&cwd)?;
    let program = super::resolve_program(provider.program()).ok_or_else(|| super::missing(provider))?;
    let mut servers = match provider {
        Provider::Claude => claude::servers(&program, &cwd).await?,
        Provider::Codex => codex::servers(&program, &cwd).await?,
        Provider::Opencode => opencode::servers(&program, &cwd).await?,
    };
    servers.sort();
    Ok(json!(servers))
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    Some(match command {
        "agents.start" => start(state, args, Output::Events).await,
        "agents.send" => send(args, false).await,
        "agents.steer" => send(args, true).await,
        "agents.answer" => answer(state, args).await,
        "agents.cancel" => cancel(args).await,
        "agents.stopTask" => stop_task(args).await,
        "agents.taskOutput" => task_output(args).await,
        // Travaux des sous-agents gardés (AP-142) : la liste sans déroulé, puis le déroulé d’un travail ouvert.
        "agents.taskList" => crate::kernel::blocking::run(|| super::task_course::list(state, &arg::<String>(args, "conversation")?)),
        "agents.taskCourse" => crate::kernel::blocking::run(|| {
            super::task_course::course(state, &arg::<String>(args, "conversation")?, &arg::<String>(args, "taskId")?)
        }),
        "agents.close" => close(state, args).await,
        "agents.models" => models(args).await,
        "agents.servers" => servers(args).await,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les souvenirs partent une fois, puis à chaque changement ; une lecture lente ou en panne ne retient jamais le message.
    #[tokio::test]
    async fn what_alfred_remembers_goes_with_a_message_only_when_it_changes() {
        let memory = Memory { conversation: "c".into(), source: "agent".into(), given: Mutex::new(None) };
        let says = |facts: &'static str| move |_: &str| Ok(facts.to_string());
        assert_eq!(memory.with("/compact".into(), says("A")).await, "/compact");
        let first = memory.with("Deux".into(), says("A")).await;
        assert!(first.starts_with("Deux\n\n<contexte titre=") && first.contains("\nA\n</contexte>"), "{first}");
        assert_eq!(memory.with("Trois".into(), says("A")).await, "Trois");
        assert!(memory.with("Quatre".into(), says("B")).await.contains("\nB\n"));

        let started = std::time::Instant::now();
        let slow = |_: &str| {
            std::thread::sleep(std::time::Duration::from_secs(3));
            Ok("C".to_string())
        };
        assert_eq!(memory.with("Cinq".into(), slow).await, "Cinq");
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
        assert_eq!(memory.with("Six".into(), |_: &str| Err(AppError::new("illisible"))).await, "Six");
    }

    /// Une session reprise apprend ses nouveaux dossiers une fois ; une session neuve les a dans ses consignes.
    #[test]
    fn a_resumed_session_is_told_its_new_folders_once() {
        let folder = |path: &str| crate::agents::agent_skill_fence::AgentFolder { path: path.into(), writable: true };
        let options = |folders, resume: bool| StartOptions {
            conversation: Some("c-dossiers-dits".into()),
            fenced_agent: Some("range".into()),
            agent_folders: folders,
            resume_session_id: resume.then(|| "s".to_string()),
            ..StartOptions::default()
        };
        assert!(FolderNews::of(&options(vec![folder("/a")], false)).is_none());
        assert!(FolderNews::of(&options(vec![folder("/a")], true)).is_none());
        let pending = Mutex::new(FolderNews::of(&options(vec![folder("/a"), folder("/b")], true)));
        assert_eq!(FolderNews::with(&pending, "/compact".into()), "/compact");
        assert!(FolderNews::with(&pending, "Range.".into()).contains("/b (lecture et écriture)"));
        assert_eq!(FolderNews::with(&pending, "Encore.".into()), "Encore.");
        assert!(FolderNews::of(&options(vec![folder("/a"), folder("/b")], true)).is_none());
        assert!(FolderNews::of(&options(Vec::new(), true)).unwrap().line.starts_with("Aucun dossier"));
    }

    #[test]
    fn un_appel_au_plan_se_reconnait_dans_toutes_les_enveloppes() {
        for command in [
            "alfred plan \"Examiner\" \"Corriger\" --current 2",
            "/Users/x/Library/Application Support/bin/alfred plan --done",
            "sh -lc 'alfred plan \"Examiner\" --current 1'",
            "bash -lc \"alfred plan --current 2\"",
            "/bin/zsh -lc 'alfred plan --done'",
            "powershell -NoProfile -Command \"alfred plan 'Examiner' 'Corriger' --current 1\"",
            "pwsh -Command alfred.exe plan --done",
            "cmd /c alfred plan \"Examiner\" --current 1",
            "& alfred.cmd plan --done",
        ] {
            assert!(is_plan_command(command), "{command}");
        }
        for command in ["alfred check", "alfred planifier", "echo alfred plan", "sh -lc 'ls; alfred plan --done'", "planner alfred plan"] {
            assert!(!is_plan_command(command), "{command}");
        }
        use super::super::event::{Activity, ActivityKind, ActivityStatus};
        let tool = Activity::new("t1", ActivityKind::Tool, "alfred_plan", ActivityStatus::Running);
        assert!(is_plan_call(&tool));
        let other = Activity::new("t2", ActivityKind::Tool, "alfred_check", ActivityStatus::Running);
        assert!(!is_plan_call(&other));
    }

    #[test]
    fn un_appel_au_plan_annonce_sans_commande_est_retire_ensuite() {
        // Ordre réel d’OpenCode : l’outil shell démarre sans entrée, puis reçoit sa commande, puis se termine.
        use super::super::event::{Activity, ActivityKind, ActivityStatus};
        let mut calls = PlanCalls::default();
        let started = Activity::new("p1", ActivityKind::Command, "Commande", ActivityStatus::Running);
        let input = started.clone().detail(Some("alfred plan \"Examiner\" \"Corriger\" --current 1"));
        let completed = Activity { status: ActivityStatus::Completed, ..input.clone() };
        assert!(calls.shows(&started), "rien ne dit encore que c’est le plan");
        assert!(calls.shows(&input), "l’interface doit voir la commande pour retirer la ligne");
        assert!(!calls.shows(&completed));
        assert!(!calls.shows(&started), "un événement tardif sans commande reste tu");
        // Commande connue dès le départ (Claude Code, Codex) : rien ne se montre.
        let direct = Activity::new("p2", ActivityKind::Command, "Commande", ActivityStatus::Running).detail(Some("sh -lc 'alfred plan --done'"));
        assert!(!calls.shows(&direct));
        let other = Activity::new("c1", ActivityKind::Command, "Commande", ActivityStatus::Running).detail(Some("alfred check"));
        assert!(calls.shows(&other) && calls.shows(&other));
    }

    #[test]
    fn a_conversation_of_the_space_receives_its_active_skills() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let skill = space.root.join("skills").join("pptx");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: pptx\ndescription: Crée des présentations\n---\n").unwrap();
        let options = |instructions: Option<&str>, one_shot: bool| StartOptions {
            cwd: space.root.to_string_lossy().into(),
            space_dir: Some(space.root.to_string_lossy().into()),
            conversation: Some("c1".into()),
            instructions: instructions.map(str::to_string),
            one_shot,
            ..StartOptions::default()
        };
        let catalog = crate::agents::test_skills::<dyn crate::skills::api::SkillCatalog>();
        let mut inactive = options(Some("Tu es Alfred."), false);
        inactive.add_skills(catalog.as_ref());
        assert_eq!(inactive.instructions.as_deref(), Some("Tu es Alfred."), "aucun skill actif : rien ne s’ajoute");

        crate::skills::set_active(&space, "pptx", true).unwrap();
        let mut active = options(Some("Tu es Alfred."), false);
        active.add_skills(catalog.as_ref());
        let text = active.instructions.unwrap();
        assert!(text.starts_with("Tu es Alfred.\n\nSkills actifs"), "{text}");
        assert!(text.contains(&skill.join("SKILL.md").to_string_lossy().to_string()));

        // Alfred suit un skill libre pour une petite tâche ; celui d’un agent n’a que son nom et son agent (AP-82).
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::write(skill.join("scripts/faire.py"), "print(1)\n").unwrap();
        let mut free = StartOptions { hands_off: true, ..options(Some("Tu es Alfred."), false) };
        free.add_skills(catalog.as_ref());
        assert!(free.instructions.unwrap().contains("- pptx : Crée des présentations (") && free.skill_scripts.len() == 1);
        let owner = crate::agents::agent_reserved::Reserved { agent: "docs".into(), name: "Documents".into(), skills: vec!["pptx".into()] };
        let mut entrusting = StartOptions { hands_off: true, reserved: vec![owner], ..options(Some("Tu es Alfred."), false) };
        entrusting.add_skills(catalog.as_ref());
        let text = entrusting.instructions.unwrap();
        assert!(text.contains("- pptx → Documents (`docs`)") && !text.contains("SKILL.md"), "{text}");
        // Ses scripts restent permis comme les autres : le skill d’un agent n’est plus refusé à Alfred (2026-12-22).
        assert_eq!(entrusting.skill_scripts.len(), 1);

        let mut alone = options(None, false);
        alone.add_skills(catalog.as_ref());
        assert!(alone.instructions.unwrap().starts_with("Skills actifs"));
        let mut one_shot = options(None, true);
        one_shot.add_skills(catalog.as_ref());
        assert_eq!(one_shot.instructions, None, "un appel unique ne reçoit pas les skills");
        let mut page = StartOptions { space_dir: None, ..options(None, false) };
        page.add_skills(catalog.as_ref());
        assert_eq!(page.instructions, None, "une page agent n’a pas l’espace, donc pas ses skills");
    }

    #[test]
    fn the_replayed_history_stays_out_of_the_opencode_instructions() {
        let options = || StartOptions {
            instructions: Some("Consignes".into()),
            history: Some("Historique".into()),
            ..StartOptions::default()
        };
        let mut opencode = options();
        opencode.merge_history(Provider::Opencode);
        assert_eq!(opencode.instructions.as_deref(), Some("Consignes"), "identiques à la reprise, sans historique");
        assert_eq!(opencode.history.as_deref(), Some("Historique"));
        for provider in [Provider::Claude, Provider::Codex] {
            let mut merged = options();
            merged.merge_history(provider);
            assert_eq!(merged.instructions.as_deref(), Some("Consignes\n\nHistorique"));
            assert_eq!(merged.history, None);
        }
    }

    #[test]
    fn claude_keeps_the_instructions_of_its_first_launch() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let launch = |text: &str, resume: Option<&str>| {
            let mut options = StartOptions {
                conversation: Some("c1".into()),
                instructions: Some(text.into()),
                resume_session_id: resume.map(str::to_string),
                ..StartOptions::default()
            };
            options.keep_first_instructions(&state).unwrap();
            options.instructions.unwrap()
        };
        assert_eq!(launch("Début\n\nHistorique", None), "Début\n\nHistorique");
        assert_eq!(launch("Modifiées", Some("s1")), "Début\n\nHistorique", "la reprise garde celles du début");
        assert_eq!(launch("Neuves", None), "Neuves", "une session neuve prend les siennes");
        assert_eq!(launch("Modifiées", Some("s2")), "Neuves");
        forget_first_instructions(&state, "c1");
        assert_eq!(launch("Du jour", Some("s2")), "Du jour", "conversation d’avant ce fichier");
        assert_eq!(launch("Modifiées", Some("s2")), "Du jour");
    }

    /// Une session neuve qui ne s’ouvre pas laisse l’ancienne reprendre avec ses consignes à elle, sans l’historique
    /// préparé pour la neuve.
    #[test]
    fn a_session_that_does_not_open_gives_the_first_instructions_back() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let options = |text: &str, resume: Option<&str>| StartOptions {
            conversation: Some("c1".into()),
            instructions: Some(text.into()),
            resume_session_id: resume.map(str::to_string),
            ..StartOptions::default()
        };
        let path = first_instructions_file(&state, "c1").unwrap();
        options("Neuves", None).keep_first_instructions(&state).unwrap().unwrap().restore();
        assert!(!path.exists());
        options("Début", None).keep_first_instructions(&state).unwrap();
        options("Début\n\nHistorique", None).keep_first_instructions(&state).unwrap().unwrap().restore();
        assert!(options("Du jour", Some("s1")).keep_first_instructions(&state).unwrap().is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Début");
    }

    #[test]
    fn options_are_checked_before_any_launch() {
        let mut options = StartOptions { cwd: "/dossier/absent".into(), ..StartOptions::default() };
        assert!(options.validate().is_err());
        let dir = std::env::temp_dir();
        let mut options = StartOptions {
            cwd: dir.to_string_lossy().into(),
            model: Some("opus; rm -rf /".into()),
            ..StartOptions::default()
        };
        assert!(options.validate().is_err());
        let mut one_shot = StartOptions {
            cwd: dir.to_string_lossy().into(),
            one_shot: true,
            conversation: Some("c".into()),
            model: Some("default".into()),
            ..StartOptions::default()
        };
        one_shot.validate().unwrap();
        assert!(one_shot.conversation.is_none(), "un appel unique n’a pas d’outils");
        assert!(one_shot.model.is_none(), "« default » est le modèle du compte");
    }

    #[test]
    fn the_workspace_mode_keeps_only_its_folder() {
        let options = StartOptions {
            cwd: "/projet".into(),
            space_dir: Some("/espace".into()),
            autonomy: Autonomy::Workspace,
            ..StartOptions::default()
        };
        assert_eq!(options.roots(), vec!["/projet".to_string()]);
        let ask = StartOptions { autonomy: Autonomy::Ask, ..options };
        assert_eq!(ask.roots(), vec!["/projet".to_string(), "/espace".into()]);
        assert_eq!(message_text("  ", &[InputFile { path: "/a.png".into(), name: "a".into(), mime_type: None }]), ATTACHMENTS_ONLY_TEXT);
    }

    /// Seul un module bâti sur un skill présent coupe le guide de l’espace.
    #[test]
    fn only_a_module_on_a_skill_drops_the_space_guide() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let space = state.space().unwrap();
        let skill = space.root.join("skills").join("meteo");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: meteo\ndescription: Météo\n---\n").unwrap();
        for (id, on) in [("meteo", Some("meteo")), ("absent", Some("inconnu")), ("nu", None)] {
            let manifest = crate::space::api::ModuleManifest {
                id: id.into(),
                name: id.into(),
                version: "0.1.0".into(),
                skill: on.map(str::to_string),
                ..Default::default()
            };
            space.write_module(&manifest).unwrap();
        }
        assert!(skill_based(&state, "meteo"));
        assert!(!skill_based(&state, "absent") && !skill_based(&state, "nu") && !skill_based(&state, "rien"));
        // Un module qui ne fait que lire un skill (`skills`) le donne aussi à ses pages.
        let reader = crate::space::api::ModuleManifest {
            id: "lecteur".into(),
            name: "lecteur".into(),
            version: "0.1.0".into(),
            skills: vec!["meteo".into()],
            ..Default::default()
        };
        space.write_module(&reader).unwrap();
        assert!(skill_based(&state, "lecteur"));
    }

    /// Conversation de page : les skills du module se lisent, leurs scripts se lancent (sauf ceux des fonctions du
    /// module), et les dossiers accordés au module s’écrivent ; un accord retiré vaut dès la session suivante.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_page_gets_its_skills_and_folders_and_nothing_else() {
        let (state, dir) = crate::accounts::clients::testing::test_state();
        let space = state.space().unwrap();
        let skill = space.root.join("skills").join("meteo");
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: meteo\ndescription: Météo\n---\n").unwrap();
        std::fs::write(skill.join("scripts/prevoir.py"), "print(1)\n").unwrap();
        std::fs::write(skill.join("scripts/outil.py"), "print(2)\n").unwrap();
        std::fs::write(
            skill.join(crate::skills::skill_modules::SKILL_MANIFEST),
            json!({ "functions": [{ "id": "prevoir", "runtime": "python", "effect": "read" }] }).to_string(),
        )
        .unwrap();
        let manifest = crate::space::api::ModuleManifest {
            id: "meteo".into(),
            name: "meteo".into(),
            version: "0.1.0".into(),
            skill: Some("meteo".into()),
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let rapports = dir.path().join("Rapports");
        std::fs::create_dir_all(&rapports).unwrap();
        let granted = crate::accounts::clients::testing::invoke(&state, "folders.grant", json!({ "module": "meteo", "path": rapports }))
            .await
            .unwrap();
        let mut options = StartOptions { cwd: space.module_dir("meteo").to_string_lossy().to_string(), ..StartOptions::default() };
        options.allow_page_skills(&state, "meteo");
        assert_eq!(options.skill_dirs.len(), 1);
        assert!(std::path::Path::new(&options.skill_dirs[0]).ends_with("skills/meteo"), "{:?}", options.skill_dirs);
        assert_eq!(options.skill_scripts.len(), 1, "{:?}", options.skill_scripts);
        assert!(options.skill_scripts[0].ends_with("outil.py"), "{:?}", options.skill_scripts);
        assert_eq!(options.work_dirs, [granted["path"].as_str().unwrap().to_string()]);
        assert!(options.roots().contains(&options.work_dirs[0]));
        crate::accounts::folders::revoke(&state, "meteo", granted["id"].as_str().unwrap()).unwrap();
        let mut next = StartOptions::default();
        next.allow_page_skills(&state, "meteo");
        assert!(next.work_dirs.is_empty());
    }

    /// Une conversation d’Alfred liée à un module (`agentModules.bind`, périmètre `only: false`) reçoit les mêmes
    /// règles qu’une page : skills du module seuls, harnais coupés, skills et dossiers accordés sans demande.
    #[tokio::test]
    async fn a_conversation_bound_to_a_module_gets_the_rules_of_a_page() {
        let (state, dir) = crate::accounts::clients::testing::test_state();
        let space = state.space().unwrap();
        let skill = space.root.join("skills").join("meteo");
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: meteo\ndescription: Météo\n---\n").unwrap();
        std::fs::write(skill.join("scripts/outil.py"), "print(2)\n").unwrap();
        crate::skills::skill_modules::create_module(&space, "meteo").unwrap();
        let rapports = dir.path().join("Rapports");
        std::fs::create_dir_all(&rapports).unwrap();
        crate::accounts::clients::testing::invoke(&state, "folders.grant", json!({ "module": "meteo", "path": rapports })).await.unwrap();
        crate::accounts::clients::testing::invoke(&state, "agentModules.bind", json!({ "conversation": "c1", "module": "meteo" })).await.unwrap();
        let scope = crate::kernel::conversation_scope::scope_of(&state, "c1").unwrap();
        assert!(!scope.only);
        let mut options = StartOptions { conversation: Some("c1".into()), ..StartOptions::default() };
        apply_scope(&state, &mut options, Some(&scope));
        assert!(options.given_skills_only && options.without_space_guide);
        assert!(options.skill_dirs.iter().any(|dir| dir.ends_with("meteo")), "{:?}", options.skill_dirs);
        assert!(options.skill_scripts.iter().any(|script| script.ends_with("outil.py")), "{:?}", options.skill_scripts);
        assert_eq!(options.work_dirs.len(), 1);
        // Une conversation libre d’Alfred garde tout.
        let mut free = StartOptions::default();
        apply_scope(&state, &mut free, None);
        assert!(!free.given_skills_only && !free.without_space_guide && free.skill_dirs.is_empty());
    }
}

