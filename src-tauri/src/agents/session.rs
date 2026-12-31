//! Sessions d’agent pilotées depuis Rust. L’interface n’a que des commandes fermées :
//!
//! - `agents.start` (harnais, dossier, modèle, autonomie, consignes, reprise) ouvre une session et rend sa poignée ;
//! - `agents.send`, `agents.steer`, `agents.answer`, `agents.cancel`, `agents.stopTask`, `agents.close` agissent sur cette poignée ;
//! - les événements normalisés (`HarnessEvent`) arrivent par le `Channel` de la session.
//!
//! L’interface ne choisit ni le programme, ni ses arguments, ni son environnement ; elle n’écrit jamais sur l’entrée
//! d’un CLI et ne reçoit ni ligne du protocole, ni jeton, ni mot de passe, ni sortie d’erreur brute.

pub use super::api::{Autonomy, Harness};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Deserialize;
use serde_json::{json, Value};

use super::event::{HarnessEvent, SessionStatus};
use super::{claude, codex, opencode, Output, Provider};
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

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

/// Modèle proposé par un harnais : `id` est celui que garde la conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    /// Alias (`opus`) : il suit la dernière version ; `name` dit celle qu’il lance aujourd’hui, d’après le CLI.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub alias: bool,
    /// Modèle exact que lance cet identifiant, d’après le CLI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    /// Ancienne version : nommée si elle sert, pas proposée.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub older: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputFile {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub mime_type: Option<String>,
}

impl InputFile {
    pub fn is_image(&self) -> bool {
        self.mime_type.as_deref().is_some_and(|mime| mime.starts_with("image/"))
            || super::content::is_image(&self.path)
    }
}

/// Options de lancement, validées avant tout lancement.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartOptions {
    pub cwd: String,
    /// Dossier de l’espace : l’agent y écrit librement même s’il travaille ailleurs (sauf en `workspace`).
    pub space_dir: Option<String>,
    /// Conversation à laquelle rattacher les outils d’Alfred ; absente pour un appel unique.
    pub conversation: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Consignes d’Alfred, hors du fil des messages.
    pub instructions: Option<String>,
    /// Historique rejoué dans une session neuve. OpenCode le garde dans son entrée à lui : les consignes restent
    /// identiques à la reprise. Les autres harnais le reçoivent à la suite des consignes (`merge_history`).
    pub history: Option<String>,
    pub resume_session_id: Option<String>,
    pub autonomy: Autonomy,
    pub title: Option<String>,
    /// Appel unique : aucun outil, aucune demande d’accord, rien de gardé dans l’historique du CLI.
    pub one_shot: bool,
    /// Schéma JSON de la réponse d’un appel unique.
    pub output_schema: Option<Value>,
    /// Interface qui ouvre la session (un identifiant par chargement de la page) : les tâches déléguées partent chez
    /// celle qui tient la coordinatrice (`delegation::claim`).
    pub owner: Option<String>,
    /// Module pour lequel la coquille ouvre la session (appel unique d’une page, `ai.oneShot`) : s’il est secret, le
    /// harnais et le modèle doivent l’être (`ai_secret`). Le module d’une conversation, lui, se lit dans son périmètre.
    pub module: Option<String>,
    /// Scripts des skills actifs sans module (chemins absolus), lus au lancement : l’agent les lance sans carte
    /// d’accord, comme un skill classique (`skills::classic_grants`). Jamais ceux d’un skill qui a un module.
    #[serde(skip)]
    pub skill_scripts: Vec<String>,
    /// Commandes propres aux skills accordés (`olk`), et leurs dossiers : lancées sans demande, hors du bac à sable (AP-67).
    #[serde(skip)]
    pub skill_programs: Vec<String>,
    #[serde(skip)]
    pub skill_homes: Vec<String>,
    /// Outils en ligne de commande du module de la conversation (`gws gmail`) : lancés sans demande.
    #[serde(skip)]
    pub cli_commands: Vec<String>,
    /// Conversation d’une page d’un module bâti sur un skill : ses consignes donnent le skill
    /// (`skill_modules::page_guide`), et le harnais ne charge pas le guide de l’espace (AGENTS.md, CLAUDE.md) de son
    /// dossier et de ses parents. Fixé par le cœur au lancement, jamais par l’interface.
    #[serde(skip)]
    pub without_space_guide: bool,
    /// Conversation lancée par une page (skills de son module), ou d’un agent à fiche (skills cochés) : seuls ceux-là lui
    /// sont donnés. Ceux d’une page viennent par ses consignes, ceux d’une fiche par le harnais (`given_skills`). Le
    /// harnais ne lui montre aucun des siens (personnels, de plugins, de l’espace) et la liste des skills de l’espace
    /// n’est pas ajoutée. Fixé par le cœur, jamais par l’interface.
    #[serde(skip)]
    pub given_skills_only: bool,
    /// Conversation où Alfred parle à l’utilisateur (AP-45, AP-82) : ses consignes disent quels skills sont à un agent.
    /// Le harnais lui laisse ses propres skills (refus retiré le 2026-12-22). Fixé par le cœur.
    #[serde(skip)]
    pub hands_off: bool,
    /// Conversation d’Alfred ou d’un de ses workers (AP-82) : ses consignes nomment les skills confiés à un agent
    /// (`agent_reserved`). Rien n’est refusé. Fixé par le cœur.
    #[serde(skip)]
    pub entrusts: bool,
    /// Le cœur connaît les commandes de skill de la session (`agent_outside`), pour Code Mode et les passages : toute
    /// conversation, sauf un appel unique et une page. Fixé par le cœur.
    #[serde(skip)]
    pub watched: bool,
    /// Skills confiés à un agent, à l’ouverture de la session : ses consignes les nomment.
    #[serde(skip)]
    pub reserved: Vec<crate::agents::agent_reserved::Reserved>,
    /// Dossiers des skills d’une conversation de page (`skill_modules::agent_skills`) : l’agent les lit sans demande,
    /// sans pouvoir y écrire. Leurs scripts sont dans `skill_scripts`.
    #[serde(skip)]
    pub skill_dirs: Vec<String>,
    /// Skills cochés sur la fiche de l’agent : le harnais les charge depuis leur dossier (AP-102).
    #[serde(skip)]
    pub given_skills: Vec<String>,
    /// Dossiers des skills non cochés, que Claude Code et OpenCode ferment à la lecture. Codex désactive ces
    /// skills sans fermer leurs fichiers (`codex::fence_profile` dit pourquoi).
    #[serde(skip)]
    pub closed_dirs: Vec<String>,
    /// Outils et serveurs MCP retirés par la fiche de l’agent : le harnais les ôte de sa liste (AP-102).
    #[serde(skip)]
    pub removed: crate::agents::agent_native_tools::Removed,
    /// Dossiers du poste accordés au module d’une conversation de page (`folders.rs`, choisis par l’utilisateur) :
    /// l’agent y lit et y écrit sans demande. Relus à chaque session : un accord retiré vaut dès la suivante.
    #[serde(skip)]
    pub work_dirs: Vec<String>,
    /// Agent à fiche de la conversation (AP-6) : OpenCode lance alors son serveur dans un bac à sable
    /// (`agents::opencode::enclosure`). `None` pour Alfred, Builder et les pages.
    #[serde(skip)]
    pub fenced_agent: Option<String>,
    /// Dossiers accordés par la fiche de l’agent (AP-16), lecture seule ou lecture-écriture.
    #[serde(skip)]
    pub agent_folders: Vec<crate::agents::agent_skill_fence::AgentFolder>,
}

