//! Activités en arrière-plan dans la pastille (AP-10, `docs/agents-et-pastille.md`) : ce qu’Alfred fait sans attendre
//! l’utilisateur (écouter une réunion, lire, attendre un build) se voit près de l’heure, plusieurs à la fois.
//!
//! - **Registre** : une activité a un identifiant, un genre (il choisit le signe et l’animation de socle-ui), un
//!   libellé court créé à la volée (40 caractères au plus, refusé au-delà, jamais coupé), une précision facultative
//!   (70), un avancement facultatif (0 à 1), un propriétaire, une heure de début et ce qu’« Arrêter » et « Ouvrir »
//!   font.
//! - **Sources** : les agents par les outils `activity_start`, `activity_update`, `activity_end` (8 par conversation) ;
//!   le cœur pour ce qu’il sait déjà : l’enregistrement d’une réunion, les tâches déléguées
//!   d’une coordinatrice, les passages agentiques des automatisations.
//! - **Pas d’activité fantôme** : une activité suit son propriétaire. Celle d’un tour d’agent se ferme à la fin du
//!   tour ; celle d’une conversation, à la fermeture de sa session ou sans nouvelles pendant son délai ; celles du cœur,
//!   quand la réunion s’arrête, que les tâches finissent ou que le passage rend la main.
//! - **Arrêter** arrête vraiment la chose (réunion, tâches, tour d’agent) ; si ce n’est pas possible, la réponse le dit.
//! - État à part de celui de la pastille (`pill.activities.state`, événement `pill:activities`) : un avancement ne
//!   redessine pas la carte d’une question.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

/// Ce que les fenêtres écoutent : la liste des activités.
pub const EVENT: &str = "pill:activities";
/// Demande à la coquille : prévenir le cœur à la fin du tour de cette conversation (`pill.activities.turnEnded`).
pub const TURN_WATCH_EVENT: &str = "pill:turnWatch";
/// Demande à la coquille : arrêter le tour de cette conversation, et dire s’il tournait.
pub const STOP_REQUEST: &str = "pill:stop";
/// Attente de la coquille pour « Arrêter ».
const STOP_WAIT: Duration = Duration::from_secs(10);

pub const MAX_LABEL: usize = 40;
pub const MAX_DETAIL: usize = 70;
/// Titre d’une tâche d’agent, au plus ; plus long, il est coupé (c’est la demande de l’utilisateur, pas un libellé).
const MAX_TITLE: usize = 120;
/// Étapes d’un plan montrées, au plus.
const MAX_STAGES: usize = 40;
/// Activités d’une même conversation d’agent, au plus.
pub const MAX_PER_CONVERSATION: usize = 8;
/// Activités en tout, au plus.
const MAX_TOTAL: usize = 32;
/// Délai d’une activité de conversation sans nouvelles, par défaut et au plus (minutes).
const DEFAULT_MINUTES: u32 = 30;
const MAX_MINUTES: u32 = 8 * 60;
/// Un tour d’agent qui ne se termine jamais (harnais muet) ne garde pas son activité plus longtemps.
const TURN_SAFETY_MS: i64 = 4 * 60 * 60 * 1000;
/// Ronde des activités périmées.
const SWEEP_EVERY: Duration = Duration::from_secs(30);

/// Genre d’une activité : le signe et l’animation de la pastille (`FloatingActivityKind` de socle-ui).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Listening,
    Reading,
    Writing,
    Searching,
    Waiting,
    Working,
}

impl Kind {
    pub const NAMES: [&'static str; 6] = ["listening", "reading", "writing", "searching", "waiting", "working"];

    fn parse(text: &str) -> AppResult<Kind> {
        serde_json::from_value(json!(text)).map_err(|_| {
            AppError::new(format!("Genre d’activité inconnu : « {text} ». Genres possibles : {}.", Kind::NAMES.join(", ")))
        })
    }
}

/// À qui appartient une activité : ce qui la ferme d’elle-même, et ce qu’« Arrêter » arrête.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    /// Un tour d’agent : fermée à la fin du tour.
    Turn(String),
    /// Une conversation d’agent : fermée à la fermeture de sa session, ou sans nouvelles pendant `minutes`.
    Conversation { conversation: String, minutes: u32 },
    /// L’enregistrement d’une réunion.
    Meeting(String),
    /// Le travail d’un agent dans son fil, suivi par la coquille : fermée à la fin du tour.
    Work(String),
    /// Les tâches déléguées d’une coordinatrice.
    Delegation(String),
    /// Un passage agentique d’automatisation, dans cette conversation.
    Automation { automation: String, conversation: String },
    /// La conversation vocale continue de la pastille (AP-12) : le micro est ouvert.
    Live,
}

impl Owner {
    /// La conversation d’agent dont l’activité dépend, s’il y en a une.
    fn conversation(&self) -> Option<&str> {
        match self {
            Owner::Turn(conversation) | Owner::Work(conversation) | Owner::Conversation { conversation, .. } => Some(conversation),
            Owner::Automation { conversation, .. } => Some(conversation),
            Owner::Delegation(coordinator) => Some(coordinator),
            Owner::Meeting(_) | Owner::Live => None,
        }
    }

    /// Activité créée par un agent (et non par le cœur).
    fn by_agent(&self) -> bool {
        matches!(self, Owner::Turn(_) | Owner::Conversation { .. })
    }
}

/// Ce qu’« Ouvrir » ouvre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "target")]
pub enum Open {
    Conversation(String),
    Page(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub id: String,
    pub kind: Kind,
    pub label: String,
    pub detail: Option<String>,
    pub progress: Option<f64>,
    pub owner: Owner,
    /// Nom de l’agent, ou de la partie d’Alfred, qui la mène.
    pub source: String,
    pub started_at: i64,
    pub touched_at: i64,
    pub open: Option<Open>,
}

/// Ce que les fenêtres reçoivent d’une activité.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityView {
    pub id: String,
    pub kind: Kind,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    pub source: String,
    pub started_at: i64,
    /// « Arrêter » est offert : ce qu’elle mène peut s’arrêter d’ici.
    pub stoppable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
}

/// Ce que montre la pastille : les travaux de fond, le principal d’abord, et les agents au travail.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub activities: Vec<ActivityView>,
    /// Agents au travail, chacun une fois, avec leurs tâches : ils se montrent dans l’étage du haut.
    pub workers: Vec<Busy>,
}

/// Un agent au travail et ce qu’il fait (AP-50).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Busy {
    #[serde(flatten)]
    pub worker: Worker,
    pub tasks: Vec<Task>,
}

/// Une tâche en cours : une conversation qui travaille, vue par l’utilisateur comme une tâche de son agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub conversation: String,
    /// L’action, montrée à la suite du nom de l’agent (AP-121) : mission, automatisation, sinon l’activité qu’il déclare.
    /// Vide : il travaille, sans plus.
    pub title: String,
    /// La demande de l’utilisateur, jamais montrée : Alfred la lit pour dire ce que fait un agent.
    #[serde(skip)]
    pub asked: String,
    /// L’étape en cours.
    pub step: String,
    /// Toutes les étapes de son plan : la carte de l’agent les montre (AP-130).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<Stage>,
    pub started_at: i64,
}

/// Travail d’un agent, dit par la coquille.
#[derive(Debug)]
pub struct Work {
    pub conversation: String,
    pub coordinator: Option<String>,
    pub worker: Worker,
    pub title: Option<String>,
    pub asked: Option<String>,
    /// La conversation est à l’écran, ou a déjà son activité (automatisation) : elle compte parmi les tâches de son
    /// agent, sans ouvrir d’activité.
    pub quiet: bool,
    /// Absente : il a fini.
    pub step: Option<PlanStep>,
}

/// Un agent au travail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    pub id: String,
    pub name: String,
    /// Icône de son métier, donnée par la coquille avec son travail : l’avatar la porte dès qu’il paraît (AP-52).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Une activité à créer.
#[derive(Debug, Clone)]
pub struct New {
    pub kind: Kind,
    pub label: String,
    pub detail: Option<String>,
    pub progress: Option<f64>,
    pub owner: Owner,
    pub source: String,
    pub open: Option<Open>,
}

/// Ce qu’une mise à jour change.
#[derive(Debug, Clone, Default)]
pub struct Patch {
    pub kind: Option<Kind>,
    pub label: Option<String>,
    /// `Some(None)` retire la précision.
    pub detail: Option<Option<String>>,
    pub progress: Option<Option<f64>>,
}

