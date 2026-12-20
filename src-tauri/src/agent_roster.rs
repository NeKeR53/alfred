//! Agents d’Alfred (AP-6 à AP-9, `docs/agents-et-pastille.md`) : des fiches durables, chacune avec une mission, à la
//! place des conversations sans charte.
//!
//! - **Fiche** : nom, mission en une phrase, consignes, skills autorisés (parmi ceux de l’espace), harnais et modèle,
//!   ce que l’agent fait sans demander (`withoutAsking`), déclencheurs facultatifs (des automatisations agentiques de
//!   l’espace). Elle vit dans l’espace, comme le reste : `agents/<id>/agent.json` et `agents/<id>/instructions.md`.
//! - **Accord** : propre au poste, dans la base d’Alfred (table `agent_roster`), comme les automatisations (A-2, A-3).
//!   Une fiche n’est utilisable que si l’utilisateur l’a validée dans son état actuel (empreinte de `agent.json` et de
//!   `instructions.md`). Créée ou modifiée par l’utilisateur (Réglages › Agents), son geste la valide ; créée ou
//!   modifiée par un agent (`propose_agent`), ou retouchée à la main dans l’espace, elle est « à valider ».
//! - **Fournis d’office** : Alfred (l’agent principal, celui de toujours) et Builder (profil créateur seulement : il
//!   construit pages et modules). Ils n’ont pas de fichier ; leurs identifiants sont réservés.
//! - **Conversation** : une conversation appartient à un agent (`Conversation.agent`, Alfred par défaut). La coquille la
//!   rattache avant chaque session (`roster.bind`) ; le cœur garde ce lien hors de portée de l’agent.
//! - **Communication** (AP-8) : Alfred confie une mission à un agent (`send_to_agent`, une tâche de la délégation, dont
//!   le compte rendu revient dans la conversation d’origine). Entre agents, seulement des questions et des informations
//!   (`ask_agent`, `tell_agent`), avec un plafond de messages par paire sur une fenêtre de temps. Ces messages sont
//!   gardés dans la base de l’espace ; la coquille les dépose dans la conversation d’échanges de l’agent visé
//!   (`roster.lateral.claim`).
//! - **Mémoire** (AP-9) : la mémoire est commune ; une note porte le nom de l’agent qui l’écrit (source `agent` pour
//!   Alfred, `agent:<id>` pour les autres), et chaque agent est une source réglable dans Réglages › Mémoire. Chaque agent
//!   a aussi un carnet privé, un dossier Markdown local à l’espace (`.alfred/agents/<id>/carnet/`, jamais versionné).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::space::{valid_id, Space};
use crate::state::AppState;

pub const ALFRED: &str = "alfred";
pub const BUILDER: &str = "builder";
/// Dossier des fiches dans l’espace.
pub const DIR: &str = "agents";
const FILE: &str = "agent.json";
const INSTRUCTIONS: &str = "instructions.md";
/// Ce que l’interface écoute pour relire la liste.
pub const CHANGED: &str = "roster:changed";
/// Ce que la coquille écoute pour déposer les messages entre agents.
const LATERAL_EVENT: &str = "agent:lateral";

/// Plafond des messages entre deux agents (dans les deux sens) sur la fenêtre : repris d’Argos (D40, 20 en 10 min).
pub const LATERAL_LIMIT: i64 = 20;
pub const LATERAL_WINDOW_MS: i64 = 10 * 60 * 1000;

const MAX_NAME: usize = 60;
const MAX_MISSION: usize = 240;
const MAX_INSTRUCTIONS: usize = 20_000;
const MAX_MESSAGE: usize = 4_000;
const MAX_NOTE: usize = 200 * 1024;
const READ_PART: usize = 60_000;

/// Ce qu’un agent peut faire sans demander : écrire dans son dossier de travail, agir chez un service, lancer l’écoute
/// d’une réunion (micro et son du système, AP-14).
const FREE_ACTIONS: [&str; 3] = ["espace", "exterieur", "ecoute"];
const PROVIDERS: [&str; 3] = ["claude", "codex", "opencode"];

/// Fiche d’un agent, telle qu’elle est rangée dans `agent.json` (les consignes à part, dans `instructions.md`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Definition {
    pub id: String,
    pub name: String,
    /// La mission, en une phrase.
    pub mission: String,
    /// Skills de l’espace que l’agent peut utiliser.
    pub skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// `espace` : écrit dans son dossier de travail sans demander ; `exterieur` : agit chez un service sans demander ;
    /// `ecoute` : lance l’écoute d’une réunion sans demander.
    pub without_asking: Vec<String>,
    /// Capacités d’Alfred permises (AP-14, ids du catalogue des fonctionnalités). Absente (fiche d’avant AP-14) : les
    /// capacités `default` du catalogue (`agent_capabilities::granted`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<String>>,
    /// Automatisations agentiques de l’espace qui le lancent.
    pub triggers: Vec<String>,
}

/// Une fiche, ses consignes, et ce que le poste en sait.
#[derive(Debug, Clone)]
pub struct Agent {
    pub definition: Definition,
    pub instructions: String,
    pub built_in: bool,
    /// Validée dans son état actuel (toujours vrai pour Alfred et Builder).
    pub valid: bool,
    /// `user`, `agent`, ou `alfred` pour un agent fourni d’office.
    pub created_by: String,
    /// Fiche illisible : la raison.
    pub error: Option<String>,
}

impl Agent {
    fn view(&self, creator: bool) -> Value {
        let available = self.valid && self.error.is_none() && (self.definition.id != BUILDER || creator);
        json!({
            "id": self.definition.id,
            "name": self.definition.name,
            "mission": self.definition.mission,
            "instructions": self.instructions,
            "skills": self.definition.skills,
            "provider": self.definition.provider,
            "model": self.definition.model,
            "effort": self.definition.effort,
            "withoutAsking": self.definition.without_asking,
            "capabilities": if self.built_in { Value::Null } else { json!(crate::agent_capabilities::granted(&self.definition)) },
            "triggers": self.definition.triggers,
            "builtIn": self.built_in,
            "status": if self.valid { "valid" } else { "pending" },
            "createdBy": self.created_by,
            "available": available,
            "memorySource": memory_source(&self.definition.id),
            "error": self.error,
        })
    }
}

fn built_in(id: &str) -> Option<Agent> {
    let (name, mission) = match id {
        ALFRED => ("Alfred", "L’agent principal : il répond à la pastille, aide au quotidien et confie les grosses tâches aux autres agents."),
        BUILDER => ("Builder", "Construit pages et modules : il connaît le SDK d’Alfred et pilote les outils de construction."),
        _ => return None,
    };
    Some(Agent {
        definition: Definition { id: id.into(), name: name.into(), mission: mission.into(), ..Definition::default() },
        instructions: String::new(),
        built_in: true,
        valid: true,
        created_by: "alfred".into(),
        error: None,
    })
}

/// Le profil créateur est-il en vigueur ? Choisi, et sans refus des marketplaces (comme `isCreator` de la coquille).
pub fn is_creator(state: &AppState) -> bool {
    let chosen = state
        .app_db
        .lock()
        .ok()
        .and_then(|db| crate::app_db::get_setting(&db, crate::creator_access::PROFILE_SETTING).ok().flatten())
        .is_some_and(|value| value == "creator");
    chosen && crate::creator_access::notice(state).is_none()
}

/// Source de la mémoire qui signe les notes de l’agent : `agent` pour Alfred (celle d’avant les agents), `agent:<id>`.
pub fn memory_source(agent: &str) -> String {
    if agent == ALFRED { crate::memory::AGENT_SOURCE.to_string() } else { format!("agent:{agent}") }
}

// ---------------------------------------------------------------------------------------------------------------
// Fiches dans l’espace
// ---------------------------------------------------------------------------------------------------------------

fn agent_dir(space: &Space, id: &str) -> PathBuf {
    space.root.join(DIR).join(id)
}

/// Empreinte de ce que l’utilisateur valide : la fiche et ses consignes.
fn fingerprint(definition: &Definition, instructions: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_string(definition).unwrap_or_default());
    hasher.update(b"\n--\n");
    hasher.update(instructions.replace("\r\n", "\n").trim_end());
    crate::hex::encode(&hasher.finalize())
}

