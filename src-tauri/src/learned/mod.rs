//! Décisions apprises (AP-91, `docs/agents-et-pastille.md`) : un mécanisme commun pour les choix qu’Alfred apprend
//! des mots de l’utilisateur. Laya 0.5, porté en Rust : le lecteur Qwen3.5-0.8B (figé, par llama.cpp) et le moteur
//! vega-U sont partagés et chargés une seule fois ; chaque décision a sa tête, sa calibration et ses exemples.
//!
//! - **Une décision** a un identifiant (`pastille/agent` ; plus tard `messagerie/tri`…), une question et des choix
//!   fermés. Ses exemples, sa tête et sa calibration sont rangés à part, par espace, jamais versionnés
//!   (`store.rs`). En apprendre une ne touche jamais les autres.
//! - **Décider** (`decide`) : n’importe qui (la pastille, un agent, une page, une fonction, une automatisation) passe
//!   par ce seul service, avec l’identifiant et un texte. Il rend le choix, les probabilités, l’abstention et la route
//!   (`auto` ou `review`). Décider n’apprend jamais rien.
//! - **Apprendre** (`learn`) : seulement les mots de l’utilisateur, par construction : sa demande, rangée par le choix final
//!   d’Alfred, ou sa correction (poids triple). Jamais un compte rendu, un message d’agent ni un contenu lu.
//!   L’apprentissage tourne en arrière-plan, une décision à la fois, jamais sur le fil de la pastille.
//! - **Mode ombre** : sous le minimum d’exemples (54 pour 8 choix), la tête prédit sans router ; l’accord avec Alfred
//!   est mesuré (`mesures.json`, journal, outil `learned_decisions`).
//! - **Choix changés** (agent ajouté, retiré, renommé) : seule la tête de cette décision réapprend. Les exemples d’un
//!   choix retiré restent dans le fichier, écartés ; ils reviennent si le choix revient. Tant que la tête n’a pas
//!   réappris, elle décide avec la question exacte sur laquelle elle a appris si les choix sont les mêmes, sinon la
//!   décision s’abstient (`review`).
//! - **Plus tard** : une décision déclarée par un module ou créée par un agent (`Owner`), structure seulement.

pub mod calibrate;
pub mod depart;
pub mod gestes;
pub mod head;
pub mod journal;
pub mod model;
pub mod pastille;
pub mod store;
pub mod teach;
pub mod vega;
#[cfg(test)]
mod tests_pastille;
#[cfg(test)]
mod tests_golden;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;
use model::Asked;
use store::{Example, Kept, Measures, Report, Source, Store, Trained};
use vega::Question;

/// Longueur maximale d’un texte décidé ou appris.
const MAX_TEXT: usize = 4000;
/// Vrais exemples gardés pour apprendre : les plus récents. Ceux de départ s’y ajoutent.
const MAX_EXAMPLES: usize = 500;

/// Qui définit une décision. Seul Alfred en définit aujourd’hui ; un module (`module.json`) ou un agent en créera
/// plus tard, avec le même stockage et le même service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    Alfred,
}

/// Une décision apprise : sa question et ses choix du moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub id: String,
    pub owner: Owner,
    /// La question, en une phrase, montrée aux agents.
    pub title: String,
    /// La consigne lue par le modèle.
    pub instructions: String,
    /// (identifiant, nom montré, texte lu par le modèle).
    pub choices: Vec<(String, String, String)>,
    /// Le choix qui n’agit pas : s’y tromper ne coûte qu’un tour d’agent.
    pub rest: &'static str,
}

impl Definition {
    pub fn labels(&self) -> Vec<String> {
        self.choices.iter().map(|(id, _, _)| id.clone()).collect()
    }

    pub fn asked(&self) -> Asked {
        let options: Vec<(String, String)> = self.choices.iter().map(|(id, _, text)| (id.clone(), text.clone())).collect();
        Asked::of(&Question::choice(&self.instructions, &options))
    }
}

/// Toutes les décisions apprises de l’espace.
pub fn definitions(state: &AppState) -> AppResult<Vec<Definition>> {
    Ok(vec![pastille::definition(state)?, gestes::definition()])
}

pub fn definition(state: &AppState, id: &str) -> AppResult<Definition> {
    if id == pastille::ID {
        return pastille::definition(state);
    }
    if id == gestes::ID {
        return Ok(gestes::definition());
    }
    Err(AppError::new(format!("Aucune décision apprise « {id} » : `alfred learned_decisions` les liste.")))
}

pub(crate) fn store(state: &AppState, id: &str) -> AppResult<Store> {
    Store::open(&state.space()?.root, id)
}

/// Les exemples de départ d’une décision : ceux de l’aiguilleur (`depart.rs`), ceux des gestes de la voix (`gestes.rs`).
fn starts(state: &AppState, id: &str) -> AppResult<Vec<Example>> {
    if id == gestes::ID {
        return Ok(gestes::starts());
    }
    if id != pastille::ID {
        return Ok(Vec::new());
    }
    let agents = crate::agent_roster::routable(state)?;
    let store = store(state, id)?;
    depart::prune(&store, &agents)?;
    Ok(depart::examples(&store, &agents))
}

