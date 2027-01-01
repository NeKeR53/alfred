//! `delegate` : un lot de tâches vérifié en entier avant tout lancement, avec son périmètre, son harnais et son dossier.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;
use serde_json::{json, Value};

use super::status::BY_DELEGATE;
use super::lineage::{passage_of, task_of};
use super::coordinators::valid_mode;
use crate::agents::adapters::delegation_store::{open, remember_harness, tasks_of};
use crate::agents::session::Harness;
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::Base;
use crate::agents::adapters::delegation_store as store;
use crate::agents::adapters::folder_files as files;

pub(super) fn autonomy_of(mode: &str) -> &'static str {
    if mode == "complet" {
        "auto"
    } else {
        "workspace"
    }
}

/// Harnais de la coordinatrice : celui de sa session ouverte (gardé au passage), sinon le dernier gardé ; `None` tant
/// qu’aucun n’est connu.
pub(super) fn coordinator_harness(state: &AppState, db: &Base, coordinator: &str) -> Option<Harness> {
    if let Some(live) = crate::agents::session::harness_of(state, coordinator) {
        let _ = remember_harness(db, coordinator, &live);
        return Some(live);
    }
    store::kept_harness(db, coordinator).ok().flatten()
}

/// Harnais d’un délégué : ce que sa tâche précise l’emporte, le reste vient de la coordinatrice. Le modèle ne se
/// reprend que sur le même harnais, l’effort que pour le même modèle : un effort dépend du modèle (OpenCode refuse
/// celui que le modèle n’offre pas). Le booléen dit si le délégué garde le modèle de la coordinatrice : la coquille
/// prend alors modèle et effort tels quels, même absents (choix par défaut du CLI), sans les choix des réglages.
pub(super) fn resolved(task: &Harness, coordinator: Option<&Harness>) -> (Harness, bool) {
    let Some(coordinator) = coordinator.filter(|coordinator| coordinator.provider.is_some()) else {
        return (task.clone(), false);
    };
    let provider = task.provider.clone().or_else(|| coordinator.provider.clone());
    let same_provider = provider == coordinator.provider;
    let model = if task.model.is_some() || !same_provider { task.model.clone() } else { coordinator.model.clone() };
    let same_model = same_provider && model == coordinator.model;
    let effort = if task.effort.is_some() || !same_model { task.effort.clone() } else { coordinator.effort.clone() };
    (Harness { provider, model, effort }, same_model)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TaskInput {
    pub(super) key: String,
    pub(super) goal: String,
    /// Sous-dossier du dossier de la coordinatrice.
    #[serde(default)]
    pub(super) path: Option<String>,
    /// Dossier accordé au module de la coordinatrice (agent de page) : `{ id, path? }`.
    #[serde(default)]
    pub(super) folder: Option<Value>,
    #[serde(default)]
    pub(super) mode: Option<String>,
    #[serde(default)]
    pub(super) depends_on: Vec<String>,
    /// Harnais, modèle et effort ; absents, ceux de la coordinatrice (`resolved`).
    #[serde(default)]
    pub(super) provider: Option<String>,
    #[serde(default)]
    pub(super) model: Option<String>,
    #[serde(default)]
    pub(super) effort: Option<String>,
    /// Module dont la tâche porte le travail : le délégué prend son harnais, son modèle et son effort, et n’atteint
    /// que lui (`module_task_harness`, `attach`).
    #[serde(default)]
    pub(super) module: Option<String>,
    /// Agent d’Alfred qui mène la tâche (`agent_roster.rs`) : son harnais par défaut, ses consignes, sa conversation.
    #[serde(default)]
    pub(super) agent: Option<String>,
}

/// Nom d’un module, pour l’utilisateur ; son identifiant s’il n’en a pas.
pub(super) fn module_name(state: &AppState, module: &str) -> String {
    state
        .try_space()
        .and_then(|space| space.module(module).ok())
        .map(|manifest| manifest.name)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| module.to_owned())
}