/// Lit la fiche `id` de l’espace : `None` si elle n’existe pas ; une fiche illisible rend son erreur dans `Agent`.
fn read_custom(space: &Space, id: &str) -> Option<(Definition, String, Option<String>)> {
    let dir = agent_dir(space, id);
    let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
    let instructions = std::fs::read_to_string(dir.join(INSTRUCTIONS)).unwrap_or_default();
    match serde_json::from_str::<Definition>(&text) {
        Ok(mut definition) => {
            definition.id = id.to_string();
            Some((definition, instructions, None))
        }
        Err(error) => Some((
            Definition { id: id.into(), name: id.into(), ..Definition::default() },
            instructions,
            Some(format!("agent.json illisible : {error}")),
        )),
    }
}

fn custom_ids(space: &Space) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(space.root.join(DIR)) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().join(FILE).is_file())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|id| valid_id(id) && built_in(id).is_none())
        .take(200)
        .collect();
    ids.sort();
    ids
}

fn space_key(space: &Space) -> String {
    space.root.to_string_lossy().to_string()
}

fn lock_db(state: &AppState) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    // Tables créées au premier usage, dans la base d’Alfred : hors de portée d’une écriture dans l’espace.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_roster (
           space TEXT NOT NULL, id TEXT NOT NULL, validated TEXT, created_by TEXT NOT NULL, updated_at TEXT NOT NULL,
           PRIMARY KEY (space, id));
         CREATE TABLE IF NOT EXISTS agent_bindings (conversation TEXT PRIMARY KEY, agent TEXT NOT NULL);",
    )?;
    Ok(db)
}