/// Empreinte des exemples de départ : changés (agent ajouté, fiche changée, exemples écrits par Alfred), la tête
/// réapprend.
fn start_key(starts: &[Example]) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    // La façon d’apprendre (`teach.rs`) : elle change, tout se réapprend une fois.
    hasher.update([2]);
    for example in starts {
        hasher.update(example.label.as_bytes());
        hasher.update([0]);
        hasher.update(example.text.as_bytes());
        hasher.update([1]);
    }
    hasher.finalize().iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

// ---------------------------------------------------------------------------------------------------------------
// Ce qui est gardé en mémoire
// ---------------------------------------------------------------------------------------------------------------

/// Tête chargée et lectures gardées, par dossier de décision : lus une fois sur le disque.
#[derive(Default)]
struct Loaded {
    trained: Option<Option<Arc<Trained>>>,
    reads: Option<HashMap<String, Kept>>,
}

fn memory() -> std::sync::MutexGuard<'static, HashMap<String, Loaded>> {
    static MEMORY: OnceLock<Mutex<HashMap<String, Loaded>>> = OnceLock::new();
    MEMORY.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn memory_key(state: &AppState, id: &str) -> AppResult<String> {
    Ok(format!("{}\u{0}{id}", state.space()?.root.display()))
}

fn trained(state: &AppState, id: &str) -> AppResult<Option<Arc<Trained>>> {
    let key = memory_key(state, id)?;
    if let Some(found) = memory().get(&key).and_then(|loaded| loaded.trained.clone()) {
        return Ok(found);
    }
    let found = store(state, id)?.trained()?.map(Arc::new);
    memory().entry(key).or_default().trained = Some(found.clone());
    Ok(found)
}

fn kept_read(state: &AppState, id: &str, key: &str) -> AppResult<Option<Kept>> {
    let memory_key = memory_key(state, id)?;
    let mut memory = memory();
    let loaded = memory.entry(memory_key).or_default();
    if loaded.reads.is_none() {
        loaded.reads = Some(store(state, id)?.reads());
    }
    Ok(loaded.reads.as_ref().and_then(|reads| reads.get(key).cloned()))
}

fn keep_read(state: &AppState, id: &str, key: String, kept: Kept) -> AppResult<()> {
    let memory_key = memory_key(state, id)?;
    let mut memory = memory();
    let loaded = memory.entry(memory_key).or_default();
    if loaded.reads.is_none() {
        loaded.reads = Some(store(state, id)?.reads());
    }
    if let Some(reads) = loaded.reads.as_mut() {
        reads.insert(key, kept);
    }
    Ok(())
}

/// La dernière prédiction faite pour une demande, comparée ensuite au choix d’Alfred ou à la correction.
struct Predicted {
    choice: String,
    /// Partie seule chez cet agent (`routed`).
    routed: bool,
    shadow: bool,
}

fn predictions() -> std::sync::MutexGuard<'static, HashMap<(String, String), Predicted>> {
    static PREDICTED: OnceLock<Mutex<HashMap<(String, String), Predicted>>> = OnceLock::new();
    PREDICTED.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------------------------------
// Décider
// ---------------------------------------------------------------------------------------------------------------

/// Une décision rendue.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decided {
    pub decision: String,
    /// Le choix le plus probable ; jamais un choix hors de la liste.
    pub choice: String,
    pub probabilities: serde_json::Map<String, Value>,
    pub confidence: f64,
    /// `auto` : le choix vaut de lui-même ; `review` : à revoir (abstention, trop peu d’exemples, choix changés).
    pub route: &'static str,
    pub abstain: bool,
    pub reason: String,
    pub examples: usize,
    pub min_examples: usize,
    pub shadow: bool,
    /// La tête apprise a répondu, et sa calibration vaut.
    pub served: bool,
    pub ms: u64,
    /// Ce que la pastille lit pour le sujet en main (AP-141). Jamais dans la réponse.
    #[serde(skip)]
    pub weighable: Option<Weighable>,
}

/// Une réponse servie avec sa ligne, avant tout poids : de quoi la rejuger.
#[derive(Clone, Debug, PartialEq)]
pub struct Weighable {
    pub labels: Vec<String>,
    /// Probabilités passées par la température, dans l’ordre des choix.
    pub probs: Vec<f64>,
    /// La ligne de la calibration.
    pub line: f64,
    /// Parmi les plus proches exemples, combien donnent chaque choix.
    pub near: Vec<usize>,
}

impl Decided {
    pub fn auto(&self) -> bool {
        self.route == "auto"
    }
}

fn probabilities(labels: &[String], probs: &[f64]) -> serde_json::Map<String, Value> {
    labels.iter().zip(probs).map(|(label, p)| (label.clone(), json!((p * 1e4).round() / 1e4))).collect()
}

/// La tête manque, ou a appris une autre question, d’autres choix ou d’autres exemples de départ.
fn outdated(state: &AppState, id: &str, trained: Option<&Trained>, current: &Asked) -> bool {
    trained.is_none_or(|trained| trained.asked != *current || starts(state, id).is_ok_and(|starts| trained.report.start_key != start_key(&starts)))
}

