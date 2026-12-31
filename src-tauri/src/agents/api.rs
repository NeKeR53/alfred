//! Les agents : harnais, fiches, conversations, missions, délégués.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn agents::api::…>()` (`docs/domaines.md`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;

pub mod scripts;
pub mod shell;
pub mod skill_files;

pub use shell::{Granted, Shell};

/// Une fiche d’agent lisible, vue comme responsable d’automatisations.
#[derive(Debug, Clone)]
pub struct Responsible {
    pub id: String,
    /// Un agent fourni d’office ne répond d’aucune automatisation par sa fiche.
    pub built_in: bool,
    /// Automatisations que la fiche nomme.
    pub triggers: Vec<String>,
}

/// Une automatisation qui dépend d’un agent, et pourquoi.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dependency {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub continuous: bool,
    /// `owner` : il en répond ; `script` : elle lance un script de son carnet ; `launch` : son script le lance ;
    /// `card` : sa fiche la nomme.
    pub because: Vec<&'static str>,
}

/// Ce qu’un retrait change sur une automatisation, et de quoi le défaire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub id: String,
    pub name: String,
    pub before: Value,
    pub after: Value,
}

/// Les automatisations de l’espace, vues par les agents qui en répondent. Ce que les agents attendent de qui les tient.
pub trait Assignments: Send + Sync {
    /// `(id, nom)`.
    fn names(&self, state: &AppState) -> AppResult<Vec<(String, String)>>;
    /// La liste montrée à un agent : sans secret ni adresse d’appel.
    fn list(&self, state: &AppState) -> AppResult<Value>;
    /// Échecs pas encore vus, par responsable.
    fn unseen_failures(&self, state: &AppState, agents: &[Responsible]) -> HashMap<String, usize>;
}

/// Les automatisations d’un agent qu’on retire : elles passent au repreneur ou en pause, jamais effacées.
pub trait Handover: Send + Sync {
    /// Celles qui dépendent de `agent` ; `card` : celles que nomme sa fiche. Se lit avant que la fiche parte.
    fn dependencies(&self, state: &AppState, space: &Space, agent: &str, card: &[String]) -> AppResult<Vec<Dependency>>;
    /// Passe `depending` au repreneur (scripts renommés selon `renames`), ou les met en pause sans lui.
    fn hand_over(&self, state: &AppState, space: &Space, heir: Option<&str>, depending: &[Dependency], renames: &HashMap<String, String>) -> AppResult<Vec<Moved>>;
    /// Rend les automatisations comme avant le retrait ; dit celles qui sont laissées telles quelles.
    fn take_back(&self, state: &AppState, space: &Space, moved: &[Moved]) -> AppResult<Vec<String>>;
    /// Coupe le passage en cours de ces automatisations ; rend celles qui tournaient.
    fn stop_all<'a>(&'a self, state: &'a Arc<AppState>, space: &'a Space, ids: &'a [String]) -> BoxFuture<'a, Vec<String>>;
}

/// Les fiches des agents, et l’agent d’une conversation.
pub trait Roster: Send + Sync {
    /// Alfred, Builder, puis les fiches de l’espace.
    fn all(&self, state: &AppState) -> AppResult<Vec<Agent>>;
    fn find(&self, state: &AppState, id: &str) -> AppResult<Option<Agent>>;
    /// La fiche, si l’agent peut travailler ; sinon l’erreur dit pourquoi.
    fn usable(&self, state: &AppState, id: &str) -> AppResult<Agent>;
    /// Les agents de métier à qui confier une demande.
    fn routable(&self, state: &AppState) -> AppResult<Vec<Routable>>;
    /// Agent d’une conversation, Alfred sinon.
    fn agent_of(&self, state: &AppState, conversation: &str) -> String;
    fn bind_delegate(&self, state: &AppState, conversation: &str, agent: &str) -> AppResult<()>;
    /// Sources de mémoire des agents : identifiant et nom.
    fn memory_sources(&self, state: &AppState) -> Vec<(String, String)>;
    /// Pourquoi cet agent ne peut pas tenir une automatisation. Lit la fiche dans l’espace, sans la base.
    fn automation_problem(&self, state: &AppState, space: &Space, id: &str) -> AppResult<Option<String>>;
    /// Qui reprend le travail d’un agent retiré.
    fn successor(&self, state: &AppState, id: &str) -> String;
    /// Mode d’autorisations appliqué à une conversation enregistrée.
    fn applied_autonomy(&self, state: &AppState, conversation: &Value) -> Option<String>;
}