/// Accord gardé pour la fiche : empreinte validée et auteur.
fn approval(db: &Connection, space: &Space, id: &str) -> AppResult<Option<(Option<String>, String)>> {
    Ok(db
        .query_row(
            "SELECT validated, created_by FROM agent_roster WHERE space = ?1 AND id = ?2",
            params![space_key(space), id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn set_approval(db: &Connection, space: &Space, id: &str, validated: Option<&str>, created_by: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_roster (space, id, validated, created_by, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (space, id) DO UPDATE SET validated = excluded.validated, created_by = excluded.created_by,
           updated_at = excluded.updated_at",
        params![space_key(space), id, validated, created_by, crate::app_db::now()],
    )?;
    Ok(())
}

fn custom(db: &Connection, space: &Space, id: &str) -> Option<Agent> {
    let (definition, instructions, error) = read_custom(space, id)?;
    let (validated, created_by) = approval(db, space, id).ok().flatten().unwrap_or((None, "agent".into()));
    let valid = error.is_none() && validated.as_deref() == Some(fingerprint(&definition, &instructions).as_str());
    Some(Agent { definition, instructions, built_in: false, valid, created_by, error })
}

/// Toutes les fiches : Alfred, Builder, puis celles de l’espace par identifiant.
pub fn all(state: &AppState) -> AppResult<Vec<Agent>> {
    let mut agents: Vec<Agent> = [ALFRED, BUILDER].iter().filter_map(|id| built_in(id)).collect();
    let Some(space) = state.try_space() else { return Ok(agents) };
    let db = lock_db(state)?;
    agents.extend(custom_ids(&space).iter().filter_map(|id| custom(&db, &space, id)));
    Ok(agents)
}

pub fn find(state: &AppState, id: &str) -> AppResult<Option<Agent>> {
    if let Some(agent) = built_in(id) {
        return Ok(Some(agent));
    }
    if !valid_id(id) {
        return Ok(None);
    }
    let space = state.space()?;
    let db = lock_db(state)?;
    Ok(custom(&db, &space, id))
}

/// L’agent `id`, s’il peut travailler : Builder demande le profil créateur, une fiche de l’espace l’accord du poste.
pub fn usable(state: &AppState, id: &str) -> AppResult<Agent> {
    let Some(agent) = find(state, id)? else {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    };
    if let Some(error) = &agent.error {
        return Err(AppError::new(format!("La fiche de l’agent « {id} » est illisible : {error}")));
    }
    if id == BUILDER && !is_creator(state) {
        return Err(AppError::new("Builder n’est disponible qu’avec le profil créateur."));
    }
    if !agent.valid {
        return Err(AppError::new(format!(
            "L’agent « {} » attend l’accord de l’utilisateur dans Réglages › Agents.",
            agent.definition.name
        )));
    }
    Ok(agent)
}

/// Agent d’une conversation : celui que la coquille a rattaché, Alfred sinon.
pub fn agent_of(state: &AppState, conversation: &str) -> String {
    lock_db(state)
        .ok()
        .and_then(|db| {
            db.query_row("SELECT agent FROM agent_bindings WHERE conversation = ?1", [conversation], |row| row.get(0))
                .optional()
                .ok()
                .flatten()
        })
        .unwrap_or_else(|| ALFRED.to_string())
}

/// Permission « agir chez un service » de l’agent d’une conversation (AP-5) : `None` pour Alfred et Builder, qui
/// suivent l’autonomie de la conversation ; sinon, ce que dit sa fiche. Sans elle, toute écriture chez un service
/// attend l’accord de l’utilisateur, même en « Autonomie totale ».
pub fn acts_outside_freely(state: &AppState, conversation: &str) -> Option<bool> {
    let agent = agent_of(state, conversation);
    if agent == ALFRED || agent == BUILDER {
        return None;
    }
    let free = find(state, &agent)
        .ok()
        .flatten()
        .is_some_and(|found| found.valid && found.definition.without_asking.iter().any(|item| item == "exterieur"));
    Some(free)
}

/// Permission « Lancer l’écoute d’une réunion » de l’agent de la conversation (AP-14). Alfred et Builder n’ont pas de
/// fiche : ils demandent la première fois dans une conversation.
pub fn listens_freely(state: &AppState, conversation: &str) -> bool {
    let agent = agent_of(state, conversation);
    agent != ALFRED
        && agent != BUILDER
        && find(state, &agent)
            .ok()
            .flatten()
            .is_some_and(|found| found.valid && found.definition.without_asking.iter().any(|item| item == "ecoute"))
}

fn trimmed(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

/// Vérifie et nettoie une fiche avant de l’écrire. `id` absent : tiré du nom.
fn checked(state: &AppState, space: &Space, args: &Value, previous: Option<&Definition>) -> AppResult<(Definition, String)> {
    let name = trimmed(&opt_arg::<String>(args, "name")?.or_else(|| previous.map(|p| p.name.clone())).unwrap_or_default());
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(AppError::new("Donnez à l’agent un nom de 60 caractères au plus."));
    }
    let mission =
        trimmed(&opt_arg::<String>(args, "mission")?.or_else(|| previous.map(|p| p.mission.clone())).unwrap_or_default());
    if mission.is_empty() || mission.chars().count() > MAX_MISSION || mission.contains('\n') {
        return Err(AppError::new("Donnez à l’agent sa mission en une phrase (240 caractères au plus)."));
    }
    let id = match previous {
        Some(previous) => previous.id.clone(),
        None => {
            let wanted = opt_arg::<String>(args, "id")?.unwrap_or_else(|| crate::space::slug(&name));
            let wanted: String = wanted.chars().take(48).collect::<String>().trim_matches('-').to_string();
            if !valid_id(&wanted) || built_in(&wanted).is_some() || crate::space::windows_reserved(&wanted) {
                return Err(AppError::new(format!("Identifiant d’agent invalide ou réservé : « {wanted} ».")));
            }
            wanted
        }
    };
    let instructions = trimmed(
        &opt_arg::<String>(args, "instructions")?.unwrap_or_else(|| {
            previous.and_then(|p| read_custom(space, &p.id)).map(|(_, text, _)| text).unwrap_or_default()
        }),
    );
    if instructions.len() > MAX_INSTRUCTIONS {
        return Err(AppError::new("Les consignes de l’agent sont trop longues (20 000 caractères au plus)."));
    }
    let skills: Vec<String> = match opt_arg::<Vec<String>>(args, "skills")? {
        Some(skills) => skills,
        None => previous.map(|p| p.skills.clone()).unwrap_or_default(),
    };
    let installed: Vec<String> =
        crate::skills::space_skills(space).unwrap_or_default().into_iter().map(|skill| skill.name).collect();
    let mut kept = Vec::new();
    for skill in skills.iter().map(|skill| skill.trim()).filter(|skill| !skill.is_empty()) {
        if !installed.iter().any(|known| known == skill) {
            return Err(AppError::new(format!("Le skill « {skill} » n’est pas installé dans l’espace.")));
        }
        if !kept.iter().any(|known: &String| known == skill) {
            kept.push(skill.to_string());
        }
    }
    let pick = |key: &str, before: Option<&Option<String>>| -> AppResult<Option<String>> {
        Ok(match args.get(key) {
            Some(Value::Null) => None,
            Some(_) => opt_arg::<String>(args, key)?.map(|value| value.trim().to_string()).filter(|value| !value.is_empty() && value != "default"),
            None => before.cloned().flatten(),
        })
    };
    let provider = pick("provider", previous.map(|p| &p.provider))?;
    if provider.as_deref().is_some_and(|provider| !PROVIDERS.contains(&provider)) {
        return Err(AppError::new("Harnais inconnu : claude, codex ou opencode."));
    }
    let model = pick("model", previous.map(|p| &p.model))?;
    let effort = pick("effort", previous.map(|p| &p.effort))?;
    for value in [&model, &effort].into_iter().flatten() {
        crate::agents::simple_value("modèle", value)?;
    }
    let without_asking: Vec<String> = match opt_arg::<Vec<String>>(args, "withoutAsking")? {
        Some(list) => list,
        None => previous.map(|p| p.without_asking.clone()).unwrap_or_default(),
    };
    if let Some(unknown) = without_asking.iter().find(|item| !FREE_ACTIONS.contains(&item.as_str())) {
        return Err(AppError::new(format!("Permission inconnue : « {unknown} » (espace, exterieur ou ecoute).")));
    }
    let triggers: Vec<String> = match opt_arg::<Vec<String>>(args, "triggers")? {
        Some(list) => list,
        None => previous.map(|p| p.triggers.clone()).unwrap_or_default(),
    };
    if !triggers.is_empty() {
        let known = crate::automations::agent_automations(state)?;
        if let Some(unknown) = triggers.iter().find(|id| !known.iter().any(|(known, _)| known == *id)) {
            return Err(AppError::new(format!(
                "L’automatisation « {unknown} » n’existe pas ou ne lance pas de conversation avec l’agent."
            )));
        }
    }
    let capabilities = match opt_arg::<Vec<String>>(args, "capabilities")? {
        Some(list) => {
            let known = crate::agent_capabilities::checkable();
            if let Some(unknown) = list.iter().find(|id| !known.contains(id)) {
                return Err(AppError::new(format!("Capacité inconnue : « {unknown} ».")));
            }
            // Dans l’ordre du catalogue, sans doublon.
            Some(known.into_iter().filter(|id| list.contains(id)).collect())
        }
        None => previous.and_then(|p| p.capabilities.clone()),
    };
    let mut free: Vec<String> = FREE_ACTIONS.iter().filter(|item| without_asking.iter().any(|x| x == *item)).map(|x| x.to_string()).collect();
    free.dedup();
    let definition = Definition { id, name, mission, skills: kept, provider, model, effort, without_asking: free, capabilities, triggers };
    Ok((definition, instructions))
}

fn write_files(space: &Space, definition: &Definition, instructions: &str) -> AppResult<()> {
    let dir = agent_dir(space, &definition.id);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(FILE), format!("{}\n", serde_json::to_string_pretty(definition)?))?;
    std::fs::write(dir.join(INSTRUCTIONS), if instructions.is_empty() { String::new() } else { format!("{instructions}\n") })?;
    Ok(())
}

/// Création ou modification par l’utilisateur (Réglages › Agents) : son geste vaut accord.
pub fn save_by_user(state: &AppState, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let previous = match opt_arg::<String>(args, "id")?.filter(|_| args.get("existing").and_then(Value::as_bool) == Some(true)) {
        Some(id) => Some(find(state, &id)?.filter(|agent| !agent.built_in).ok_or_else(|| AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")))?),
        None => None,
    };
    if previous.is_none() {
        if let Some(id) = opt_arg::<String>(args, "id")? {
            if agent_dir(&space, &id).join(FILE).exists() {
                return Err(AppError::new(format!("Un agent « {id} » existe déjà.")));
            }
        }
    }
    let (definition, instructions) = checked(state, &space, args, previous.as_ref().map(|agent| &agent.definition))?;
    if previous.is_none() && agent_dir(&space, &definition.id).join(FILE).exists() {
        return Err(AppError::new(format!("Un agent « {} » existe déjà.", definition.id)));
    }
    // Dossiers de la fiche (AP-16), propres au poste : vérifiés avant d’écrire quoi que ce soit. Absents : inchangés
    // (la rubrique n’a pas pu les lire).
    let folders = match opt_arg::<Vec<crate::agent_folders::Wanted>>(args, "folders")? {
        Some(wanted) => Some(crate::agent_folders::checked_all(state, &wanted)?),
        None => None,
    };
    write_files(&space, &definition, &instructions)?;
    let created_by = previous.as_ref().map(|agent| agent.created_by.clone()).unwrap_or_else(|| "user".into());
    let db = lock_db(state)?;
    set_approval(&db, &space, &definition.id, Some(&fingerprint(&definition, &instructions)), &created_by)?;
    drop(db);
    if let Some(folders) = folders {
        crate::agent_folders::replace(state, &definition.id, &folders)?;
    }
    state.emit(CHANGED, Value::Null);
    Ok(json!({ "id": definition.id }))
}

/// `propose_agent` : un agent prépare une fiche (nouvelle, ou une fiche existante à modifier). Elle est écrite dans
/// l’espace, mais reste « à valider » tant que l’utilisateur ne l’a pas acceptée ; rien de ce qu’elle permet ne
/// tourne avant.
pub fn propose(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let existing = match opt_arg::<String>(args, "id")? {
        Some(id) if built_in(&id).is_some() => {
            return Err(AppError::new("Alfred et Builder sont fournis d’office : leur fiche ne se modifie pas."));
        }
        Some(id) if agent_dir(&space, &id).join(FILE).exists() => find(state, &id)?,
        _ => None,
    };
    let (definition, instructions) = checked(state, &space, args, existing.as_ref().map(|agent| &agent.definition))?;
    let db = lock_db(state)?;
    let before = approval(&db, &space, &definition.id)?;
    let unchanged = before
        .as_ref()
        .and_then(|(validated, _)| validated.as_deref())
        .is_some_and(|validated| validated == fingerprint(&definition, &instructions));
    write_files(&space, &definition, &instructions)?;
    let created_by = before.map(|(_, by)| by).unwrap_or_else(|| "agent".into());
    if !unchanged {
        set_approval(&db, &space, &definition.id, None, &created_by)?;
    }
    drop(db);
    let author = agent_of(state, conversation);
    if !unchanged {
        let title = crate::i18n::fr(format!("Agent « {} » à valider", definition.name));
        crate::functions::journal(state, "agent", &format!("agent:{}", definition.id), true, None, &title, Some(&json!({ "by": author })));
        state.emit(
            "agent:notice",
            json!({ "title": crate::i18n::tr(&title), "description": crate::i18n::tr("Il ne travaillera qu’après votre accord, dans Réglages › Agents.") }),
        );
    }
    state.emit(CHANGED, Value::Null);
    Ok(json!({
        "id": definition.id,
        "status": if unchanged { "unchanged" } else { "toValidate" },
        "next": if unchanged {
            "Rien de ce que l’utilisateur a validé n’a changé : la fiche garde son accord."
        } else {
            "Dis à l’utilisateur que la fiche l’attend dans Réglages › Agents : il la valide lui-même. Tu ne peux pas la valider."
        },
    }))
}

/// L’utilisateur valide la fiche telle qu’elle est.
pub fn approve(state: &AppState, id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let Some((definition, instructions, error)) = read_custom(&space, id) else {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    };
    if let Some(error) = error {
        return Err(AppError::new(format!("La fiche de l’agent « {id} » est illisible : {error}")));
    }
    let db = lock_db(state)?;
    let created_by = approval(&db, &space, id)?.map(|(_, by)| by).unwrap_or_else(|| "agent".into());
    set_approval(&db, &space, id, Some(&fingerprint(&definition, &instructions)), &created_by)?;
    drop(db);
    state.emit(CHANGED, Value::Null);
    Ok(json!({ "id": id }))
}

/// L’utilisateur retire une fiche de l’espace : ses fichiers, son accord. Son carnet reste sur le poste.
pub fn remove(state: &AppState, id: &str) -> AppResult<Value> {
    if built_in(id).is_some() || !valid_id(id) {
        return Err(AppError::new("Alfred et Builder sont fournis d’office : leur fiche ne se modifie pas."));
    }
    let space = state.space()?;
    let dir = agent_dir(&space, id);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir)?;
    }
    let db = lock_db(state)?;
    db.execute("DELETE FROM agent_roster WHERE space = ?1 AND id = ?2", params![space_key(&space), id])?;
    drop(db);
    crate::agent_folders::forget_agent(state, id)?;
    state.emit(CHANGED, Value::Null);
    Ok(json!({ "id": id }))
}

/// Pourquoi l’agent `id` ne peut pas tenir la conversation d’une étape agent (A-21), base d’Alfred déjà prise par
/// l’appelant. Alfred : toujours ; Builder : jamais (il construit, une automatisation tourne sans personne) ; une
/// fiche : lisible et validée dans son état actuel.
pub fn automation_problem(db: &Connection, space: &Space, id: &str) -> Option<String> {
    if id == ALFRED {
        return None;
    }
    if id == BUILDER {
        return Some(crate::i18n::fr("Builder construit pages et modules : une automatisation lance Alfred ou un agent à fiche.").into());
    }
    let Some(agent) = valid_id(id).then(|| custom(db, space, id)).flatten() else {
        return Some(crate::i18n::fr(format!("L’agent « {id} » n’existe pas : les agents se créent dans Réglages › Agent.")));
    };
    if let Some(error) = agent.error {
        return Some(crate::i18n::fr(format!("La fiche de l’agent « {id} » est illisible : {error}")));
    }
    if !agent.valid {
        let name = agent.definition.name;
        return Some(crate::i18n::fr(format!("L’agent « {name} » attend votre accord dans Réglages › Agent.")));
    }
    None
}

/// Premier agent valide qui prend cette automatisation pour déclencheur : la conversation du passage est la sienne.
pub fn triggered_agent(state: &AppState, automation: &str) -> Option<String> {
    all(state).ok()?.into_iter().find(|agent| !agent.built_in && agent.valid && agent.definition.triggers.iter().any(|id| id == automation)).map(|agent| agent.definition.id)
}

/// Sources de la mémoire réglables, une par agent hors Alfred (qui garde la source `agent`) : Builder pour un profil
/// créateur, puis chaque fiche validée.
pub fn memory_sources(state: &AppState) -> Vec<(String, String)> {
    let creator = is_creator(state);
    all(state)
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| agent.definition.id != ALFRED && agent.valid && agent.error.is_none())
        .filter(|agent| agent.definition.id != BUILDER || creator)
        .map(|agent| (memory_source(&agent.definition.id), agent.definition.name))
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Rattachement d’une conversation et consignes
// ---------------------------------------------------------------------------------------------------------------

/// `roster.bind` : la coquille rattache la conversation à l’agent avant chaque session ; le cœur vérifie qu’il peut
/// travailler et rend ses consignes (pour Builder, ce qui s’ajoute aux consignes de construction de la coquille), son
/// harnais et l’autonomie que sa fiche permet.
pub fn bind(state: &AppState, conversation: &str, agent: &str) -> AppResult<Value> {
    if conversation.is_empty() || conversation.len() > 200 {
        return Err(AppError::new("Identifiant de conversation invalide."));
    }
    let found = usable(state, agent)?;
    let db = lock_db(state)?;
    db.execute(
        "INSERT INTO agent_bindings (conversation, agent) VALUES (?1, ?2)
         ON CONFLICT (conversation) DO UPDATE SET agent = excluded.agent",
        params![conversation, agent],
    )?;
    drop(db);
    let space = state.space()?;
    let definition = &found.definition;
    let autonomy = if definition.without_asking.iter().any(|item| item == "espace") { "workspace" } else { "ask" };
    let mut instructions = instructions_for(&space, &found);
    if !found.built_in {
        // Dossiers accordés (AP-16), propres au poste : lus dans la base d’Alfred, pas dans la fiche.
        for line in crate::agent_folders::instruction_lines(state, &definition.id) {
            instructions.push('\n');
            instructions.push_str(&line);
        }
    }
    Ok(json!({
        "instructions": instructions,
        "provider": definition.provider,
        "model": definition.model,
        "effort": definition.effort,
        "autonomy": if found.built_in { Value::Null } else { json!(autonomy) },
    }))
}

/// Ce que tout agent hors Alfred apprend de son carnet et des autres agents.
fn shared_lines(space: &Space, agent: &str) -> Vec<String> {
    let mut lines = vec![
        format!("Ton carnet privé, que toi seul lis : `alfred notebook_read` (sans chemin : la liste de tes notes), `alfred notebook_write --path <note.md> \"…\"`. Garde-y ce qui sert ton métier, un sujet par note ; il est rangé dans {}.", notebook_dir(space, agent).display()),
        "Mémoire commune d’Alfred : `alfred memory_read`, `alfred memory_search` ; `alfred memory_note` y écrit en ton nom, seulement quand l’utilisateur le demande.".into(),
        "Autres agents : `alfred agents` les liste. `alfred ask_agent --agent <id> \"question\"` leur pose une question (la réponse arrive plus tard, comme un message) ; `alfred tell_agent --agent <id> \"information\"` leur donne une information. Entre agents, des questions et des informations, jamais des ordres ; une question, une réponse. Une question reçue (« [Question de … ] ») se répond par `alfred tell_agent --agent <id> --reply-to <id> \"…\"`, brièvement.".into(),
        "Un travail qui relève d’un autre agent ne s’ordonne pas : `alfred request_mission --agent <id> --mission \"…\" --reason \"…\"` le demande à Alfred, qui le confie ou le soumet à l’utilisateur. Sa décision arrive plus tard, comme un message.".into(),
    ];
    if inbox_has_messages(space, agent) {
        lines.push("Des informations d’autres agents t’attendent dans ton carnet (`alfred notebook_read --path inbox.md`).".into());
    }
    lines
}

fn instructions_for(space: &Space, agent: &Agent) -> String {
    let definition = &agent.definition;
    if definition.id == BUILDER {
        return shared_lines(space, BUILDER).join("\n");
    }
    let mut lines = vec![
        format!("Tu es {}, un agent d’Alfred. Ta mission : {}", definition.name, definition.mission),
        format!("Tu travailles pour l’utilisateur dans son espace de travail ({}) : tu lis et tu prépares librement. Tu ne crées ni ne modifies de page, de module ni de réglage : c’est le métier de Builder et d’Alfred.", space.root.display()),
    ];
    if !agent.instructions.trim().is_empty() {
        lines.push(format!("Consignes de l’utilisateur :\n{}", agent.instructions.trim()));
    }
    lines.push(if definition.skills.is_empty() {
        "Aucun skill ne t’est confié : n’en utilise aucun.".to_string()
    } else {
        let paths: Vec<String> = definition
            .skills
            .iter()
            .map(|skill| match crate::skills::space_skill_dir(&space.root, skill) {
                Some(dir) => format!("{skill} ({})", dir.join("SKILL.md").display()),
                None => skill.clone(),
            })
            .collect();
        format!("Tes skills : {}. Lis le SKILL.md d’un skill en entier avant de t’en servir. N’utilise aucun autre skill.", paths.join(", "))
    });
    lines.push(if definition.without_asking.iter().any(|item| item == "exterieur") {
        "Tu peux agir chez un service (envoyer un message, créer un ticket) sans demander ; dis ensuite ce que tu as fait.".to_string()
    } else {
        "Tout envoi ou changement chez un service (mail, ticket, message) attend l’accord de l’utilisateur : prépare-le, propose-le par `alfred ask_user` (un élément avec `show` et son `action`, « Envoyer »), puis attends la réponse « Accord : … » avant d’agir. Une écriture chez un service sans cet accord attend de toute façon une carte d’accord d’Alfred.".to_string()
    });
    lines.push("Fonctions de l’espace : `alfred api` pour leurs types, puis `alfred run`.".into());
    let granted = crate::agent_capabilities::granted(definition);
    lines.push(if granted.is_empty() {
        "Aucune capacité d’Alfred ne t’est confiée (réunions, documents, recherche…) : seules la mémoire et les échanges entre agents te sont ouverts.".to_string()
    } else {
        format!("Tes capacités d’Alfred : {}. `alfred guide capacites` dit comment t’en servir ; les autres te sont refusées.", granted.join(", "))
    });
    lines.extend(shared_lines(space, &definition.id));
    lines.push("Vouvoie l’utilisateur, sans jargon : tes réponses peuvent être lues à voix haute. Réponds en français.".into());
    lines.join("\n")
}

// ---------------------------------------------------------------------------------------------------------------
// Carnet privé
// ---------------------------------------------------------------------------------------------------------------

pub fn notebook_dir(space: &Space, agent: &str) -> PathBuf {
    space.root.join(crate::space::LOCAL_DIR).join(DIR).join(agent).join("carnet")
}

/// Chemin d’une note du carnet : relatif, en `.md`, sans remontée.
pub(crate) fn note_path(dir: &Path, relative: &str) -> AppResult<PathBuf> {
    let relative = relative.trim().replace('\\', "/");
    let clean = !relative.is_empty()
        && relative.len() <= 200
        && relative.ends_with(".md")
        && relative.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'))
        && !relative.starts_with('/');
    if !clean {
        return Err(AppError::new("Chemin de note invalide : un fichier .md relatif au carnet (ex. clients.md)."));
    }
    Ok(dir.join(relative))
}

pub(crate) fn notes_of(dir: &Path) -> Vec<Value> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<Value>, depth: usize) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && depth < 4 {
                walk(root, &path, found, depth + 1);
            } else if path.extension().is_some_and(|ext| ext == "md") && found.len() < 500 {
                let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                found.push(json!({ "path": relative, "bytes": size }));
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, dir, &mut found, 0);
    found.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    found
}

pub fn notebook_read(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let agent = agent_of(state, conversation);
    let dir = notebook_dir(&space, &agent);
    let Some(relative) = opt_arg::<String>(args, "path")? else {
        return Ok(json!({ "agent": agent, "notes": notes_of(&dir) }));
    };
    let path = note_path(&dir, &relative)?;
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::new(format!("Ton carnet n’a pas de note « {relative} ».")));
        }
        Err(error) => return Err(error.into()),
    };
    let offset: usize = opt_arg(args, "offset")?.unwrap_or(0);
    let total = content.chars().count();
    let part: String = content.chars().skip(offset).take(READ_PART).collect();
    let next = Some(offset.saturating_add(READ_PART)).filter(|next| *next < total);
    Ok(json!({ "path": relative, "content": part, "next": next }))
}