/// Étape en cours du plan d’un agent, mise en mots par la coquille (dans la langue de l’utilisateur).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    /// « 2/4 · Écrire la page » : libellé d’une activité.
    pub label: String,
    /// L’étape en entier, si elle tient dans la précision.
    #[serde(default)]
    pub detail: Option<String>,
    /// Part des étapes faites, de 0 à 1 ; absente sans plan : le libellé dit seulement qu’il travaille.
    #[serde(default)]
    pub progress: Option<f64>,
    /// Le plan entier.
    #[serde(default)]
    pub plan: Vec<Stage>,
}

/// Une étape du plan d’un agent. `status` : `completed`, `inProgress` ou `pending`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub text: String,
    pub status: String,
}

impl PlanStep {
    pub fn checked(self) -> AppResult<Self> {
        Ok(Self {
            label: check_label(&self.label)?,
            detail: self.detail.as_deref().map(check_detail).transpose()?.flatten(),
            progress: self.progress.map(check_progress).transpose()?,
            // Un long plan se coupe, il ne se refuse pas.
            plan: self.plan.into_iter().take(MAX_STAGES).map(|stage| Stage { text: stage.text.trim().chars().take(MAX_TITLE).collect(), ..stage }).collect(),
        })
    }
}

/// Ce que montre l’activité d’une coordinatrice : le plan de son délégué s’il est seul, sinon le compte des tâches.
fn delegation_look(done: usize, total: usize, plan: Option<&PlanStep>) -> (String, Option<String>, Option<f64>) {
    match plan.filter(|_| total == 1) {
        Some(plan) => (plan.label.clone(), plan.detail.clone(), plan.progress),
        None => (
            crate::i18n::tr("Je mène des tâches déléguées"),
            Some(crate::i18n::translate(&crate::i18n::fr(format!("{done} sur {total} finies")))),
            (total > 0).then(|| done as f64 / total as f64),
        ),
    }
}

#[derive(Debug, Default)]
pub struct Registry {
    list: Vec<Activity>,
    /// Par conversation au travail : son agent.
    workers: std::collections::BTreeMap<String, (Worker, Task)>,
    /// Par coordinatrice : la conversation du délégué et l’étape de son plan.
    plans: std::collections::HashMap<String, (String, PlanStep)>,
    /// Par coordinatrice : ses tâches finies et en tout.
    delegated: std::collections::HashMap<String, (usize, usize)>,
}

/// Libellé court : non vide, une ligne, 40 caractères au plus. Refusé avec la raison, jamais coupé.
pub fn check_label(label: &str) -> AppResult<String> {
    let label = label.trim();
    if label.is_empty() {
        return Err(AppError::new("Le libellé de l’activité est vide : dis en quelques mots ce que tu fais (« J’écoute la réunion »)."));
    }
    if label.contains('\n') {
        return Err(AppError::new("Le libellé de l’activité tient sur une ligne."));
    }
    let count = label.chars().count();
    if count > MAX_LABEL {
        return Err(AppError::new(format!(
            "Libellé trop long ({count} caractères, {MAX_LABEL} au plus) : « {label} ». Reformule plus court, sans couper ; le reste va dans `detail`."
        )));
    }
    Ok(label.to_string())
}

fn check_detail(detail: &str) -> AppResult<Option<String>> {
    let detail = detail.trim();
    if detail.is_empty() {
        return Ok(None);
    }
    let count = detail.chars().count();
    if count > MAX_DETAIL || detail.contains('\n') {
        return Err(AppError::new(format!(
            "Précision trop longue ({count} caractères, {MAX_DETAIL} au plus, sur une ligne) : « {detail} ». Reformule plus court."
        )));
    }
    Ok(Some(detail.to_string()))
}

fn check_progress(progress: f64) -> AppResult<f64> {
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err(AppError::new(format!("Avancement invalide : {progress}. Donne une valeur entre 0 et 1 (0,42 pour 42 %).")));
    }
    Ok(progress)
}

/// Un texte du cœur qui tient dans la limite, sinon rien (jamais coupé).
fn fits(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= max && !text.contains('\n')).then(|| text.to_string())
}