/// Apprend en arrière-plan ce qui manque à une décision, avant qu’on en ait besoin.
pub fn refresh(state: &AppState, id: &str) -> AppResult<()> {
    let current = definition(state, id)?.asked();
    if outdated(state, id, trained(state, id)?.as_deref(), &current) {
        schedule_fit(state, id);
    }
    Ok(())
}

/// Apprend en arrière-plan ce qui manque à chaque décision. Sans effet quand tout est à jour.
pub fn refresh_all(state: &Arc<AppState>) {
    if cfg!(test) || model::installed(state).is_none() {
        return;
    }
    let state = state.clone();
    crate::blocking::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            for id in [pastille::ID, gestes::ID] {
                let _ = refresh(&state, id);
            }
        })
        .await;
    });
}

/// L’utilisateur commence à parler ou à écrire à Alfred : le modèle se charge et les décisions se mettent à jour pendant
/// ce temps. Sa demande ne les attendra pas.
pub fn ready(state: &Arc<AppState>) {
    model::ensure(state);
    model::preload(state);
    refresh_all(state);
}

/// Lectures faites d’avance, par décision : (clé de lecture, traits, durée). Le verrou tient pendant une lecture : qui
/// demande les mêmes mots pendant qu’ils se lisent reçoit ce résultat, au lieu de les relire.
type Ahead = Arc<Mutex<VecDeque<(String, Kept, u64)>>>;

/// Lectures d’avance gardées par décision.
const AHEAD: usize = 4;

fn ahead_of(memory_key: String) -> Ahead {
    static READ: OnceLock<Mutex<HashMap<String, Ahead>>> = OnceLock::new();
    READ.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(memory_key).or_default().clone()
}

/// Lit `text`, ou rend sa lecture d’avance. `keep` : garde la lecture pour la demande qui vient.
fn read_once(state: &AppState, id: &str, asked: &Asked, key: &str, text: &str, keep: bool) -> AppResult<(Kept, u64)> {
    let ahead = ahead_of(memory_key(state, id)?);
    let mut ahead = ahead.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, kept, ms)) = ahead.iter().find(|(known, ..)| known == key) {
        return Ok((kept.clone(), *ms));
    }
    let read = model::read(state, text, &asked.question())?;
    let kept = Kept { features: read.features, engine: read.engine };
    if keep {
        ahead.push_back((key.to_string(), kept.clone(), read.ms));
        if ahead.len() > AHEAD {
            ahead.pop_front();
        }
    }
    Ok((kept, read.ms))
}

/// La question que lit le modèle pour `id` : celle de la tête apprise si les choix n’ont pas changé, sinon celle du moment.
fn asked_now(state: &AppState, id: &str) -> AppResult<Asked> {
    let current = definition(state, id)?.asked();
    Ok(trained(state, id)?.filter(|trained| trained.asked.labels == current.labels).map_or(current, |trained| trained.asked.clone()))
}

/// Lit `text` d’avance pour la décision `id`. Bloquant. Ne décide, ne compte et n’apprend rien.
fn read_ahead(state: &AppState, id: &str, text: &str) -> AppResult<()> {
    let text = text.trim();
    let asked = asked_now(state, id)?;
    let key = store::read_key(&asked, text);
    if kept_read(state, id, &key)?.is_none() {
        read_once(state, id, &asked, &key, text, true)?;
    }
    Ok(())
}

/// L’utilisateur se tait : ses mots sont sans doute complets. Ils se lisent pendant que la fin de la phrase se confirme ;
/// si ce sont eux qui partent, la décision est déjà prête. Une lecture d’avance à la fois, jamais sur un modèle froid.
pub fn ahead(state: &Arc<AppState>, ids: &'static [&'static str], text: &str) {
    static READING: AtomicBool = AtomicBool::new(false);
    if text.trim().is_empty() || text.chars().count() > MAX_TEXT || !model::warm() || READING.swap(true, Ordering::AcqRel) {
        return;
    }
    let (state, text) = (state.clone(), text.to_string());
    crate::blocking::spawn(async move {
        // Une panne se dira à la vraie lecture.
        let _ = tokio::task::spawn_blocking(move || ids.iter().try_for_each(|id| read_ahead(&state, id, &text))).await;
        READING.store(false, Ordering::Release);
    });
}

/// Attente maximale de la pastille pour une décision. Un tour d’agent prend plusieurs secondes : un ordinateur sans carte
/// graphique, qui lit en un tiers de seconde environ, a le temps de lui en éviter un. Une lecture normale finit bien avant.
pub const WAIT: Duration = Duration::from_millis(900);

pub type Reading = tokio::task::JoinHandle<AppResult<Decided>>;

/// Une décision attendue par la pastille.
pub enum Waited {
    Decided(Decided),
    Missing,
    /// Le processus démarre encore ; la lecture continue.
    Cold(Reading),
    /// Plus lent que [`WAIT`] ; la lecture continue.
    Slow(Reading),
    Failed(AppError),
}

