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
//! - **Plusieurs demandes à la fois** (AP-141) : une mission va à la demande qu’Alfred nomme, sinon à la seule en
//!   cours. S’il y en a plusieurs, on ne sait pas : rien ne s’apprend d’elles.
//! - **Sujet en main** (AP-141) : l’agent à qui la dernière demande est allée. Une suite lui revient, et il pèse plus
//!   lourd dans le choix ([`weigh`]). La décision apprise, elle, ne change pas.
//! - **Corrections** : `learned_correct` (Alfred, pendant une demande de l’utilisateur) ; le texte doit être une
//!   demande récente de la pastille, mot pour mot. La tâche de l’agent qui l’avait reçue seule s’arrête, la demande
//!   repart vers le bon agent, sauf s’il l’a déjà. Un agent qui reçoit une demande qui n’est pas pour lui appelle `reroute` : Alfred la reprend,
//!   et son choix compte comme une correction.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use super::journal::{self, Choice, Entry, Named, Status};
use super::store::{normal, Source};
use super::{model, Decided, Definition, Outcome, Owner, Reading, Waited, WAIT};
use crate::error::{arg, AppError, AppResult};
use crate::state::AppState;

pub const ID: &str = "pastille/agent";
/// Le choix « Alfred s’en occupe ».
pub const ALFRED: &str = crate::agent_roster::ALFRED;
/// Le choix « la suite de l’échange en cours » (AP-127) : à l’agent qui vient de parler, sinon à Alfred. Le modèle lit ce
/// nom ; aucun agent ne peut le porter (« : »).
pub const FOLLOWS: &str = "alfred:suite";
/// Demandes de la pastille gardées en mémoire, pour reconnaître une correction. La mémoire est commune aux tests, qui
/// tournent ensemble : ils en gardent assez pour que les leurs ne se chassent pas.
const RECENT: usize = if cfg!(test) { 500 } else { 20 };
/// Une correction vise une demande de moins de 30 minutes.
const RECENT_MS: i64 = 30 * 60 * 1000;
/// Le sujet en main dure 10 minutes au plus : au-delà, on a changé de sujet.
const SUBJECT_MS: i64 = 10 * 60 * 1000;
/// Poids de l’agent du sujet en main : une phrase dite juste après lui est bien plus souvent pour lui. Valeur mesurée et
/// accordée par l’utilisateur.
const SUBJECT_WEIGHT: f64 = 12.0;
/// Un seul exemple proche suffit pour l’agent du sujet en main (les autres en demandent [`super::teach::NEAR`]) : le sujet
/// apporte la preuve que les mots ne donnent pas. Valeur accordée par l’utilisateur.
const SUBJECT_NEAR: usize = 1;
/// L’identifiant court d’une demande, celui qu’Alfred passe à `send_to_agent`.
const SHORT: usize = 8;