/// Harnais d’une tâche portée par un module : celui du module (`module_agent::module_harness`), qui l’emporte sur ce
/// que la tâche ou la coordinatrice précisent ; `None` si le module n’en a pas. Un module secret demande un modèle
/// secret réglé pour lui : sinon la tâche ne part pas (`ai-secret`).
pub(super) fn module_task_harness(state: &AppState, module: &str) -> AppResult<Option<Harness>> {
    let harness = crate::agents::module_agent::module_harness(state, module);
    if state.port::<dyn crate::ai::api::Secrecy>().module_secret(state, module) {
        let Some(own) = &harness else {
            return Err(crate::ai::api::refused(module, crate::kernel::i18n::fr("aucun modèle n’est réglé pour lui, la tâche ne part pas.")));
        };
        let provider = own.provider.as_deref().unwrap_or_default();
        if !state.port::<dyn crate::ai::api::Secrecy>().harness_secret(state, provider, own.model.as_deref()) {
            let title = state.port::<dyn crate::ai::api::Secrecy>().harness_title(provider, own.model.as_deref());
            return Err(crate::ai::api::refused(module, &crate::kernel::i18n::fr(format!("{title} n’est pas un modèle secret, la tâche ne part pas."))));
        }
    }
    Ok(harness)
}

/// Résultat d’une tâche que la coordinatrice ne voit pas : celle d’un module secret, quand elle ne tourne pas sur un
/// modèle secret. Rend la phrase qui le remplace.
pub(super) fn kept_result(state: &AppState, coordinator: &str, module: Option<&str>) -> Option<String> {
    let module = module?;
    if !state.port::<dyn crate::ai::api::Secrecy>().module_secret(state, module) || state.port::<dyn crate::ai::api::Secrecy>().conversation_secret(state, coordinator) {
        return None;
    }
    Some(format!("Résultat gardé dans la conversation du délégué : le module {} est secret.", module_name(state, module)))
}

/// Tâches telles que la coordinatrice les lit : le résultat d’un module secret n’y est pas (`kept_result`).
pub(super) fn masked(state: &AppState, coordinator: &str, mut tasks: Vec<Value>) -> Vec<Value> {
    for task in &mut tasks {
        if let Some(kept) = kept_result(state, coordinator, task["module"].as_str()) {
            if !task["summary"].is_null() {
                task["summary"] = json!(kept);
            }
            task["artifacts"] = json!([]);
            task["questions"] = json!([]);
        }
    }
    tasks
}

/// Ordre topologique des clés ; une dépendance inconnue ou un cycle refuse tout le lot.
pub(super) fn topological(tasks: &[TaskInput]) -> AppResult<Vec<usize>> {
    let index: HashMap<&str, usize> = tasks.iter().enumerate().map(|(i, task)| (task.key.as_str(), i)).collect();
    let mut state = vec![0_u8; tasks.len()];
    let mut order = Vec::new();
    fn visit(i: usize, tasks: &[TaskInput], index: &HashMap<&str, usize>, state: &mut [u8], order: &mut Vec<usize>) -> AppResult<()> {
        match state[i] {
            2 => return Ok(()),
            1 => return Err(AppError::new(format!("Les dépendances forment une boucle autour de « {} ».", tasks[i].key))),
            _ => {}
        }
        state[i] = 1;
        for dependency in &tasks[i].depends_on {
            let &j = index.get(dependency.as_str()).ok_or_else(|| {
                AppError::new(format!("La tâche « {} » dépend de « {dependency} », absente du lot.", tasks[i].key))
            })?;
            visit(j, tasks, index, state, order)?;
        }
        state[i] = 2;
        order.push(i);
        Ok(())
    }
    for i in 0..tasks.len() {
        visit(i, tasks, &index, &mut state, &mut order)?;
    }
    Ok(order)
}

/// La mission part-elle dans le fil unique de son agent (AP-46) ? Oui quand Alfred la confie à un autre agent. Non pour
/// le délégué d’un agent (lui-même), un travail tenu à un module, ou une coordinatrice bornée (page, automatisation) :
/// leur périmètre ne se pose pas sur un fil.
pub(super) fn goes_to_thread(state: &AppState, task: &Value) -> bool {
    let coordinator = task["coordinator"].as_str().unwrap_or_default();
    task["module"].is_null()
        && task["agent"].as_str().is_some_and(|agent| agent != crate::agents::agent_roster::agent_of(state, coordinator))
        && crate::kernel::conversation_scope::scope_of(state, coordinator).is_none()
}