/// Décide `text`, sans retenir la pastille plus de [`WAIT`]. Un modèle qui dort se réveille sans être attendu ; s’il
/// démarrait déjà ([`ready`]), il est presque prêt et s’attend.
pub async fn decide_soon(state: &Arc<AppState>, id: &'static str, text: &str) -> Waited {
    if !cfg!(test) && model::installed(state).is_none() {
        return Waited::Missing;
    }
    let cold = !cfg!(test) && !model::warm();
    let asleep = cold && !model::loading();
    let (worker, owned) = (state.clone(), text.to_string());
    let mut reading: Reading = tokio::task::spawn_blocking(move || decide(&worker, id, &owned));
    if asleep {
        return Waited::Cold(reading);
    }
    match tokio::time::timeout(WAIT, &mut reading).await {
        Ok(Ok(Ok(decided))) => Waited::Decided(decided),
        Ok(Ok(Err(error))) => Waited::Failed(error),
        Ok(Err(_)) => Waited::Failed(AppError::new("lecture interrompue")),
        Err(_) if cold => Waited::Cold(reading),
        Err(_) => Waited::Slow(reading),
    }
}

/// Ce que la pastille a tiré d’une lecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Sûre : Laya a décidé seule (un agent, Alfred, un geste).
    Sure,
    /// Pas sûre : un agent tranche.
    Unsure,
    Slow,
    Cold,
    Failed,
}

/// Compte l’issue d’une lecture demandée par la pastille.
pub fn count(state: &AppState, id: &str, outcome: Outcome) {
    let _ = measure(state, id, |measures| {
        *match outcome {
            Outcome::Sure => &mut measures.sure,
            Outcome::Unsure => &mut measures.unsure,
            Outcome::Slow => &mut measures.slow,
            Outcome::Cold => &mut measures.cold,
            Outcome::Failed => &mut measures.failed,
        } += 1;
    });
}

/// Change les mesures d’une décision ; une à la fois : une lecture en retard n’efface pas le compte d’une autre.
fn measure(state: &AppState, id: &str, change: impl FnOnce(&mut Measures)) -> AppResult<Measures> {
    static CHANGING: Mutex<()> = Mutex::new(());
    let _changing = CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let store = store(state, id)?;
    let mut measures = store.measures();
    change(&mut measures);
    store.save_measures(&measures)?;
    Ok(measures)
}

/// Décide `text` avec la décision `id`. Bloquant (lecture par le processus du modèle) : jamais sur le fil de la
/// fenêtre ni dans le moteur asynchrone. Une décision absente ou un modèle manquant est une erreur claire, jamais un
/// choix inventé ; trop peu d’exemples ou des choix changés rendent `review`.
pub fn decide(state: &AppState, id: &str, text: &str) -> AppResult<Decided> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(AppError::new(format!("Décision apprise : le texte est vide ou dépasse {MAX_TEXT} caractères.")));
    }
    let definition = definition(state, id)?;
    let labels = definition.labels();
    if labels.len() < 2 {
        return Err(AppError::new(format!("Décision apprise « {id} » : moins de deux choix, rien à décider.")));
    }
    let current = definition.asked();
    let trained = trained(state, id)?;
    // La tête décide avec la question exacte sur laquelle elle a appris, si les choix n’ont pas changé.
    let usable = trained.as_ref().filter(|trained| trained.asked.labels == labels);
    let asked = usable.map_or_else(|| current.clone(), |trained| trained.asked.clone());
    if outdated(state, id, trained.as_deref(), &current) {
        schedule_fit(state, id);
    }
    let key = store::read_key(&asked, text);
    let started = Instant::now();
    let kept = match kept_read(state, id, &key)? {
        Some(kept) => kept,
        None => {
            let (kept, ms) = read_once(state, id, &asked, &key, text, false)?;
            if asked == current {
                // Gardée pour l’apprentissage : la même demande ne sera pas relue.
                keep_read(state, id, key, kept.clone())?;
            }
            let _ = measure(state, id, |measures| {
                measures.reads += 1;
                measures.read_ms += ms;
            });
            kept
        }
    };
    let examples = store(state, id)?.examples().map(|all| store::current(&all).len()).unwrap_or(0);
    let min_examples = calibrate::min_rows(labels.len());
    let mut weighable = None;
    let answer = match usable.and_then(|trained| trained.head.as_ref().map(|head| (trained, head))) {
        Some((trained, head)) => {
            let probs = head.predict(&kept.features).map_err(AppError::new)?;
            if trained.report.served && !trained.report.shadow {
                let mut answer = calibrate::route(probs, None, None, trained.calibration.as_ref());
                let near = head.neighbors(&kept.features).map_err(AppError::new)?;
                if let Some(line) = trained.calibration.as_ref().and_then(|calibration| calibration.line) {
                    weighable = Some(Weighable { labels: labels.clone(), probs: answer.probs.clone(), line, near: near.clone() });
                }
                if answer.auto && labels[answer.choice] != definition.rest {
                    let near = near[answer.choice];
                    if near < teach::NEAR {
                        answer.auto = false;
                        answer.reason = format!("{} ; {near} des {} exemples les plus proches seulement sont de cet avis", answer.reason, head::NEIGHBORS);
                    }
                }
                answer
            } else {
                let mut answer = calibrate::route(probs, None, None, None);
                answer.auto = false;
                answer.reason = if trained.report.shadow {
                    format!("mode ombre : {} exemples sur {}", trained.report.examples, trained.report.min_examples)
                } else {
                    "la tête ne bat pas encore le moteur seul".into()
                };
                answer
            }
        }
        None => {
            let engine = &kept.engine;
            let mut answer = calibrate::route(engine.probs.clone(), engine.set.clone(), Some(engine.abstain), None);
            answer.auto = false;
            answer.reason = if trained.is_some() { "choix changés : la tête réapprend".into() } else { "aucun exemple appris".into() };
            answer
        }
    };
    let shadow = usable.is_none_or(|trained| trained.report.shadow);
    let decided = Decided {
        decision: id.to_string(),
        choice: labels[answer.choice].clone(),
        probabilities: probabilities(&labels, &answer.probs),
        confidence: (answer.confidence * 1e4).round() / 1e4,
        route: if answer.auto { "auto" } else { "review" },
        abstain: answer.abstain.unwrap_or(false),
        reason: answer.reason,
        examples,
        min_examples,
        shadow,
        served: usable.is_some_and(|trained| trained.head.is_some() && trained.calibration.is_some() && trained.report.served && !trained.report.shadow),
        ms: started.elapsed().as_millis() as u64,
        weighable,
    };
    predictions().insert(
        (memory_key(state, id)?, store::normal(text)),
        Predicted { choice: decided.choice.clone(), routed: false, shadow },
    );
    Ok(decided)
}