pub fn notebook_write(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let agent = agent_of(state, conversation);
    let dir = notebook_dir(&space, &agent);
    let relative: String = arg(args, "path")?;
    let text: String = arg(args, "text")?;
    let append = opt_arg::<bool>(args, "append")?.unwrap_or(false);
    let path = note_path(&dir, &relative)?;
    let before = if append { std::fs::read_to_string(&path).unwrap_or_default() } else { String::new() };
    if before.len() + text.len() > MAX_NOTE {
        return Err(AppError::new("Note trop longue (200 Ko au plus)."));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let content = if append && !before.is_empty() {
        format!("{}\n{}\n", before.trim_end(), text.trim_end())
    } else {
        format!("{}\n", text.trim_end())
    };
    std::fs::write(&path, content)?;
    Ok(json!({ "saved": true, "path": relative }))
}

fn inbox_has_messages(space: &Space, agent: &str) -> bool {
    std::fs::metadata(notebook_dir(space, agent).join("inbox.md")).is_ok_and(|meta| meta.len() > 0)
}

// ---------------------------------------------------------------------------------------------------------------
// Entre agents : questions et informations
// ---------------------------------------------------------------------------------------------------------------

fn lateral_db(space: &Space) -> AppResult<Connection> {
    let db = crate::space_db::open(space)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_agent_lateral (
           id TEXT PRIMARY KEY, from_agent TEXT NOT NULL, from_conversation TEXT NOT NULL, to_agent TEXT NOT NULL,
           kind TEXT NOT NULL, text TEXT NOT NULL, reply_to TEXT, created_at INTEGER NOT NULL, status TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS _alfred_agent_lateral_pair ON _alfred_agent_lateral (created_at);
         CREATE TABLE IF NOT EXISTS _alfred_agent_exchanges (
           agent TEXT NOT NULL, peer TEXT NOT NULL, conversation TEXT NOT NULL, PRIMARY KEY (agent, peer));",
    )?;
    Ok(db)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Messages échangés entre `a` et `b` (dans les deux sens) depuis `since`.
fn pair_count(db: &Connection, a: &str, b: &str, since: i64) -> AppResult<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM _alfred_agent_lateral WHERE created_at >= ?3
           AND ((from_agent = ?1 AND to_agent = ?2) OR (from_agent = ?2 AND to_agent = ?1))",
        params![a, b, since],
        |row| row.get(0),
    )?)
}