/// Dossier d’une tâche : un sous-dossier de la coordinatrice, ou un dossier accordé au module qui l’a lancée.
/// `anywhere` : la coordinatrice est en « Ne jamais demander », son harnais ne borne pas ses dossiers ; `path` peut
/// alors être un chemin absolu.
pub(super) fn task_dir(state: &AppState, scope: Option<&AgentScope>, root: &Path, anywhere: bool, task: &TaskInput) -> AppResult<PathBuf> {
    if let Some(folder) = &task.folder {
        let scope = scope.ok_or_else(|| {
            AppError::new("Un dossier accordé (`folder`) ne vaut que pour une coordinatrice lancée par une page ; utilise `path`.")
        })?;
        let id = folder["id"].as_str().ok_or_else(|| AppError::new("`folder` demande son `id`."))?;
        return state.port::<dyn crate::accounts::api::Folders>().resolve_dir(state, &scope.module, id, folder["path"].as_str());
    }
    if let Some(asked) = task.path.as_deref().map(Path::new).filter(|_| anywhere && scope.is_none()) {
        let asked = root.join(asked);
        if !files::is_folder(&asked) {
            return Err(AppError::new(format!("La tâche « {} » vise un dossier introuvable.", task.key)));
        }
        return Ok(crate::accounts::api::plain(&files::real_path(&asked)?));
    }
    // `resolve` attend une racine déjà résolue (liens symboliques, `/var` → `/private/var` sous macOS).
    let root = files::real_path(root).map_err(|_| AppError::new("Le dossier de la coordinatrice est introuvable."))?;
    let path = crate::accounts::api::resolve(&root, task.path.as_deref().unwrap_or_default())?;
    if !files::is_folder(&path) {
        return Err(AppError::new(format!("La tâche « {} » vise un dossier introuvable.", task.key)));
    }
    Ok(crate::accounts::api::plain(&path))
}

/// Ce qui borne les délégués d’une coordinatrice (AP-22 à AP-25).
pub(super) struct Perimeter {
    /// Agent à fiche de la coordinatrice : chacun de ses délégués est cet agent, dans son périmètre.
    pub(super) agent: Option<String>,
    /// Automatisation dont un passage délègue, ou `tache:<id>` d’un délégué qui délègue : personne ne les relance.
    pub(super) passage: Option<String>,
    /// La conversation confie une tâche à un autre agent : toute conversation, sauf une page (passage obligé par Alfred
    /// retiré le 2026-12-22, `docs/garde-fous.md`).
    pub(super) entrusts: bool,
}

impl Perimeter {
    pub(super) fn of(state: &AppState, coordinator: &str, scope: Option<&AgentScope>) -> Self {
        let agent = crate::agents::agent_roster::agent_of(state, coordinator);
        let fiche = agent != crate::agents::agent_roster::ALFRED && agent != crate::agents::agent_roster::BUILDER;
        Perimeter {
            entrusts: scope.is_none() || passage_of(scope).is_some(),
            passage: passage_of(scope).or_else(|| task_of(state, coordinator).map(|id| format!("{BY_DELEGATE}{id}"))),
            agent: fiche.then_some(agent),
        }
    }

    /// Agent à qui la coordinatrice confie la tâche, s’il n’est ni Alfred ni elle-même.
    pub(super) fn entrusted<'a>(&self, task: &'a TaskInput) -> Option<&'a str> {
        let agent = task.agent.as_deref()?;
        (self.entrusts && agent != crate::agents::agent_roster::ALFRED && self.agent.as_deref() != Some(agent)).then_some(agent)
    }

    /// Une page ne sort pas de son module : elle ne confie rien à un agent de l’équipe. Rien d’autre n’est refusé.
    pub(super) fn check(&self, task: &TaskInput) -> AppResult<()> {
        match task.agent.as_deref().filter(|agent| !self.entrusts && self.agent.as_deref() != Some(*agent)) {
            Some(agent) => Err(AppError::new(format!(
                "« {} » : une conversation lancée par une page ne confie pas de tâche à l’agent « {agent} ». Retire `agent`.",
                task.key
            ))),
            None => Ok(()),
        }
    }
}