/// Consignes du début d’une session Claude Code, avant celles d’une session neuve. Si celle-ci ne s’ouvre pas,
/// l’ancienne se reprend encore : ses consignes sont remises.
struct PreviousInstructions {
    path: PathBuf,
    text: Option<String>,
}

impl PreviousInstructions {
    fn restore(self) {
        let _ = match self.text {
            Some(text) => std::fs::write(&self.path, text),
            None => std::fs::remove_file(&self.path),
        };
    }
}

impl StartOptions {
    fn validate(&mut self) -> AppResult<()> {
        if !Path::new(&self.cwd).is_dir() {
            return Err(AppError::new(format!("Le dossier de travail de l’agent est introuvable : {}", self.cwd)));
        }
        if let Some(space) = &self.space_dir {
            if !Path::new(space).is_dir() {
                self.space_dir = None;
            }
        }
        let length = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        if length(&self.instructions) + length(&self.history) > MAX_INSTRUCTIONS_BYTES {
            return Err(AppError::new("Les consignes de l’agent sont trop longues."));
        }
        if self.instructions.as_ref().is_some_and(|text| text.trim().is_empty()) {
            self.instructions = None;
        }
        if self.history.as_ref().is_some_and(|text| text.trim().is_empty()) {
            self.history = None;
        }
        for (name, value) in [("modèle", &self.model), ("effort", &self.effort)] {
            if let Some(value) = value {
                super::simple_value(name, value)?;
            }
        }
        if let Some(owner) = &self.owner {
            super::simple_value("interface", owner)?;
        }
        if self.model.as_deref() == Some("default") {
            self.model = None;
        }
        if self.one_shot {
            self.conversation = None;
            self.resume_session_id = None;
        }
        Ok(())
    }