/// Ce qu’un module dit de ses agents dans `module.json` et dans ses réglages (`module_agent`).
pub trait ModuleAgents: Send + Sync {
    /// Harnais, modèle et effort propres au module ; `None` s’il n’en a pas.
    fn module_harness(&self, state: &AppState, module: &str) -> Option<Harness>;
    /// Ce que `check` dit de `agent` dans `module.json`.
    fn agent_problems(&self, agent: &crate::space::api::ModuleAgent) -> Vec<String>;
}

/// Les sessions des harnais : leur tour, leur dossier, ce que leurs commandes peuvent lancer, les fichiers qu’elles citent.
pub trait Sessions: Send + Sync {
    /// Harnais, modèle et effort de la session ouverte ; `None` sans session.
    fn harness_of(&self, state: &AppState, conversation: &str) -> Option<Harness>;
    fn turn_of(&self, state: &AppState, conversation: &str) -> Option<String>;
    fn cwd_of(&self, state: &AppState, conversation: &str) -> Option<String>;
    /// Ce qu’il faut pour lancer une commande de skill comme la session ouverte ; `None` sans session surveillée.
    fn skill_watch(&self, state: &AppState, conversation: &str) -> Option<SkillWatch>;
    /// La même chose pour le script gardé d’un agent, sans session.
    fn agent_skill_watch(&self, state: &AppState, agent: &str) -> AppResult<SkillWatch>;
    /// Chemin complet et taille d’un fichier cité par un agent.
    fn file_to_show(&self, reference: &str) -> AppResult<(PathBuf, u64)>;
    /// Chemin complet d’une image citée par un agent, si elle peut s’afficher.
    fn image_to_show(&self, reference: &str) -> AppResult<PathBuf>;
}

/// Les conversations gardées. Chaque lecture prend la base d’Alfred.
pub trait Conversations: Send + Sync {
    /// La conversation entière ; `None` si elle n’existe pas, ou pas dans `space`.
    fn saved(&self, state: &AppState, id: &str, space: Option<&str>) -> Option<Value>;
    /// Celles de l’espace dont le dernier tour est noté « en cours », la plus ancienne d’abord.
    fn running(&self, state: &AppState, space: &str) -> AppResult<Vec<Running>>;
}

/// Une conversation dont le dernier tour est noté « en cours ».
pub struct Running {
    pub id: String,
    /// La conversation sans ses tours.
    pub header: Value,
    pub data: Value,
}

/// Les accords demandés à l’utilisateur dans une conversation.
pub trait Approvals: Send + Sync {
    /// « Accord à chaque action ».
    fn strict(&self, state: &AppState, conversation: &str) -> bool;
    /// Note au Journal un accord et sa raison.
    fn record(&self, state: &AppState, conversation: &str, subject: &str, reason: &str);
    /// Pose une carte dans la conversation et attend l’option choisie ; `None` sans session ou sans réponse à temps.
    #[allow(clippy::too_many_arguments)]
    fn ask<'a>(
        &'a self,
        state: &'a AppState,
        conversation: &'a str,
        title: &'a str,
        detail: &'a str,
        options: Vec<ApprovalOption>,
        wait: Duration,
        pill_after: Option<Duration>,
    ) -> BoxFuture<'a, Option<String>>;
    /// Inscrit tout de suite l’attente de la carte `id`, posée hors d’une conversation.
    fn expect(&self, id: &str) -> Option<PendingAnswer>;
    /// Répond à une carte d’Alfred depuis ailleurs que sa conversation.
    fn answer(&self, approval: &str, option: &str);
}