/// Coordinatrices dont un passage d’automatisation délègue pendant cette exécution d’Alfred. Une tâche d’un passage
/// qui n’y est pas vient d’une exécution arrêtée : son passage est fini.
pub(super) fn open_passages() -> &'static Mutex<HashSet<String>> {
    static OPEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    OPEN.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Refus d’un délégué sur un modèle public quand sa coordinatrice tourne sur un modèle secret : ce qu’elle lui
/// confie pourrait venir d’un module secret. Sans harnais précisé, le délégué prend celui de la coordinatrice.
pub(super) fn public_after_secret(state: &AppState, coordinator: &Harness, delegate: &Harness) -> Option<String> {
    let secret = |harness: &Harness| {
        harness.provider.as_deref().is_some_and(|provider| state.port::<dyn crate::ai::api::Secrecy>().harness_secret(state, provider, harness.model.as_deref()))
    };
    if !secret(coordinator) || delegate.provider.is_none() || secret(delegate) {
        return None;
    }
    let provider = delegate.provider.as_deref().unwrap_or_default();
    Some(crate::kernel::i18n::fr(format!(
        "ta conversation tourne sur un modèle secret, et {} n’en est pas un.",
        state.port::<dyn crate::ai::api::Secrecy>().harness_title(provider, delegate.model.as_deref())
    )))
}

/// Mode d’exécution d’un délégué : celui de sa coordinatrice (AP-68), lu dans sa session, sinon dans sa conversation
/// enregistrée, sinon le mode par défaut. Une limite que l’utilisateur a choisie (« Écrire dans son dossier », « Accord à
/// chaque action ») suit donc aussi. Une page et un module gardent le leur : `None`.
pub(super) fn inherited_autonomy(state: &AppState, coordinator: &str) -> Option<&'static str> {
    use crate::agents::session::Autonomy;
    if crate::kernel::conversation_scope::scope_of(state, coordinator).is_some_and(|scope| !crate::agents::unattended::is_run_scope(&scope)) {
        return None;
    }
    if let Some(live) = crate::agents::consents::autonomy(state, coordinator) {
        return Some(match live {
            Autonomy::Strict => "strict",
            Autonomy::Ask => "ask",
            Autonomy::Workspace => "workspace",
            Autonomy::Auto => "auto",
        });
    }
    let stored = crate::agents::consents::stored_autonomy(state, coordinator);
    Some(["strict", "workspace", "auto"].into_iter().find(|known| *known == stored).unwrap_or("ask"))
}

