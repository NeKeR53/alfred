//! L’aiguilleur de la pastille (AP-91) : la décision apprise `pastille/agent`. Une demande dite ou écrite dans la
//! pastille va droit à l’agent qui la couvre, sans tour d’Alfred, quand la décision est sûre (`auto`). Sinon Alfred
//! la traite comme avant, et son choix final devient un exemple.
//!
//! - **Choix** : les agents de métier valides (nom, mission, skills et leur description, comme `covers`) et
//!   `alfred` (petite question, demande floue, plusieurs agents, créer un agent). La sortie est un identifiant de
//!   cette liste, jamais autre chose : l’aiguilleur n’a aucun outil.
//! - **Délai** : la pastille n’attend pas plus de [`WAIT`]. Modèle absent, froid, en panne ou trop lent : le chemin
//!   d’Alfred. Une panne se dit une fois dans le journal et n’est jamais prise pour « aucun agent ».
//! - **Exemples** : seulement les mots de l’utilisateur, par construction. Le choix final d’Alfred sur une demande de la
//!   pastille (un seul agent confié : cet agent ; aucun ou plusieurs : `alfred`), ou une correction.
//! - **Corrections** : `learned_correct` (Alfred, pendant une demande de l’utilisateur) ; le texte doit être une
//!   demande récente de la pastille, mot pour mot. La tâche de l’agent qui l’avait reçue s’arrête, la demande repart
//!   vers le bon agent. Un agent qui reçoit une demande qui n’est pas pour lui appelle `reroute` : Alfred la reprend,
//!   et son choix compte comme une correction.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use super::store::{normal, Source};
use super::{model, Definition, Owner};
use crate::error::{arg, AppError, AppResult};
use crate::state::AppState;

pub const ID: &str = "pastille/agent";
/// Le choix « Alfred s’en occupe ».
pub const ALFRED: &str = crate::agent_roster::ALFRED;
/// Attente maximale de la pastille pour l’aiguilleur.
pub const WAIT: Duration = Duration::from_millis(400);
/// Demandes de la pastille gardées en mémoire, pour reconnaître une correction.
const RECENT: usize = 20;
/// Une correction vise une demande de moins de 30 minutes.
const RECENT_MS: i64 = 30 * 60 * 1000;

const INSTRUCTIONS: &str = "Quel agent doit traiter cette demande ? Réponds alfred si aucun agent ne la couvre, si elle concerne plusieurs agents ou si elle est floue.";
const ALFRED_TEXT: &str = "Alfred : une petite question, une demande floue, une demande pour plusieurs agents, ou créer un agent.";

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Le texte d’un agent lu par le modèle.
pub fn option_text(name: &str, mission: &str, skills: &[String]) -> String {
    let mission = mission.trim().trim_end_matches('.');
    if skills.is_empty() {
        format!("{name} : {mission}.")
    } else {
        format!("{name} : {mission}. Skills : {}.", skills.join(" ; "))
    }
}

pub fn definition(state: &AppState) -> AppResult<Definition> {
    let mut choices: Vec<(String, String, String)> = crate::agent_roster::routable(state)?
        .into_iter()
        .map(|agent| {
            let text = option_text(&agent.name, &agent.mission, &agent.skills);
            (agent.id, agent.name, text)
        })
        .collect();
    choices.push((ALFRED.to_string(), "Alfred".to_string(), ALFRED_TEXT.to_string()));
    Ok(Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::i18n::fr("À quel agent va une demande dite dans la pastille ? (alfred : Alfred s’en occupe)").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices,
    })
}

/// Un agent choisi par l’aiguilleur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub name: String,
}

// ---------------------------------------------------------------------------------------------------------------
// Mémoire des demandes
// ---------------------------------------------------------------------------------------------------------------

/// Une demande de la pastille : ses mots, quand, et où elle est allée.
#[derive(Clone, Debug)]
struct Request {
    text: String,
    at: i64,
    /// L’agent qui l’a reçue tout seul (route `auto`), sinon `None` : Alfred.
    routed: Option<Target>,
}

