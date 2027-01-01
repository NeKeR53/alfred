//! Ce qu’est une automatisation : déclencheur, action, étapes, supervision.

use crate::agents::api::Runs;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use super::adapters::store::load;
use super::cron::Cron;
use super::instant;
use super::calendar;
use super::adapters::files;

/// Ce qui lance l’automatisation. L’exécution manuelle (« Exécuter maintenant ») vaut pour toutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// Planning cron, en heure locale, tant qu’Alfred est ouvert.
    Cron { cron: String },
    /// Appel HTTP local `http://127.0.0.1:<port>/automations/<id>`, avec le secret : un service (webhook) ou un
    /// autre processus du poste (`curl`).
    Webhook,
    /// Un script ou une fonction de l’espace, par le SDK : `automations.trigger("<id>", event)`.
    Script,
    /// Un état partagé change (`states.rs`) : « module/etat », avec ses paramètres et son compte. Active, elle compte
    /// comme abonnée : le fournisseur rafraîchit l’état même sans page ouverte (`state_refresh.rs`).
    State {
        state: String,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        params: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance: Option<String>,
    },
    /// En continu (A-35) : tant qu’Alfred est ouvert, l’action repart dès que le passage d’avant finit
    /// (`automations/listening.rs`).
    Continuous,
    /// Une seule fois (A-37), à cet instant ; `lateMinutes` : au-delà de ce retard, elle est abandonnée.
    Once {
        at: String,
        #[serde(default, rename = "lateMinutes", skip_serializing_if = "Option::is_none")]
        late_minutes: Option<u32>,
    },
    /// Selon l’agenda (A-38).
    Calendar(calendar::Calendar),
    /// Ce que la base garde ne se lit pas : rien ne part, et la colonne reste telle quelle (`store`).
    #[serde(skip_deserializing)]
    Unreadable,
}

impl Trigger {
    pub(super) fn check(&self) -> AppResult<()> {
        match self {
            Self::Cron { cron } => {
                Cron::parse(cron)?;
            }
            Self::Once { at, .. } => {
                instant::parse_instant(at).ok_or_else(|| unreadable_time(at))?;
            }
            Self::Calendar(calendar) => calendar.check()?,
            _ => {}
        }
        Ok(())
    }

    /// Agent de la source d’agenda : il répond de l’automatisation si personne d’autre n’est choisi (A-38).
    pub(super) fn source_agent(&self) -> Option<&str> {
        let Self::Calendar(calendar) = self else { return None };
        crate::agents::api::parse(&calendar.source).map(|(agent, _)| &calendar.source[..agent.len()])
    }

    /// Écrit la forme rangée : l’instant exact d’un « une fois », la source en toutes lettres.
    pub(super) fn settle(&mut self, kept: &dyn Runs, space: &Space, caller: Option<&str>) -> AppResult<()> {
        match self {
            Self::Once { at, .. } => *at = instant::iso(instant::parse_instant(at).ok_or_else(|| unreadable_time(at))?),
            Self::Calendar(calendar) => {
                if let Some(caller) = caller {
                    calendar.source = kept.qualify_script(space, caller, &calendar.source);
                }
                calendar.event = calendar.event.take().filter(|id| !id.trim().is_empty());
                calendar.title = calendar.title.take().map(|word| word.trim().to_string()).filter(|word| !word.is_empty());
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn unreadable_time(at: &str) -> AppError {
    AppError::new(format!("Heure illisible : « {at} ». Écrivez « 2027-01-05T09:50 » (heure locale) ou avec un décalage, « 2027-01-05T09:50+01:00 »."))
}

/// L’heure d’un « une fois » qu’on arme doit être à venir.
pub(super) const TIME_PASSED: &str = "Cette heure est passée : donnez une nouvelle date.";

/// Que faire quand une étape échoue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnError {
    /// Le passage s’arrête en échec (par défaut).
    #[default]
    Stop,
    /// L’étape suivante part ; `$prev` vaut `{ "error": "<message>" }`.
    Continue,
}

/// Une étape d’une action déterministe : une fonction, une capacité d’Alfred (A-22) ou un agent (A-21, en dernier),
/// son entrée (où `$prev`, `$event` et `$steps.N` sont remplacés), et deux conditions facultatives à une seule
/// comparaison. Une étape d’avant A-21 n’a que `function` : sa forme rangée ne change pas.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// `module/fonction`, ou le script gardé d’un agent, `<agent>/scripts/<nom>.ts` (AP-97).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub function: String,
    /// Capacité d’Alfred appelée à la place d’une fonction (`ai.decide`…, voir `CAPABILITIES`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    /// Conversation d’un agent, lancée par la dernière étape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<StepAgent>,
    /// Carte de la pastille qui attend la réponse de l’utilisateur (A-30) ; sa réponse est la sortie de l’étape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<StepAsk>,
    #[serde(default = "empty_object")]
    pub input: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// L’étape ne part que si la condition est vraie ; sinon elle est passée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// Après l’étape, le passage s’arrête (en réussite) si la condition est vraie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_if: Option<String>,
    #[serde(default, skip_serializing_if = "is_default_on_error")]
    pub on_error: OnError,
}

/// Agent que lance une étape (A-21) : Alfred ou un agent à fiche validé, ou l’agent d’une page ; une conversation
/// neuve à chaque passage ou une conversation existante (A-18). Mêmes limites sans surveillance que A-15.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepAgent {
    /// Agent à fiche (`agents/<id>/agent.json`) ; absent : Alfred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub instruction: String,
    #[serde(default = "default_minutes")]
    pub max_minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<AgentPage>,
}

/// Étape « Demander à l’utilisateur » (A-30) : la carte de la pastille d’AP-3 (question de 120 caractères au plus,
/// choix courts, « Montre-moi » avec un contenu), puis l’attente de la réponse, au plus `max_minutes`. Une valeur qui
/// est entièrement une référence (`$prev.brouillon`) est lue au passage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepAsk {
    pub question: String,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<AskShow>,
    #[serde(default = "default_ask_minutes")]
    pub max_minutes: u32,
}