    /// Claude Code et Codex n’ont qu’un texte de consignes : l’historique rejoué le suit.
    fn merge_history(&mut self, provider: Provider) {
        if provider == Provider::Opencode {
            return;
        }
        if let Some(history) = self.history.take() {
            self.instructions = Some(match self.instructions.take() {
                Some(text) => format!("{text}\n\n{history}"),
                None => history,
            });
        }
    }

    /// Les consignes se fixent une seule fois, au début de la session. OpenCode et Codex les gardent ; Claude Code les
    /// demande à chaque lancement : Alfred garde celles du début, historique rejoué compris, et les lui redonne telles
    /// quelles à la reprise. Rend celles d’avant, à remettre si la session ne s’ouvre pas.
    fn keep_first_instructions(&mut self, state: &AppState) -> AppResult<Option<PreviousInstructions>> {
        let (Some(conversation), false) = (&self.conversation, self.one_shot) else { return Ok(None) };
        let path = first_instructions_file(state, conversation)?;
        let previous = PreviousInstructions { text: std::fs::read_to_string(&path).ok(), path: path.clone() };
        if self.resume_session_id.is_some() {
            match std::fs::read_to_string(&path) {
                Ok(first) => {
                    self.instructions = Some(first);
                    return Ok(None);
                }
                // Conversation commencée avant ce fichier : les consignes du jour deviennent les siennes.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        match &self.instructions {
            Some(text) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, text)?;
            }
            // Des consignes retirées qui resteraient sur le disque seraient encore lues : l’échec remonte.
            None => crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_file(&path))?,
        }
        Ok(Some(previous))
    }

    /// Qui donne les ordres (`agent_outside::RULE`) : une mission confiée vaut demande de l’utilisateur. La même règle pour
    /// tous les rôles et tous les harnais, dite ici seulement.
    fn add_outside_rule(&mut self) {
        if self.one_shot {
            return;
        }
        // Annoncer un fait, ou montrer un contenu (AP-113) : dit au même endroit, donc aux trois harnais.
        for rule in [crate::agents::agent_outside::RULE, crate::agents::api::WHICH] {
            self.instructions = Some(match self.instructions.take() {
                Some(text) if text.contains(rule) => text,
                Some(text) => format!("{text}\n\n{rule}"),
                None => rule.to_string(),
            });
        }
    }

    /// Les noms des voix de la bibliothèque (AP-169), pour les trois harnais ; rien si elle est vide.
    fn add_voices(&mut self, state: &AppState) {
        if self.one_shot || self.conversation.is_none() || self.instructions.as_ref().is_some_and(|text| text.contains("Voix : «")) {
            return;
        }
        if let Some(line) = state.port::<dyn crate::voice::api::Voices>().session_line(state) {
            self.instructions = Some(match self.instructions.take() {
                Some(text) => format!("{text}\n\n{line}"),
                None => line,
            });
        }
    }

    /// Une conversation de l’espace reçoit la liste de ses skills actifs dans ses consignes, quel que soit le harnais
    /// (fichier de `--append-system-prompt-file` pour Claude Code, consignes de Codex et d’OpenCode). Ni un appel
    /// unique, ni une page agent (sans `space_dir`) ne la reçoivent.
    fn add_skills(&mut self, catalog: &dyn crate::skills::api::SkillCatalog) {
        // Une conversation de page s’en tient aux skills de son module : pas la liste de ceux de l’espace.
        let (Some(space), Some(_), false, false) = (&self.space_dir, &self.conversation, self.one_shot, self.given_skills_only) else {
            return;
        };
        let entrusted: Vec<(String, String)> = self
            .reserved
            .iter()
            .flat_map(|owner| owner.skills.iter().map(move |skill| (skill.clone(), format!("{} (`{}`)", owner.name, owner.agent))))
            .collect();
        let granted = catalog.classic_grants(Path::new(space), &[]);
        self.skill_scripts = granted.scripts;
        self.skill_programs = granted.programs;
        self.skill_homes = granted.homes;
        self.skill_scripts.extend(self.space_scripts(catalog, Path::new(space)));
        let skills = catalog.instructions(Path::new(space), &entrusted, self.hands_off);
        if let Some(skills) = skills {
            self.instructions = Some(match self.instructions.take() {
                Some(text) => format!("{text}\n\n{skills}"),
                None => skills,
            });
        }
    }

    /// Conversation de page : les skills de son module se lisent et leurs scripts se lancent sans demande, dans
    /// chaque harnais. Rien d’autre n’est ouvert.
    fn allow_page_skills(&mut self, state: &AppState, module: &str) {
        let Ok(space) = state.space() else { return };
        let Ok(manifest) = space.module(module) else { return };
        let skills = state.port::<dyn crate::skills::api::ModuleSkills>();
        self.skill_dirs = skills
            .of_module(&space, module)
            .into_iter()
            .map(|(_, dir)| dir.to_string_lossy().to_string())
            .collect();
        self.skill_scripts = skills.page_scripts(&space, module);
        self.cli_commands = state.port::<dyn crate::functions::api::Programs>().agent_commands(state, &space, &manifest.id);
        self.work_dirs = state.port::<dyn crate::accounts::api::Folders>().list(state, module)
            .unwrap_or_default()
            .into_iter()
            .map(|folder| folder.path)
            .filter(|path| Path::new(path).is_dir())
            .collect();
    }

    /// Scripts de l’espace que l’agent n’a pas pu écrire (AP-67).
    fn space_scripts(&self, catalog: &dyn crate::skills::api::SkillCatalog, space: &Path) -> Vec<String> {
        let writable = self.roots().into_iter().map(PathBuf::from).chain(self.agent_folders.iter().filter(|folder| folder.writable).map(|folder| folder.path.clone()));
        catalog.space_scripts(space, &writable.collect::<Vec<_>>())
    }

    /// Ce que l’agent lance sans demande, hors du bac à sable.
    pub fn granted(&self) -> crate::agents::harness_commands::Granted {
        crate::agents::harness_commands::Granted {
            scripts: self.skill_scripts.clone(),
            programs: self.skill_programs.clone(),
            homes: self.skill_homes.clone(),
        }
    }

    /// Dossiers où l’agent écrit librement : son dossier, et celui de l’espace sauf en mode espace de travail.
    pub fn roots(&self) -> Vec<String> {
        let mut roots = vec![self.cwd.clone()];
        roots.extend(self.work_dirs.iter().filter(|dir| **dir != self.cwd).cloned());
        if self.autonomy != Autonomy::Workspace {
            if let Some(space) = self.space_dir.as_ref().filter(|space| **space != self.cwd) {
                roots.push(space.clone());
            }
        }
        roots
    }
}