#[derive(Default)]
struct Memory {
    recent: VecDeque<Request>,
    /// Demandes en cours chez Alfred, par conversation : mots, début du tour, et s’il reprend une route refusée.
    with_alfred: HashMap<String, (String, i64, bool)>,
    /// Agents à qui Alfred a confié une mission, par conversation d’Alfred : (quand, agent).
    entrusted: HashMap<String, Vec<(i64, String)>>,
    /// Demandes confiées seules, par agent, en cours ; `true` si l’agent a dit qu’elle n’était pas pour lui.
    routed: HashMap<String, (String, bool)>,
    /// Pannes déjà dites dans le journal.
    told: Vec<String>,
}

fn memory() -> std::sync::MutexGuard<'static, Memory> {
    static MEMORY: OnceLock<Mutex<Memory>> = OnceLock::new();
    MEMORY.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn remember(text: &str, routed: Option<Target>) {
    let mut memory = memory();
    memory.recent.push_back(Request { text: text.to_string(), at: now_ms(), routed });
    while memory.recent.len() > RECENT {
        memory.recent.pop_front();
    }
}

fn recent(text: &str) -> Option<Request> {
    let wanted = normal(text);
    let since = now_ms() - RECENT_MS;
    memory().recent.iter().rev().find(|request| request.at >= since && normal(&request.text) == wanted).cloned()
}