/// Contenu que « Montre-moi » ouvre en grand (AP-4) : un titre et un texte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskShow {
    pub label: String,
    pub body: String,
}

pub(super) fn default_ask_minutes() -> u32 {
    60
}

/// Attente maximale d’une réponse à l’étape « Demander à l’utilisateur » : un jour.
pub const MAX_ASK_MINUTES: u32 = 24 * 60;

/// Revue régulière par l’agent responsable (A-29).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Review {
    #[default]
    Never,
    Daily,
    Weekly,
}

impl Review {
    pub(super) fn is_never(&self) -> bool {
        *self == Self::Never
    }
}

/// Supervision par l’agent responsable, sans être sur le chemin de chaque passage (A-27 à A-29, A-31).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Supervision {
    /// « Confier les exceptions à <responsable> » : un échec, ou la condition d’exception vraie, réveille l’agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exceptions: bool,
    /// Condition d’exception, une comparaison A-12 lue après le passage (« $steps.2.confidence < 0.7 »).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exception_if: Option<String>,
    #[serde(default, skip_serializing_if = "Review::is_never")]
    pub review: Review,
    /// « Me prévenir quand elle agit ».
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
}

impl Supervision {
    /// L’agent responsable tourne pour elle : réveil sur exception ou revue.
    pub(super) fn wakes_agent(&self) -> bool {
        self.exceptions || !self.review.is_never()
    }
}

impl Step {
    /// Une étape qui appelle une fonction.
    pub fn function(function: String, input: Value, instance: Option<String>) -> Self {
        Self { function, input, instance, ..Self::default() }
    }

    /// Ce qu’on montre au Journal et dans une ligne : la fonction, la capacité, la question ou l’agent.
    pub(super) fn label(&self) -> String {
        if self.ask.is_some() {
            return crate::kernel::i18n::fr("question à l’utilisateur").into();
        }
        match (&self.capability, &self.agent) {
            (Some(capability), _) => crate::kernel::i18n::fr(format!("capacité {capability}")),
            (_, Some(StepAgent { page: Some(page), .. })) => crate::kernel::i18n::fr(format!("agent de la page {}", page.reference)),
            (_, Some(StepAgent { id: Some(id), .. })) => crate::kernel::i18n::fr(format!("agent {id}")),
            (_, Some(_)) => crate::kernel::i18n::fr("agent Alfred").into(),
            _ => self.function.clone(),
        }
    }
}

/// Capacités d’Alfred qu’une étape appelle sans script (A-22) : le nom du SDK, les seuls champs transmis, et ceux
/// qui sont requis. Chacune appelle le service du cœur que le SDK appelle déjà ; aucune n’écrit chez un service.
pub const CAPABILITIES: &[(&str, &[&str], &[&str])] = &[
    ("ai.decide", &["text", "question", "type", "choices", "questions", "preset", "decision"], &["text"]),
    ("ai.oneShot", &["instruction", "context", "schema"], &["instruction", "schema"]),
    ("shell.notify", &["title", "description", "tone", "show", "openNow"], &["title"]),
];