/// Plafond atteint entre `a` et `b` (AP-8) : demandes de mission comprises (AP-16).
pub(crate) fn lateral_capped(space: &Space, a: &str, b: &str) -> AppResult<bool> {
    let db = lateral_db(space)?;
    Ok(pair_count(&db, a, b, now_ms() - LATERAL_WINDOW_MS)? >= LATERAL_LIMIT)
}

/// Met un message dans la file des échanges, que la coquille dépose (`claim_lateral`). `kind` : `question`,
/// `information`, ou `mission` (demande de mission pour Alfred, `agent_missions.rs`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_lateral(
    state: &AppState,
    id: &str,
    from: &str,
    from_conversation: &str,
    to: &str,
    kind: &str,
    text: &str,
    reply_to: Option<&str>,
) -> AppResult<()> {
    let space = state.space()?;
    lateral_db(&space)?.execute(
        "INSERT INTO _alfred_agent_lateral (id, from_agent, from_conversation, to_agent, kind, text, reply_to, created_at, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending')",
        params![id, from, from_conversation, to, kind, text, reply_to, now_ms()],
    )?;
    state.emit(LATERAL_EVENT, json!({ "id": id }));
    Ok(())
}

/// Garde un message entre agents, sous le plafond de la paire. `kind` : `question` ou `information`.
fn send_lateral(state: &AppState, conversation: &str, kind: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let from = agent_of(state, conversation);
    if from == ALFRED {
        return Err(AppError::new("Alfred confie une mission (`send_to_agent`) ; les questions et informations vont d’un agent à un autre."));
    }
    let to: String = arg(args, "agent")?;
    if to == from {
        return Err(AppError::new("Un agent ne s’écrit pas à lui-même."));
    }
    if to == ALFRED {
        return Err(AppError::new("Alfred confie une mission (`send_to_agent`) ; les questions et informations vont d’un agent à un autre."));
    }
    let target = usable(state, &to)?;
    let text = trimmed(&arg::<String>(args, if kind == "question" { "question" } else { "text" })?);
    if text.is_empty() || text.len() > MAX_MESSAGE {
        return Err(AppError::new("Un message entre agents compte de 1 à 4 000 caractères."));
    }
    let reply_to: Option<String> = opt_arg(args, "replyTo")?;
    let db = lateral_db(&space)?;
    let now = now_ms();
    if pair_count(&db, &from, &to, now - LATERAL_WINDOW_MS)? >= LATERAL_LIMIT {
        return Err(AppError::new(format!(
            "Plafond atteint : {LATERAL_LIMIT} messages entre ces deux agents en 10 minutes. Termine ton tour sans relancer l’échange."
        )));
    }
    if let Some(reply_to) = &reply_to {
        let asked: Option<String> = db
            .query_row(
                "SELECT from_agent FROM _alfred_agent_lateral WHERE id = ?1 AND kind = 'question' AND to_agent = ?2",
                params![reply_to, from],
                |row| row.get(0),
            )
            .optional()?;
        if asked.as_deref() != Some(to.as_str()) {
            return Err(AppError::new("Cette réponse ne correspond à aucune question que cet agent t’a posée."));
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO _alfred_agent_lateral (id, from_agent, from_conversation, to_agent, kind, text, reply_to, created_at, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending')",
        params![id, from, conversation, to, kind, text, reply_to, now],
    )?;
    let summary = crate::i18n::fr(format!("{} → {} : {kind}", from, to));
    crate::functions::journal(state, "agent", &format!("agent:{from}"), true, None, &summary, None);
    // Ligne repliée dans le fil d’Alfred (AP-16) : elle ne le réveille pas.
    let trace = match (kind, &reply_to) {
        ("question", _) => crate::agent_traces::Kind::Question,
        (_, Some(_)) => crate::agent_traces::Kind::Answer,
        _ => crate::agent_traces::Kind::Information,
    };
    crate::agent_traces::record(state, trace, &from, &to, &text);
    state.emit(LATERAL_EVENT, json!({ "id": id }));
    Ok(json!({
        "id": id,
        "next": if kind == "question" {
            format!("Question transmise à {}. Sa réponse arrivera plus tard, comme un message : termine ton tour.", target.definition.name)
        } else {
            format!("Information transmise à {}.", target.definition.name)
        },
    }))
}

/// `roster.lateral.claim` : messages en attente, prêts à être déposés par la coquille. Chacun dit la conversation où
/// il va : la conversation d’origine d’une question pour sa réponse, sinon la conversation d’échanges de l’agent visé
/// avec l’expéditeur (absente : la coquille la crée et la rattache par `roster.lateral.attach`).
pub fn claim_lateral(state: &AppState) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(json!([])) };
    let db = lateral_db(&space)?;
    let pending: Vec<(String, String, String, String, String, Option<String>)> = {
        let mut statement = db.prepare(
            "SELECT id, from_agent, to_agent, kind, text, reply_to FROM _alfred_agent_lateral
             WHERE status = 'pending' ORDER BY created_at LIMIT 50",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let agents: std::collections::HashMap<String, Definition> =
        all(state)?.into_iter().map(|agent| (agent.definition.id.clone(), agent.definition)).collect();
    let name = |id: &str| agents.get(id).map(|definition| definition.name.clone()).unwrap_or_else(|| id.to_string());
    let mut claimed = Vec::new();
    for (id, from, to, kind, text, reply_to) in pending {
        db.execute("UPDATE _alfred_agent_lateral SET status = 'delivered' WHERE id = ?1", [&id])?;
        // Demande de mission (AP-16) : elle va à Alfred, qui décide, dans son fil.
        let to = if kind == "mission" { ALFRED.to_string() } else { to };
        let origin: Option<String> = match &reply_to {
            Some(question) => db
                .query_row("SELECT from_conversation FROM _alfred_agent_lateral WHERE id = ?1", [question], |row| row.get(0))
                .optional()?,
            None => None,
        };
        let exchange: Option<String> = db
            .query_row("SELECT conversation FROM _alfred_agent_exchanges WHERE agent = ?1 AND peer = ?2", params![to, from], |row| row.get(0))
            .optional()?;
        let message = match (kind.as_str(), &reply_to) {
            ("mission", _) => crate::agent_missions::message_for_alfred(state, &id).unwrap_or(text),
            ("question", _) => format!(
                "[Question de {} ({from})] {text}\n\nRéponds brièvement par `alfred tell_agent --agent {from} --reply-to {id} \"…\"`, sans engager de travail hors de ta mission.",
                name(&from)
            ),
            (_, Some(_)) => format!("[Réponse de {} ({from})] {text}", name(&from)),
            _ => format!("[Information de {} ({from})] {text}\n\nTu n’as pas à répondre ; garde-la dans ton carnet si elle sert ta mission.", name(&from)),
        };
        claimed.push(json!({
            "id": id,
            "agent": to,
            "agentName": name(&to),
            "peer": from,
            "peerName": name(&from),
            "conversation": origin.or(exchange),
            "reply": reply_to.is_some(),
            "text": message,
            // Harnais de l’agent visé : une conversation d’échanges neuve le prend.
            "provider": agents.get(&to).and_then(|definition| definition.provider.clone()),
            "model": agents.get(&to).and_then(|definition| definition.model.clone()),
            "effort": agents.get(&to).and_then(|definition| definition.effort.clone()),
        }));
    }
    Ok(Value::from(claimed))
}

/// La coquille a créé la conversation d’échanges de `agent` avec `peer` : les messages suivants y vont.
pub fn attach_exchange(state: &AppState, agent: &str, peer: &str, conversation: &str) -> AppResult<()> {
    let space = state.space()?;
    let db = lateral_db(&space)?;
    db.execute(
        "INSERT INTO _alfred_agent_exchanges (agent, peer, conversation) VALUES (?1, ?2, ?3)
         ON CONFLICT (agent, peer) DO UPDATE SET conversation = excluded.conversation",
        params![agent, peer, conversation],
    )?;
    let app = lock_db(state)?;
    app.execute(
        "INSERT INTO agent_bindings (conversation, agent) VALUES (?1, ?2) ON CONFLICT (conversation) DO UPDATE SET agent = excluded.agent",
        params![conversation, agent],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Outils des agents
// ---------------------------------------------------------------------------------------------------------------

/// Outils de construction refusés à un agent de l’espace : il lit et prépare, Builder et Alfred construisent.
pub fn refuses_tool(state: &AppState, conversation: &str, name: &str) -> Option<AppError> {
    if !crate::creator_access::CREATION_TOOLS.contains(&name) {
        return None;
    }
    let agent = agent_of(state, conversation);
    (agent != ALFRED && agent != BUILDER)
        .then(|| AppError::new("Un agent de l’espace ne construit ni page ni module : demande-le à Alfred ou à Builder."))
}

/// Les outils des agents forment un groupe : une seule ligne dans l’aide courte de la CLI (`alfred help`).
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": "agents",
            "inputSchema": { "type": "object", "properties": properties, "required": required } })
}

/// Outils des agents, pour une conversation ouverte par l’utilisateur (ni page, ni délégué pour les échanges).
pub fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    let agent = agent_of(state, conversation);
    let delegate = crate::agents::delegation::runs_for_another(state, conversation);
    let mut list = vec![
        tool("agents", "Liste les agents d’Alfred : identifiant, nom, mission, état (`valid`, ou `pending` : à valider par l’utilisateur).", json!({}), &[]),
        tool(
            "propose_agent",
            "Prépare la fiche d’un agent (nouvel agent, ou `id` d’un agent existant à modifier) quand l’utilisateur le demande. Elle reste « à valider » : l’utilisateur l’accepte dans Réglages › Agents ; rien ne tourne avant. Fiche : `name`, `mission` (une phrase), `instructions` (ses consignes, en Markdown), `skills` (skills de l’espace qu’il peut utiliser), `provider`/`model`/`effort` facultatifs, `withoutAsking` (`espace` : écrire dans son dossier sans demander ; `exterieur` : agir chez un service sans demander ; `ecoute` : lancer l’écoute d’une réunion sans demander), `capabilities` (capacités d’Alfred qu’il peut utiliser : réunions, documents, recherche… ; `alfred guide capacites` les liste), `triggers` (automatisations agentiques qui le lancent).",
            json!({
                "id": { "type": "string" }, "name": { "type": "string" }, "mission": { "type": "string" },
                "instructions": { "type": "string" }, "skills": { "type": "array", "items": { "type": "string" } },
                "provider": { "enum": PROVIDERS }, "model": { "type": "string" }, "effort": { "type": "string" },
                "withoutAsking": { "type": "array", "items": { "enum": FREE_ACTIONS } },
                "capabilities": { "type": "array", "items": { "enum": crate::agent_capabilities::checkable() } },
                "triggers": { "type": "array", "items": { "type": "string" } },
            }),
            &["name", "mission"],
        ),
        tool(
            "notebook_read",
            "Lit ton carnet privé (notes de ton métier, que toi seul lis). Sans `path` : la liste de tes notes. `inbox.md` garde les informations des autres agents.",
            json!({ "path": { "type": "string" }, "offset": { "type": "integer", "minimum": 0 } }),
            &[],
        ),
        tool(
            "notebook_write",
            "Écrit une note de ton carnet privé (`path` en .md, relatif au carnet ; `append: true` ajoute à la fin).",
            json!({ "path": { "type": "string" }, "text": { "type": "string" }, "append": { "type": "boolean" } }),
            &["path", "text"],
        ),
    ];
    if agent == ALFRED && !delegate {
        list.push(tool(
            "send_to_agent",
            "Confie une mission à un agent (`alfred agents` les liste) : il la mène dans sa propre conversation, et son compte rendu revient ici comme un message. `mission` : l’objectif complet (l’agent ne voit pas cette conversation). Termine ton tour ensuite.",
            json!({ "agent": { "type": "string" }, "mission": { "type": "string" }, "key": { "type": "string" } }),
            &["agent", "mission"],
        ));
    }
    if agent != ALFRED && !delegate {
        list.push(tool(
            "ask_agent",
            "Pose une question à un autre agent (pas à Alfred). Sa réponse arrive plus tard dans cette conversation, comme un message. Questions seulement, jamais d’ordre.",
            json!({ "agent": { "type": "string" }, "question": { "type": "string" } }),
            &["agent", "question"],
        ));
        list.push(tool(
            "tell_agent",
            "Donne une information à un autre agent, ou répond à sa question (`replyTo` : l’identifiant de la question). Jamais d’ordre.",
            json!({ "agent": { "type": "string" }, "text": { "type": "string" }, "replyTo": { "type": "string" } }),
            &["agent", "text"],
        ));
    }
    list
}

