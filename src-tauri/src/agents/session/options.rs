//! Les options d’une session : ce que demande l’interface, ce que le cœur y ajoute, les consignes gardées d’une reprise.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::{first_instructions_file, Autonomy, MAX_INSTRUCTIONS_BYTES};
use crate::agents::adapters::{folders, instruction_files};
use super::super::Provider;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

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
            || super::super::content::is_image(&self.path)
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
pub(super) struct PreviousInstructions {
    path: PathBuf,
    text: Option<String>,
}

impl PreviousInstructions {
    pub(super) fn restore(self) {
        let _ = match self.text {
            Some(text) => instruction_files::keep(&self.path, &text),
            None => instruction_files::discard(&self.path),
        };
    }
}

impl StartOptions {
    pub(super) fn validate(&mut self) -> AppResult<()> {
        if !folders::is_folder(&self.cwd) {
            return Err(AppError::new(format!("Le dossier de travail de l’agent est introuvable : {}", self.cwd)));
        }
        if let Some(space) = &self.space_dir {
            if !folders::is_folder(space) {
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
                super::super::simple_value(name, value)?;
            }
        }
        if let Some(owner) = &self.owner {
            super::super::simple_value("interface", owner)?;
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
    pub(super) fn merge_history(&mut self, provider: Provider) {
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
    pub(super) fn keep_first_instructions(&mut self, state: &AppState) -> AppResult<Option<PreviousInstructions>> {
        let (Some(conversation), false) = (&self.conversation, self.one_shot) else { return Ok(None) };
        let path = first_instructions_file(state, conversation)?;
        let previous = PreviousInstructions { text: instruction_files::kept(&path).ok(), path: path.clone() };
        if self.resume_session_id.is_some() {
            match instruction_files::kept(&path) {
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
                instruction_files::keep(&path, text)?;
            }
            // Des consignes retirées qui resteraient sur le disque seraient encore lues : l’échec remonte.
            None => crate::kernel::best_effort::missing_ok(instruction_files::discard(&path))?,
        }
        Ok(Some(previous))
    }

    /// Qui donne les ordres (`agent_outside::RULE`) : une mission confiée vaut demande de l’utilisateur. La même règle pour
    /// tous les rôles et tous les harnais, dite ici seulement.
    pub(super) fn add_outside_rule(&mut self) {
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
    pub(super) fn add_voices(&mut self, state: &AppState) {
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
    pub(super) fn add_skills(&mut self, catalog: &dyn crate::skills::api::SkillCatalog) {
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
    pub(super) fn allow_page_skills(&mut self, state: &AppState, module: &str) {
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
            .filter(|path| folders::is_folder(path))
            .collect();
    }

    /// Scripts de l’espace que l’agent n’a pas pu écrire (AP-67).
    pub(super) fn space_scripts(&self, catalog: &dyn crate::skills::api::SkillCatalog, space: &Path) -> Vec<String> {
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