/// Attente d’une interruption, retour au repos compris ; au-delà, l’interface ferme la session. Un harnais bloqué gardait
/// jusqu’à 30 s (Codex, et autant par sous-agent) ou 120 s (OpenCode) l’arrêt, et avec lui le message suivant.
const INTERRUPT_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// Attente de la fermeture d’un harnais ; au-delà, elle finit seule et la conversation peut repartir.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Destination des événements d’une session, avec sa poignée.
#[derive(Clone)]
pub struct Sink {
    state: Arc<AppState>,
    output: Output,
    /// Réveillé à chaque retour au repos du harnais : `agents.cancel` s’en sert de confirmation.
    rest: Arc<tokio::sync::Notify>,
    handle: String,
    /// Conversation de la session : les travaux de ses sous-agents sont gardés avec elle (AP-142). `None` pour un appel
    /// unique.
    conversation: Option<String>,
    /// Appels à `alfred plan`, dont seul le plan se montre.
    plan_calls: Arc<Mutex<PlanCalls>>,
    /// Ce que le cœur sait des commandes de skill de la session.
    watch: Option<Arc<crate::agents::agent_outside::Watch>>,
    /// Sous-agents natifs au travail : les workers de la conversation (AP-87).
    workers: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Le tour en cours tient Alfred éveillé (AP-148), jusqu’au repos du harnais ou à la fin de sa session.
    busy: Arc<Mutex<Option<crate::kernel::busy::Busy>>>,
    /// Commandes de fond de la conversation, pour relancer l’agent si elles meurent avec la session (AP-151).
    follow: Option<Arc<super::watches::Follow>>,
}