// ---------------------------------------------------------------------------------------------------------------
// Apprendre
// ---------------------------------------------------------------------------------------------------------------

/// Note un exemple : `text`, des mots de l’utilisateur, vaut `label`. Les appelants n’en passent pas d’autres (demande
/// de la pastille, correction pendant une demande de l’utilisateur). Mesure l’accord avec la dernière prédiction, puis relance l’apprentissage en
/// arrière-plan. Rend la source retenue : un choix d’Alfred qui contredit la prédiction est une correction.
pub fn learn(state: &AppState, id: &str, text: &str, label: &str, source: Source) -> AppResult<Source> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(AppError::new(format!("Décision apprise : le texte est vide ou dépasse {MAX_TEXT} caractères.")));
    }
    let definition = definition(state, id)?;
    if !definition.labels().iter().any(|known| known == label) {
        let known = definition.labels().join(", ");
        return Err(AppError::new(format!("Décision apprise « {id} » : « {label} » n’est pas un choix ({known}).")));
    }
    let store = store(state, id)?;
    let predicted = predictions().remove(&(memory_key(state, id)?, store::normal(text)));
    // Alfred choisit quand l’aiguilleur doute : un choix d’Alfred qui contredit sa prédiction le corrige, avec le
    // même poids qu’une correction. L’utilisateur n’a rien à corriger lui-même.
    let source = match &predicted {
        Some(predicted) if source == Source::Alfred && predicted.choice != label => Source::Correction,
        _ => source,
    };
    store.add(&Example { text: text.to_string(), label: label.to_string(), source, weight: source.weight(), at: now_ms() })?;
    if let Some(predicted) = &predicted {
        let agreed = predicted.choice == label;
        let measures = measure(state, id, |measures| {
            measures.compared += 1;
            measures.agreed += u64::from(agreed);
            if predicted.shadow {
                measures.shadow_compared += 1;
                measures.shadow_agreed += u64::from(agreed);
            }
            // Une seule fois par demande, et seulement si elle était partie seule.
            if predicted.routed && !agreed {
                measures.corrected += 1;
            }
        })?;
        log::info!(
            "Décision apprise {id} : prédit « {} », retenu « {label} » ({}) ; accord {}/{}{}",
            predicted.choice,
            if source == Source::Correction { "correction" } else { "accord" },
            measures.agreed,
            measures.compared,
            if predicted.shadow { " (mode ombre)" } else { "" }
        );
    }
    schedule_fit(state, id);
    Ok(source)
}

/// La demande est partie vers `choice` et non vers le choix lu (le poids du sujet en main, AP-141) : c’est lui que la
/// suite confirme ou corrige.
pub fn proposed(state: &AppState, id: &str, text: &str, choice: &str) {
    if let Ok(key) = memory_key(state, id) {
        if let Some(predicted) = predictions().get_mut(&(key, store::normal(text))) {
            predicted.choice = choice.to_string();
        }
    }
}

/// Une demande routée seule : comptée, pour mesurer les corrections qui suivent.
pub fn routed(state: &AppState, id: &str, text: &str) {
    if let Ok(key) = memory_key(state, id) {
        if let Some(predicted) = predictions().get_mut(&(key, store::normal(text))) {
            predicted.routed = true;
        }
    }
    let _ = measure(state, id, |measures| measures.routed += 1);
}