const INSTRUCTIONS: &str = "Quel agent doit traiter cette demande ? Réponds alfred si aucun agent ne la couvre, si elle concerne plusieurs agents ou si elle est floue.";
const ALFRED_TEXT: &str = "Alfred : une petite question, une demande floue, une demande pour plusieurs agents, ou créer un agent.";
pub const FOLLOWS_TEXT: &str = "Suite de l’échange : une phrase courte qui ne se comprend qu’avec ce qui vient d’être dit ou montré.";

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
    choices.push((FOLLOWS.to_string(), crate::i18n::tr("Suite de l’échange"), FOLLOWS_TEXT.to_string()));
    choices.push((ALFRED.to_string(), "Alfred".to_string(), ALFRED_TEXT.to_string()));
    Ok(Definition {
        id: ID.to_string(),
        owner: Owner::Alfred,
        title: crate::i18n::fr("À quel agent va une demande dite dans la pastille ? (alfred : Alfred s’en occupe)").to_string(),
        instructions: INSTRUCTIONS.to_string(),
        choices,
        rest: ALFRED,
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
    /// Sa ligne dans le journal.
    id: String,
    /// Son rang d’arrivée.
    seq: u64,
    text: String,
    at: i64,
    /// L’agent qui l’a reçue tout seul (route `auto` ou correction), sinon `None` : Alfred.
    routed: Option<Target>,
    /// Les agents qui l’ont vraiment reçue et ne l’ont pas rendue.
    received: Vec<String>,
    /// Les agents d’une mission « sans demande connue » partie pendant qu’Alfred avait celle-ci.
    maybe: Vec<String>,
    /// Une suite, ou ce qui y ressemble : le choix qui en sort dépend de l’échange, pas des mots. Rien ne s’en apprend.
    follows: bool,
    /// Les tâches qu’Alfred a confiées pour elle : leur compte rendu parle d’elle (AP-143).
    missions: Vec<String>,
}

/// Une demande en cours chez Alfred.
struct WithAlfred {
    /// Sa ligne dans le journal.
    id: String,
    text: String,
    started: i64,
    /// Un agent l’a rendue : le choix d’Alfred est une correction.
    rerouted: bool,
    /// Les agents à qui Alfred l’a confiée pendant ce tour.
    agents: Vec<String>,
    /// Une mission « sans demande connue » est partie : on ne sait pas si elle était pour celle-ci.
    unsure: bool,
}

/// L’agent à qui la dernière demande de la pastille est allée, dans un espace.
struct Subject {
    /// `None` : le sujet est retombé.
    agent: Option<String>,
    /// Le rang de la demande : une plus ancienne ne remplace pas une plus récente.
    seq: u64,
    at: i64,
}

#[derive(Default)]
struct Memory {
    recent: VecDeque<Request>,
    /// Demandes en cours chez Alfred, par conversation.
    with_alfred: HashMap<String, Vec<WithAlfred>>,
    /// Missions parties d’une conversation qui n’a aucune demande en cours : (quand, agent). La coquille a pu recréer
    /// la conversation « Pastille » pendant la demande.
    loose: HashMap<String, Vec<(i64, String)>>,
    /// Le sujet en main, par espace.
    subject: HashMap<PathBuf, Subject>,
    /// Le rang de la dernière demande.
    seq: u64,
    /// Demandes confiées seules, en cours, par espace et agent, dans l’ordre : leur ligne du journal, et `true` si
    /// l’agent a dit qu’elle n’était pas pour lui.
    routed: HashMap<(PathBuf, String), Vec<(String, bool)>>,
    /// Pannes déjà dites dans le journal.
    told: Vec<String>,
}

fn memory() -> std::sync::MutexGuard<'static, Memory> {
    static MEMORY: OnceLock<Mutex<Memory>> = OnceLock::new();
    MEMORY.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn remember(id: &str, text: &str, routed: Option<Target>, follows: bool) {
    let mut memory = memory();
    memory.seq += 1;
    let received = routed.iter().map(|target| target.id.clone()).collect();
    let request = Request { id: id.to_string(), seq: memory.seq, text: text.to_string(), at: crate::clock::now_millis(), routed, received, maybe: Vec::new(), follows, missions: Vec::new() };
    memory.recent.push_back(request);
    while memory.recent.len() > RECENT {
        memory.recent.pop_front();
    }
}

fn recent(text: &str) -> Option<Request> {
    let wanted = normal(text);
    let since = crate::clock::now_millis() - RECENT_MS;
    memory().recent.iter().rev().find(|request| request.at >= since && normal(&request.text) == wanted).cloned()
}

/// Ces mots sont-ils une suite ?
fn is_follow_up(id: &str) -> bool {
    memory().recent.iter().any(|request| request.id == id && request.follows)
}

impl Memory {
    fn request(&mut self, id: &str) -> Option<&mut Request> {
        self.recent.iter_mut().find(|request| request.id == id)
    }

    /// La demande de rang `seq` met le sujet chez `agent`, ou le fait retomber.
    fn hold(&mut self, space: PathBuf, seq: u64, agent: Option<String>) {
        if self.subject.get(&space).is_none_or(|subject| seq >= subject.seq) {
            self.subject.insert(space, Subject { agent, seq, at: crate::clock::now_millis() });
        }
    }
}

fn space_of(state: &AppState) -> PathBuf {
    state.try_space().map(|space| space.root.clone()).unwrap_or_default()
}

/// L’agent du sujet en main, s’il existe encore.
fn subject(state: &AppState) -> Option<Target> {
    let space = space_of(state);
    let since = crate::clock::now_millis() - SUBJECT_MS;
    let agent = memory().subject.get(&space).filter(|subject| subject.at > since)?.agent.clone()?;
    crate::blocking::run(|| {
        let found = crate::agent_roster::find(state, &agent).ok().flatten()?;
        Some(Target { id: agent, name: found.definition.name })
    })
}

#[cfg(test)]
pub(crate) fn age_subject(state: &AppState, ms: i64) {
    if let Some(subject) = memory().subject.get_mut(&space_of(state)) {
        subject.at -= ms;
    }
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

/// Ce que l’aiguilleur a fait d’une demande : sa ligne dans le journal, et l’agent qui la reçoit seul (`None` : Alfred
/// la traite).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routed {
    pub request: String,
    pub target: Option<Target>,
    /// La suite de l’échange en cours, sans aucun doute : il continue.
    pub follows: bool,
}

impl Routed {
    /// Qui confie cette demande à l’agent, et pourquoi.
    pub fn by(&self) -> By {
        if self.follows {
            By::Follow
        } else {
            By::Router
        }
    }
}

/// Choisit l’agent qui reçoit seul cette demande. `speaking` : l’agent qui vient de parler, à qui revient une suite ;
/// sinon elle va à celui du sujet en main.
/// N’attend jamais plus de [`WAIT`] ; une lecture plus lente continue en arrière-plan et complète la ligne du journal.
pub async fn route(state: &Arc<AppState>, text: &str, speaking: Option<Target>) -> Routed {
    // Lu à l’instant de la demande, pas après la lecture du modèle.
    let held = subject(state);
    let Chosen { status, decided, error, target, reading, weighted, looks } = choose(state, text, speaking, held).await;
    let request = uuid::Uuid::new_v4().to_string();
    let follows = looks && matches!(status, Status::Solo | Status::Alfred);
    remember(&request, text, target.clone(), looks);
    crate::blocking::run(|| {
        let mut entry = Entry::new(&request, crate::clock::now_millis(), text, status);
        entry.error = error;
        if let Some(decided) = &decided {
            // Une suite se montre par l’agent qui la reçoit, ou par Alfred.
            let receives = target.as_ref().map_or(ALFRED, |target| target.id.as_str());
            entry.proposed = Some(named(state, if follows { receives } else { &decided.choice }));
            entry.follows = follows;
            entry.confidence = Some(decided.confidence);
            entry.subject_weight = weighted;
        }
        if weighted {
            if let Some(target) = &target {
                super::proposed(state, ID, text, &target.id);
            }
        }
        if status == Status::Training {
            if let Some(trained) = super::trained(state, ID).ok().flatten().filter(|trained| trained.report.shadow) {
                entry.examples = Some(trained.report.examples);
                entry.min_examples = Some(trained.report.min_examples);
            }
        }
        journal::add(state, entry);
        let outcome = match status {
            Status::Solo | Status::Alfred => Some(Outcome::Sure),
            Status::Doubt | Status::Training => Some(Outcome::Unsure),
            Status::Slow => Some(Outcome::Slow),
            Status::Cold => Some(Outcome::Cold),
            Status::Failed => Some(Outcome::Failed),
            // Un geste ne passe pas par ici : `lessons.rs` le note.
            Status::Missing | Status::Downloading | Status::Gesture => None,
        };
        if let Some(outcome) = outcome {
            super::count(state, ID, outcome);
        }
    });
    if let Some(reading) = reading {
        let (state, request) = (state.clone(), request.clone());
        crate::blocking::spawn(async move {
            match reading.await {
                Ok(Ok(decided)) => {
                    if decided.choice == FOLLOWS {
                        memory().recent.iter_mut().filter(|known| known.id == request).for_each(|known| known.follows = true);
                    }
                    journal::late(&state, &request, named(&state, &decided.choice), decided.confidence);
                }
                Ok(Err(error)) => {
                    failed(&error);
                    journal::failed(&state, &request, &error.message);
                }
                Err(_) => journal::failed(&state, &request, "lecture interrompue"),
            }
        });
    }
    Routed { request, target, follows }
}

struct Chosen {
    status: Status,
    decided: Option<Decided>,
    error: Option<String>,
    target: Option<Target>,
    /// La lecture qui continue après le délai.
    reading: Option<Reading>,
    /// Le poids du sujet en main a joué : la confiance est la sienne.
    weighted: bool,
    /// Une suite, ou ce qui y ressemble.
    looks: bool,
}

impl Chosen {
    fn without(status: Status) -> Self {
        Self { status, decided: None, error: None, target: None, reading: None, weighted: false, looks: false }
    }

    fn broken(error: &AppError) -> Self {
        // Le modèle manque : ce n’est pas une panne.
        if error.message == model::missing_model().message {
            return Self::without(Status::Missing);
        }
        failed(error);
        Self { error: Some(error.message.clone()), ..Self::without(Status::Failed) }
    }
}

async fn choose(state: &Arc<AppState>, text: &str, speaking: Option<Target>, held: Option<Target>) -> Chosen {
    let decided = match super::decide_soon(state, ID, text).await {
        Waited::Decided(decided) => decided,
        Waited::Missing => {
            let downloading = model::status(state)["status"] == "downloading";
            return Chosen::without(if downloading { Status::Downloading } else { Status::Missing });
        }
        Waited::Failed(error) => return Chosen::broken(&error),
        // La lecture finira après : elle complète la ligne du journal.
        Waited::Cold(reading) => return Chosen { reading: Some(reading), ..Chosen::without(Status::Cold) },
        Waited::Slow(reading) => {
            log::info!("Aiguilleur de la pastille : plus de {} ms, Alfred prend la demande", WAIT.as_millis());
            return Chosen { reading: Some(reading), ..Chosen::without(Status::Slow) };
        }
    };
    settle(state, decided, speaking, held)
}

/// Rejuge une réponse servie avec l’agent du sujet en main `held` (AP-141) : sa probabilité compte [`SUBJECT_WEIGHT`] fois
/// et reçoit celle de la suite. `None` : le poids ne joue pas (rien à rejuger, agent hors des choix, ou suite sûre, que
/// l’échange tranche).
pub(super) fn weigh(decided: &Decided, held: &str) -> Option<Decided> {
    if decided.auto() && decided.choice == FOLLOWS {
        return None;
    }
    let read = decided.weighable.as_ref()?;
    let held_at = read.labels.iter().position(|label| label == held)?;
    let follows_at = read.labels.iter().position(|label| label == FOLLOWS)?;
    let mut q = read.probs.clone();
    q[held_at] = q[held_at] * SUBJECT_WEIGHT + q[follows_at];
    q[follows_at] = 0.0;
    let total: f64 = q.iter().sum();
    q.iter_mut().for_each(|value| *value /= total);
    let best = super::vega::argmax(&q);
    let choice = read.labels[best].clone();
    let near = if best == held_at { SUBJECT_NEAR } else { super::teach::NEAR };
    // Comme dans la décision : « Alfred » au-dessus de la ligne est sûr, sans avis des voisins, et ne part nulle part.
    let sure = q[best] > read.line && (choice == ALFRED || read.near[best] >= near);
    Some(Decided {
        choice,
        confidence: (q[best] * 1e4).round() / 1e4,
        route: if sure { "auto" } else { "review" },
        ..decided.clone()
    })
}

/// Ce que l’aiguilleur fait d’une réponse lue à temps.
fn settle(state: &Arc<AppState>, decided: Decided, speaking: Option<Target>, held: Option<Target>) -> Chosen {
    // La réponse d’origine dit si les mots ressemblent à une suite ; rien ne s’apprend d’elles.
    let looks = decided.choice == FOLLOWS;
    let weighed = held.as_ref().and_then(|held| weigh(&decided, &held.id));
    let weighted = weighed.is_some();
    let decided = weighed.unwrap_or(decided);
    let chosen = judged(state, decided, speaking, held);
    Chosen { weighted, looks, ..chosen }
}

fn judged(state: &Arc<AppState>, decided: Decided, speaking: Option<Target>, held: Option<Target>) -> Chosen {
    let undecided = |status: Status, decided: Decided| Chosen { decided: Some(decided), ..Chosen::without(status) };
    if !decided.auto() {
        return undecided(if decided.shadow { Status::Training } else { Status::Doubt }, decided);
    }
    if decided.choice == ALFRED {
        return undecided(Status::Alfred, decided);
    }
    if decided.choice == FOLLOWS {
        let Some(target) = speaking.or(held) else { return undecided(Status::Alfred, decided) };
        log::info!("Aiguilleur de la pastille : suite de l’échange avec {} ({:.0} %, {} ms)", target.name, decided.confidence * 100.0, decided.ms);
        return Chosen { target: Some(target), ..undecided(Status::Solo, decided) };
    }
    // La sortie est vérifiée contre les agents du moment : un agent retiré entre-temps ne reçoit rien.
    let choice = decided.choice.clone();
    let target = crate::blocking::run(|| {
        let agents = crate::agent_roster::routable(state).ok()?;
        let agent = agents.iter().find(|agent| agent.id == choice)?;
        trusted(state, &agents, agent).then(|| Target { id: agent.id.clone(), name: agent.name.clone() })
    });
    let Some(target) = target else { return undecided(Status::Doubt, decided) };
    log::info!("Aiguilleur de la pastille : confiée à {} ({:.0} %, {} ms)", target.name, decided.confidence * 100.0, decided.ms);
    Chosen { target: Some(target), ..undecided(Status::Solo, decided) }
}

/// Un agent et son nom du moment.
fn named(state: &AppState, id: &str) -> Named {
    let name = if id == ALFRED {
        "Alfred".to_string()
    } else if id == FOLLOWS {
        crate::i18n::tr("Suite de l’échange")
    } else {
        crate::agent_roster::find(state, id).ok().flatten().map_or_else(|| id.to_string(), |found| found.definition.name)
    };
    Named { id: id.to_string(), name }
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

/// Qui a confié une demande à un agent sans tour d’Alfred : l’aiguilleur, ou Alfred qui le corrige (`learned_correct`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Router,
    /// L’aiguilleur, parce que la phrase continue l’échange avec cet agent (AP-127).
    Follow,
    Alfred,
}

/// La consigne jointe à une demande confiée à un agent sans tour d’Alfred.
pub fn routed_context(by: By) -> Value {
    let by = match by {
        By::Router => "l’aiguilleur d’Alfred",
        By::Follow => "l’aiguilleur d’Alfred, comme la suite de ce que tu viens de dire ou de montrer, ou de la dernière demande qui t’a été confiée",
        By::Alfred => "Alfred, qui corrige l’aiguilleur",
    };
    json!({
        "title": "Aiguilleur",
        "text": format!("Demande dite par l’utilisateur dans la pastille, confiée directement à toi par {by}. Si elle n’est pas pour toi (hors de ton métier), ne la fais pas : `alfred reroute`, puis termine ton tour sans rien dire. Alfred la reprend."),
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

/// `current` : la demande qu’Alfred prend, avec l’identifiant qu’il passe en la confiant.
pub fn alfred_context(current: Option<&str>, rerouted_from: Option<&str>, missing: &[(String, String)]) -> Option<Value> {
    let since = crate::clock::now_millis() - RECENT_MS;
    let lines: Vec<String> = memory()
        .recent
        .iter()
        .rev()
        .filter(|request| request.at >= since)
        // Celle-ci n’est pas à rappeler, sauf si un agent l’a rendue.
        .filter(|request| rerouted_from.is_some() || current != Some(request.id.as_str()))
        .take(3)
        .map(|request| match &request.routed {
            Some(target) => format!("- « {} » → confiée seule à {} (`{}`)", request.text, target.name, target.id),
            None => format!("- « {} » → toi", request.text),
        })
        .collect();
    let mut text = String::new();
    if let Some(id) = current {
        let short: String = id.chars().take(SHORT).collect();
        text.push_str(&format!(
            "Identifiant de cette demande : `{short}`. Si tu la confies, passe-le : `alfred send_to_agent --agent <id> --request {short} \"mission\"`. "
        ));
    }
    if let Some(agent) = rerouted_from {
        text.push_str(&format!(
            "Cette demande avait été confiée à {agent}, qui dit qu’elle n’est pas pour lui. Confie-la au bon agent (`send_to_agent`) ou fais-la toi-même. "
        ));
    }
    if !lines.is_empty() {
        text.push_str(&format!(
            "Dernières demandes de la pastille :\n{}\nSi l’une d’elles est allée au mauvais agent (tu le vois à sa réponse, ou l’utilisateur le dit), corrige l’aiguilleur toi-même, sans rien demander à l’utilisateur : appelle `alfred learned_correct --text \"<ses mots exacts de cette demande>\" --choice <agent ou alfred>` (`--choice {FOLLOWS}` pour une phrase qui ne se comprend qu’avec ce qui précède) : la tâche de l’agent qui l’avait reçue seule s’arrête et la demande repart vers le bon agent, sauf s’il l’a déjà.",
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
pub fn sent_to_alfred(conversation: &str, request: &str, text: &str, started: i64, rerouted: bool) {
    let sent = WithAlfred { id: request.to_string(), text: text.to_string(), started, rerouted, agents: Vec::new(), unsure: false };
    let since = crate::clock::now_millis() - RECENT_MS;
    let mut memory = memory();
    let waiting = memory.with_alfred.entry(conversation.to_string()).or_default();
    // Un tour jamais fini ne doit pas rendre douteuses toutes les demandes suivantes.
    waiting.retain(|known| known.id != sent.id && known.started >= since);
    waiting.push(sent);
}

/// Alfred confie une mission à un agent (`send_to_agent`) depuis sa conversation. Elle va à la demande `request`
/// (identifiant court), sinon à la seule en cours. `false` : `request` ne désigne aucune demande ; la mission part
/// quand même.
pub fn entrusted(state: &AppState, coordinator: &str, agent: &str, request: Option<&str>, mission: Option<&str>) -> bool {
    let space = space_of(state);
    let request = request.map(str::trim).filter(|request| !request.is_empty());
    let mut memory = memory();
    let named = request.and_then(|wanted| {
        let matches = |id: &str| id == wanted || (wanted.len() >= SHORT && id.starts_with(wanted));
        let recent = memory.recent.iter().map(|known| &known.id);
        let waiting = memory.with_alfred.values().flatten().map(|known| &known.id);
        recent.chain(waiting).find(|id| matches(id)).cloned()
    });
    let known = request.is_none() || named.is_some();
    let target = named.or_else(|| match memory.with_alfred.get(coordinator).map(Vec::as_slice) {
        Some([only]) => Some(only.id.clone()),
        _ => None,
    });
    let agent_id = agent.to_string();
    match target {
        Some(id) => {
            let mut given_back = None;
            for sent in memory.with_alfred.values_mut().flatten().filter(|sent| sent.id == id) {
                sent.agents.push(agent_id.clone());
                given_back = sent.rerouted.then(|| sent.text.clone());
            }
            if let Some(found) = memory.request(&id) {
                found.received.push(agent_id.clone());
                found.missions.extend(mission.map(str::to_string));
                let seq = found.seq;
                memory.hold(space, seq, Some(agent_id));
            }
            drop(memory);
            // La demande qu’un agent a rendue part chez celui-ci : la flèche de la pastille suit.
            if let Some(text) = given_back {
                crate::pill::follows(&text, agent);
            }
        }
        None => {
            let waiting: Vec<String> = memory.with_alfred.get_mut(coordinator).into_iter().flatten().map(|sent| {
                sent.unsure = true;
                sent.id.clone()
            }).collect();
            if waiting.is_empty() {
                let since = crate::clock::now_millis() - RECENT_MS;
                memory.loose.retain(|_, missions| missions.iter().any(|(at, _)| *at >= since));
                memory.loose.entry(coordinator.to_string()).or_default().push((crate::clock::now_millis(), agent_id));
            } else {
                for id in waiting {
                    if let Some(found) = memory.request(&id) {
                        found.maybe.push(agent_id.clone());
                    }
                }
            }
        }
    }
    known
}

/// La demande pour laquelle Alfred a confié la tâche `mission`, si on le sait.
pub fn asked_for(mission: &str) -> Option<String> {
    memory().recent.iter().rev().find(|request| request.missions.iter().any(|known| known == mission)).map(|request| request.text.clone())
}

/// Le tour d’Alfred sur la demande `request` est fini : son choix devient un exemple. Un seul agent confié : cet agent ;
/// aucun, ou plusieurs : `alfred`. Rien si le tour n’a pas abouti, ou si une mission est peut-être la sienne sans qu’on
/// le sache.
pub fn alfred_finished(state: &AppState, asked_in: &str, request: &str, used: &str, done: bool) {
    let space = space_of(state);
    let (sent, agents, unsure) = {
        let mut memory = memory();
        let Some(waiting) = memory.with_alfred.get_mut(asked_in) else { return };
        let Some(index) = waiting.iter().position(|sent| sent.id == request) else { return };
        let mut sent = waiting.remove(index);
        let alone = waiting.is_empty();
        if alone {
            memory.with_alfred.remove(asked_in);
        }
        if !done {
            return;
        }
        let mut agents = std::mem::take(&mut sent.agents);
        let mut unsure = sent.unsure;
        // La coquille a recréé la conversation : ses missions sont parties de la nouvelle.
        if used != asked_in {
            let missions = memory.loose.remove(used).unwrap_or_default();
            let since = missions.into_iter().filter(|(at, _)| *at >= sent.started).map(|(_, agent)| agent);
            let since: Vec<String> = since.collect();
            unsure |= !alone && !since.is_empty();
            let list = memory.request(request).map(|found| if alone { &mut found.received } else { &mut found.maybe });
            if let Some(list) = list {
                list.extend(since.iter().cloned());
            }
            if alone {
                agents.extend(since);
            }
        }
        agents.sort();
        agents.dedup();
        // Le sujet en main : plusieurs agents, ou une nouvelle demande qu’Alfred garde, le font retomber.
        if let Some(found) = memory.request(request) {
            let (seq, follows, nobody) = (found.seq, found.follows, found.received.is_empty());
            match agents.as_slice() {
                [agent] => memory.hold(space, seq, Some(agent.clone())),
                // Une suite ne l’efface pas.
                [] if !follows && (nobody || unsure) => memory.hold(space, seq, None),
                [] => {}
                _ => memory.hold(space, seq, None),
            }
        }
        (sent, agents, unsure)
    };
    if unsure {
        return;
    }
    let WithAlfred { id, text, rerouted, .. } = sent;
    let label = match agents.as_slice() {
        [agent] => agent.clone(),
        _ => ALFRED.to_string(),
    };
    let source = if rerouted { Source::Correction } else { Source::Alfred };
    // « Réponds-lui que oui » va à Mails aujourd’hui, à iMessage demain : l’apprendre pour l’un tromperait l’autre.
    let learned = (!is_follow_up(&id)).then(|| super::learn(state, ID, &text, &label, source));
    if let Some(Err(error)) = &learned {
        // Un agent hors des choix (Builder, agent pas encore valide) : pas d’exemple.
        log::info!("Aiguilleur de la pastille : choix d’Alfred non appris : {}", error.message);
    }
    let choice = Choice {
        label,
        chosen: agents.iter().map(|agent| named(state, agent)).collect(),
        known: matches!(learned, Some(Ok(_))),
        weight: learned.and_then(Result::ok).map(Source::weight),
        by_tool: false,
        rerouted,
        at: crate::clock::now_millis(),
    };
    journal::choose(state, &id, choice);
}

// ---------------------------------------------------------------------------------------------------------------
// Corrections
// ---------------------------------------------------------------------------------------------------------------

fn at_agent(state: &AppState, agent: &str) -> (PathBuf, String) {
    (space_of(state), agent.to_string())
}

/// Une demande confiée seule part chez son agent.
pub fn routed_to(state: &AppState, agent: &str, request: &str) {
    let key = at_agent(state, agent);
    let mut memory = memory();
    if let Some(seq) = memory.request(request).map(|found| found.seq) {
        memory.hold(key.0.clone(), seq, Some(agent.to_string()));
    }
    memory.routed.entry(key).or_default().push((request.to_string(), false));
}

/// La demande confiée seule est finie chez l’agent : `true` s’il a dit qu’elle n’était pas pour lui.
pub fn routed_finished(state: &AppState, agent: &str, request: &str) -> bool {
    let key = at_agent(state, agent);
    let mut memory = memory();
    let Some(waiting) = memory.routed.get_mut(&key) else { return false };
    let refused = waiting.iter().position(|(id, _)| id == request).is_some_and(|index| waiting.remove(index).1);
    if waiting.is_empty() {
        memory.routed.remove(&key);
    }
    refused
}

/// `reroute` : l’agent dit que la demande confiée par l’aiguilleur n’est pas pour lui.
pub fn reroute(state: &AppState, conversation: &str) -> AppResult<Value> {
    let agent = crate::agent_roster::agent_of(state, conversation);
    let key = at_agent(state, &agent);
    let request = {
        let mut memory = memory();
        // L’agent les prend dans l’ordre : la plus ancienne est celle qu’il lit.
        let waiting = memory.routed.get_mut(&key).and_then(|waiting| waiting.iter_mut().find(|(_, refused)| !*refused));
        let Some((request, refused)) = waiting else {
            return Err(AppError::new("Aucune demande de l’aiguilleur n’est en cours chez toi : rien à rendre."));
        };
        *refused = true;
        let request = request.clone();
        // Il ne l’a plus : une correction vers lui la renverrait, et la suite n’est pas pour lui.
        if let Some(found) = memory.request(&request) {
            found.received.retain(|known| *known != agent);
            found.routed = found.routed.take().filter(|routed| routed.id != agent);
            let seq = found.seq;
            if memory.subject.get(&key.0).is_some_and(|subject| subject.seq == seq) {
                memory.hold(key.0.clone(), seq, None);
            }
        }
        request
    };
    // Pas encore une correction : elle se compte une fois, quand Alfred a choisi (`learn`).
    journal::refused(state, &request);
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

/// `learned_correct` : Alfred (ou un agent) corrige la route d’une demande récente de la pastille, à tout moment, y compris après
/// le compte rendu d’un agent (AP-93). Seuls les mots d’une demande récente de la pastille deviennent un exemple :
/// un contenu lu n’en devient jamais un.
pub fn correct_by_tool(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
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
    let source = super::learn(state, ID, &request.text, &label, Source::Correction)?;
    let choice = Choice {
        label: label.clone(),
        chosen: if label == ALFRED || label == FOLLOWS { Vec::new() } else { vec![named(state, &label)] },
        known: true,
        weight: Some(source.weight()),
        by_tool: true,
        rerouted: false,
        at: crate::clock::now_millis(),
    };
    journal::choose(state, &request.id, choice);
    let name = definition.choices.iter().find(|(id, _, _)| *id == label).map(|(_, name, _)| name.clone()).unwrap_or_else(|| label.clone());
    let own = label == ALFRED || label == FOLLOWS;
    // Qui l’a, et qui doit s’arrêter, se décident d’un coup : une seconde correction identique ne renvoie rien.
    let (wrong, has, may_have) = {
        let space = space_of(state);
        let mut memory = memory();
        let Some(found) = memory.request(&request.id) else {
            return Err(AppError::new("Cette demande est trop ancienne pour repartir."));
        };
        // L’agent qui l’avait reçue seule s’arrête : il ne l’a plus.
        let wrong = found.routed.take_if(|routed| routed.id != label);
        if let Some(wrong) = &wrong {
            found.received.retain(|known| *known != wrong.id);
        }
        let has = !own && found.received.contains(&label);
        let may_have = !own && !has && found.maybe.contains(&label);
        if !own && !has && !may_have {
            found.received.push(label.clone());
            found.routed = Some(Target { id: label.clone(), name: name.clone() });
        }
        let seq = found.seq;
        // « Une suite » ne dit pas de quel sujet : il ne bouge pas.
        if label == ALFRED {
            memory.hold(space, seq, None);
        } else if has {
            memory.hold(space, seq, Some(label.clone()));
        }
        (wrong, has, may_have)
    };
    // Le même « Arrêter » que la pastille.
    if let Some(wrong) = wrong {
        let (state, agent) = (state.clone(), wrong.id);
        crate::pill::background(async move {
            let target = format!("{}{agent}", crate::pill::tell::AGENT_TARGET);
            if let Err(error) = state.ask_ui(crate::pill::activities::STOP_REQUEST, json!({ "conversation": target }), Duration::from_secs(10)).await {
                log::info!("Aiguilleur : tâche de {agent} non arrêtée : {}", error.message);
            }
        });
    }
    if own {
        return Ok(json!({ "learned": true, "sent": false, "next": "Correction apprise. Fais la demande toi-même maintenant." }));
    }
    if has {
        return Ok(json!({ "learned": true, "sent": false, "next": format!("Correction apprise. {name} a déjà la demande : rien n’est renvoyé, ne la confie pas de nouveau.") }));
    }
    if may_have {
        return Ok(json!({ "learned": true, "sent": false, "next": format!("Correction apprise, rien n’est renvoyé : une mission est partie vers {name} sans dire pour quelle demande. S’il n’a pas celle-ci, confie-la-lui par `alfred send_to_agent`.") }));
    }
    crate::pill::send_corrected_later(state, request.id.clone(), request.text.clone(), Target { id: label, name: name.clone() });
    // Comme un travail confié : la phrase courte qui finit ce tour ne se montre ni ne se dit (AP-58), la flèche la dit.
    crate::pill::activities::entrusted(conversation);
    Ok(json!({
        "learned": true,
        "sent": true,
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

    /// Une réponse servie, probabilités et voisins donnés à la main. Ligne : 0,9.
    fn read(mails: (f64, usize), agenda: (f64, usize), follows: (f64, usize), alfred: (f64, usize)) -> Decided {
        let labels: Vec<String> = ["mails", "agenda", FOLLOWS, ALFRED].map(String::from).to_vec();
        let (probs, near): (Vec<f64>, Vec<usize>) = [mails, agenda, follows, alfred].into_iter().unzip();
        let best = crate::learned::vega::argmax(&probs);
        let auto = labels[best] != ALFRED && probs[best] > 0.9 && near[best] >= super::super::teach::NEAR;
        Decided {
            decision: ID.into(),
            choice: labels[best].clone(),
            probabilities: serde_json::Map::new(),
            confidence: probs[best],
            route: if auto || (labels[best] == ALFRED && probs[best] > 0.9) { "auto" } else { "review" },
            abstain: false,
            reason: String::new(),
            examples: 40,
            min_examples: 35,
            shadow: false,
            served: true,
            ms: 1,
            weighable: Some(crate::learned::Weighable { labels, probs, line: 0.9, near }),
        }
    }

    /// Des agents en qui l’aiguilleur a confiance : de vrais exemples pour chacun.
    fn trusted_agents() -> (Arc<AppState>, tempfile::TempDir) {
        let (state, dir) = crate::clients::testing::test_state();
        for (id, name) in [("mails", "Mails"), ("agenda", "Agenda")] {
            crate::agent_roster::save_by_user(&state, &json!({ "id": id, "name": name, "mission": name })).unwrap();
            for index in 0..TRUSTED_REAL {
                crate::learned::learn(&state, ID, &format!("{name} {index}"), id, Source::Alfred).unwrap();
            }
        }
        (state, dir)
    }

    /// Agenda a le sujet en main depuis `age` millisecondes.
    fn holding_agenda(state: &AppState, age: i64) -> Option<Target> {
        let seq = memory().seq + 1;
        memory().hold(space_of(state), seq, Some("agenda".into()));
        age_subject(state, age);
        subject(state)
    }

    fn goes(state: &Arc<AppState>, decided: Decided, held: Option<Target>) -> (Option<String>, Status, bool) {
        let chosen = settle(state, decided, None, held);
        (chosen.target.map(|target| target.id), chosen.status, chosen.weighted)
    }

    const AGENDA_WEAK: ((f64, usize), (f64, usize), (f64, usize), (f64, usize)) = ((0.05, 0), (0.50, 1), (0.05, 0), (0.40, 4));

    fn weak() -> Decided {
        let (mails, agenda, follows, alfred) = AGENDA_WEAK;
        read(mails, agenda, follows, alfred)
    }

    #[test]
    fn the_subject_weight_takes_its_agent_over_the_line() {
        let (state, _dir) = trusted_agents();
        let held = holding_agenda(&state, 0);
        let chosen = settle(&state, weak(), None, held);
        assert_eq!(chosen.target.map(|target| target.id), Some("agenda".into()));
        assert_eq!((chosen.status, chosen.weighted, chosen.looks), (Status::Solo, true, false));
        assert_eq!(chosen.decided.unwrap().confidence, 0.9308, "(0,5 × 12 + 0,05) / 6,5");
        assert_eq!(goes(&state, weak(), None), (None, Status::Doubt, false), "sans sujet en main : Alfred");
        let old = holding_agenda(&state, 11 * 60 * 1000);
        assert_eq!(goes(&state, weak(), old), (None, Status::Doubt, false), "onze minutes : Alfred");
    }

    #[test]
    fn the_subject_weight_lets_a_much_more_likely_agent_and_alfred_win() {
        let (state, _dir) = trusted_agents();
        let held = holding_agenda(&state, 0);
        let other = read((0.98, 3), (0.001, 0), (0.009, 0), (0.01, 0));
        assert_eq!(goes(&state, other, held.clone()), (Some("mails".into()), Status::Solo, true));
        let few = read((0.98, 2), (0.001, 0), (0.009, 0), (0.01, 0));
        assert_eq!(goes(&state, few, held.clone()), (None, Status::Doubt, true), "un autre agent garde ses trois voisins");
        let alfred = read((0.005, 0), (0.01, 1), (0.005, 0), (0.98, 5));
        assert_eq!(goes(&state, alfred, held.clone()), (None, Status::Doubt, true), "0,98 passe sous la ligne avec le poids");
        let surely = read((0.0, 0), (0.0001, 0), (0.0, 0), (0.9999, 5));
        assert_eq!(goes(&state, surely, held.clone()), (None, Status::Alfred, true), "sûr pour Alfred, comme avant");
        let alone = read((0.05, 0), (0.50, 0), (0.05, 0), (0.40, 4));
        assert_eq!(goes(&state, alone, held), (None, Status::Doubt, true), "aucun voisin : Alfred");
    }

    #[test]
    fn a_sure_follow_up_is_left_to_the_exchange_and_a_doubtful_one_feeds_the_subject() {
        let (state, _dir) = trusted_agents();
        let held = holding_agenda(&state, 0);
        let sure = read((0.01, 0), (0.02, 0), (0.95, 3), (0.02, 0));
        let chosen = settle(&state, sure, None, held.clone());
        assert_eq!((chosen.target.map(|target| target.id), chosen.weighted, chosen.looks), (Some("agenda".into()), false, true));
        let doubtful = read((0.0, 0), (0.20, 1), (0.60, 3), (0.20, 0));
        let chosen = settle(&state, doubtful, None, held);
        assert_eq!((chosen.target.map(|target| target.id), chosen.weighted, chosen.looks), (Some("agenda".into()), true, true));
    }

    #[test]
    fn without_a_served_answer_the_subject_changes_nothing() {
        let (state, _dir) = trusted_agents();
        let held = holding_agenda(&state, 0);
        let shadow = Decided { weighable: None, route: "review", shadow: true, ..weak() };
        assert_eq!(goes(&state, shadow, held), (None, Status::Training, false));
    }

    #[test]
    fn two_requests_at_the_same_agent_do_not_mix() {
        let (state, _dir) = crate::clients::testing::test_state();
        crate::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Lit mes mails." })).unwrap();
        crate::agent_roster::bind(&state, "c-mails", "mails").unwrap();
        routed_to(&state, "mails", "un");
        routed_to(&state, "mails", "deux");
        assert!(!routed_finished(&state, "mails", "un"));
        reroute(&state, "c-mails").unwrap();
        assert!(routed_finished(&state, "mails", "deux"), "la fin de la première n’efface pas la seconde");
        assert!(reroute(&state, "c-mails").is_err());
    }

    #[test]
    fn alfred_learns_one_agent_and_otherwise_himself() {
        let (state, _dir) = crate::clients::testing::test_state();
        let pending = |conversation: &str| {
            let memory = memory();
            let pending: Vec<(Vec<String>, bool)> = memory.with_alfred.get(conversation).into_iter().flatten().map(|sent| (sent.agents.clone(), sent.unsure)).collect();
            pending
        };
        sent_to_alfred("c-un", "demande-un", "Lis mes mails", crate::clock::now_millis(), false);
        assert!(entrusted(&state, "c-un", "mails", None, None));
        assert_eq!(pending("c-un"), [(vec!["mails".to_string()], false)], "la seule en cours");
        sent_to_alfred("c-un", "demande-deux", "Mon agenda", crate::clock::now_millis(), false);
        assert!(entrusted(&state, "c-un", "agenda", Some("demande-deux"), None));
        assert!(!entrusted(&state, "c-un", "veille", Some("inconnue"), None), "plusieurs en cours : à aucune");
        assert_eq!(pending("c-un"), [(vec!["mails".to_string()], true), (vec!["agenda".to_string()], true)]);
    }
}