impl Sink {
    /// Le cœur lit-il chaque commande de cette session, même là où le harnais ne demande rien ?
    pub fn watched(&self) -> bool {
        self.watch.is_some()
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Le harnais s’est arrêté de lui-même : ses commandes de fond sont perdues (AP-151). Appelé avant d’annoncer leur fin.
    pub fn exited(&self) {
        self.end_tasks(super::watches::Fate::Lost, "exited");
    }

    fn end_tasks(&self, fate: super::watches::Fate, cause: &str) {
        if let Some(follow) = &self.follow {
            follow.end(&self.state, fate, cause);
        }
    }

    pub fn emit(&self, event: HarnessEvent) {
        if let HarnessEvent::Task(task) = &event {
            if let Some(follow) = &self.follow {
                follow.task(task);
            }
            if task.kind == super::event::TaskKind::Agent {
                if let Ok(mut workers) = self.workers.lock() {
                    if task.status.finished() {
                        workers.remove(&task.task_id);
                    } else {
                        workers.insert(task.task_id.clone());
                    }
                }
            }
        }
        if let HarnessEvent::Activity(activity) = &event {
            if self.plan_calls.lock().is_ok_and(|mut calls| !calls.shows(activity)) {
                return;
            }
        }
        if let HarnessEvent::Status { status } = &event {
            if let Ok(mut busy) = self.busy.lock() {
                match status {
                    SessionStatus::Responding => {
                        busy.get_or_insert_with(crate::kernel::busy::hold);
                    }
                    SessionStatus::Idle | SessionStatus::Closed => *busy = None,
                    _ => {}
                }
            }
        }
        if let Some(conversation) = &self.conversation {
            super::task_course::record(&self.state, conversation, &event);
        }
        let Ok(mut payload) = serde_json::to_value(&event) else {
            return;
        };
        if let Some(object) = payload.as_object_mut() {
            object.insert("session".into(), Value::String(self.handle.clone()));
        }
        match &self.output {
            Output::Events => self.state.emit("agent:event", payload),
            Output::Channel(send) => send(payload),
        }
        if matches!(event, HarnessEvent::Status { status: SessionStatus::Idle }) {
            self.rest.notify_waiters();
        }
    }
}

/// Tri des activités d’une session : un appel à `alfred plan` ne se montre pas. Un harnais peut annoncer l’outil avant
/// sa commande (OpenCode : démarrage sans entrée, puis entrée, puis fin) : l’activité déjà montrée reçoit alors une
/// dernière fois l’événement qui révèle la commande, pour que l’interface la retire, puis plus rien.
#[derive(Default)]
struct PlanCalls {
    shown: std::collections::HashSet<String>,
    hidden: std::collections::HashSet<String>,
}

impl PlanCalls {
    fn shows(&mut self, activity: &super::event::Activity) -> bool {
        let id = &activity.item_id;
        if self.hidden.contains(id) {
            return false;
        }
        if is_plan_call(activity) {
            self.hidden.insert(id.clone());
            // Déjà montrée : cet événement passe, l’interface le reconnaît et retire la ligne.
            return self.shown.remove(id);
        }
        self.shown.insert(id.clone());
        true
    }
}

/// Un appel au plan d’Alfred : la commande `alfred plan …` (seule ou dans `sh -lc`, `bash -lc`, `powershell -Command`…),
/// ou l’outil `alfred_plan`. Comme une liste de tâches du harnais, il ne se montre que dans le plan.
fn is_plan_call(activity: &super::event::Activity) -> bool {
    use super::event::ActivityKind;
    match activity.kind {
        ActivityKind::Command => activity.detail.as_deref().is_some_and(is_plan_command),
        ActivityKind::Tool => [Some(activity.title.as_str()), activity.detail.as_deref()]
            .into_iter()
            .flatten()
            .any(|name| matches!(name.trim(), "alfred_plan" | "mcp__alfred__plan" | "alfred.plan")),
        _ => false,
    }
}

/// `alfred plan …` derrière une éventuelle enveloppe de shell, sans autre commande avant.
pub fn is_plan_command(command: &str) -> bool {
    let mut rest = command.trim();
    // Enveloppes : `sh -lc '…'`, `/bin/zsh -lc "…"`, `powershell -NoProfile -Command "…"`, `cmd /c …`.
    loop {
        let unquoted = rest.trim_matches(|c| c == '\'' || c == '"' || c == '&' || c == ' ');
        if let Some(found) = direct_plan(unquoted) {
            return found;
        }
        let Some((program, tail)) = unquoted.split_once(char::is_whitespace) else { return false };
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
        let name = name.trim_end_matches(".exe").trim_end_matches(".cmd").trim_end_matches(".ps1");
        match name {
            "alfred" => return tail.split_whitespace().next() == Some("plan"),
            "sh" | "bash" | "zsh" | "pwsh" | "powershell" | "cmd" => {
                // Options de l’enveloppe (`-lc`, `-NoProfile`, `-Command`, `/c`) jusqu’à la commande.
                let mut tail = tail.trim_start();
                while let Some(option) = tail.split_whitespace().next().filter(|word| word.starts_with('-') || word.starts_with('/') && word.len() == 2) {
                    tail = tail[option.len()..].trim_start();
                }
                rest = tail;
            }
            _ => return false,
        }
    }
}

/// `…/alfred plan …` lancé par son chemin complet, même avec des espaces (« Application Support ») : `None` si la
/// commande ne commence pas par un chemin.
fn direct_plan(command: &str) -> Option<bool> {
    if !(command.starts_with('/') || command.starts_with('~') || command.get(1..3) == Some(":\\")) {
        return None;
    }
    let lower = command.to_ascii_lowercase();
    let (index, _) = lower.match_indices("alfred").find(|(index, _)| lower[..*index].ends_with(['/', '\\']))?;
    if command[..index].contains([';', '|', '&', '`', '$']) {
        return Some(false);
    }
    let tail = lower[index + "alfred".len()..].trim_start_matches(".exe").trim_start_matches(".cmd");
    Some(tail.starts_with(char::is_whitespace) && tail.split_whitespace().next() == Some("plan"))
}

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

#[derive(Clone)]
pub enum Driver {
    Claude(Arc<claude::Claude>),
    Codex(Arc<codex::Codex>),
    Opencode(Arc<opencode::OpenCode>),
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
    driver: Driver,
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
pub(crate) fn skill_gate(state: &AppState, conversation: &str) -> Option<crate::skills::api::Gate> {
    let entry = entry_of(state, conversation)?;
    let watch = entry.sink.watch.clone()?;
    // Les skills de la fiche se relisent : un skill coché pendant la session sert tout de suite.
    let homes = crate::agents::agent_skill_fence::skill_fence(state, conversation).map(|fence| fence.allowed).unwrap_or_default();
    Some(crate::agents::agent_outside::gate_of(&watch, homes, entry.autonomy == Autonomy::Auto))
}

/// Les mêmes gardes pour le script gardé d’un agent, lancé par une automatisation sans session (AP-97) : les skills de sa
/// fiche, relus à chaque passage, comme à l’ouverture d’une session dans le dossier de l’espace.
pub(crate) fn agent_skill_gate(state: &AppState, agent: &str) -> AppResult<crate::skills::api::Gate> {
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
    let watch = crate::agents::agent_outside::Watch::of(state, &options).ok_or_else(|| AppError::new("Les skills de l’agent sont illisibles."))?;
    Ok(crate::agents::agent_outside::gate_of(&watch, homes, crate::agents::agent_roster::passage_is_free(state, agent)))
}

/// Tour de la conversation auquel l’agent travaille (`TASK_TURN`, `MISSION_TURN`… de la coquille) ; `None` sans session.
pub fn turn_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).and_then(|entry| entry.turn.lock().ok()?.clone())
}