/// Les tâches confiées à d’autres agents, et ce qui les relance.
pub trait Delegations: Send + Sync {
    /// La coordinatrice en haut de la chaîne d’un délégué.
    fn root_coordinator(&self, state: &AppState, conversation: &str) -> Option<String>;
    /// La coordinatrice qui a confié sa tâche à cette conversation, si quelqu’un peut lui répondre : ni page, ni délégué.
    fn answering_coordinator(&self, state: &AppState, conversation: &str) -> Option<String>;
    fn is_delegate(&self, state: &AppState, conversation: &str) -> bool;
    fn task_title(&self, state: &AppState, task: &str) -> Option<String>;
    /// Le tour qui a confié la tâche.
    fn task_turn(&self, state: &AppState, task: &str) -> Option<String>;
    /// Fin d’un passage d’automatisation : ses tâches encore au travail s’arrêtent. Rend leur nombre.
    fn passage_ended(&self, state: &AppState, conversation: &str) -> usize;
    /// Les refus du passage qui finit, pour son compte rendu.
    fn take_refusals(&self, conversation: &str) -> Option<String>;
    /// Ce message entre agents informe son destinataire ou lui rend une réponse.
    fn lateral_informs(&self, state: &AppState, message: &str) -> bool;
    /// Un module a publié un événement : les suivis qui l’attendent partent.
    fn event_published(&self, space: &Space, event: &str, payload: &Value);
}

/// Ce que le fil d’Alfred garde des échanges entre agents et avec l’utilisateur.
pub trait Traces: Send + Sync {
    /// `source` : ce qui a déclenché l’échange.
    fn record(&self, state: &AppState, kind: Kind, from: &str, to: &str, text: &str, source: Option<&str>);
    /// Comme `record`, sous un identifiant déjà connu de l’appelant.
    #[allow(clippy::too_many_arguments)]
    fn record_as(&self, state: &AppState, id: &str, kind: Kind, from: &str, to: &str, text: &str, source: Option<&str>);
    fn record_asked(&self, state: &AppState, from: &str, conversation: &str, text: &str, source: Option<&str>);
    /// Les questions posées depuis `since` lisibles dans le fil d’Alfred : identifiant et texte.
    fn asked_since(&self, state: &AppState, since: i64) -> AppResult<Vec<(String, String)>>;
    fn mark_said(&self, state: &AppState, id: &str, say: &str) -> AppResult<()>;
}

/// Ce qu’un agent fait hors d’une conversation : ses scripts gardés, et les pages qui ont un agent.
pub trait Runs: Send + Sync {
    /// Fichier d’un script gardé ; l’erreur dit ce qui manque.
    fn script_file(&self, space: &Space, reference: &str) -> AppResult<PathBuf>;
    /// Forme gardée d’un script nommé par un agent.
    fn qualify_script(&self, space: &Space, caller: &str, reference: &str) -> String;
    /// Pourquoi le script gardé ne peut pas tourner, ou `None`.
    fn script_problem(&self, space: &Space, reference: &str) -> Option<String> {
        self.script_file(space, reference).err().map(|error| error.message)
    }
    /// Lance le script : sa sortie, et les modules lus.
    fn run_script<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        space: &'a Space,
        reference: &'a str,
        scope: AgentScope,
        input: Value,
    ) -> BoxFuture<'a, (AppResult<Value>, Vec<String>)>;
    /// Les scripts gardés proposés par la page Automatisations, un groupe par agent.
    fn script_catalog(&self, state: &AppState, space: &Space) -> Vec<Value>;
    /// Ce qui ne va pas dans la déclaration d’une page agent. `exists` : la fonction d’un autre module existe.
    fn page_problems(&self, page: &PageCheck<'_>, exists: &dyn Fn(&str, &str) -> bool) -> Vec<String>;
    /// L’agent d’une page pour une conversation neuve d’automatisation, figé pour elle. Prend la base d’Alfred.
    fn prepare_page_run(&self, state: &AppState, space: &Space, reference: &str, conversation: &str) -> AppResult<AutomationPage>;
    /// Les conversations d’une page renommée ou déplacée la suivent.
    fn carry_page_conversations(&self, state: &AppState, space: &Space, rename: &dyn Fn(&str) -> Option<String>) -> AppResult<()>;
    /// Le module `source` a fusionné dans `target` : ses pages agent et ses périmètres suivent. Prend la base d’Alfred.
    fn module_merged(&self, state: &AppState, space: &Space, source: &str, target: &str) -> AppResult<()>;
}