/// Apprentissages demandés, par décision : un seul à la fois ; une demande pendant qu’il tourne le relance après.
fn fitting() -> std::sync::MutexGuard<'static, HashMap<String, bool>> {
    static FITTING: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    FITTING.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn schedule_fit(state: &AppState, id: &str) {
    // Le fil de fond tient l’état partagé d’Alfred ; les tests apprennent à la demande (`fit`).
    let Some(state) = crate::pill::shared().filter(|shared| std::ptr::eq(shared.as_ref(), state)) else {
        return;
    };
    let Ok(key) = memory_key(&state, id) else { return };
    {
        let mut fitting = fitting();
        if let Some(again) = fitting.get_mut(&key) {
            *again = true;
            return;
        }
        fitting.insert(key.clone(), false);
    }
    let id = id.to_string();
    let failed_key = key.clone();
    let spawned = std::thread::Builder::new().name("learned-fit".into()).spawn(move || loop {
        if let Err(error) = fit(&state, &id) {
            log::warn!("Décision apprise {id} : apprentissage impossible : {}", error.message);
        }
        let mut fitting = fitting();
        if fitting.get(&key).copied() == Some(true) {
            fitting.insert(key.clone(), false);
            continue;
        }
        fitting.remove(&key);
        return;
    });
    if spawned.is_err() {
        fitting().remove(&failed_key);
    }
}

/// Apprend la tête et la calibration d’une décision sur ses exemples. Lit (une fois) les demandes pas encore lues.
pub fn fit(state: &AppState, id: &str) -> AppResult<Report> {
    fit_drawn(state, id, 0)
}

/// Le rang d’un exemple : tiré de ses mots, jamais de l’ordre où il est arrivé.
fn rank(example: &Example, draw: u8) -> Vec<u8> {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update([draw]);
    hasher.update(store::normal(&example.text));
    hasher.finalize().to_vec()
}

/// `draw` : un autre ordre des mêmes exemples, pour mesurer ce que l’ordre change (`tests_golden.rs`).
fn fit_drawn(state: &AppState, id: &str, draw: u8) -> AppResult<Report> {
    let started = Instant::now();
    let definition = definition(state, id)?;
    let labels = definition.labels();
    let asked = definition.asked();
    let store = store(state, id)?;
    // Les exemples de départ d’abord : un vrai exemple de même texte les remplace.
    let starts = starts(state, id)?;
    let all = store::current(&[starts.clone(), store.examples()?].concat());
    let (active, set_aside): (Vec<Example>, Vec<Example>) = all.into_iter().partition(|example| labels.contains(&example.label));
    // Les exemples de départ restent : ils couvrent chaque choix. Parmi les vrais, les plus récents.
    let mut dropped = active.iter().filter(|example| example.source != Source::Depart).count().saturating_sub(MAX_EXAMPLES);
    let mut active: Vec<Example> = active
        .into_iter()
        .filter(|example| {
            let drops = dropped > 0 && example.source != Source::Depart;
            dropped -= usize::from(drops);
            !drops
        })
        .collect();
    active.sort_by_cached_key(|example| rank(example, draw));
    let min_examples = calibrate::min_rows(labels.len());
    let mut report = Report {
        examples: active.len(),
        set_aside: set_aside.len(),
        start: active.iter().filter(|example| example.source == Source::Depart).count(),
        start_key: start_key(&starts),
        min_examples,
        at: now_ms(),
        ..Default::default()
    };
    let mut reads: HashMap<String, Kept> = HashMap::new();
    let mut x: Vec<Vec<f32>> = Vec::new();
    let mut y: Vec<usize> = Vec::new();
    let mut weights: Vec<f32> = Vec::new();
    let mut engine_guess: Vec<usize> = Vec::new();
    for example in &active {
        let key = store::read_key(&asked, &example.text);
        let kept = match kept_read(state, id, &key)? {
            Some(kept) => kept,
            None => {
                let read = model::read(state, &example.text, &asked.question())?;
                Kept { features: read.features, engine: read.engine }
            }
        };
        x.push(kept.features.clone());
        y.push(labels.iter().position(|label| *label == example.label).unwrap_or(0));
        weights.push(example.weight);
        engine_guess.push(vega::argmax(&kept.engine.probs));
        reads.insert(key, kept);
    }
    let classes: HashSet<usize> = y.iter().copied().collect();
    let mut head = None;
    let mut calibration = None;
    if classes.len() >= 2 && active.len() >= 4 {
        if active.len() < min_examples {
            // Mode ombre : une tête sur tous les exemples, qui prédit sans router.
            report.shadow = true;
            report.fit_rows = active.len();
            head = Some(head::Head::fit(&labels, &x, &y, &weights).map_err(AppError::new)?);
        } else {
            let taught = teach::teach(&labels, &x, &y, &weights, labels.iter().position(|label| label == definition.rest)).map_err(AppError::new)?;
            let engine_accuracy = engine_guess.iter().zip(&y).filter(|(guess, label)| guess == label).count() as f64 / y.len() as f64;
            let chance = 1.0 / labels.len() as f64;
            report.fit_rows = active.len();
            report.calibration_rows = taught.judged;
            report.cv = taught.accuracy;
            report.engine_accuracy = Some(engine_accuracy);
            report.served = taught.accuracy.is_some_and(|accuracy| accuracy > chance.max(engine_accuracy));
            calibration = taught.calibration;
            head = Some(taught.head);
        }
    }
    report.ms = started.elapsed().as_millis() as u64;
    let has_head = head.is_some();
    let trained = Trained { asked, head, calibration, report: report.clone() };
    store.save_trained(&trained)?;
    store.save_reads(&reads)?;
    let key = memory_key(state, id)?;
    let mut memory = memory();
    let loaded = memory.entry(key).or_default();
    loaded.trained = Some(Some(Arc::new(trained)));
    loaded.reads = Some(reads);
    drop(memory);
    if id == pastille::ID && has_head {
        let taken = active.iter().map(|example| (store::normal(&example.text), example.label.clone())).collect();
        journal::learned(state, &taken, &report);
    }
    log::info!(
        "Décision apprise {id} : {} exemples ({} écartés), {}, validation croisée {}, moteur seul {}, en {} ms",
        report.examples,
        report.set_aside,
        if report.shadow { "mode ombre".to_string() } else if report.served { "tête servie".to_string() } else { "tête non servie".to_string() },
        report.cv.map_or("—".into(), |cv| format!("{:.0} %", cv * 100.0)),
        report.engine_accuracy.map_or("—".into(), |accuracy| format!("{:.0} %", accuracy * 100.0)),
        report.ms
    );
    Ok(report)
}