impl Registry {
    pub fn start(&mut self, new: New, now: i64) -> AppResult<String> {
        let label = check_label(&new.label)?;
        let detail = match &new.detail {
            Some(detail) => check_detail(detail)?,
            None => None,
        };
        let progress = new.progress.map(check_progress).transpose()?;
        if new.owner.by_agent() {
            let conversation = new.owner.conversation().unwrap_or_default();
            let mine = |known: &Activity| known.owner.by_agent() && known.owner.conversation() == Some(conversation);
            // Aucun refus (AP-101) : à l’écran plein, la plus ancienne activité de l’agent laisse sa place.
            if self.list.iter().filter(|known| mine(known)).count() >= MAX_PER_CONVERSATION {
                if let Some(oldest) = self.list.iter().position(mine) {
                    self.list.remove(oldest);
                }
            }
        }
        if self.list.len() >= MAX_TOTAL {
            let oldest = self.list.iter().position(|known| known.owner.by_agent());
            let Some(oldest) = oldest else {
                return Err(AppError::new(format!("{MAX_TOTAL} activités sont déjà en cours dans la pastille.")));
            };
            self.list.remove(oldest);
        }
        let id = format!("act-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        self.list.push(Activity {
            id: id.clone(),
            kind: new.kind,
            label,
            detail,
            progress,
            owner: new.owner,
            source: new.source,
            started_at: now,
            touched_at: now,
            open: new.open,
        });
        Ok(id)
    }

    fn find_mut(&mut self, id: &str, conversation: Option<&str>) -> AppResult<&mut Activity> {
        self.list
            .iter_mut()
            .find(|activity| activity.id == id && conversation.is_none_or(|mine| activity.owner.by_agent() && activity.owner.conversation() == Some(mine)))
            .ok_or_else(|| AppError::new(format!("Aucune activité « {id} » en cours dans cette conversation : elle est finie, ou a été arrêtée.")))
    }

    /// Change une activité. `conversation` : seule une activité de cette conversation d’agent peut changer.
    pub fn update(&mut self, id: &str, conversation: Option<&str>, patch: Patch, now: i64) -> AppResult<()> {
        let label = patch.label.as_deref().map(check_label).transpose()?;
        let detail = match &patch.detail {
            Some(Some(detail)) => Some(check_detail(detail)?),
            Some(None) => Some(None),
            None => None,
        };
        let progress = match patch.progress {
            Some(Some(progress)) => Some(Some(check_progress(progress)?)),
            other => other,
        };
        let activity = self.find_mut(id, conversation)?;
        if let Some(kind) = patch.kind {
            activity.kind = kind;
        }
        if let Some(label) = label {
            activity.label = label;
        }
        if let Some(detail) = detail {
            activity.detail = detail;
        }
        if let Some(progress) = progress {
            activity.progress = progress;
        }
        activity.touched_at = now;
        Ok(())
    }

    pub fn end(&mut self, id: &str, conversation: Option<&str>) -> AppResult<Activity> {
        self.find_mut(id, conversation)?;
        let index = self.list.iter().position(|activity| activity.id == id).unwrap_or_default();
        Ok(self.list.remove(index))
    }

    /// Ferme ce qui répond à `which` ; rend le nombre d’activités fermées.
    pub fn end_where(&mut self, which: impl Fn(&Activity) -> bool) -> usize {
        let before = self.list.len();
        self.list.retain(|activity| !which(activity));
        before - self.list.len()
    }

    /// Le tour d’agent de cette conversation est fini : ses activités de tour se ferment.
    pub fn turn_ended(&mut self, conversation: &str) -> usize {
        self.end_where(|activity| matches!(&activity.owner, Owner::Turn(owner) if owner == conversation))
    }

    /// Ferme les activités d’agent sans nouvelles : celles d’une conversation après leur délai, celles d’un tour après
    /// la borne de sûreté, et celles dont la session n’existe plus (`alive`).
    pub fn sweep(&mut self, now: i64, alive: impl Fn(&str) -> bool) -> usize {
        self.end_where(|activity| match &activity.owner {
            Owner::Conversation { conversation, minutes } => {
                now - activity.touched_at > i64::from(*minutes) * 60_000 || !alive(conversation)
            }
            Owner::Turn(conversation) | Owner::Work(conversation) => now - activity.touched_at > TURN_SAFETY_MS || !alive(conversation),
            _ => false,
        })
    }

    pub fn get(&self, id: &str) -> Option<&Activity> {
        self.list.iter().find(|activity| activity.id == id)
    }

    pub fn find_owner(&self, owner: &Owner) -> Option<&Activity> {
        self.list.iter().find(|activity| activity.owner == *owner)
    }

    /// Le travail d’un agent dans son fil : ouvre, met à jour ou ferme (`None`) son activité ; `true` si elle change.
    fn set_work(&mut self, conversation: &str, source: &str, step: Option<PlanStep>, now: i64) -> bool {
        let owner = Owner::Work(conversation.to_string());
        let Some(step) = step else { return self.end_where(|activity| activity.owner == owner) > 0 };
        match self.find_owner(&owner).map(|activity| activity.id.clone()) {
            Some(id) => {
                let patch = Patch { label: Some(step.label), detail: Some(step.detail), progress: Some(step.progress), ..Patch::default() };
                self.update(&id, None, patch, now).is_ok()
            }
            None => self
                .start(
                    New {
                        kind: Kind::Working,
                        label: step.label,
                        detail: step.detail,
                        progress: step.progress,
                        owner,
                        source: source.to_string(),
                        open: Some(Open::Conversation(conversation.to_string())),
                    },
                    now,
                )
                .is_ok(),
        }
    }

    /// Remet l’activité d’une coordinatrice d’après ses tâches et le plan de son délégué ; `true` si elle change.
    fn show_delegation(&mut self, coordinator: &str) -> bool {
        let Some((done, total)) = self.delegated.get(coordinator).copied() else { return false };
        let (label, detail, progress) = delegation_look(done, total, self.plans.get(coordinator).map(|(_, plan)| plan));
        let owner = Owner::Delegation(coordinator.to_string());
        let Some(known) = self.find_owner(&owner) else { return false };
        if known.label == label && known.detail == detail && known.progress == progress {
            return false;
        }
        let id = known.id.clone();
        let patch = Patch { label: Some(label), detail: Some(detail), progress: Some(progress), ..Patch::default() };
        self.update(&id, None, patch, now_ms()).is_ok()
    }

    /// Le plan du délégué `conversation` a avancé, ou n’est plus suivi (`None`).
    fn set_plan(&mut self, coordinator: &str, conversation: &str, plan: Option<PlanStep>) -> bool {
        match plan {
            Some(plan) => {
                self.plans.insert(coordinator.to_string(), (conversation.to_string(), plan));
            }
            // La fin du tour d’un délégué n’efface pas le plan d’un autre.
            None if self.plans.get(coordinator).is_some_and(|(known, _)| known == conversation) => {
                self.plans.remove(coordinator);
            }
            None => return false,
        }
        self.show_delegation(coordinator)
    }

    /// La principale d’abord : une écoute (on doit savoir que le micro est ouvert), puis la plus récente.
    fn sorted(&self) -> Vec<&Activity> {
        let mut list: Vec<&Activity> = self.list.iter().collect();
        list.sort_by_key(|activity| (activity.kind != Kind::Listening, std::cmp::Reverse(activity.started_at)));
        list
    }

    pub fn view(&self) -> View {
        View {
            activities: self
                .sorted()
                .into_iter()
                // La barre d’Alfred montre déjà la conversation à la voix ; les avatars, le travail confié (AP-58).
                .filter(|activity| !matches!(activity.owner, Owner::Live | Owner::Delegation(_)))
                .map(|activity| ActivityView {
                    id: activity.id.clone(),
                    kind: activity.kind,
                    label: activity.label.clone(),
                    detail: activity.detail.clone(),
                    progress: activity.progress,
                    source: activity.source.clone(),
                    started_at: activity.started_at,
                    stoppable: true,
                    open: activity.open.clone(),
                })
                .collect(),
            workers: self.busy(),
        }
    }

    /// Agents au travail, chacun une fois, avec ses tâches de la plus ancienne à la plus récente.
    fn busy(&self) -> Vec<Busy> {
        let mut agents: Vec<Busy> = Vec::new();
        for (worker, task) in self.workers.values() {
            match agents.iter_mut().find(|known| known.worker.id == worker.id) {
                Some(known) => known.tasks.push(task.clone()),
                None => agents.push(Busy { worker: worker.clone(), tasks: vec![task.clone()] }),
            }
        }
        for agent in &mut agents {
            for task in agent.tasks.iter_mut().filter(|task| task.title.is_empty()) {
                task.title = self.declared(&task.conversation).unwrap_or_default();
            }
            agent.tasks.sort_by_key(|task| task.started_at);
        }
        agents
    }

    /// La dernière activité que l’agent de cette conversation déclare (`activity_start`).
    fn declared(&self, conversation: &str) -> Option<String> {
        let own = self.list.iter().filter(|activity| activity.owner.by_agent() && activity.owner.conversation() == Some(conversation));
        own.max_by_key(|activity| activity.started_at).map(|activity| activity.label.clone())
    }

    /// Note le travail de la conversation ; `true` si ce que montre son agent change.
    fn set_busy(&mut self, work: &Work, now: i64) -> bool {
        let Some(step) = &work.step else { return self.workers.remove(&work.conversation).is_some() };
        let started_at = self.workers.get(&work.conversation).map_or(now, |(_, task)| task.started_at);
        let short = |text: &Option<String>| text.as_deref().map(|text| text.trim().chars().take(MAX_TITLE).collect()).unwrap_or_default();
        let task = Task {
            conversation: work.conversation.clone(),
            title: short(&work.title),
            asked: short(&work.asked),
            step: match &step.detail {
                Some(detail) => format!("{} · {detail}", step.label),
                None => step.label.clone(),
            },
            plan: step.plan.clone(),
            started_at,
        };
        let entry = (work.worker.clone(), task);
        self.workers.insert(work.conversation.clone(), entry.clone()).as_ref() != Some(&entry)
    }

    fn running(&self) -> Running {
        let shown = || self.list.iter().filter(|activity| activity.owner != Owner::Live);
        let works = |activity: &Activity| activity.kind != Kind::Listening;
        let own = [crate::agent_roster::ALFRED, crate::agent_traces::WORKER];
        Running {
            // Une tâche confiée et un passage d’automatisation sont à l’agent qui les mène : son tour le dit.
            alfred: self.workers.values().any(|(worker, _)| own.contains(&worker.id.as_str()))
                || shown().any(|activity| works(activity) && activity.owner.by_agent() && activity.source == "Alfred"),
            anyone: !self.workers.is_empty() || shown().any(works),
            listens: shown().any(|activity| activity.kind == Kind::Listening),
        }
    }

    /// Libellés et identifiants : ce que le menu de l’icône montre (il ne se refait que s’ils changent). Chaque ligne est à
    /// celui qui travaille (AP-115) : l’activité d’un agent porte son nom, et des tâches qu’Alfred au repos a confiées, il
    /// ne reste que le nom des agents qui les mènent.
    fn menu_lines(&self) -> Vec<(String, String)> {
        let rests = !self.running().alfred;
        let mut lines = Vec::new();
        for activity in self.sorted() {
            match &activity.owner {
                Owner::Delegation(_) if rests => lines.extend(self.led_by_agents()),
                Owner::Turn(_) | Owner::Work(_) | Owner::Conversation { .. } if activity.source != "Alfred" => {
                    lines.push((activity.id.clone(), format!("{} · {}", activity.source, activity.label)));
                }
                _ => lines.push((activity.id.clone(), activity.label.clone())),
            }
        }
        let mut seen = std::collections::HashSet::new();
        lines.retain(|(id, _)| seen.insert(id.clone()));
        lines
    }

    /// Les agents au travail sans activité à eux, une ligne chacun : un clic ouvre la conversation où il travaille.
    fn led_by_agents(&self) -> Vec<(String, String)> {
        let listed = |conversation: &str| {
            let mut own = self.list.iter().filter(|activity| !matches!(activity.owner, Owner::Delegation(_)));
            own.any(|activity| activity.owner.conversation() == Some(conversation))
        };
        let told = |busy: &Busy| busy.tasks.iter().any(|task| listed(&task.conversation));
        let agents = self.busy().into_iter().filter(|busy| !told(busy));
        agents.filter_map(|busy| busy.tasks.first().map(|task| (format!("{MENU_TASK}{}", task.conversation), busy.worker.name.clone()))).collect()
    }
}

#[track_caller]
fn registry() -> crate::held::Guard<'static, Registry> {
    static REGISTRY: OnceLock<crate::held::Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| crate::held::Mutex::new("activités", Registry::default())).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// La vue des activités, comme `pill.activities.state` : lue aussi par le panneau d’un agent (`roster.panel`).
pub(crate) fn view_value() -> Value {
    serde_json::to_value(registry().view()).unwrap_or(Value::Null)
}

/// Ce qui avance en ce moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Running {
    /// Alfred travaille lui-même, workers compris : l’anneau de l’icône tourne (AP-115).
    pub alfred: bool,
    /// Alfred ou un autre agent travaille : au survol, la pastille a quelque chose à dire.
    pub anyone: bool,
    /// Une réunion s’écoute.
    pub listens: bool,
}

pub(crate) fn running() -> Running {
    registry().running()
}

/// Dernier menu de l’icône posé : il ne se refait que si les libellés changent, pas à chaque avancement.
fn menu_cache() -> &'static Mutex<Vec<(String, String)>> {
    static MENU: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
    MENU.get_or_init(Default::default)
}