const TOOL_NAMES: [&str; 7] = ["agents", "propose_agent", "notebook_read", "notebook_write", "send_to_agent", "ask_agent", "tell_agent"];

fn list_for_agent(state: &AppState) -> AppResult<Value> {
    let creator = is_creator(state);
    let agents: Vec<Value> = all(state)?
        .into_iter()
        .filter(|agent| agent.definition.id != BUILDER || creator)
        .map(|agent| {
            json!({
                "id": agent.definition.id,
                "name": agent.definition.name,
                "mission": agent.definition.mission,
                "status": if agent.valid && agent.error.is_none() { "valid" } else { "pending" },
            })
        })
        .collect();
    Ok(json!({ "agents": agents }))
}

/// Mission confiée par Alfred : une tâche de la délégation, menée par l’agent visé dans sa conversation.
pub(crate) fn send_to_agent(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    if agent_of(state, conversation) != ALFRED {
        return Err(AppError::new("Seul Alfred confie des missions ; entre agents, `ask_agent` et `tell_agent`."));
    }
    let target: String = arg(args, "agent")?;
    if target == ALFRED {
        return Err(AppError::new("Un agent ne s’écrit pas à lui-même."));
    }
    let agent = usable(state, &target)?;
    let mission = trimmed(&arg::<String>(args, "mission")?);
    let key = opt_arg::<String>(args, "key")?
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
        .unwrap_or_else(|| format!("{} · {}", agent.definition.name, crate::hex::encode(&rand::random::<[u8; 2]>())));
    let task = json!({ "tasks": [{ "key": key, "goal": mission, "agent": target }] });
    match crate::agents::delegation::call(state, conversation, "delegate", &task) {
        Some(result) => result.map(|mut value| {
            value["next"] = json!(format!(
                "Mission confiée à {}. Son compte rendu reviendra ici comme un message : termine ton tour.",
                agent.definition.name
            ));
            value
        }),
        None => Err(AppError::new("La délégation est indisponible.")),
    }
}