/// Interface qui tient la session ouverte pour `conversation` ; `None` sans session ou sans interface connue.
pub fn owner_of(state: &AppState, conversation: &str) -> Option<String> {
    entry_of(state, conversation).and_then(|entry| entry.owner.clone())
}

/// Cartes d’accord posées par Alfred (et non par le harnais), en attente de la réponse de l’utilisateur.
fn own_approvals() -> &'static Mutex<HashMap<String, tokio::sync::oneshot::Sender<String>>> {
    static PENDING: OnceLock<Mutex<HashMap<String, tokio::sync::oneshot::Sender<String>>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

/// Préfixe des cartes posées par Alfred.
const OWN_APPROVAL: &str = "alfred-";

/// Une carte d’accord posée : elle se ferme partout (conversation, pastille) quand l’attente finit, même coupée. Le
/// harnais tue une commande trop longue (10 s par défaut chez Codex) : sans cela, sa carte restait, et « Autoriser »
/// ne menait plus à rien.
struct Card<'a> {
    state: &'a AppState,
    id: String,
    sink: Option<Sink>,
}

impl Drop for Card<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = own_approvals().lock() {
            pending.remove(&self.id);
        }
        self.state.port::<dyn crate::kernel::contracts::user::Attention>().consent_closed(self.state, &self.id);
        if let Some(sink) = &self.sink {
            sink.emit(HarnessEvent::ApprovalClosed { id: self.id.clone() });
        }
    }
}

/// Réponse de `code_mode::TEST_ANSWERS` qui laisse la carte attendre [`answer_own`], sous l’identifiant
/// `alfred-essai-<conversation>`.
#[cfg(test)]
pub const TEST_WAITS: &str = "attend";