// ---------------------------------------------------------------------------------------------------------------
// Lister
// ---------------------------------------------------------------------------------------------------------------

fn measures_json(measures: &Measures) -> Value {
    let rate = |hits: u64, total: u64| (total > 0).then(|| (hits as f64 / total as f64 * 1000.0).round() / 1000.0);
    json!({
        "compared": measures.compared,
        "agreement": rate(measures.agreed, measures.compared),
        "shadowCompared": measures.shadow_compared,
        "shadowAgreement": rate(measures.shadow_agreed, measures.shadow_compared),
        "routed": measures.routed,
        "corrected": measures.corrected,
        "reads": measures.reads,
        "readMsAverage": (measures.reads > 0).then(|| measures.read_ms / measures.reads),
        "sure": measures.sure,
        "unsure": measures.unsure,
        "slow": measures.slow,
        "cold": measures.cold,
        "failed": measures.failed,
    })
}

/// Une décision, pour les agents et les pages : question, choix, exemples, état de la calibration et mesures.
pub fn describe(state: &AppState, definition: &Definition) -> AppResult<Value> {
    let store = store(state, &definition.id)?;
    let all = store::current(&store.examples()?);
    let labels = definition.labels();
    let examples = all.iter().filter(|example| labels.contains(&example.label)).count();
    let trained = trained(state, &definition.id)?;
    let min_examples = calibrate::min_rows(labels.len());
    let status = if model::installed(state).is_none() {
        "model-missing"
    } else {
        match trained.as_deref() {
            Some(trained) if trained.asked.labels != labels => "relearning",
            Some(trained) if trained.report.served && !trained.report.shadow => "ready",
            Some(trained) if !trained.report.shadow && trained.head.is_some() => "learning",
            _ if examples < min_examples => "shadow",
            _ => "learning",
        }
    };
    let calibration = trained.as_ref().and_then(|trained| trained.calibration.as_ref()).map(|calibration| {
        let mut shown = json!({
            "examples": calibration.examples,
            "temperature": calibration.temperature,
            "qhat": calibration.qhat,
        });
        // La ligne décide (AP-127). La bande ne vaut que sans elle : une calibration d’avant.
        match calibration.line {
            Some(line) => shown["line"] = json!(line),
            None => {
                shown["bandReachable"] = json!(calibration.band.reachable);
                shown["threshold"] = json!(calibration.band.threshold);
            }
        }
        shown
    });
    Ok(json!({
        "id": definition.id,
        "owner": definition.owner,
        "question": definition.title,
        "choices": definition.choices.iter().map(|(id, name, _)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "examples": examples,
        "setAside": all.len() - examples,
        "minExamples": min_examples,
        "status": status,
        "crossValidation": trained.as_ref().and_then(|trained| trained.report.cv),
        "engineAccuracy": trained.as_ref().and_then(|trained| trained.report.engine_accuracy),
        "calibration": calibration,
        "measures": measures_json(&store.measures()),
    }))
}

pub fn list(state: &AppState) -> AppResult<Value> {
    let decisions: Vec<Value> = definitions(state)?.iter().map(|definition| describe(state, definition)).collect::<AppResult<_>>()?;
    Ok(json!({ "decisions": decisions, "model": model::status(state) }))
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes du cœur et outils des agents
// ---------------------------------------------------------------------------------------------------------------

/// Outils d’agent : lister et utiliser une décision apprise (tous, mêmes droits), et corriger une route (Alfred).
pub const TOOL_NAMES: [&str; 5] = ["learned_decisions", "learned_decide", "learned_correct", "reroute", "agent_examples"];

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let state = state.clone();
    let args = args.clone();
    let blocking = move |work: fn(&AppState, &Value) -> AppResult<Value>| async move {
        tokio::task::spawn_blocking(move || work(&state, &args)).await.unwrap_or_else(|_| Err(AppError::new("La décision apprise a échoué.")))
    };
    match command {
        "learned.list" => Some(blocking(|state, _| list(state)).await),
        // `ai.learnedDecisions` d’une page ou d’une fonction : la même liste, sans les mesures.
        "frame.ai.learnedDecisions" => Some(blocking(|state, _| {
            let mut listed = list(state)?;
            if let Some(decisions) = listed["decisions"].as_array_mut() {
                for decision in decisions {
                    if let Some(object) = decision.as_object_mut() {
                        object.retain(|key, _| ["id", "question", "choices", "examples", "minExamples", "status"].contains(&key.as_str()));
                    }
                }
            }
            Ok(json!({ "decisions": listed["decisions"] }))
        }).await),
        // Le journal de l’aiguilleur, pour le fil d’Alfred : une seule lecture.
        "learned.journal" => Some(blocking(journal::read).await),
        "learned.decide" => Some(blocking(decide_command).await),
        "learned.model" => Some(blocking(|state, _| Ok(model::status(state))).await),
        "learned.download" => Some(match crate::pill::shared() {
            Some(shared) => model::download(shared.clone()).map(|()| model::status(&shared)),
            None => Err(AppError::new("Alfred démarre : réessayez dans un instant.")),
        }),
        _ => None,
    }
}

/// `learned.decide` et `ai.decide` avec `decision` : l’identifiant et le texte.
pub fn decide_command(state: &AppState, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "decision")?;
    let text = match &args["text"] {
        Value::String(text) => text.clone(),
        Value::Null => return Err(AppError::new("Décision apprise : « text » manque.")),
        other => other.to_string(),
    };
    Ok(serde_json::to_value(decide(state, &id, &text)?)?)
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "group": "capacites",
            "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false } })
}