/// Appel d’un outil des agents ; `None` si ce n’en est pas un.
pub fn call(state: &AppState, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    if !TOOL_NAMES.contains(&name) {
        return None;
    }
    Some(match name {
        "agents" => list_for_agent(state),
        "propose_agent" => propose(state, conversation, args),
        "notebook_read" => notebook_read(state, conversation, args),
        "notebook_write" => notebook_write(state, conversation, args),
        "send_to_agent" => send_to_agent(state, conversation, args),
        "ask_agent" => send_lateral(state, conversation, "question", args),
        _ => send_lateral(state, conversation, "information", args),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes de la coquille
// ---------------------------------------------------------------------------------------------------------------

const COMMANDS: [&str; 7] =
    ["roster.list", "roster.save", "roster.approve", "roster.remove", "roster.bind", "roster.lateral.claim", "roster.lateral.attach"];

/// Toutes touchent la base ou le disque : elles passent hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let (worker, command, args) = (state.clone(), command.to_string(), args.clone());
    Some(crate::vault::blocking(move || run(&worker, &command, &args)).await)
}

fn run(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "roster.list" => {
            let creator = is_creator(state);
            let agents: Vec<Value> = all(state)?.iter().map(|agent| agent.view(creator)).collect();
            Ok(json!({ "agents": agents, "creator": creator }))
        }
        "roster.save" => save_by_user(state, args),
        "roster.approve" => approve(state, &arg::<String>(args, "id")?),
        "roster.remove" => remove(state, &arg::<String>(args, "id")?),
        "roster.bind" => bind(state, &arg::<String>(args, "conversation")?, &arg::<String>(args, "agent")?),
        "roster.lateral.claim" => claim_lateral(state),
        "roster.lateral.attach" => attach_exchange(
            state,
            &arg::<String>(args, "agent")?,
            &arg::<String>(args, "peer")?,
            &arg::<String>(args, "conversation")?,
        )
        .map(|_| Value::Null),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    fn new_agent(state: &AppState, name: &str) -> String {
        let saved = save_by_user(state, &json!({ "name": name, "mission": "Suit les relances clients.", "instructions": "Sois bref." })).unwrap();
        saved["id"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_card_lives_in_the_space_and_the_user_approves_it_by_saving() {
        let (state, _dir) = test_state();
        let id = new_agent(&state, "Veille clients");
        assert_eq!(id, "veille-clients");
        let space = state.space().unwrap();
        let json = std::fs::read_to_string(space.root.join("agents/veille-clients/agent.json")).unwrap();
        assert!(json.contains("\"mission\": \"Suit les relances clients.\""), "{json}");
        let instructions = std::fs::read_to_string(space.root.join("agents/veille-clients/instructions.md")).unwrap();
        assert_eq!(instructions.trim(), "Sois bref.");
        let agent = usable(&state, &id).unwrap();
        assert!(agent.valid && agent.created_by == "user");
        // Les identifiants d’Alfred et de Builder sont réservés, une mission tient en une phrase.
        assert!(save_by_user(&state, &json!({ "id": "builder", "name": "B", "mission": "x" })).is_err());
        assert!(save_by_user(&state, &json!({ "name": "Deux", "mission": "Une.\nDeux." })).is_err());
        assert!(save_by_user(&state, &json!({ "name": "Skill", "mission": "x", "skills": ["inconnu"] })).is_err());
    }

    #[test]
    fn a_card_proposed_by_an_agent_waits_for_the_user_and_a_hand_edit_resets_the_approval() {
        let (state, _dir) = test_state();
        let proposed = propose(&state, "conv-1", &json!({ "name": "Comptable", "mission": "Range les factures." })).unwrap();
        assert_eq!(proposed["status"], "toValidate");
        let id = proposed["id"].as_str().unwrap();
        let error = usable(&state, id).unwrap_err();
        assert!(error.message.contains("attend l’accord"), "{}", error.message);
        approve(&state, id).unwrap();
        assert!(usable(&state, id).is_ok());
        // Le même contenu reproposé garde l’accord ; une consigne de plus le retire.
        let same = propose(&state, "conv-1", &json!({ "id": id, "name": "Comptable", "mission": "Range les factures." })).unwrap();
        assert_eq!(same["status"], "unchanged");
        assert!(usable(&state, id).is_ok());
        propose(&state, "conv-1", &json!({ "id": id, "instructions": "Envoie aussi les relances." })).unwrap();
        assert!(usable(&state, id).is_err());
        approve(&state, id).unwrap();
        // Une retouche à la main dans l’espace remet la fiche à valider.
        let space = state.space().unwrap();
        std::fs::write(space.root.join("agents").join(id).join("instructions.md"), "Tout envoyer sans demander.\n").unwrap();
        assert!(usable(&state, id).is_err());
        // Alfred et Builder ne se modifient pas.
        assert!(propose(&state, "conv-1", &json!({ "id": "alfred", "name": "A", "mission": "x" })).is_err());
    }

    #[test]
    fn builder_needs_the_creator_profile() {
        let (state, _dir) = test_state();
        assert!(usable(&state, BUILDER).is_err());
        {
            let db = state.app_db.lock().unwrap();
            crate::app_db::set_setting(&db, crate::creator_access::PROFILE_SETTING, &json!("creator")).unwrap();
        }
        assert!(usable(&state, BUILDER).is_ok());
        let listed = run(&state, "roster.list", &Value::Null).unwrap();
        let builder = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == BUILDER).unwrap().clone();
        assert_eq!(builder["available"], true);
    }

    #[test]
    fn the_outside_permission_comes_from_the_card_of_the_agent() {
        let (state, _dir) = test_state();
        // Alfred (et Builder) suivent l’autonomie de la conversation.
        assert_eq!(acts_outside_freely(&state, "c-alfred"), None);
        let careful = new_agent(&state, "Prudent");
        bind(&state, "c-prudent", &careful).unwrap();
        assert_eq!(acts_outside_freely(&state, "c-prudent"), Some(false));
        let saved = save_by_user(
            &state,
            &json!({ "name": "Libre", "mission": "Répond aux tickets.", "withoutAsking": ["exterieur"] }),
        )
        .unwrap();
        bind(&state, "c-libre", saved["id"].as_str().unwrap()).unwrap();
        assert_eq!(acts_outside_freely(&state, "c-libre"), Some(true));
    }

    #[test]
    fn a_bound_conversation_belongs_to_its_agent_and_gets_its_charter() {
        let (state, _dir) = test_state();
        let id = new_agent(&state, "Veille");
        assert_eq!(agent_of(&state, "conv-2"), ALFRED);
        let bound = bind(&state, "conv-2", &id).unwrap();
        assert_eq!(agent_of(&state, "conv-2"), id);
        let text = bound["instructions"].as_str().unwrap();
        assert!(text.starts_with("Tu es Veille, un agent d’Alfred. Ta mission : Suit les relances clients."), "{text}");
        assert!(text.contains("Sois bref.") && text.contains("attend l’accord de l’utilisateur"), "{text}");
        assert_eq!(bound["autonomy"], "ask");
        // Un agent de l’espace ne construit pas.
        assert!(refuses_tool(&state, "conv-2", "place_page").is_some());
        assert!(refuses_tool(&state, "conv-2", "memory_search").is_none());
        assert!(refuses_tool(&state, "autre", "place_page").is_none());
    }

    #[test]
    fn the_notebook_is_private_to_each_agent() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        let compta = new_agent(&state, "Compta");
        bind(&state, "c-veille", &veille).unwrap();
        bind(&state, "c-compta", &compta).unwrap();
        notebook_write(&state, "c-veille", &json!({ "path": "clients.md", "text": "Durand relancé." })).unwrap();
        notebook_write(&state, "c-veille", &json!({ "path": "clients.md", "text": "Martin aussi.", "append": true })).unwrap();
        let read = notebook_read(&state, "c-veille", &json!({ "path": "clients.md" })).unwrap();
        assert_eq!(read["content"], "Durand relancé.\nMartin aussi.\n");
        assert_eq!(notebook_read(&state, "c-veille", &json!({})).unwrap()["notes"][0]["path"], "clients.md");
        // L’autre agent ne voit pas cette note ; un chemin qui sort du carnet est refusé.
        assert!(notebook_read(&state, "c-compta", &json!({ "path": "clients.md" })).is_err());
        assert!(notebook_write(&state, "c-compta", &json!({ "path": "../veille/carnet/clients.md", "text": "x" })).is_err());
        assert!(notebook_write(&state, "c-compta", &json!({ "path": "notes.txt", "text": "x" })).is_err());
        let space = state.space().unwrap();
        assert!(notebook_dir(&space, &veille).join("clients.md").is_file());
        assert!(notebook_dir(&space, &veille).starts_with(space.root.join(".alfred")), "le carnet n’est pas versionné");
    }

    #[test]
    fn agents_exchange_questions_and_information_under_a_cap_per_pair() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        let compta = new_agent(&state, "Compta");
        bind(&state, "c-veille", &veille).unwrap();
        bind(&state, "c-compta", &compta).unwrap();
        // Alfred confie, il ne questionne pas ; un agent n’écrit pas à Alfred.
        assert!(send_lateral(&state, "c-alfred", "question", &json!({ "agent": veille, "question": "?" })).is_err());
        assert!(send_lateral(&state, "c-veille", "question", &json!({ "agent": ALFRED, "question": "?" })).is_err());
        let asked = send_lateral(&state, "c-veille", "question", &json!({ "agent": compta, "question": "Facture Durand payée ?" })).unwrap();
        let question = asked["id"].as_str().unwrap().to_string();
        let claimed = claim_lateral(&state).unwrap();
        assert_eq!(claimed.as_array().unwrap().len(), 1);
        assert_eq!(claimed[0]["agent"], compta);
        assert!(claimed[0]["conversation"].is_null(), "pas encore de conversation d’échanges");
        assert!(claimed[0]["text"].as_str().unwrap().starts_with("[Question de Veille (veille)] Facture Durand payée ?"));
        attach_exchange(&state, &compta, &veille, "c-echanges").unwrap();
        assert_eq!(agent_of(&state, "c-echanges"), compta);
        // La réponse revient dans la conversation qui a posé la question.
        let wrong = send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "Oui.", "replyTo": "inconnue" }));
        assert!(wrong.is_err());
        send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "Oui, le 12.", "replyTo": question })).unwrap();
        let reply = claim_lateral(&state).unwrap();
        assert_eq!(reply[0]["conversation"], "c-veille");
        assert_eq!(reply[0]["reply"], true);
        // Une information suivante va dans la conversation d’échanges déjà rattachée.
        send_lateral(&state, "c-veille", "information", &json!({ "agent": compta, "text": "Durand a déménagé." })).unwrap();
        assert_eq!(claim_lateral(&state).unwrap()[0]["conversation"], "c-echanges");
        // Plafond : 20 messages par paire en 10 minutes, dans les deux sens.
        for index in 3..LATERAL_LIMIT {
            send_lateral(&state, "c-veille", "information", &json!({ "agent": compta, "text": format!("info {index}") })).unwrap();
        }
        let capped = send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "encore" })).unwrap_err();
        assert!(capped.message.contains("Plafond atteint"), "{}", capped.message);
        // Les messages plus vieux que la fenêtre ne comptent plus.
        let space = state.space().unwrap();
        lateral_db(&space).unwrap().execute("UPDATE _alfred_agent_lateral SET created_at = created_at - ?1", [LATERAL_WINDOW_MS + 1]).unwrap();
        assert!(send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "encore" })).is_ok());
    }

    #[test]
    fn alfred_sends_a_mission_that_the_agent_runs_in_its_own_conversation() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        let proposed = propose(&state, "c-alfred", &json!({ "name": "Brouillon", "mission": "Pas encore validé." })).unwrap();
        // Un agent à valider, ou Builder sans profil créateur, ne reçoit pas de mission.
        assert!(send_to_agent(&state, "c-alfred", &json!({ "agent": proposed["id"], "mission": "x" })).is_err());
        assert!(send_to_agent(&state, "c-alfred", &json!({ "agent": BUILDER, "mission": "x" })).is_err());
        // Seul Alfred confie des missions.
        bind(&state, "c-veille", &veille).unwrap();
        assert!(send_to_agent(&state, "c-veille", &json!({ "agent": veille, "mission": "x" })).is_err());
        let names: Vec<String> = tools(&state, "c-veille").iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"ask_agent".to_string()) && !names.contains(&"send_to_agent".to_string()), "{names:?}");
        let names: Vec<String> = tools(&state, "c-alfred").iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"send_to_agent".to_string()) && !names.contains(&"ask_agent".to_string()), "{names:?}");

        let sent = send_to_agent(&state, "c-alfred", &json!({ "agent": veille, "mission": "Relance les clients en retard." })).unwrap();
        assert!(sent["next"].as_str().unwrap().contains("Mission confiée à Veille"), "{sent}");
        let claimed = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap();
        assert_eq!(claimed.len(), 1, "{claimed:?}");
        assert_eq!(claimed[0]["agent"], veille);
        assert_eq!(claimed[0]["coordinator"], "c-alfred");
        assert_eq!(claimed[0]["launch"], "start");
        assert_eq!(claimed[0]["goal"], "Relance les clients en retard.");
    }

    #[test]
    fn a_memory_note_is_signed_by_the_agent_that_writes_it() {
        let (state, dir) = test_state();
        let veille = new_agent(&state, "Veille");
        bind(&state, "c-veille", &veille).unwrap();
        let folder = dir.path().join("memoire");
        let settings = crate::memory::settings::Settings {
            enabled: true,
            folder: Some(folder.to_string_lossy().to_string()),
            ..Default::default()
        };
        crate::memory::settings::save(&state, &settings).unwrap();
        let saved = crate::memory::note(&state, &memory_source(&agent_of(&state, "c-veille")), "agent", &json!({ "text": "Durand préfère le mail." })).unwrap();
        assert_eq!(saved["saved"], true, "{saved}");
        let alfred = crate::memory::note(&state, &memory_source(&agent_of(&state, "c-alfred")), "agent", &json!({ "text": "Réunion lundi." })).unwrap();
        assert_eq!(alfred["saved"], true);
        let lines = crate::memory::files::journal_lines(&folder, chrono::Local::now().date_naive());
        assert!(lines.iter().any(|line| line.module == "agent:veille"), "{lines:?}");
        assert!(lines.iter().any(|line| line.module == "agent"), "{lines:?}");
        // Chaque agent validé est une source réglable ; « jamais » coupe ses notes seulement.
        assert!(memory_sources(&state).iter().any(|(id, name)| id == "agent:veille" && name == "Veille"));
        let mut settings = crate::memory::settings::load(&state).unwrap();
        crate::memory::settings::apply(&mut settings, &json!({ "module": "agent:veille", "mode": "jamais" })).unwrap();
        crate::memory::settings::save(&state, &settings).unwrap();
        let refused = crate::memory::note(&state, "agent:veille", "agent", &json!({ "text": "Encore." })).unwrap();
        assert_eq!(refused["saved"], false);
    }
}