/// L’attente d’une réponse déjà inscrite : appelée avec la durée, elle rend l’option choisie. Lâchée, elle se retire.
pub type PendingAnswer = Box<dyn FnOnce(Duration) -> BoxFuture<'static, Option<String>> + Send>;

/// Les gardes du shell d’un agent : ce qu’une commande de skill lancée pour lui a le droit d’être.
pub struct SkillWatch {
    pub watch: Arc<Watch>,
    /// Dossiers des skills de sa fiche.
    pub homes: Vec<PathBuf>,
    /// Il décide seul, sans demande.
    pub free: bool,
}

/// Ce que la vérification d’une page agent lit de son module et d’elle.
pub struct PageCheck<'a> {
    pub module: &'a str,
    /// Fonctions que le module déclare.
    pub functions: Vec<&'a str>,
    /// La page est dans une section du menu.
    pub in_tab: bool,
    /// La page suit les comptes d’un service.
    pub per_instance: bool,
    pub agent: &'a AgentPageDecl,
}

/// Une valeur d’option de harnais (modèle, effort) sans rien qui puisse sortir de son argument.
pub fn simple_value(name: &str, value: &str) -> AppResult<()> {
    let valid = !value.is_empty()
        && value.len() <= 200
        && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/' | '[' | ']'));
    if valid {
        Ok(())
    } else {
        Err(AppError::new(format!("Option d’agent invalide : {name}.")))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Claude,
    Codex,
    Opencode,
}

/// Les identifiants des harnais ([`Provider::id`]).
pub(crate) const PROVIDERS: [&str; 3] = ["claude", "codex", "opencode"];

impl Provider {
    /// Identifiant du harnais, celui que gardent les conversations et les tâches déléguées.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    /// Nom affiché du harnais.
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Opencode => "OpenCode",
        }
    }

    /// Nom affiché d’un identifiant de harnais ; inconnu, il se dit tel quel.
    pub fn label_of(id: &str) -> &str {
        [Self::Claude, Self::Codex, Self::Opencode].into_iter().find(|provider| provider.id() == id).map_or(id, |provider| provider.label())
    }
}

/// Liberté d’action de l’agent.
///
/// - `ask` : libre dans ses dossiers, une carte d’accord pour le reste (page Agent, par défaut) ;
/// - `strict` : une carte d’accord à chaque écriture et chaque commande ;
/// - `auto` : le mode **complet** — l’agent fait ce qu’il veut, sans aucune demande ;
/// - `workspace` : le mode **espace de travail** — l’agent n’agit que dans son dossier de travail, sans demande ;
///   tout ce qui en sortirait est refusé, jamais proposé.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Autonomy {
    #[default]
    Ask,
    Strict,
    Auto,
    Workspace,
}

/// Harnais, modèle et effort d’un agent. Ce qui manque revient au choix par défaut : pour une session, le modèle et
/// l’effort par défaut du CLI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Harness {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ApprovalOption {
    pub id: String,
    pub label: String,
    pub kind: OptionKind,
}

impl ApprovalOption {
    pub fn new(id: &str, label: &str, kind: OptionKind) -> Self {
        Self { id: id.into(), label: label.into(), kind }
    }
}

/// Ce que le cœur sait d’une session pour lancer ses commandes de skill.
#[derive(Debug, Clone)]
pub struct Watch {
    pub(crate) cwd: PathBuf,
    pub(crate) shell: Shell,
    pub(crate) granted: Granted,
}

