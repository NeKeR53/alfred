//! Le registre des activités : qui travaille, ce qui s’affiche, sans effet sur le reste.

use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use serde::Serialize;
use serde_json::json;
use serde::Deserialize;
use crate::kernel::contracts::user::{Stage, Task};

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

    pub(super) fn parse(text: &str) -> AppResult<Kind> {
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
}

impl Owner {
    /// La conversation d’agent dont l’activité dépend, s’il y en a une.
    pub(super) fn conversation(&self) -> Option<&str> {
        match self {
            Owner::Turn(conversation) | Owner::Work(conversation) | Owner::Conversation { conversation, .. } => Some(conversation),
            Owner::Automation { conversation, .. } => Some(conversation),
            Owner::Delegation(coordinator) => Some(coordinator),
            Owner::Meeting(_) => None,
        }
    }

    /// Activité créée par un agent (et non par le cœur).
    pub(super) fn by_agent(&self) -> bool {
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
pub(super) fn delegation_look(done: usize, total: usize, plan: Option<&PlanStep>) -> (String, Option<String>, Option<f64>) {
    match plan.filter(|_| total == 1) {
        Some(plan) => (plan.label.clone(), plan.detail.clone(), plan.progress),
        None => (
            crate::kernel::i18n::tr("Je mène des tâches déléguées"),
            Some(crate::kernel::i18n::translate(&crate::kernel::i18n::fr(format!("{done} sur {total} finies")))),
            (total > 0).then(|| done as f64 / total as f64),
        ),
    }
}

#[derive(Debug, Default)]
pub struct Registry {
    pub(super) list: Vec<Activity>,
    /// Par conversation au travail : son agent.
    pub(super) workers: std::collections::BTreeMap<String, (Worker, Task)>,
    /// Par coordinatrice : la conversation du délégué et l’étape de son plan.
    pub(super) plans: std::collections::HashMap<String, (String, PlanStep)>,
    /// Par coordinatrice : ses tâches finies et en tout.
    pub(super) delegated: std::collections::HashMap<String, (usize, usize)>,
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

pub(super) fn check_detail(detail: &str) -> AppResult<Option<String>> {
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

pub(super) fn check_progress(progress: f64) -> AppResult<f64> {
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err(AppError::new(format!("Avancement invalide : {progress}. Donne une valeur entre 0 et 1 (0,42 pour 42 %).")));
    }
    Ok(progress)
}

/// Un texte du cœur qui tient dans la limite, sinon rien (jamais coupé).
pub(super) fn fits(text: &str, max: usize) -> Option<String> {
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

    pub(super) fn find_mut(&mut self, id: &str, conversation: Option<&str>) -> AppResult<&mut Activity> {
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
    pub(super) fn set_work(&mut self, conversation: &str, source: &str, step: Option<PlanStep>, now: i64) -> bool {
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
    pub(super) fn show_delegation(&mut self, coordinator: &str) -> bool {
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
    pub(super) fn set_plan(&mut self, coordinator: &str, conversation: &str, plan: Option<PlanStep>) -> bool {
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
    pub(super) fn sorted(&self) -> Vec<&Activity> {
        let mut list: Vec<&Activity> = self.list.iter().collect();
        list.sort_by_key(|activity| (activity.kind != Kind::Listening, std::cmp::Reverse(activity.started_at)));
        list
    }

    pub fn view(&self) -> View {
        View {
            activities: self
                .sorted()
                .into_iter()
                // Les avatars montrent déjà le travail confié (AP-58).
                .filter(|activity| !matches!(activity.owner, Owner::Delegation(_)))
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
    pub(super) fn busy(&self) -> Vec<Busy> {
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
    pub(super) fn declared(&self, conversation: &str) -> Option<String> {
        let own = self.list.iter().filter(|activity| activity.owner.by_agent() && activity.owner.conversation() == Some(conversation));
        own.max_by_key(|activity| activity.started_at).map(|activity| activity.label.clone())
    }

    /// Note le travail de la conversation ; `true` si ce que montre son agent change.
    pub(super) fn set_busy(&mut self, work: &Work, now: i64) -> bool {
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

    pub(super) fn running(&self) -> Running {
        let shown = || self.list.iter();
        let works = |activity: &Activity| activity.kind != Kind::Listening;
        let own = [crate::agents::api::ALFRED, crate::agents::api::WORKER];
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
    pub(super) fn menu_lines(&self) -> Vec<(String, String)> {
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
    pub(super) fn led_by_agents(&self) -> Vec<(String, String)> {
        let listed = |conversation: &str| {
            let mut own = self.list.iter().filter(|activity| !matches!(activity.owner, Owner::Delegation(_)));
            own.any(|activity| activity.owner.conversation() == Some(conversation))
        };
        let told = |busy: &Busy| busy.tasks.iter().any(|task| listed(&task.conversation));
        let agents = self.busy().into_iter().filter(|busy| !told(busy));
        agents.filter_map(|busy| busy.tasks.first().map(|task| (format!("{MENU_TASK}{}", task.conversation), busy.worker.name.clone()))).collect()
    }
}

pub const MAX_LABEL: usize = 40;

pub const MAX_DETAIL: usize = 70;

/// Titre d’une tâche d’agent, au plus ; plus long, il est coupé (c’est la demande de l’utilisateur, pas un libellé).
pub(super) const MAX_TITLE: usize = 120;

/// Étapes d’un plan montrées, au plus.
pub(super) const MAX_STAGES: usize = 40;

/// Activités d’une même conversation d’agent, au plus.
pub const MAX_PER_CONVERSATION: usize = 8;

/// Activités en tout, au plus.
pub(super) const MAX_TOTAL: usize = if cfg!(test) { 256 } else { 32 }; // Les essais se partagent un seul registre et y laissent leurs missions.

/// Un tour d’agent qui ne se termine jamais (harnais muet) ne garde pas son activité plus longtemps.
pub(super) const TURN_SAFETY_MS: i64 = 4 * 60 * 60 * 1000;

pub(super) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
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

/// Ligne du menu qui nomme un agent : la suite est la conversation où il travaille.
pub(super) const MENU_TASK: &str = "task:";