/// Pose une carte d’accord dans le tour en cours de la conversation et attend le choix de l’utilisateur (l’identifiant
/// de l’option), au plus `wait`. `None` : aucune session ouverte pour cette conversation, ou pas de réponse à temps.
/// `pill_after` : passé ce délai, la carte va aussi dans la pastille, même si Alfred est devant l’utilisateur ; elle y
/// survit à la fin du tour, qui retire celle de la conversation.
/// Dans les tests, la réponse vient de `code_mode::TEST_ANSWERS`, sans carte.
pub async fn ask_in_conversation(
    state: &AppState,
    conversation: &str,
    title: &str,
    detail: &str,
    options: Vec<super::event::ApprovalOption>,
    wait: std::time::Duration,
    pill_after: Option<std::time::Duration>,
) -> Option<String> {
    #[cfg(test)]
    let waits = {
        let answer = crate::skills::api::TEST_ANSWERS
            .lock()
            .ok()
            .and_then(|answers| answers.iter().find(|(asked, _)| *asked == conversation).map(|(_, answer)| answer.to_string()));
        match answer {
            Some(answer) if answer != TEST_WAITS => return Some(answer),
            answer => answer.is_some(),
        }
    };
    #[cfg(not(test))]
    let waits = false;
    let sink = entry_of(state, conversation).map(|entry| entry.sink.clone());
    if sink.is_none() && !waits {
        return None;
    }
    let id = if waits { format!("{OWN_APPROVAL}essai-{conversation}") } else { format!("{OWN_APPROVAL}{}", uuid::Uuid::new_v4().simple()) };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    own_approvals().lock().ok()?.insert(id.clone(), sender);
    let card = Card { state, id, sink };
    // L’utilisateur n’est peut-être pas dans Alfred : la carte est doublée dans la pastille (AP-5).
    let choices: Vec<_> = options.iter().map(|option| crate::kernel::contracts::user::ConsentOption { id: &option.id, label: &option.label, kind: option.kind }).collect();
    let mirror = |always: bool| {
        state.port::<dyn crate::kernel::contracts::user::Attention>().ask_consent(state, crate::kernel::contracts::user::Consent { conversation, id: &card.id, title, detail, options: &choices }, always)
    };
    let in_pill = mirror(false);
    if let Some(sink) = &card.sink {
        sink.emit(HarnessEvent::Approval {
            request: super::event::ApprovalRequest { id: card.id.clone(), title: title.into(), detail: Some(detail.into()), options: options.clone(), in_pill },
        });
    }
    // Un script qui attend cette carte garde ses 60 s de calcul.
    let _pause = state.port::<dyn crate::skills::api::CodeMode>().pause(wait);
    let started = std::time::Instant::now();
    let mut receiver = receiver;
    if let Some(after) = pill_after.filter(|after| *after < wait) {
        if let Ok(answer) = tokio::time::timeout(after, &mut receiver).await {
            return answer.ok();
        }
        mirror(true);
    }
    tokio::time::timeout(wait.saturating_sub(started.elapsed()), receiver).await.ok().and_then(Result::ok)
}

/// Réponse attendue à une carte posée par Alfred hors d’une conversation (étape « Demander à l’utilisateur » d’une
/// automatisation, A-30) ; même registre que les cartes d’accord, rempli par `answer_own`. Inscrite avant que la carte
/// ne se montre, pour qu’une réponse rapide ne se perde pas ; retirée du registre quand elle tombe.
pub struct OwnWait {
    id: String,
    receiver: Option<tokio::sync::oneshot::Receiver<String>>,
}

impl OwnWait {
    /// La réponse, au plus `wait` ; rien au-delà.
    pub async fn answer(mut self, wait: std::time::Duration) -> Option<String> {
        let receiver = self.receiver.take()?;
        tokio::time::timeout(wait, receiver).await.ok().and_then(Result::ok)
    }
}

impl Drop for OwnWait {
    fn drop(&mut self) {
        if let Ok(mut pending) = own_approvals().lock() {
            pending.remove(&self.id);
        }
    }
}

/// Inscrit l’attente de la réponse à la carte `id`.
pub fn expect_own(id: &str) -> Option<OwnWait> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    own_approvals().lock().ok()?.insert(id.to_string(), sender);
    Some(OwnWait { id: id.to_string(), receiver: Some(receiver) })
}

/// Répond à une carte d’accord d’Alfred depuis ailleurs que la conversation (la pastille, AP-5).
pub fn answer_own(approval: &str, option: &str) {
    let sender = own_approvals().lock().ok().and_then(|mut pending| pending.remove(approval));
    if let Some(sender) = sender {
        let _ = sender.send(option.to_string());
    }
}

/// La carte `approval` attend-elle sa réponse ? Pour les essais.
#[cfg(test)]
pub fn own_waits(approval: &str) -> bool {
    own_approvals().lock().is_ok_and(|pending| pending.contains_key(approval))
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
        crate::kernel::adapters::best_effort::remove_file(&path);
    }
}

pub fn write_prompt(state: &AppState, handle: &str, prompt: &str) -> AppResult<PathBuf> {
    let path = prompt_file(state, handle);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, prompt)?;
    Ok(path)
}