impl Watch {
    /// Ce que la session lance sans demande : les commandes des skills accordés.
    pub fn granted(&self) -> &Granted {
        &self.granted
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub fn shell(&self) -> Shell {
        self.shell
    }
}

pub const ALFRED: &str = "alfred";

pub const BUILDER: &str = "builder";

/// Ce que l’interface écoute pour relire la liste.
pub const CHANGED: &str = "roster:changed";

/// Alfred ou Builder : fournis d’office, sans dossier dans l’espace.
pub fn built_in_id(id: &str) -> bool {
    id == ALFRED || id == BUILDER
}

/// Fiche d’un agent, telle qu’elle est rangée dans `agent.json` (les consignes à part, dans `instructions.md`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Definition {
    pub id: String,
    pub name: String,
    /// La mission, en une phrase.
    pub mission: String,
    /// Icône de son métier (`agentIcons.json`) ; absente : tirée de son nom et de sa mission (`Definition::icon`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Couleur de l’agent (D-722), une teinte d’identité de socle-ui ; absente : la couleur de l’app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hue: Option<String>,
    /// Skills que l’agent peut utiliser, par leur nom : ceux de l’espace, puis ceux du poste (`skills::skills_named`).
    pub skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Limites d’une fiche écrite avant AP-95 : lues, jamais réécrites. Ses consignes les reprennent (`old_limits`).
    #[serde(skip_serializing)]
    pub without_asking: Option<Vec<String>>,
    /// Cases « Accès à Alfred » d’une fiche écrite avant AP-100 : lues pour le micro (`microphone`), jamais réécrites.
    #[serde(skip_serializing)]
    pub capabilities: Option<Vec<String>>,
    /// Modules avec lesquels il travaille (AP-100), par leur identifiant : un guide, ils ne ferment rien.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<String>,
    /// Mode de permission du harnais (« Autorisations », AP-100) : `ask`, `auto`, `strict` ou `workspace`. Absent : celui
    /// d’Alfred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<String>,
    /// « Accès au micro ». Toujours connu après la lecture (`read_custom`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microphone: Option<bool>,
    /// Outils (`agent_native_tools::TOOLS`) et serveurs MCP retirés à l’agent par son harnais (AP-102). Vides : il a tout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_tools: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_servers: Vec<String>,
    /// Automatisations agentiques de l’espace qui le lancent.
    pub triggers: Vec<String>,
}

/// Une fiche, ses consignes, et ce que le poste en sait.
#[derive(Debug, Clone)]
pub struct Agent {
    pub definition: Definition,
    pub instructions: String,
    pub built_in: bool,
    /// `user`, `agent`, ou `alfred` pour un agent fourni d’office.
    pub created_by: String,
    /// Fiche illisible : la raison.
    pub error: Option<String>,
}

/// Un agent à qui confier une demande : identifiant, nom, mission, et ce que couvrent ses skills.
pub struct Routable {
    pub id: String,
    pub name: String,
    pub mission: String,
    pub skills: Vec<String>,
}

/// Celui qui fait un travail sans agent de métier : un délégué d’Alfred.
pub const WORKER: &str = "worker";

/// Celui à qui parle la voix.
pub const USER: &str = "user";

/// Nature d’une trace, celle que la vue montre (`AgentMessage` de socle-ui).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Question,
    Information,
    Answer,
    MissionRequest,
    MissionReport,
    /// Travail qu’Alfred confie, à un agent ou à un worker (AP-46).
    Mission,
    /// Phrase dite à voix haute à l’utilisateur (AP-66), écrite nulle part ailleurs.
    Spoken,
    /// Question posée à l’utilisateur par `ask_user` (AP-159).
    Asked,
}

/// Sépare « <agent>/scripts/<nom>.ts » ; `None` : ce n’est pas un script gardé (« module/fonction »).
pub fn parse(reference: &str) -> Option<(&str, &str)> {
    reference.split_once('/').filter(|(agent, path)| valid_id(agent) && path.starts_with("scripts/") && path.ends_with(".ts"))
}