/// `delegate` : valide tout le lot, puis l’enregistre ; les tâches sans dépendance sont prêtes à partir.
pub fn delegate(state: &AppState, coordinator: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let db = open(&space)?;
    let (root, max_mode, marked) = store::coordinator_settings(&db, coordinator)?
        .ok_or_else(|| AppError::new("Cette conversation ne répartit pas le travail : l’utilisateur doit la désigner coordinatrice."))?;
    let request_id: Option<String> = opt_arg(args, "requestId")?;
    if let Some(request) = &request_id {
        let known = store::request_count(&db, coordinator, request)?;
        if known > 0 {
            let tasks: Vec<Value> = masked(state, coordinator, tasks_of(&db, coordinator)?);
            return Ok(json!({ "repeated": true, "tasks": tasks }));
        }
    }
    let tasks: Vec<TaskInput> = arg(args, "tasks")?;
    let scope = crate::kernel::conversation_scope::scope_of(state, coordinator);
    // Seule une page tient ses délégués à son module ; un passage d’automatisation a les droits de son agent.
    let page = scope.as_ref().filter(|scope| passage_of(Some(scope)).is_none());
    if tasks.is_empty() {
        return Err(AppError::new("Le lot est vide : donne au moins une tâche."));
    }
    let mut keys = BTreeSet::new();
    for task in &tasks {
        if task.key.trim().is_empty() || task.key.len() > 60 || !keys.insert(task.key.as_str()) {
            return Err(AppError::new(format!("Clé de tâche vide, trop longue ou en double : « {} ».", task.key)));
        }
        if task.goal.trim().is_empty() || task.goal.len() > 20_000 {
            return Err(AppError::new(format!("L’objectif de « {} » est vide ou trop long.", task.key)));
        }
        let mode = task.mode.as_deref().unwrap_or("espace-de-travail");
        if !valid_mode(mode) {
            return Err(AppError::new(format!("Mode inconnu pour « {} » : « complet » ou « espace-de-travail ».", task.key)));
        }
        // Hors d’une page, un mode au-dessus de celui de la coordinatrice prend le sien, sans refus.
        if mode == "complet" && max_mode != "complet" && page.is_some() {
            return Err(AppError::new(format!("« {} » ne peut pas être en mode complet : la coordinatrice ne l’est pas.", task.key)));
        }
        if let Some(provider) = &task.provider {
            if !crate::agents::PROVIDERS.contains(&provider.as_str()) {
                return Err(AppError::new(format!("Harnais inconnu pour « {} ».", task.key)));
            }
        }
        if let Some(model) = &task.model {
            crate::agents::simple_value("modèle", model)?;
        }
        if let Some(effort) = &task.effort {
            crate::agents::simple_value("effort", effort)?;
        }
    }
    let order = topological(&tasks)?;
    let perimeter = Perimeter::of(state, coordinator, scope.as_ref());
    for task in &tasks {
        perimeter.check(task)?;
    }
    // Dans un fil, un worker est plutôt un sous-agent natif (AP-87) : la réponse le conseille, la tâche part quand même.
    let native = scope.is_none()
        && !marked
        && tasks.iter().any(|task| perimeter.entrusted(task).is_none() && task.module.is_none());
    if perimeter.passage.is_some() {
        open_passages().lock().map_err(|_| AppError::new("La délégation est indisponible."))?.insert(coordinator.to_owned());
    }
    // Tâche confiée par Alfred à un autre agent : il peut travailler, et son harnais vaut pour ce que la tâche ne
    // précise pas. Le délégué d’un agent à fiche (lui-même) garde le harnais de sa coordinatrice.
    let mut agents: Vec<Option<Harness>> = Vec::new();
    for task in &tasks {
        agents.push(match perimeter.entrusted(task) {
            Some(agent) => {
                let definition = crate::agents::agent_roster::usable(state, agent)?.definition;
                Some(Harness { provider: definition.provider, model: definition.model, effort: definition.effort })
            }
            None => None,
        });
    }
    // Tâche portée par un module : il existe, la coordinatrice l’atteint, et son harnais est celui du module.
    let mut harnesses: Vec<Option<Harness>> = Vec::new();
    for task in &tasks {
        let Some(module) = &task.module else {
            harnesses.push(None);
            continue;
        };
        if space.module(module).is_err() {
            return Err(AppError::new(format!(
                "La tâche « {} » vise le module « {module} », absent de l’espace : `alfred api` liste les modules.",
                task.key
            )));
        }
        if let Some(scope) = page.filter(|scope| &scope.module != module) {
            return Err(AppError::new(format!(
                "Cette conversation a été lancée par le module « {} » : elle ne confie pas de travail sur « {module} ».",
                scope.module
            )));
        }
        harnesses.push(module_task_harness(state, module)?);
    }
    let mut dirs = Vec::new();
    for task in &tasks {
        dirs.push(task_dir(state, page, Path::new(&root), max_mode == "complet", task)?);
    }
    // Harnais, modèle et effort de chaque tâche : le module l’emporte sur la tâche, puis l’agent qui la mène si ni
    // le module ni la tâche n’en précisent un. Rien : ceux de la coordinatrice, au départ (`resolved`).
    let mut chosen: Vec<Harness> = Vec::new();
    for (i, task) in tasks.iter().enumerate() {
        let own = harnesses[i].as_ref();
        let pick = |module: Option<&Option<String>>, asked: &Option<String>| module.cloned().unwrap_or_else(|| asked.clone());
        let mut harness = Harness {
            provider: pick(own.map(|own| &own.provider), &task.provider),
            model: pick(own.map(|own| &own.model), &task.model),
            effort: pick(own.map(|own| &own.effort), &task.effort),
        };
        if let (None, None, Some(agent)) = (own, &harness.provider, agents[i].as_ref()) {
            if agent.provider.is_some() {
                harness = agent.clone();
            }
        }
        chosen.push(harness);
    }
    // Coordinatrice sur un modèle secret : aucun délégué sur un modèle public (AP-22).
    if let Some(coordinator_harness) = coordinator_harness(state, &db, coordinator) {
        for (i, task) in tasks.iter().enumerate() {
            if let Some(refused) = public_after_secret(state, &coordinator_harness, &chosen[i]) {
                return Err(AppError::new(format!("La tâche « {} » ne part pas : {refused}", task.key)));
            }
        }
    }
    let start = store::last_position(&db, coordinator)?;
    let now = crate::kernel::clock::now_millis();
    let asked_in = crate::agents::session::turn_of(state, coordinator);
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for (offset, &i) in order.iter().enumerate() {
        let task = &tasks[i];
        let id = uuid::Uuid::new_v4().to_string();
        let status = if task.depends_on.is_empty() { "ready" } else { "waiting" };
        let depends: Vec<&String> = task.depends_on.iter().map(|key| &ids[key]).collect();
        let harness = &chosen[i];
        store::insert_task(
            &db,
            &store::NewTask {
                id: &id,
                coordinator,
                request_id: request_id.as_deref(),
                key: &task.key,
                goal: &task.goal,
                cwd: &dirs[i].to_string_lossy(),
                mode: task.mode.as_deref().filter(|mode| *mode != "complet" || max_mode == "complet").unwrap_or("espace-de-travail"),
                depends: &serde_json::to_string(&depends)?,
                harness,
                status,
                position: start + 1 + offset as i64,
                now,
                module: task.module.as_deref(),
                agent: perimeter.entrusted(task).or(perimeter.agent.as_deref()),
                passage: perimeter.passage.as_deref(),
                asked_in: asked_in.as_deref(),
            },
        )?;
        ids.insert(task.key.clone(), id);
    }
    state.emit("agent:tasks", json!({ "coordinator": coordinator }));
    state.port::<dyn crate::kernel::contracts::user::Activity>().entrusted(coordinator);
    // Le départ se voit dans le fil d’Alfred : à qui, et quoi (AP-46).
    // La demande de la pastille qu’Alfred confie (AP-141). Elle ne fait jamais échouer l’envoi.
    let pill_request = args.get("request").and_then(Value::as_str);
    let mut unknown_request = false;
    if perimeter.entrusts {
        let from = crate::agents::agent_roster::agent_of(state, coordinator);
        for task in &tasks {
            let entrusted = perimeter.entrusted(task);
            // Les délégués d’un agent à fiche sont lui-même : pas de trace de mission (AP-22).
            if from != crate::agents::agent_roster::ALFRED && entrusted.is_none() {
                continue;
            }
            // Le choix d’Alfred sur une demande de la pastille apprend à l’aiguilleur (AP-91).
            if let (Some(agent), true) = (entrusted, from == crate::agents::agent_roster::ALFRED) {
                unknown_request |= !state.port::<dyn crate::ai::api::Routing>().entrusted(state, coordinator, agent, pill_request, ids.get(&task.key).map(String::as_str));
            }
            let to = entrusted.unwrap_or(crate::agents::agent_traces::WORKER);
            crate::agents::agent_traces::record(state, crate::agents::agent_traces::Kind::Mission, &from, to, &format!("« {} »\n{}", task.key, task.goal));
        }
    }
    let mut answer = json!({
        "tasks": masked(state, coordinator, tasks_of(&db, coordinator)?),
        "next": if perimeter.passage.is_some() {
            "Les tâches partent dès que leurs dépendances ont réussi. Personne ne te relancera : attends-les par `alfred task_status --wait 90`, à répéter jusqu’à leur fin, puis lis leurs rapports et finis ton tour. Elles s’arrêtent quand tu finis."
        } else {
            "Les tâches partent dès que leurs dépendances ont réussi. Termine ton tour : Alfred te relance avec le rapport de chaque tâche."
        },
    });
    if native {
        answer["hint"] = json!(crate::agents::agent_roster::WORKER_IS_NATIVE);
    }
    if unknown_request {
        answer["hint"] = json!(format!("« {} » ne désigne aucune demande de la pastille : la mission est partie quand même.", pill_request.unwrap_or_default()));
    }
    Ok(answer)
}