pub(super) fn empty_object() -> Value {
    json!({})
}

pub(super) fn is_default_on_error(value: &OnError) -> bool {
    *value == OnError::Stop
}

pub(super) fn default_minutes() -> u32 {
    15
}

/// Durée maximale d’un passage agentique, en minutes.
pub const MAX_AGENT_MINUTES: u32 = 24 * 60;

/// Ce que fait l’automatisation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    /// Déterministe : des fonctions, dans l’ordre.
    Steps { steps: Vec<Step> },
    /// Un script : une fonction de module (TypeScript, Python, bash, PowerShell) qui enchaîne les autres par le
    /// SDK. Son code fait partie de ce que l’utilisateur valide. Ou le script gardé d’un agent (AP-97).
    Script {
        function: String,
        #[serde(default = "empty_object")]
        input: Value,
    },
    /// Agentique : une conversation avec l’agent d’Alfred, avec une consigne fixe et les données du déclencheur.
    #[serde(rename_all = "camelCase")]
    Agent {
        instruction: String,
        #[serde(default = "default_minutes")]
        max_minutes: u32,
        /// Conversation existante qui reçoit chaque passage ; absente : une conversation neuve à chaque passage.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
        /// Agent d’une page : la conversation tourne avec l’agent de cette page (consigne, fonctions, dossier, modèle
        /// et skills de son module). Avec `conversation`, une conversation de cette page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<AgentPage>,
    },
    /// Ce que la base garde ne se lit pas : rien ne part, et les colonnes restent telles quelles (`store`).
    #[serde(skip_deserializing)]
    Unreadable,
}

/// Page dont l’agent reçoit les passages, et le document de la page sur lequel porte une conversation neuve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentPage {
    /// `module/page`.
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<PageDocument>,
}

/// Document d’une page : son identifiant propre à la page (200 caractères au plus) et son titre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageDocument {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Conversation qu’une automatisation confie à un agent : ce que demande le `launch` d’un passage (A-36), ou le tour
/// d’exception et de revue du responsable (A-28, A-29). Tout passe par le même chemin.
#[derive(Debug, Clone, Copy)]
pub(super) struct AgentRun<'a> {
    /// Agent à fiche. Absent : Alfred.
    pub(super) agent: Option<&'a str>,
    pub(super) instruction: &'a str,
    pub(super) max_minutes: u32,
    pub(super) conversation: Option<&'a str>,
    pub(super) page: Option<&'a AgentPage>,
    /// Passage, exception confiée à l’agent responsable (A-28) ou revue (A-29).
    pub(super) purpose: Purpose,
}

/// Pourquoi une automatisation lance un agent : son passage, une exception, ou la revue de ses passages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Passage,
    Exception,
    Review,
}

/// Fichier d’une fonction de module ou d’un script gardé.
pub(super) fn source_file(kept: &dyn Runs, space: &Space, reference: &str) -> Option<std::path::PathBuf> {
    if crate::agents::api::parse(reference).is_some() {
        return kept.script_file(space, reference).ok();
    }
    reference.split_once('/').map(|(module, name)| space.function_file(module, name))
}

impl Action {
    /// Écrit en toutes lettres les scripts gardés que nomme l’agent `caller` : « scripts/<nom>.ts » devient
    /// « <agent>/scripts/<nom>.ts » (AP-97).
    pub(super) fn qualify_scripts(&mut self, kept: &dyn Runs, space: &Space, caller: &str) {
        let named: Vec<&mut String> = match self {
            Self::Steps { steps } => steps.iter_mut().map(|step| &mut step.function).collect(),
            Self::Script { function, .. } => vec![function],
            Self::Agent { .. } | Self::Unreadable => Vec::new(),
        };
        for reference in named {
            *reference = kept.qualify_script(space, caller, reference);
        }
    }

    /// Fonctions et scripts que lance l’action.
    pub(super) fn scripts(&self) -> Vec<&str> {
        match self {
            Self::Steps { steps } => steps.iter().map(|step| step.function.as_str()).collect(),
            Self::Script { function, .. } => vec![function],
            Self::Agent { .. } | Self::Unreadable => Vec::new(),
        }
    }

    /// Code des fonctions et scripts lancés ; un fichier illisible n’y est pas.
    pub(super) fn sources(&self, kept: &dyn Runs, space: &Space) -> Vec<String> {
        self.scripts().into_iter().filter_map(|reference| files::script_code(&source_file(kept, space, reference)?)).collect()
    }