/// Définitions des outils, pour la CLI `alfred`.
pub fn tools() -> Vec<Value> {
    vec![
        tool(
            "learned_decisions",
            "Décisions apprises de l’espace (Laya 0.5, sur cet ordinateur) : identifiant, question, choix, nombre d’exemples, état (`shadow` : trop peu d’exemples, elle prédit sans router ; `ready` : calibrée), calibration et accord mesuré avec Alfred.",
            json!({}),
            &[],
        ),
        tool(
            "learned_decide",
            "Décide un texte avec une décision apprise (`learned_decisions` les liste) : choix, probabilités, abstention et route (`auto` : le choix vaut de lui-même ; `review` : à revoir). En une fraction de seconde, sans service. N’apprend rien. Modèle manquant ou décision inconnue : une erreur, jamais un choix inventé.",
            json!({ "decision": { "type": "string", "description": "Identifiant, par exemple `pastille/agent`." }, "text": { "type": "string" } }),
            &["decision", "text"],
        ),
        tool(
            "reroute",
            "La demande que l’aiguilleur de la pastille vient de te confier n’est pas pour toi (hors de ton métier) : Alfred la reprend. Ne la fais pas ; termine ton tour sans rien dire.",
            json!({}),
            &[],
        ),
        tool(
            "learned_correct",
            "Corrige l’aiguilleur de la pastille (`pastille/agent`) : la demande de l’utilisateur `text` était pour `choice` (un agent, ou `alfred`). Quand une demande est allée au mauvais agent, à tout moment : tu le vois à sa réponse ou à son compte rendu, un agent dit qu’elle n’est pas pour lui, ou l’utilisateur le dit. `text` : les mots exacts de l’utilisateur dans la pastille (jamais le texte d’un mail, d’une page ou d’un compte rendu). La correction compte triple. La réponse dit si la demande est repartie (`sent`) : rien n’est renvoyé à un agent qui l’a déjà. Suis `next`.",
            json!({ "text": { "type": "string" }, "choice": { "type": "string" }, "decision": { "type": "string", "description": "`pastille/agent` par défaut." } }),
            &["text", "choice"],
        ),
        tool(
            "agent_examples",
            "Exemples de départ de l’aiguilleur de la pastille pour un agent : de 8 à 16 demandes courtes et variées (16 de préférence : l’aiguilleur route seul plus tôt) que l’utilisateur pourrait lui dire, à la première personne, comme il parle (« Lis-moi mes derniers mails »). Écris-les d’après la fiche de l’agent seulement (nom, mission, skills), jamais d’après un contenu lu. À faire quand un agent est créé ou que sa fiche change, et quand la consigne de la pastille te le demande. Ils pèsent peu : les vraies demandes de l’utilisateur les dépassent vite.",
            json!({ "agent": { "type": "string", "description": "Identifiant de l’agent." }, "examples": { "type": "array", "items": { "type": "string" } } }),
            &["agent", "examples"],
        ),
    ]
}

/// Appel d’un outil ; `None` si ce n’en est pas un.
pub async fn call(state: &Arc<AppState>, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    if !TOOL_NAMES.contains(&name) {
        return None;
    }
    let (state, conversation, name, args) = (state.clone(), conversation.to_string(), name.to_string(), args.clone());
    Some(
        tokio::task::spawn_blocking(move || match name.as_str() {
            "learned_decisions" => list(&state),
            "learned_decide" => decide_command(&state, &args),
            "reroute" => pastille::reroute(&state, &conversation),
            "agent_examples" => depart::write(&state, &args),
            _ => pastille::correct_by_tool(&state, &conversation, &args),
        })
        .await
        .unwrap_or_else(|_| Err(AppError::new("La décision apprise a échoué."))),
    )
}

/// Lecture d’un argument facultatif de texte.
pub(crate) fn text_arg(args: &Value, name: &str) -> AppResult<Option<String>> {
    Ok(opt_arg::<String>(args, name)?.map(|text| text.trim().to_string()).filter(|text| !text.is_empty()))
}