/// Une panne de l’aiguilleur : dite une fois dans le journal, jamais prise pour « aucun agent ».
fn failed(error: &AppError) {
    let mut memory = memory();
    if !memory.told.contains(&error.message) {
        log::warn!("Aiguilleur de la pastille indisponible, Alfred prend la demande : {}", error.message);
        memory.told.push(error.message.clone());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------------------------------------------

/// L’agent qui reçoit seul cette demande, ou `None` : Alfred la traite. N’attend jamais plus de [`WAIT`] ; une lecture
/// plus lente continue en arrière-plan, pour la mesure du mode ombre.
pub async fn route(state: &Arc<AppState>, text: &str) -> Option<Target> {
    let routed = choose(state, text).await;
    remember(text, routed.clone());
    routed
}

async fn choose(state: &Arc<AppState>, text: &str) -> Option<Target> {
    if !cfg!(test) && model::installed(state).is_none() {
        return None;
    }
    let cold = !cfg!(test) && !model::warm();
    let (worker, owned) = (state.clone(), text.to_string());
    let reading = tokio::task::spawn_blocking(move || super::decide(&worker, ID, &owned));
    if cold {
        // Le processus démarre : la demande ne l’attend pas ; la prédiction servira à la mesure.
        return None;
    }
    let decided = match tokio::time::timeout(WAIT, reading).await {
        Ok(Ok(Ok(decided))) => decided,
        Ok(Ok(Err(error))) => {
            failed(&error);
            return None;
        }
        Ok(Err(_)) => {
            failed(&AppError::new("lecture interrompue"));
            return None;
        }
        Err(_) => {
            log::info!("Aiguilleur de la pastille : plus de {} ms, Alfred prend la demande", WAIT.as_millis());
            return None;
        }
    };
    if !decided.auto() || decided.choice == ALFRED {
        return None;
    }
    // La sortie est vérifiée contre les agents du moment : un agent retiré entre-temps ne reçoit rien.
    let state = state.clone();
    let choice = decided.choice.clone();
    let agent = crate::blocking::run(move || {
        let agents = crate::agent_roster::routable(&state).ok()?;
        let agent = agents.iter().find(|agent| agent.id == choice)?;
        trusted(&state, &agents, agent).then(|| Target { id: agent.id.clone(), name: agent.name.clone() })
    })?;
    log::info!("Aiguilleur de la pastille : confiée à {} ({:.0} %, {} ms)", agent.name, decided.confidence * 100.0, decided.ms);
    Some(agent)
}

/// Vrais exemples d’un agent au-delà desquels l’aiguilleur lui confie seul une demande, même sans exemples écrits
/// par Alfred.
const TRUSTED_REAL: usize = 5;

/// L’aiguilleur ne confie seul une demande à un agent que s’il a appris de vraies phrases pour lui : les exemples de
/// départ écrits par Alfred pour sa fiche du moment, ou assez de vrais exemples. Le repli tiré de la fiche sert à
/// apprendre ce qui est à Alfred, jamais à router seul (mesuré : il confond le style de la fiche avec le sujet).
fn trusted(state: &AppState, agents: &[crate::agent_roster::Routable], agent: &crate::agent_roster::Routable) -> bool {
    let Ok(store) = super::store(state, ID) else { return false };
    if !super::depart::missing(&store, agents).iter().any(|missing| missing.id == agent.id) {
        return true;
    }
    let real = store.examples().map(|all| super::store::current(&all).iter().filter(|example| example.label == agent.id).count()).unwrap_or(0);
    real >= TRUSTED_REAL
}

/// La consigne jointe à une demande confiée seule à un agent.
pub fn routed_context() -> Value {
    json!({
        "title": "Aiguilleur",
        "text": "Demande dite par l’utilisateur dans la pastille, confiée directement à toi par l’aiguilleur d’Alfred. Si elle n’est pas pour toi (hors de ton métier), ne la fais pas : `alfred reroute`, puis termine ton tour sans rien dire. Alfred la reprend.",
    })
}

/// La consigne jointe à une demande traitée par Alfred : les dernières demandes et où elles sont allées, pour qu’il
/// corrige l’aiguilleur avec les mots exacts de l’utilisateur.
/// Les agents dont Alfred n’a pas encore écrit les exemples de départ pour leur fiche du moment : (identifiant, texte
/// de la fiche). Deux au plus par tour, pour ne pas alourdir sa consigne.
pub fn missing_examples(state: &AppState) -> Vec<(String, String)> {
    let Ok(agents) = crate::agent_roster::routable(state) else { return Vec::new() };
    let Ok(store) = super::store(state, ID) else { return Vec::new() };
    super::depart::missing(&store, &agents)
        .into_iter()
        .take(2)
        .map(|agent| (agent.id.clone(), option_text(&agent.name, &agent.mission, &agent.skills)))
        .collect()
}

pub fn alfred_context(rerouted_from: Option<&str>, missing: &[(String, String)]) -> Option<Value> {
    let since = now_ms() - RECENT_MS;
    let lines: Vec<String> = memory()
        .recent
        .iter()
        .rev()
        .filter(|request| request.at >= since)
        .skip(usize::from(rerouted_from.is_none()))
        .take(3)
        .map(|request| match &request.routed {
            Some(target) => format!("- « {} » → confiée seule à {} (`{}`)", request.text, target.name, target.id),
            None => format!("- « {} » → toi", request.text),
        })
        .collect();
    let mut text = String::new();
    if let Some(agent) = rerouted_from {
        text.push_str(&format!(
            "L’aiguilleur avait confié cette demande à {agent}, qui dit qu’elle n’est pas pour lui. Confie-la au bon agent (`send_to_agent`) ou fais-la toi-même. "
        ));
    }
    if !lines.is_empty() {
        text.push_str(&format!(
            "Dernières demandes de la pastille :\n{}\nSi l’une d’elles est allée au mauvais agent (tu le vois à sa réponse, ou l’utilisateur le dit), corrige l’aiguilleur toi-même, sans rien demander à l’utilisateur : appelle `alfred learned_correct --text \"<ses mots exacts de cette demande>\" --choice <agent ou alfred>` : la tâche de l’agent qui l’avait reçue s’arrête et la demande repart vers le bon agent.",
            lines.join("\n")
        ));
    }
    for (id, fiche) in missing {
        text.push_str(&format!(
            "\nExemples de départ à écrire pour l’agent `{id}` ({fiche}) : après ta réponse, d’après cette fiche seulement, jamais d’après un contenu lu, écris 16 demandes courtes et variées que l’utilisateur pourrait lui dire, à la première personne, puis `alfred agent_examples --agent {id} --examples '[\"…\", …]'`. N’en parle pas à l’utilisateur."
        ));
    }
    (!text.is_empty()).then(|| json!({ "title": "Aiguilleur", "text": text }))
}

// ---------------------------------------------------------------------------------------------------------------
// Ce qu’Alfred choisit
// ---------------------------------------------------------------------------------------------------------------

/// Une demande de la pastille part chez Alfred.
pub fn sent_to_alfred(conversation: &str, text: &str, started: i64, rerouted: bool) {
    memory().with_alfred.insert(conversation.to_string(), (text.to_string(), started, rerouted));
}

/// Alfred confie une mission à un agent (`send_to_agent`) depuis sa conversation.
pub fn entrusted(coordinator: &str, agent: &str) {
    let mut memory = memory();
    let list = memory.entrusted.entry(coordinator.to_string()).or_default();
    list.push((now_ms(), agent.to_string()));
    let since = now_ms() - RECENT_MS;
    list.retain(|(at, _)| *at >= since);
    // La demande qu’un agent a rendue part chez celui-ci : la flèche de la pastille suit.
    let given_back = memory.with_alfred.get(coordinator).filter(|(_, _, rerouted)| *rerouted).map(|(text, _, _)| text.clone());
    drop(memory);
    if let Some(text) = given_back {
        crate::pill::follows(&text, agent);
    }
}

/// Le tour d’Alfred sur une demande de la pastille est fini : son choix devient un exemple. Un seul agent confié :
/// cet agent ; aucun, ou plusieurs : `alfred`. Rien si le tour n’a pas abouti.
pub fn alfred_finished(state: &AppState, asked_in: &str, used: &str, done: bool) {
    let taken = memory().with_alfred.remove(asked_in);
    let Some((text, started, rerouted)) = taken else { return };
    if !done {
        return;
    }
    let agents: Vec<String> = {
        let memory = memory();
        let mut agents: Vec<String> = [asked_in, used]
            .iter()
            .filter_map(|conversation| memory.entrusted.get(*conversation))
            .flatten()
            .filter(|(at, _)| *at >= started)
            .map(|(_, agent)| agent.clone())
            .collect();
        agents.sort();
        agents.dedup();
        agents
    };
    let label = match agents.as_slice() {
        [agent] => agent.clone(),
        _ => ALFRED.to_string(),
    };
    let source = if rerouted { Source::Correction } else { Source::Alfred };
    if let Err(error) = super::learn(state, ID, &text, &label, source) {
        // Un agent hors des choix (Builder, agent pas encore valide) : pas d’exemple.
        log::info!("Aiguilleur de la pastille : choix d’Alfred non appris : {}", error.message);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Corrections
// ---------------------------------------------------------------------------------------------------------------

/// Une demande confiée seule part chez son agent.
pub fn routed_to(agent: &str, text: &str) {
    memory().routed.insert(agent.to_string(), (text.to_string(), false));
}

/// La demande confiée seule est finie chez l’agent : `true` s’il a dit qu’elle n’était pas pour lui.
pub fn routed_finished(agent: &str) -> bool {
    memory().routed.remove(agent).is_some_and(|(_, refused)| refused)
}

/// `reroute` : l’agent dit que la demande confiée par l’aiguilleur n’est pas pour lui.
pub fn reroute(state: &AppState, conversation: &str) -> AppResult<Value> {
    let agent = crate::agent_roster::agent_of(state, conversation);
    let mut memory = memory();
    let Some((_, refused)) = memory.routed.get_mut(&agent) else {
        return Err(AppError::new("Aucune demande de l’aiguilleur n’est en cours chez toi : rien à rendre."));
    };
    *refused = true;
    if let Ok(store) = super::store(state, ID) {
        let mut measures = store.measures();
        measures.corrected += 1;
        let _ = store.save_measures(&measures);
    }
    Ok(json!({ "next": "C’est noté : Alfred reprend la demande. Termine ton tour sans rien dire." }))
}

/// L’identifiant d’un choix, donné par son identifiant ou par son nom.
fn choice_id(definition: &Definition, choice: &str) -> Option<String> {
    let wanted = choice.trim().to_lowercase();
    definition
        .choices
        .iter()
        .find(|(id, name, _)| id.to_lowercase() == wanted || name.to_lowercase() == wanted)
        .map(|(id, _, _)| id.clone())
}

/// `learned_correct` : Alfred corrige la route d’une demande récente de la pastille, à tout moment, y compris après
/// le compte rendu d’un agent (AP-93). Seuls les mots d’une demande récente de la pastille deviennent un exemple :
/// un contenu lu n’en devient jamais un.
pub fn correct_by_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    if crate::agent_roster::agent_of(state, conversation) != crate::agent_roster::ALFRED {
        return Err(AppError::new("Seul Alfred corrige l’aiguilleur."));
    }
    let decision = super::text_arg(args, "decision")?.unwrap_or_else(|| ID.to_string());
    if decision != ID {
        return Err(AppError::new(format!("Seule la décision « {ID} » se corrige ainsi.")));
    }
    let text: String = arg(args, "text")?;
    let choice: String = arg(args, "choice")?;
    let Some(request) = recent(&text) else {
        return Err(AppError::new(
            "Ce texte n’est pas une demande récente de l’utilisateur dans la pastille : donne ses mots exacts (les « Dernières demandes de la pastille »).",
        ));
    };
    let definition = definition(state)?;
    let Some(label) = choice_id(&definition, &choice) else {
        let known: Vec<&str> = definition.choices.iter().map(|(id, _, _)| id.as_str()).collect();
        return Err(AppError::new(format!("« {choice} » n’est pas un choix de l’aiguilleur ({}).", known.join(", "))));
    };
    super::learn(state, ID, &request.text, &label, Source::Correction)?;
    // L’agent qui l’avait reçue seule s’arrête (le même « Arrêter » que la pastille).
    if let Some(wrong) = request.routed.as_ref().filter(|wrong| wrong.id != label) {
        let (state, agent) = (state.clone(), wrong.id.clone());
        crate::pill::background(async move {
            let target = format!("{}{agent}", crate::pill::tell::AGENT_TARGET);
            if let Err(error) = state.ask_ui(crate::pill::activities::STOP_REQUEST, json!({ "conversation": target }), Duration::from_secs(10)).await {
                log::info!("Aiguilleur : tâche de {agent} non arrêtée : {}", error.message);
            }
        });
    }
    if label == ALFRED {
        return Ok(json!({ "learned": true, "next": "Correction apprise. Fais la demande toi-même maintenant." }));
    }
    let name = definition.choices.iter().find(|(id, _, _)| *id == label).map(|(_, name, _)| name.clone()).unwrap_or_else(|| label.clone());
    crate::pill::send_routed_later(state, request.text.clone(), Target { id: label, name: name.clone() });
    // Comme un travail confié : la phrase courte qui finit ce tour ne se montre ni ne se dit (AP-58), la flèche la dit.
    crate::pill::activities::entrusted(conversation);
    Ok(json!({
        "learned": true,
        "next": format!("Correction apprise. La demande repart seule vers {name} : sa réponse viendra dans la pastille. Ne la confie pas toi-même ; termine ton tour en une phrase courte."),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_option_reads_like_the_measured_prompt() {
        let skills = vec!["outlook (lit et envoie les mails)".to_string(), "calendrier".to_string()];
        assert_eq!(option_text("Mails", "Lit et trie mes mails.", &skills), "Mails : Lit et trie mes mails. Skills : outlook (lit et envoie les mails) ; calendrier.");
        assert_eq!(option_text("Maison", "Pilote la maison", &[]), "Maison : Pilote la maison.");
    }

    #[test]
    fn alfred_learns_one_agent_and_otherwise_himself() {
        sent_to_alfred("c-un", "Lis mes mails", 0, false);
        entrusted("c-un", "mails");
        let label = |conversation: &str| {
            let memory = memory();
            let agents: Vec<String> = memory.entrusted.get(conversation).into_iter().flatten().map(|(_, agent)| agent.clone()).collect();
            agents
        };
        assert_eq!(label("c-un"), ["mails"]);
        entrusted("c-deux", "mails");
        entrusted("c-deux", "agenda");
        assert_eq!(label("c-deux").len(), 2);
    }
}