    /// Fonctions et scripts lancés dont le fichier n’a aucun code, dans les quatre langages : le passage réussit sans rien
    /// faire (AP-113).
    pub(super) fn empty_scripts<'a>(&'a self, kept: &dyn Runs, space: &Space) -> Vec<&'a str> {
        let empty = |reference: &str| {
            let file = source_file(kept, space, reference);
            let Some((file, code)) = file.and_then(|file| files::script_code(&file).map(|code| (file, code))) else { return false };
            use crate::space::api::Runtime::{Bash, Pwsh, Python, Ts};
            [Ts, Bash, Pwsh, Python]
                .into_iter()
                .find(|runtime| file.extension().is_some_and(|extension| extension == runtime.extension()))
                .is_some_and(|runtime| runtime.does_nothing(&code))
        };
        self.scripts().into_iter().filter(|reference| empty(reference)).collect()
    }

    /// Agent du premier script gardé lancé (AP-97) : il répond de l’automatisation si personne d’autre ne le fait.
    pub(super) fn script_agent(&self) -> Option<&str> {
        let owner = |reference: &str| -> Option<usize> { crate::agents::api::parse(reference).map(|(agent, _)| agent.len()) };
        match self {
            Self::Steps { steps } => steps.iter().find_map(|step| owner(&step.function).map(|end| &step.function[..end])),
            Self::Script { function, .. } => owner(function).map(|end| &function[..end]),
            Self::Agent { .. } | Self::Unreadable => None,
        }
    }

    /// Ancienne forme (A-36) : l’agent à fiche que nommait son étape agent. Il reste son responsable.
    pub(super) fn legacy_agent(&self) -> Option<&str> {
        let Self::Steps { steps } = self else { return None };
        let agent = steps.iter().rev().find_map(|step| step.agent.as_ref())?;
        agent.id.as_deref().filter(|id| *id != crate::agents::api::ALFRED)
    }

    /// Ce qu’on montre dans une ligne : la fonction, le script ou l’agent.
    pub(super) fn label(&self) -> String {
        match self {
            Self::Steps { steps } if steps.len() == 1 => steps[0].label(),
            Self::Steps { steps } => {
                crate::kernel::i18n::fr(format!("{} étapes : {}", steps.len(), steps.iter().map(Step::label).collect::<Vec<_>>().join(" → ")))
            }
            Self::Script { function, .. } => crate::kernel::i18n::fr(format!("script {function}")),
            Self::Agent { page: Some(page), conversation: Some(_), .. } => {
                crate::kernel::i18n::fr(format!("agent de la page {}, conversation existante", page.reference))
            }
            Self::Agent { page: Some(page), .. } => crate::kernel::i18n::fr(format!("agent de la page {}", page.reference)),
            Self::Agent { conversation: Some(_), .. } => crate::kernel::i18n::fr("agent, conversation existante").into(),
            Self::Agent { .. } => "agent".into(),
            Self::Unreadable => crate::kernel::i18n::fr("action illisible").into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Automation {
    pub id: String,
    pub name: String,
    pub action: Action,
    pub trigger: Trigger,
    pub enabled: bool,
    /// Empreinte de la dernière version enregistrée. Elle ne conditionne plus rien : plus aucune automatisation n’est
    /// « à valider » (2026-12-22, `docs/garde-fous.md`).
    pub(super) validated: Option<String>,
    /// `user` ou `agent`.
    pub created_by: String,
    pub(super) created_at: String,
    pub(super) secret: Option<String>,
    pub(super) last_run_at: Option<String>,
    pub(super) last_status: Option<String>,
    pub(super) last_error: Option<String>,
    pub(super) last_trigger: Option<String>,
    pub(super) last_conversation: Option<String>,
    /// Agent responsable (A-27) ; absent : celui que l’action lance, sinon Alfred (`owner_of`).
    pub owner: Option<String>,
    pub supervision: Supervision,
    /// Un passage a échoué et l’utilisateur ne l’a pas encore vu (A-32).
    pub(super) unseen_failure: bool,
    /// Dernière revue de l’agent responsable (A-29).
    pub(super) last_review: Option<String>,
    /// « Faite » (A-37, A-38) : quand, et son issue (`ok`, `error`, `stopped`, `dropped`, `cancelled`, `running`).
    pub(super) done_at: Option<String>,
    pub(super) done_status: Option<String>,
    /// Depuis quand un départ d’agenda la concerne.
    pub(super) armed_at: Option<String>,
    /// Le rendez-vous précis qu’elle vise, tel que vu en dernier.
    pub(super) target: Option<String>,
}

/// Empreinte du code d’un script : son fichier et sa déclaration. Elle dit si l’utilisateur a validé cette version-là
/// (carte, « Accord à chaque action »).
pub(super) fn code_hash(kept: &dyn Runs, space: &Space, reference: &str) -> String {
    if crate::agents::api::parse(reference).is_some() {
        // Script gardé d’un agent (AP-97) : son fichier seul ; la version actuelle tourne, sans accord à redonner.
        let code = kept.script_file(space, reference).ok().and_then(|file| files::script_bytes(&file));
        return code.map_or_else(|| "absent".into(), |code| crate::kernel::hex::encode(&Sha256::digest(&code)));
    }
    let Some((module, function)) = reference.split_once('/') else { return "absent".into() };
    let declaration = space
        .module(module)
        .ok()
        .and_then(|manifest| manifest.functions.into_iter().find(|declared| declared.id == function));
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_string(&declaration).unwrap_or_default());
    match files::script_bytes(&space.function_file(module, function)) {
        Some(bytes) => hasher.update(&bytes),
        None => hasher.update(b"absent"),
    }
    crate::kernel::hex::encode(&hasher.finalize())
}

impl Automation {
    /// Ce que l’utilisateur valide : l’action (et le code d’un script) et le déclencheur. Le nom n’en fait pas
    /// partie.
    pub(super) fn fingerprint(&self, kept: &dyn Runs, space: &Space) -> String {
        // Une fonction seule, sans condition : la forme des premières automatisations, validations comprises.
        if let Action::Steps { steps } = &self.action {
            if let [step] = steps.as_slice() {
                // Une capacité ou un agent (A-21, A-22) prennent la forme complète : l’empreinte les couvre.
                let plain = step.capability.is_none() && step.agent.is_none() && step.ask.is_none() && !self.supervision.wakes_agent();
                if plain && step.when.is_none() && step.stop_if.is_none() && step.on_error == OnError::Stop {
                    return json!({
                        "function": step.function,
                        "input": step.input,
                        "instance": step.instance,
                        "trigger": self.trigger,
                    })
                    .to_string();
                }
            }
        }
        let mut print = json!({ "action": self.action, "trigger": self.trigger });
        if let Action::Script { function, .. } = &self.action {
            print["code"] = json!(code_hash(kept, space, function));
        }
        // A-27 : le responsable n’entre dans l’empreinte que s’il tourne pour elle (exceptions, revue) ; prévenir
        // l’utilisateur n’exécute rien. Sans supervision, l’empreinte reste celle d’avant.
        if self.supervision.wakes_agent() {
            print["supervision"] = json!({
                "owner": self.owner,
                "exceptions": self.supervision.exceptions,
                "exceptionIf": self.supervision.exception_if,
                "review": self.supervision.review,
            });
        }
        print.to_string()
    }

    /// Peut-elle partir d’elle-même ? Active, et pas d’une ancienne forme (A-36). Créée, elle l’est : aucune
    /// validation ne l’attend (2026-12-22).
    pub(super) fn is_active(&self) -> bool {
        self.enabled && self.done_at.is_none() && stop_reason(self).is_none()
    }
}

/// Une ancienne forme lance un agent d’elle-même (action « agent », ou étape agent). Elle se lit, avec sa consigne,
/// mais elle ne part plus, par aucun déclencheur (A-36). La raison, sinon rien.
pub fn legacy_reason(automation: &Automation) -> Option<&'static str> {
    let direct = match &automation.action {
        Action::Agent { .. } => true,
        Action::Steps { steps } => steps.iter().any(|step| step.agent.is_some()),
        Action::Script { .. } | Action::Unreadable => false,
    };
    direct.then_some("Elle lance un agent directement. Elle doit passer par un script.")
}

/// Pourquoi elle ne part plus, par aucun déclencheur : illisible, ou d’une ancienne forme. La raison, sinon rien.
pub fn stop_reason(automation: &Automation) -> Option<&'static str> {
    if automation.action == Action::Unreadable {
        return Some(crate::kernel::i18n::fr("Action illisible : enregistrez-en une nouvelle."));
    }
    if automation.trigger == Trigger::Unreadable {
        return Some(crate::kernel::i18n::fr("Déclencheur illisible : enregistrez-en un nouveau."));
    }
    legacy_reason(automation)
}

pub(super) fn existing(db: &crate::kernel::Base, space: &str, id: &str) -> AppResult<Automation> {
    load(db, space, id)?.ok_or_else(|| AppError::new(format!("L’automatisation « {id} » n’existe pas.")))
}