pub use crate::space::api::AgentPageDecl;
pub use crate::kernel::contracts::user::ConsentKind as OptionKind;

/// Agent d’une page qu’une automatisation appelle : la page déclarée dans `module.json` (`agent`), ou une page qui
/// place des conversations (`agents.create` du SDK), dont l’agent est celui de sa dernière conversation. Rend le titre
/// de la page, son harnais, son modèle et son effort prévus, et l’agent à figer pour une conversation neuve (`None` :
/// la déclaration de `module.json`, relue à chaque session).
pub struct AutomationPage {
    pub title: String,
    pub declared: Value,
    pub(crate) spec: Option<(String, String, String)>,
}

pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if cleaned.is_empty() {
        "fichier".to_string()
    } else if crate::kernel::space::windows_reserved(&cleaned) {
        // `CON.txt`, `nul.png`… ne peuvent pas être créés sous Windows.
        format!("_{}", cleaned.chars().take(119).collect::<String>())
    } else {
        cleaned.chars().take(120).collect()
    }
}

/// Raison notée pour une écriture sans carte, hors d’« Accord à chaque action ».
pub const FREE_REASON: &str = "sans carte, l’autonomie de la conversation ne la demande pas";

/// Laquelle prendre, partout où un agent apprend à parler à l’utilisateur : l’aide de `notify` et de `ask_user`, les
/// chartes, un passage, la pastille.
pub const WHICH: &str = "Annoncer un fait : `alfred notify \"<titre>\"`, une carte courte. Montrer un contenu (mail, ticket, document, image), ou répondre à « montre », « affiche », « ouvre », « lis-moi » : `alfred ask_user \"<titre>\" --show \"<le texte entier en Markdown, ou le chemin d’un fichier>\"`. S’il vient de demander à le voir, Alfred l’ouvre en grand tout de suite et la réponse dit `opened: true` ; sinon il l’annonce, et il l’ouvre quand il veut. Ne dis qu’il est ouvert que si `opened` est vrai. Une question s’affiche aussitôt devant lui : elle a toujours ses choix, ou finit par « ? ». Pas de question de politesse (« Autre chose ? », « Ça vous va ? ») : une réponse dont la dernière phrase finit par « ? » devient une question à laquelle il doit répondre. Il veut l’entendre (« raconte », « à voix haute ») : ajoute `--say \"<tes mots>\"`, ou, pour une phrase, marque-la `<say aloud>…</say>` dans ta réponse écrite.";

/// La consigne, écrite une fois : la pastille et la charte d’un agent la donnent.
pub const INSTRUCTION: &str = "Commence ta réponse finale par une ligne que l’utilisateur ne voit pas : `<!-- sujet : Icônes des agents | Vous avez demandé des icônes sans fond. -->`. Avant la barre, ce dont tu parles en 2 à 5 mots, sans verbe ni ponctuation finale ; après la barre, une phrase qui résume sa demande, en le vouvoyant ; le tout dans sa langue. Garde le même sujet pour la suite d’une même demande, et, au retour d’une mission, celui de la demande d’origine. Ne parle jamais de cette ligne ; elle ne compte pas dans la longueur de ta réponse.";

/// Demande à la coquille : arrêter le tour de cette conversation, et dire s’il tournait.
pub const STOP_REQUEST: &str = "pill:stop";

/// Ce que `notify --failed` rend à un agent de fond.
pub fn failure_answer() -> serde_json::Value {
    json!({ "shown": true, "failed": true, "next": "Le passage est noté en échec avec cette cause. Termine ton tour, sans rien ajouter." })
}

/// Ce que `notify` rend à un agent de fond.
pub fn told_answer(content: bool) -> serde_json::Value {
    let next = if content {
        "Alfred le montre à l’utilisateur ; « Ouvrir » lui montre le contenu en grand. Rien à attendre, ne le répète pas."
    } else {
        "Alfred le montre à l’utilisateur. Ne le répète pas."
    };
    json!({ "shown": true, "told": true, "next": next })
}