/// Réglages d’une session Claude Code (`--settings`), retirés avec elle.
pub fn write_settings(state: &AppState, handle: &str, settings: &str) -> AppResult<PathBuf> {
    let path = prompt_file(state, handle).with_extension("settings.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, settings)?;
    Ok(path)
}

fn forget(state: &AppState, handle: &str) {
    crate::kernel::adapters::best_effort::remove_file(&prompt_file(state, handle));
    crate::kernel::adapters::best_effort::remove_file(&prompt_file(state, handle).with_extension("settings.json"));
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
        Provider::Claude => claude::Claude::start(launch).map(Driver::Claude),
        Provider::Codex => codex::Codex::start(launch).await.map(Driver::Codex),
        Provider::Opencode => opencode::OpenCode::start(launch).await.map(Driver::Opencode),
    };
    let driver = match opened {
        Ok(driver) => driver,
        Err(error) => {
            crate::kernel::adapters::best_effort::remove_file(&prompt_file(state, &handle));
            if let Some(previous) = previous_instructions {
                previous.restore();
            }
            if let (Some(token), Ok(mut tokens)) = (&token, state.agent_tokens.lock()) {
                tokens.remove(token);
            }
            return Err(error);
        }
    };
    let session_id = match &driver {
        Driver::Claude(_) => None,
        Driver::Codex(codex) => codex.session_id(),
        Driver::Opencode(opencode) => Some(opencode.session_id()),
    };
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
    match (&entry.driver, steer) {
        (Driver::Claude(claude), false) => claude.send(&text, &files, client_id.as_deref()),
        (Driver::Codex(codex), false) => codex.send(&text, &files, client_id.as_deref()).await,
        (Driver::Codex(codex), true) => codex.steer(&text, &files, client_id.as_deref()).await,
        // Claude Code prend le message entre deux étapes et poursuit sa tâche (voir `Claude::steer`).
        (Driver::Claude(claude), true) => claude.steer(&text, &files, client_id.as_deref()),
        (Driver::Opencode(opencode), false) => opencode.send(&text, &files, client_id.as_deref()).await,
        // OpenCode le donne au modèle entre deux étapes de l’exécution en cours (voir `OpenCode::steer`).
        (Driver::Opencode(opencode), true) => opencode.steer(&text, &files, client_id.as_deref()).await,
    }?;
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
    match &entry(&handle)?.driver {
        Driver::Claude(claude) => claude.answer(&approval, &option),
        Driver::Codex(codex) => codex.answer(&approval, &option),
        Driver::Opencode(opencode) => opencode.answer(&approval, &option).await,
    }?;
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
    let asked = crate::kernel::blocking::spawn(async move {
        match driver {
            Driver::Claude(claude) => claude.cancel(),
            Driver::Codex(codex) => codex.cancel().await,
            Driver::Opencode(opencode) => opencode.cancel().await,
        }
    });
    let accepted = match tokio::time::timeout_at(limit, asked).await {
        Ok(answer) => answer.map_err(|_| gone())??,
        Err(_) => {
            log::warn!("Agent : arrêt non confirmé après {} s, sa session se ferme.", INTERRUPT_WAIT.as_secs());
            // Codex et OpenCode ont un serveur commun aux conversations : la suivante en lance un neuf.
            match &entry.driver {
                Driver::Claude(_) => {}
                Driver::Codex(codex) => codex.set_aside(),
                Driver::Opencode(opencode) => opencode.set_aside(),
            }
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
    match &entry(&handle)?.driver {
        Driver::Claude(claude) => claude.stop_task(&task).await,
        Driver::Codex(codex) => codex.stop_task(&task).await,
        Driver::Opencode(opencode) => opencode.stop_task(&task).await,
    }?;
    Ok(Value::Null)
}

/// Fin de la sortie d’une commande de fond (`AgentTask.output`), lue dans le fichier que le harnais a annoncé. Avec
/// `known` (taille déjà lue), répond quand la sortie change, ou après `task_output::WAIT` : l’interface n’a pas de
/// minuterie.
async fn task_output(args: &Value) -> AppResult<Value> {
    let handle: String = arg(args, "handle")?;
    let task: String = arg(args, "taskId")?;
    super::simple_value("tâche", &task)?;
    let path = match &entry(&handle)?.driver {
        Driver::Claude(claude) => claude.task_output(&task),
        Driver::Opencode(opencode) => opencode.task_output(&task),
        Driver::Codex(_) => None,
    };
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
    let closing = crate::kernel::blocking::spawn(async move {
        match driver {
            Driver::Claude(claude) => tokio::task::spawn_blocking(move || claude.close()).await,
            Driver::Codex(codex) => tokio::task::spawn_blocking(move || codex.close()).await,
            Driver::Opencode(opencode) => {
                opencode.close().await;
                Ok(())
            }
        }
    });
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
        Box::new(move || match &entry.driver {
            Driver::Claude(claude) => claude.close(),
            Driver::Codex(codex) => codex.close(),
            Driver::Opencode(opencode) => opencode.stop_now(),
        })
    });
    crate::platform::process_tree::all_at_once(sessions.collect());
    crate::platform::process_tree::all_at_once(vec![Box::new(opencode::shutdown), Box::new(codex::shutdown)]);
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