/// Montre le changement : événement vers les fenêtres, menu de l’icône.
fn changed(state: &AppState) {
    state.emit(EVENT, view_value());
    super::refresh_icon();
    let lines = registry().menu_lines();
    let refresh = menu_cache().lock().map(|mut known| {
        let differs = *known != lines;
        *known = lines;
        differs
    });
    if refresh.unwrap_or(true) {
        crate::background::refresh_menu();
    }
}

fn shared() -> Option<Arc<AppState>> {
    super::shared()
}

/// Ligne du menu qui nomme un agent : la suite est la conversation où il travaille.
const MENU_TASK: &str = "task:";

/// Les lignes du menu de l’icône : (identifiant, libellé).
pub fn menu_entries() -> Vec<(String, String)> {
    registry().menu_lines()
}

/// Ronde des activités périmées.
pub fn install(state: &Arc<AppState>) {
    let weak = Arc::downgrade(state);
    super::background(async move {
        loop {
            tokio::time::sleep(SWEEP_EVERY).await;
            let Some(state) = weak.upgrade() else { return };
            let alive = |conversation: &str| crate::agents::session::harness_of(&state, conversation).is_some();
            let gone = {
                let mut registry = registry();
                let before = registry.workers.len();
                registry.workers.retain(|conversation, _| alive(conversation));
                registry.sweep(now_ms(), alive) > 0 || registry.workers.len() != before
            };
            if gone {
                changed(&state);
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Sources du cœur
// ---------------------------------------------------------------------------------------------------------------

/// Crée une activité du cœur ; une panne (registre plein) est notée sans arrêter ce qui est en cours.
fn start_core(state: &AppState, new: New) -> Option<String> {
    let started = registry().start(new, now_ms());
    match started {
        Ok(id) => {
            changed(state);
            Some(id)
        }
        Err(error) => {
            log::warn!("Activité de la pastille non créée : {}", error.message);
            None
        }
    }
}

/// Le registre est commun aux tests et borné ([`MAX_TOTAL`]) : un test qui confie des missions retire la sienne.
#[cfg(test)]
pub(crate) fn forget_delegation(coordinator: &str) {
    registry().end_where(|activity| activity.owner == Owner::Delegation(coordinator.to_string()));
}

fn end_owner(state: &AppState, owner: &Owner) {
    if registry().end_where(|activity| activity.owner == *owner) > 0 {
        changed(state);
    }
}

/// Une écoute est demandée : « J’ouvre le micro », tout de suite. Le micro répond en quelques secondes, ou jamais.
pub fn meeting_opening(state: &AppState, meeting: &str, title: &str) {
    listens(state, meeting, title, crate::i18n::tr("J’ouvre le micro"), true);
}

/// Une réunion s’enregistre : « J’écoute la réunion », avec les niveaux du son.
pub fn meeting_started(state: &AppState, meeting: &str, title: &str) {
    listens(state, meeting, title, crate::i18n::tr("J’écoute la réunion"), false);
}

/// La même activité, de l’ouverture du micro à la fin : elle change de mots sans disparaître.
fn listens(state: &AppState, meeting: &str, title: &str, label: String, opening: bool) {
    let owner = Owner::Meeting(meeting.to_string());
    let known = {
        let mut registry = registry();
        let id = registry.find_owner(&owner).map(|activity| activity.id.clone());
        id.and_then(|id| registry.list.iter_mut().find(|activity| activity.id == id)).map(|activity| activity.label = label.clone())
    };
    if known.is_some() {
        changed(state);
    } else {
        let source = crate::i18n::tr("Réunions");
        start_core(state, New { kind: Kind::Listening, label: label.clone(), detail: fits(title, MAX_DETAIL), progress: None, owner, source, open: None });
    }
    super::hearing::records(meeting, title, if opening { super::hearing::Mic::Opening } else { super::hearing::Mic::On });
    super::hearing::say(state, meeting, label, opening);
}

/// La page qui a lancé l’enregistrement : « Ouvrir » y mène.
pub fn meeting_page(state: &AppState, meeting: &str, page: &str) {
    let found = {
        let mut registry = registry();
        let owner = Owner::Meeting(meeting.to_string());
        let id = registry.find_owner(&owner).map(|activity| activity.id.clone());
        id.and_then(|id| registry.list.iter_mut().find(|activity| activity.id == id)).map(|activity| {
            activity.open = Some(Open::Page(page.to_string()));
        })
    };
    if found.is_some() {
        changed(state);
    }
}

/// Un agent a lancé l’écoute (AP-14) : « Ouvrir » mène à sa conversation.
pub fn meeting_conversation(state: &AppState, meeting: &str, conversation: &str) {
    let found = {
        let mut registry = registry();
        let id = registry.find_owner(&Owner::Meeting(meeting.to_string())).map(|activity| activity.id.clone());
        id.and_then(|id| registry.list.iter_mut().find(|activity| activity.id == id)).map(|activity| {
            activity.open = Some(Open::Conversation(conversation.to_string()));
        })
    };
    if found.is_some() {
        changed(state);
    }
}

/// Le micro de l’écoute ne donne plus de son (`false`), ou est revenu : la pastille le dit à la place des barres plates.
pub fn meeting_mic(state: &AppState, meeting: &str, heard: bool) {
    let label = crate::i18n::tr(if heard { "J’écoute la réunion" } else { "Le micro ne donne aucun son" });
    let found = {
        let mut registry = registry();
        let id = registry.find_owner(&Owner::Meeting(meeting.to_string())).map(|activity| activity.id.clone());
        id.and_then(|id| registry.list.iter_mut().find(|activity| activity.id == id)).map(|activity| activity.label = label.clone())
    };
    if found.is_some() {
        super::hearing::hears_mic(meeting, if heard { super::hearing::Mic::On } else { super::hearing::Mic::Muted });
        changed(state);
        // Le retour du son ne se dit pas : le signe revient, l’écoute continue.
        if heard {
            super::hearing::show(state);
        } else {
            super::hearing::say(state, meeting, label, false);
        }
    }
}

/// Ce que « Ouvrir » ouvrait pendant l’écoute : la nouvelle « réunion prête » y mène aussi.
pub fn meeting_target(meeting: &str) -> Option<String> {
    let registry = registry();
    match registry.find_owner(&Owner::Meeting(meeting.to_string()))?.open.clone()? {
        Open::Conversation(id) => Some(id),
        Open::Page(page) => Some(format!("{}{page}", super::tell::PAGE_TARGET)),
    }
}

/// L’enregistrement s’est arrêté (bouton, panne, fin) : l’écoute se ferme.
pub fn meeting_ended(state: &AppState, meeting: &str) {
    end_owner(state, &Owner::Meeting(meeting.to_string()));
    super::hearing::end(state, meeting);
}

/// La conversation vocale continue commence (AP-12) : « Conversation à la voix », le micro ouvert se voit dans le
/// menu de l’icône et la liste des activités.
pub fn live_started(state: &AppState) {
    end_owner(state, &Owner::Live);
    start_core(
        state,
        New {
            kind: Kind::Listening,
            label: crate::i18n::tr("Conversation à la voix"),
            detail: None,
            progress: None,
            owner: Owner::Live,
            source: crate::i18n::tr("Pastille"),
            open: None,
        },
    );
}

/// La conversation vocale est finie : le micro est fermé.
pub fn live_ended(state: &AppState) {
    end_owner(state, &Owner::Live);
}

/// Travail d’un agent suivi par la coquille : `step` absent, il a fini. Un délégué se montre dans l’activité de sa
/// coordinatrice ; un agent dans son fil a la sienne. Rien ne se redessine si rien n’a changé.
pub fn work(state: &AppState, mut work: Work) {
    if work.coordinator.is_some() && work.worker.id == crate::agent_roster::ALFRED {
        // Alfred ne fait pas ce travail lui-même : un worker le mène, avec son propre avatar (AP-58).
        work.worker = Worker { id: crate::agent_traces::WORKER.to_string(), name: crate::i18n::tr("Worker"), icon: None };
    }
    let agent = work.worker.id.clone();
    let touched = {
        let mut registry = registry();
        let mut touched = registry.set_busy(&work, now_ms());
        let Work { conversation, coordinator, worker, quiet, step, .. } = work;
        touched |= match coordinator {
            Some(coordinator) => registry.set_plan(&coordinator, &conversation, step.filter(|step| step.progress.is_some() && !quiet)),
            None => registry.set_work(&conversation, &worker.name, step.filter(|_| !quiet), now_ms()),
        };
        touched
    };
    if touched {
        changed(state);
    }
    // La flèche « → Agenda » s’en va quand l’agent a fini (AP-91).
    super::agent_works(state, &agent, !tasks_of(&agent).is_empty());
}

/// Tâches en cours d’un agent, pour qu’Alfred dise ce qu’il fait (AP-50).
pub fn tasks_of(agent: &str) -> Vec<Task> {
    registry().busy().into_iter().find(|busy| busy.worker.id == agent).map(|busy| busy.tasks).unwrap_or_default()
}

/// Dernière tâche confiée par chaque coordinatrice (millisecondes).
fn entrusted_at() -> &'static Mutex<std::collections::HashMap<String, i64>> {
    static ENTRUSTED: OnceLock<Mutex<std::collections::HashMap<String, i64>>> = OnceLock::new();
    ENTRUSTED.get_or_init(Default::default)
}

/// `coordinator` vient de confier ou de relancer une tâche.
pub fn entrusted(coordinator: &str) {
    if let Ok(mut entrusted) = entrusted_at().lock() {
        entrusted.insert(coordinator.to_string(), now_ms());
    }
    super::work_entrusted(coordinator);
}

/// « C’est confié à Mails » : la fin courte d’un tour commencé à `since` qui a confié le travail. L’utilisateur attend le
/// résultat, pas cette annonce (AP-58) : elle ne se montre ni ne se dit. Une vraie réponse, longue, se garde.
pub fn only_entrusts(conversation: &str, since: i64, text: &str) -> bool {
    is_brief(text) && entrusted_at().lock().is_ok_and(|entrusted| entrusted.get(conversation).is_some_and(|at| *at >= since))
}

/// « Je cherche, je vous réponds dès que c’est prêt » : la fin courte d’un tour pendant qu’un sous-agent travaille encore
/// (`working`). Elle se montre ; la voix attend le résultat (AP-134).
pub fn only_waits(text: &str, working: bool) -> bool {
    working && is_brief(text)
}

fn is_brief(text: &str) -> bool {
    let text = text.trim();
    text.chars().count() <= super::SHORT_REPLY && !text.contains('\n') && !text.ends_with('?')
}

/// Tâches déléguées en cours, par coordinatrice : (coordinatrice, finies, en tout).
pub type DelegationProgress = Vec<(String, usize, usize)>;

/// Remet les activités des tâches déléguées d’après la base : une par coordinatrice qui a des tâches au travail.
pub fn sync_delegation(state: &AppState, working: DelegationProgress) {
    let mut touched = false;
    {
        let mut registry = registry();
        let current: Vec<String> = working.iter().map(|(coordinator, _, _)| coordinator.clone()).collect();
        touched |= registry.end_where(|activity| matches!(&activity.owner, Owner::Delegation(owner) if !current.contains(owner))) > 0;
        registry.plans.retain(|coordinator, _| current.contains(coordinator));
        registry.delegated = working.iter().map(|(coordinator, done, total)| (coordinator.clone(), (*done, *total))).collect();
        for (coordinator, done, total) in working {
            let owner = Owner::Delegation(coordinator.clone());
            let (label, detail, progress) = delegation_look(done, total, registry.plans.get(&coordinator).map(|(_, plan)| plan));
            match registry.find_owner(&owner).map(|activity| activity.id.clone()) {
                Some(_) => touched |= registry.show_delegation(&coordinator),
                None => {
                    let new = New {
                        kind: Kind::Working,
                        label,
                        detail,
                        progress,
                        owner,
                        source: "Alfred".into(),
                        open: Some(Open::Conversation(coordinator)),
                    };
                    touched |= registry.start(new, now_ms()).is_ok();
                }
            }
        }
    }
    if touched {
        changed(state);
    }
}

/// Un passage agentique d’automatisation : l’activité vit autant que cette garde.
pub struct AutomationGuard {
    owner: Owner,
}

impl Drop for AutomationGuard {
    fn drop(&mut self) {
        if let Some(state) = shared() {
            end_owner(&state, &self.owner);
        } else {
            registry().end_where(|activity| activity.owner == self.owner);
        }
    }
}

/// Commence l’activité d’un passage d’automatisation dans `conversation`.
pub fn automation(state: &AppState, automation: &str, name: &str, conversation: &str) -> AutomationGuard {
    let owner = Owner::Automation { automation: automation.to_string(), conversation: conversation.to_string() };
    let (label, detail) = match fits(name, MAX_LABEL) {
        Some(label) => (label, Some(crate::i18n::tr("Automatisation"))),
        None => (crate::i18n::tr("J’exécute une automatisation"), fits(name, MAX_DETAIL)),
    };
    start_core(
        state,
        New {
            kind: Kind::Working,
            label,
            detail,
            progress: None,
            owner: owner.clone(),
            source: crate::i18n::tr("Automatisations"),
            open: Some(Open::Conversation(conversation.to_string())),
        },
    );
    AutomationGuard { owner }
}

/// Fin d’un tour d’agent : ses activités de tour se ferment (dit par la coquille, qui tient les tours).
pub fn turn_ended(state: &AppState, conversation: &str) {
    if registry().turn_ended(conversation) > 0 {
        changed(state);
    }
}


// ---------------------------------------------------------------------------------------------------------------
// Outils d’agent
// ---------------------------------------------------------------------------------------------------------------

/// Outils `activity_start`, `activity_update`, `activity_end`.
pub fn tools() -> Vec<Value> {
    let kind = json!({ "enum": Kind::NAMES, "description": "Genre : listening (écouter un son, une réunion), reading (lire), writing (écrire, rédiger), searching (chercher), waiting (attendre un service, un build), working (autre travail)." });
    vec![
        json!({
            "name": "activity_start",
            "group": "pastille",
            "description": format!(
                "Montre dans la pastille d’Alfred, près de l’heure, un travail que tu mènes en arrière-plan, pendant que l’utilisateur fait autre chose : « J’écoute la réunion », « Je lis vos mails non lus ». Crée tes états à la volée, plusieurs à la fois ({MAX_PER_CONVERSATION} à l’écran ; au-delà, la plus ancienne laisse sa place). Libellé ≤ {MAX_LABEL} caractères, à la première personne, au présent ; précision ≤ {MAX_DETAIL}. Un texte trop long est refusé : reformule, ne coupe pas. Par défaut, l’activité se ferme à la fin de ton tour ; `lasts: \"conversation\"` la garde après ton tour (travail de fond que tu suis), jusqu’à `activity_end`, la fermeture de ta session, ou {DEFAULT_MINUTES} minutes sans `activity_update` (`minutes` change ce délai, {MAX_MINUTES} au plus). L’utilisateur peut l’arrêter : ton tour est alors interrompu. Rend `activity`, l’identifiant à passer aux deux autres outils."
            ),
            "inputSchema": { "type": "object", "required": ["label", "kind"], "additionalProperties": false, "properties": {
                "label": { "type": "string", "maxLength": MAX_LABEL },
                "kind": kind,
                "detail": { "type": "string", "maxLength": MAX_DETAIL, "description": "Précision montrée dans la liste dépliée : « Point d’équipe · 3 voix »." },
                "progress": { "type": "number", "minimum": 0, "maximum": 1, "description": "Avancement de 0 à 1, s’il est connu." },
                "lasts": { "enum": ["turn", "conversation"], "description": "turn (par défaut) : fermée à la fin de ton tour. conversation : gardée après." },
                "minutes": { "type": "integer", "minimum": 1, "maximum": MAX_MINUTES, "description": "Avec lasts=conversation : délai sans nouvelles avant fermeture." },
            } },
        }),
        json!({
            "name": "activity_update",
            "group": "pastille",
            "description": "Change une activité de la pastille : libellé, genre, précision, avancement. Chaque appel repousse son délai sans nouvelles.",
            "inputSchema": { "type": "object", "required": ["activity"], "additionalProperties": false, "properties": {
                "activity": { "type": "string" },
                "label": { "type": "string", "maxLength": MAX_LABEL },
                "kind": kind,
                "detail": { "type": "string", "maxLength": MAX_DETAIL, "description": "Vide : retire la précision." },
                "progress": { "type": ["number", "null"], "minimum": 0, "maximum": 1, "description": "null : retire l’avancement." },
            } },
        }),
        json!({
            "name": "activity_end",
            "group": "pastille",
            "description": "Ferme une activité de la pastille quand le travail est fini. Sans cet appel, une activité de tour se ferme à la fin de ton tour.",
            "inputSchema": { "type": "object", "required": ["activity"], "additionalProperties": false, "properties": {
                "activity": { "type": "string" },
            } },
        }),
    ]
}

/// Appel d’un outil d’activité par l’agent de `conversation`.
pub fn agent_tool(state: &AppState, conversation: &str, source: &str, name: &str, args: &Value) -> AppResult<Value> {
    let result = match name {
        "activity_start" => {
            let lasts = opt_arg::<String>(args, "lasts")?.unwrap_or_else(|| "turn".into());
            let minutes = opt_arg::<u32>(args, "minutes")?.unwrap_or(DEFAULT_MINUTES);
            if !(1..=MAX_MINUTES).contains(&minutes) {
                return Err(AppError::new(format!("`minutes` va de 1 à {MAX_MINUTES}.")));
            }
            let owner = match lasts.as_str() {
                "turn" => Owner::Turn(conversation.to_string()),
                "conversation" => Owner::Conversation { conversation: conversation.to_string(), minutes },
                other => return Err(AppError::new(format!("`lasts` vaut « turn » ou « conversation », pas « {other} »."))),
            };
            let new = New {
                kind: Kind::parse(&arg::<String>(args, "kind")?)?,
                label: arg(args, "label")?,
                detail: opt_arg(args, "detail")?,
                progress: opt_arg(args, "progress")?,
                owner,
                source: source.to_string(),
                open: Some(Open::Conversation(conversation.to_string())),
            };
            let watch = matches!(new.owner, Owner::Turn(_));
            let id = registry().start(new, now_ms())?;
            // La coquille tient les tours : elle dira au cœur quand celui-ci finit.
            if watch {
                state.emit(TURN_WATCH_EVENT, json!({ "conversation": conversation }));
            }
            json!({ "activity": id, "next": "Activité montrée dans la pastille. `activity_update` pour la changer, `activity_end` quand c’est fini." })
        }
        "activity_update" => {
            let id: String = arg(args, "activity")?;
            let patch = Patch {
                kind: opt_arg::<String>(args, "kind")?.map(|kind| Kind::parse(&kind)).transpose()?,
                label: opt_arg(args, "label")?,
                detail: opt_arg::<String>(args, "detail")?.map(|detail| Some(detail).filter(|text| !text.trim().is_empty())),
                progress: if args.get("progress").is_some() { Some(opt_arg::<f64>(args, "progress")?) } else { None },
            };
            registry().update(&id, Some(conversation), patch, now_ms())?;
            json!({ "activity": id, "updated": true })
        }
        "activity_end" => {
            let id: String = arg(args, "activity")?;
            registry().end(&id, Some(conversation))?;
            json!({ "activity": id, "ended": true })
        }
        _ => return Err(AppError::new(format!("Commande inconnue : {name}"))),
    };
    changed(state);
    Ok(result)
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes des fenêtres et des réglages
// ---------------------------------------------------------------------------------------------------------------

/// Ce qu’« Arrêter » doit faire, hors du verrou.
enum Stop {
    Interrupt(String),
    Meeting,
    Delegation(String),
    Live,
}

/// « Arrêter » : arrête vraiment ce que l’activité mène. Rend `{ stopped, message? }` ; une activité qui ne peut pas
/// s’arrêter d’ici le dit, sans disparaître.
/// « Arrêter » une tâche d’un agent : le tour de sa conversation, qu’elle ait une activité ou non.
async fn stop_task(state: &Arc<AppState>, conversation: &str) -> AppResult<Value> {
    Ok(match state.ask_ui(STOP_REQUEST, json!({ "conversation": conversation }), STOP_WAIT).await {
        Ok(_) => json!({ "stopped": true }),
        Err(error) => json!({
            "stopped": false,
            "message": crate::i18n::translate(&crate::i18n::fr(format!("Cette activité n’a pas pu être arrêtée d’ici : {}", error.message))),
        }),
    })
}

async fn stop(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let action = {
        let registry = registry();
        let activity = registry.get(id).ok_or_else(|| AppError::new("Cette activité est déjà finie."))?;
        match &activity.owner {
            Owner::Turn(conversation)
            | Owner::Work(conversation)
            | Owner::Conversation { conversation, .. }
            | Owner::Automation { conversation, .. } => {
                Stop::Interrupt(conversation.clone())
            }
            Owner::Meeting(_) => Stop::Meeting,
            Owner::Delegation(coordinator) => Stop::Delegation(coordinator.clone()),
            Owner::Live => Stop::Live,
        }
    };
    let outcome: AppResult<Option<String>> = match action {
        // La coquille tient les tours : elle arrête celui de la conversation, comme le bouton « Arrêter » de la page
        // Agent. Le tour arrêté, ou déjà fini, l’activité n’a plus de raison d’être.
        Stop::Interrupt(conversation) => state.ask_ui(STOP_REQUEST, json!({ "conversation": conversation }), STOP_WAIT).await.map(|_| None),
        Stop::Meeting => {
            let state = state.clone();
            crate::blocking::run(move || crate::meetings::stop_recording_from_pill(&state)).map(|_| None)
        }
        // Comme l’arrêt de la coordinatrice dans la page Agent : tâches annulées, délégués au travail arrêtés.
        Stop::Delegation(coordinator) => {
            state.ask_ui(STOP_REQUEST, json!({ "coordinator": coordinator }), STOP_WAIT).await.map(|_| None)
        }
        // La conversation vocale s’arrête ; son activité se ferme avec elle.
        Stop::Live => {
            super::live::stop();
            Ok(None)
        }
    };
    match outcome {
        Ok(message) => {
            // Une réunion se ferme à la fin de son enregistrement ; le reste tout de suite.
            if registry().get(id).is_some_and(|activity| !matches!(activity.owner, Owner::Meeting(_))) {
                registry().end_where(|activity| activity.id == id);
            }
            changed(state);
            Ok(json!({ "stopped": true, "message": message }))
        }
        Err(error) => Ok(json!({
            "stopped": false,
            "message": crate::i18n::translate(&crate::i18n::fr(format!("Cette activité n’a pas pu être arrêtée d’ici : {}", error.message))),

        })),
    }
}

/// « Ouvrir » : la conversation ou la page dans la fenêtre principale.
fn open(state: &AppState, id: &str) -> AppResult<Value> {
    let open = match id.strip_prefix(MENU_TASK) {
        Some(conversation) => Some(Open::Conversation(conversation.to_string())),
        None => registry().get(id).and_then(|activity| activity.open.clone()),
    };
    match open {
        Some(Open::Conversation(conversation)) => state.emit(super::OPEN_EVENT, json!({ "conversation": conversation })),
        Some(Open::Page(page)) => state.emit(super::OPEN_EVENT, json!({ "page": page })),
        None => {}
    }
    if let Some(app) = super::APP.get() {
        crate::background::reveal_main(app);
    }
    Ok(view_value())
}

/// Clic sur une activité dans le menu de l’icône : elle s’ouvre.
pub fn open_from_menu(id: &str) {
    if let Some(state) = shared() {
        let _ = open(&state, id);
    }
}

pub async fn command(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "pill.activities.state" => Ok(view_value()),
        "pill.activities.turnEnded" => {
            turn_ended(state, &arg::<String>(args, "conversation")?);
            Ok(Value::Null)
        }
        "pill.activities.stop" => stop(state, &arg::<String>(args, "id")?).await,
        "pill.activities.stopTask" => stop_task(state, &arg::<String>(args, "conversation")?).await,
        "pill.activities.open" => open(state, &arg::<String>(args, "id")?),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

/// Pour les tests des sources : l’activité des tâches d’une coordinatrice (identifiant, précision, avancement).
#[cfg(test)]
pub fn test_find_delegation(coordinator: &str) -> Option<(String, Option<String>, Option<f64>)> {
    registry()
        .find_owner(&Owner::Delegation(coordinator.to_string()))
        .map(|activity| (activity.id.clone(), activity.detail.clone(), activity.progress))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(label: &str, conversation: &str) -> New {
        New {
            kind: Kind::Listening,
            label: label.into(),
            detail: None,
            progress: None,
            owner: Owner::Turn(conversation.into()),
            source: "Alfred".into(),
            open: Some(Open::Conversation(conversation.into())),
        }
    }

    #[test]
    fn an_activity_is_created_on_the_fly_and_shown_first_when_it_listens() {
        let mut registry = Registry::default();
        let reading = registry.start(New { kind: Kind::Reading, progress: Some(0.42), ..agent("Je lis vos mails", "c1") }, 1_000).unwrap();
        let listening = registry.start(agent("J’écoute la réunion", "c1"), 500).unwrap();
        let view = registry.view();
        assert_eq!(view.activities[0].id, listening, "l’écoute passe devant");
        assert_eq!(view.activities[1].id, reading);
        assert_eq!(view.activities[1].progress, Some(0.42));
        let json = serde_json::to_value(&view.activities[0]).unwrap();
        assert_eq!(json["kind"], "listening");
        assert_eq!(json["open"], json!({ "kind": "conversation", "target": "c1" }));
    }

    #[test]
    fn a_long_label_is_refused_never_cut() {
        let mut registry = Registry::default();
        let long = "J’écoute la réunion d’équipe du lundi matin avec Paul";
        let refused = registry.start(agent(long, "c1"), 0).unwrap_err();
        assert!(refused.message.contains("Libellé trop long") && refused.message.contains(long), "{}", refused.message);
        assert!(registry.start(agent("", "c1"), 0).is_err());
        assert!(registry.start(agent("Deux\nlignes", "c1"), 0).is_err());
        assert!(registry.start(agent(&"é".repeat(MAX_LABEL), "c1"), 0).is_ok(), "40 caractères, accents compris, passent");
        let detail = New { detail: Some("x".repeat(MAX_DETAIL + 1)), ..agent("Je lis", "c1") };
        assert!(registry.start(detail, 0).is_err());
        let progress = New { progress: Some(1.5), ..agent("Je lis", "c1") };
        assert!(registry.start(progress, 0).unwrap_err().message.contains("entre 0 et 1"));
        assert_eq!(registry.view().activities.len(), 1, "rien n’est créé par un appel refusé");
    }

    #[test]
    fn a_ninth_activity_takes_the_place_of_the_oldest() {
        let mut registry = Registry::default();
        for i in 0..MAX_PER_CONVERSATION {
            registry.start(agent(&format!("Activité {i}"), "c1"), 0).unwrap();
        }
        registry.start(agent("Une de plus", "c1"), 0).unwrap();
        let labels: Vec<&str> = registry.list.iter().map(|known| known.label.as_str()).collect();
        assert!(labels.len() == MAX_PER_CONVERSATION && !labels.contains(&"Activité 0") && labels.contains(&"Une de plus"), "{labels:?}");
        assert!(registry.start(agent("Autre conversation", "c2"), 0).is_ok());
        // Le cœur n’entre pas dans le plafond d’un agent.
        let meeting = New { owner: Owner::Meeting("m1".into()), ..agent("J’écoute la réunion", "c1") };
        assert!(registry.start(meeting, 0).is_ok());
    }

    #[test]
    fn an_activity_closes_by_itself_when_its_owner_ends() {
        let mut registry = Registry::default();
        let turn = registry.start(agent("Je lis", "c1"), 0).unwrap();
        let kept = registry
            .start(New { owner: Owner::Conversation { conversation: "c1".into(), minutes: 10 }, ..agent("J’écoute", "c1") }, 0)
            .unwrap();
        let other = registry.start(agent("J’écris", "c2"), 0).unwrap();
        assert_eq!(registry.turn_ended("c1"), 1, "fin du tour : seule l’activité du tour se ferme");
        assert!(registry.get(&turn).is_none() && registry.get(&kept).is_some());
        // Sans nouvelles pendant son délai, l’activité de conversation se ferme ; une mise à jour le repousse.
        registry.update(&kept, Some("c1"), Patch { progress: Some(Some(0.5)), ..Patch::default() }, 9 * 60_000).unwrap();
        assert_eq!(registry.sweep(15 * 60_000, |_| true), 0);
        assert_eq!(registry.sweep(20 * 60_000, |_| true), 1);
        // Session fermée : tout ce que l’agent avait ouvert se ferme.
        assert_eq!(registry.sweep(20 * 60_000, |conversation| conversation != "c2"), 1);
        assert!(registry.get(&other).is_none());
        // Un tour muet ne garde pas son activité au-delà de la borne de sûreté.
        registry.start(agent("Je cherche", "c4"), 0).unwrap();
        assert_eq!(registry.sweep(TURN_SAFETY_MS + 1, |_| true), 1);
    }

    #[test]
    fn an_agent_only_touches_its_own_activities() {
        let mut registry = Registry::default();
        let id = registry.start(agent("Je lis", "c1"), 0).unwrap();
        assert!(registry.update(&id, Some("c2"), Patch { label: Some("Volé".into()), ..Patch::default() }, 0).is_err());
        assert!(registry.end(&id, Some("c2")).is_err());
        registry.update(&id, Some("c1"), Patch { label: Some("Je lis le 2e mail".into()), detail: Some(Some("Boîte pro".into())), ..Patch::default() }, 0).unwrap();
        assert_eq!(registry.get(&id).unwrap().label, "Je lis le 2e mail");
        assert!(registry.update(&id, Some("c1"), Patch { label: Some("x".repeat(41)), ..Patch::default() }, 0).is_err());
        assert_eq!(registry.end(&id, Some("c1")).unwrap().id, id);
        assert!(registry.end(&id, Some("c1")).unwrap_err().message.contains("finie"));
    }

    /// L’activité retirée (l’utilisateur regarde le fil), l’agent travaille encore : la pastille ouverte reste (AP-58).
    #[test]
    fn a_meeting_shows_while_it_records_and_stops_from_the_pill() {
        let _one = crate::meetings::ONE_RECORDING.blocking_lock();
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let meeting = format!("m-{}", uuid::Uuid::new_v4().simple());
        meeting_started(&state, &meeting, "Point d’équipe");
        let owner = Owner::Meeting(meeting.clone());
        let found = registry().find_owner(&owner).cloned().unwrap();
        assert_eq!((found.kind, found.detail.as_deref()), (Kind::Listening, Some("Point d’équipe")));
        assert_eq!(found.label, crate::i18n::tr("J’écoute la réunion"));
        meeting_page(&state, &meeting, "reunions/direct");
        assert_eq!(registry().find_owner(&owner).unwrap().open, Some(Open::Page("reunions/direct".into())));
        // « Arrêter » passe par l’arrêt de l’enregistrement : sans réunion en cours, la panne est dite, l’activité reste.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let answer = runtime.block_on(stop(&state, &found.id)).unwrap();
        assert_eq!(answer["stopped"], false);
        assert!(answer["message"].as_str().unwrap().contains("Aucune réunion"), "{answer}");
        assert!(registry().get(&found.id).is_some(), "une erreur n’est jamais une absence");
        // Micro perdu, puis revenu : la pastille le dit à la place de « J’écoute la réunion ».
        meeting_mic(&state, &meeting, false);
        assert_eq!(registry().find_owner(&owner).unwrap().label, crate::i18n::tr("Le micro ne donne aucun son"));
        meeting_mic(&state, &meeting, true);
        assert_eq!(registry().find_owner(&owner).unwrap().label, crate::i18n::tr("J’écoute la réunion"));
        meeting_ended(&state, &meeting);
        assert!(registry().find_owner(&owner).is_none(), "l’enregistrement arrêté ferme l’écoute");
    }

    /// Un agent mène plusieurs tâches : il se montre une fois, avec chacune. Une tâche à l’écran compte, sans activité.
    #[test]
    fn an_agent_shows_once_with_every_task() {
        let mut registry = Registry::default();
        let work = |conversation: &str, title: &str, step: Option<&str>| Work {
            conversation: conversation.into(),
            coordinator: None,
            worker: Worker { id: "mails".into(), name: "Mails".into(), icon: Some("mail".into()) },
            title: Some(title.into()),
            asked: None,
            quiet: true,
            step: step.map(|label| PlanStep { label: label.into(), detail: None, progress: None, plan: Vec::new() }),
        };
        assert!(registry.set_busy(&work("b", "Trouver le contrat", Some("Je cherche")), 20));
        assert!(registry.set_busy(&work("a", "Lire les mails", Some("1/2 · Lire")), 10));
        assert!(!registry.set_busy(&work("a", "Lire les mails", Some("1/2 · Lire")), 30), "rien de neuf");
        assert!(registry.set_busy(&work("a", "Lire les mails", Some("2/2 · Trier")), 30));
        let view = registry.view();
        assert_eq!(view.workers.len(), 1);
        let tasks: Vec<_> = view.workers[0].tasks.iter().map(|task| (task.title.as_str(), task.step.as_str(), task.started_at)).collect();
        assert_eq!(tasks, [("Lire les mails", "2/2 · Trier", 10), ("Trouver le contrat", "Je cherche", 20)]);
        assert!(view.activities.is_empty(), "une tâche à l’écran n’a pas d’activité");
        assert!(registry.set_busy(&work("a", "", None), 40) && registry.set_busy(&work("b", "", None), 40));
        let view = registry.view();
        assert!(view.workers.is_empty());
    }

    /// AP-121 : sans mission ni automatisation, l’action est l’activité que l’agent déclare. La demande reste au cœur.
    #[test]
    fn a_task_without_a_title_takes_the_declared_activity_never_the_request() {
        let mut registry = Registry::default();
        let work = |conversation: &str, title: Option<&str>| Work {
            conversation: conversation.into(),
            coordinator: None,
            worker: Worker { id: "mails".into(), name: "Mails".into(), icon: None },
            title: title.map(Into::into),
            asked: Some("Peux-tu relever mes mails ?".into()),
            quiet: true,
            step: Some(PlanStep { label: "Mails travaille".into(), detail: None, progress: None, plan: Vec::new() }),
        };
        registry.set_busy(&work("fil", None), 0);
        registry.set_busy(&work("mission", Some("Trier les factures")), 1);
        let titles = |registry: &Registry| registry.view().workers[0].tasks.iter().map(|task| task.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&registry), ["", "Trier les factures"], "rien de connu : le nom seul");
        for conversation in ["fil", "mission"] {
            registry.start(New { kind: Kind::Reading, source: "Mails".into(), ..agent("Je lis vos mails", conversation) }, 2).unwrap();
        }
        assert_eq!(titles(&registry), ["Je lis vos mails", "Trier les factures"]);
        let view = registry.view();
        assert_eq!(view.workers[0].tasks[0].asked, "Peux-tu relever mes mails ?", "Alfred sait ce qui est demandé");
        assert!(!serde_json::to_string(&view).unwrap().contains("Peux-tu"), "la demande ne s’affiche nulle part");
    }

    /// AP-115 : Alfred confie, finit son tour, l’agent travaille : Alfred est au repos. L’agent rend compte, Alfred parle.
    #[test]
    fn the_icon_turns_for_alfred_not_for_another_agent() {
        let mut registry = Registry::default();
        let work = |conversation: &str, id: &str, busy: bool| Work {
            conversation: conversation.into(),
            coordinator: None,
            worker: Worker { id: id.into(), name: id.into(), icon: None },
            title: None,
            asked: None,
            quiet: false,
            step: busy.then(|| PlanStep { label: "Je travaille".into(), detail: None, progress: None, plan: Vec::new() }),
        };
        let says = |alfred: bool, anyone: bool| Running { alfred, anyone, listens: false };
        assert_eq!(registry.running(), says(false, false));
        registry.set_busy(&work("fil", crate::agent_roster::ALFRED, true), 0);
        assert_eq!(registry.running(), says(true, true));
        // Il confie à Mails et finit : la tâche déléguée porte son nom, le travail est à Mails.
        let led = New { kind: Kind::Working, owner: Owner::Delegation("fil".into()), ..agent("Je mène des tâches déléguées", "fil") };
        registry.start(led, 0).unwrap();
        registry.set_busy(&work("fil-mails", "mails", true), 0);
        registry.set_busy(&work("fil", crate::agent_roster::ALFRED, false), 0);
        assert_eq!(registry.running(), says(false, true));
        // Une activité que Mails déclare, un passage d’automatisation : pas à Alfred non plus.
        registry.start(New { kind: Kind::Reading, source: "Mails".into(), ..agent("Je lis vos mails", "fil-mails") }, 0).unwrap();
        let passage = Owner::Automation { automation: "tri".into(), conversation: "auto-1".into() };
        registry.start(New { kind: Kind::Working, owner: passage, source: "Automatisations".into(), ..agent("Tri", "auto-1") }, 0).unwrap();
        assert_eq!(registry.running(), says(false, true));
        // Mails rend compte, Alfred parle.
        registry.set_busy(&work("fil-mails", "mails", false), 0);
        registry.set_busy(&work("fil", crate::agent_roster::ALFRED, true), 0);
        assert!(registry.running().alfred);
        registry.set_busy(&work("fil", crate::agent_roster::ALFRED, false), 0);
        assert!(!registry.running().alfred);
        // Un worker, sans agent de métier, est à lui.
        registry.set_busy(&work("tache", crate::agent_traces::WORKER, true), 0);
        assert!(registry.running().alfred);
    }

    /// AP-115 : le menu du clic droit ne dit plus « Je mène des tâches déléguées » quand Alfred est au repos.
    #[test]
    fn the_menu_names_the_agent_that_works_while_alfred_rests() {
        let mut registry = Registry::default();
        let busy = |registry: &mut Registry, conversation: &str, id: &str, name: &str, busy: bool| {
            let work = Work {
                conversation: conversation.into(),
                coordinator: None,
                worker: Worker { id: id.into(), name: name.into(), icon: None },
                title: None,
                asked: None,
                quiet: true,
                step: busy.then(|| PlanStep { label: "Je travaille".into(), detail: None, progress: None, plan: Vec::new() }),
            };
            registry.set_busy(&work, 0);
        };
        let labels = |registry: &Registry| registry.menu_lines().into_iter().map(|(_, label)| label).collect::<Vec<_>>();
        let led = New { kind: Kind::Working, owner: Owner::Delegation("fil".into()), ..agent("Je mène des tâches déléguées", "fil") };
        registry.start(led, 0).unwrap();
        // Alfred travaille aussi : la ligne est à lui.
        busy(&mut registry, "fil", crate::agent_roster::ALFRED, "Alfred", true);
        busy(&mut registry, "mission", "mails", "Mails", true);
        assert_eq!(labels(&registry), ["Je mène des tâches déléguées"]);
        // Il finit : le menu nomme Mails, une fois, et ouvre son travail.
        busy(&mut registry, "fil", crate::agent_roster::ALFRED, "Alfred", false);
        busy(&mut registry, "mission-2", "mails", "Mails", true);
        assert_eq!(registry.menu_lines(), [("task:mission".to_string(), "Mails".to_string())]);
        // Mails dit lui-même ce qu’il fait : une seule ligne, à son nom.
        registry.start(New { kind: Kind::Reading, source: "Mails".into(), ..agent("Je lis vos mails", "mission") }, 0).unwrap();
        assert_eq!(labels(&registry), ["Mails · Je lis vos mails"]);
        // Un worker est le travail d’Alfred ; plus personne au travail : rien.
        registry.turn_ended("mission");
        busy(&mut registry, "aide", crate::agent_traces::WORKER, "Worker", true);
        assert_eq!(labels(&registry), ["Je mène des tâches déléguées"]);
        for (conversation, id) in [("aide", crate::agent_traces::WORKER), ("mission", "mails"), ("mission-2", "mails")] {
            busy(&mut registry, conversation, id, id, false);
        }
        assert!(labels(&registry).is_empty());
    }

    #[test]
    fn the_plan_of_the_only_delegate_shows_in_the_activity() {
        let mut registry = Registry::default();
        registry.start(New { owner: Owner::Delegation("c1".into()), ..agent("Je mène des tâches déléguées", "c1") }, 0).unwrap();
        registry.delegated.insert("c1".into(), (0, 1));
        let step = |label: &str| Some(PlanStep { label: label.into(), detail: None, progress: Some(0.25), plan: Vec::new() });
        assert!(registry.set_plan("c1", "builder-1", step("2/4 · Écrire la page")));
        assert!(!registry.set_plan("c1", "builder-1", step("2/4 · Écrire la page")), "rien de neuf : rien à redessiner");
        let shown = registry.find_owner(&Owner::Delegation("c1".into())).unwrap();
        assert_eq!((shown.label.as_str(), shown.progress), ("2/4 · Écrire la page", Some(0.25)));
        // Le travail d’Alfred dans son fil a sa propre activité, qui se ferme avec lui.
        assert!(registry.set_work("c1", "Alfred", Some(PlanStep { label: "Je travaille".into(), detail: None, progress: None, plan: Vec::new() }), 0));
        assert_eq!(registry.find_owner(&Owner::Work("c1".into())).unwrap().label, "Je travaille");
        assert!(registry.set_work("c1", "Alfred", None, 0) && !registry.set_work("c1", "Alfred", None, 0));
        // Un autre délégué qui finit n’efface rien ; plusieurs tâches : le compte revient.
        assert!(!registry.set_plan("c1", "autre", None));
        registry.delegated.insert("c1".into(), (1, 2));
        assert!(registry.show_delegation("c1"));
        assert_eq!(registry.find_owner(&Owner::Delegation("c1".into())).unwrap().detail.as_deref(), Some("1 sur 2 finies"));
    }

    #[test]
    fn the_meeting_and_delegation_sources_follow_the_core() {
        let mut registry = Registry::default();
        let meeting = New {
            owner: Owner::Meeting("m1".into()),
            label: crate::i18n::tr("J’écoute la réunion"),
            detail: fits("Point d’équipe", MAX_DETAIL),
            open: None,
            ..agent("x", "c1")
        };
        registry.start(meeting, 0).unwrap();
        assert!(registry.find_owner(&Owner::Meeting("m1".into())).is_some());
        assert_eq!(registry.end_where(|activity| activity.owner == Owner::Meeting("m1".into())), 1);
        // Un titre trop long n’est pas coupé : il n’est pas montré.
        assert_eq!(fits(&"mot ".repeat(30), MAX_DETAIL), None);
        assert_eq!(fits("Revue", MAX_LABEL).as_deref(), Some("Revue"));
    }
}
