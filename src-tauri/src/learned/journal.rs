//! Journal de l’aiguilleur (AP-91) : une ligne par demande de la pastille, avec ce que l’aiguilleur a proposé, ce
//! qu’Alfred a choisi et la correction s’il y en a une. Le fil d’Alfred le montre sous chaque demande (`learned.journal`).
//!
//! - **Rangement** : `journal.json`, à côté de `mesures.json` (`.alfred/decisions/…`), local, jamais versionné, jamais
//!   envoyé. Les [`KEPT`] dernières demandes ; les comptes ne baissent pas quand une vieille ligne part.
//! - **« Même choix qu’Alfred »** : les demandes où l’aiguilleur a proposé, puis où Alfred a choisi ou corrigé, sur les
//!   [`VERIFIED`] dernières. Une demande confiée seule et jamais corrigée n’y entre pas : personne ne l’a vérifiée. Elle
//!   est comptée à part. Chaque ligne garde les comptes du moment de sa décision.
//! - **Geste** : un geste fait par Laya a sa ligne aussi (AP-120). Personne n’est choisi : il n’entre dans aucun compte.
//! - **Exemple** : « gardé » dès qu’il est rangé, « appris » quand un apprentissage l’a pris.
//! - Une panne du journal ne retient jamais une demande : elle se note, la demande continue. Un fichier illisible n’est
//!   ni pris pour un journal vide, ni écrasé.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::store::{normal, Report, Store};
use super::{model, pastille};
use crate::error::{opt_arg, AppResult};
use crate::state::AppState;

/// Ce que le fil d’Alfred écoute pour relire le journal.
pub const EVENT: &str = "learned:journal";
/// Demandes gardées au plus.
const KEPT: usize = 500;
/// Demandes vérifiées gardées pour le taux.
const VERIFIED: usize = 50;
/// Longueur gardée d’une demande.
const MAX_TEXT: usize = 4000;

/// Ce que l’aiguilleur a fait d’une demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Sûr de lui : confiée seule à un agent.
    Solo,
    /// Sûr que la demande est pour Alfred.
    Alfred,
    /// Hésitant : Alfred choisit.
    Doubt,
    /// Pas encore assez d’exemples pour confier seul.
    Training,
    /// Modèle absent, ou en téléchargement.
    Missing,
    Downloading,
    /// Le processus du modèle démarrait.
    Cold,
    /// Plus lent que le délai de la pastille.
    Slow,
    Failed,
    /// Un geste compris et fait par Laya, sans tour d’agent (AP-120). Il ne compte dans aucun taux.
    Gesture,
}

/// Le geste fait (`gestes.rs`), et l’agent qui demandait ; `None` : Alfred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureDone {
    pub id: String,
    pub agent: Option<Named>,
}

/// Un agent et son nom du moment : il peut disparaître ensuite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Learned {
    Kept,
    Learned,
}

/// Qui a corrigé une demande confiée seule, et vers qui.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub by: Named,
    pub to: Vec<Named>,
    pub at: i64,
}

/// « 14 fois sur 17 ».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub same: usize,
    pub of: usize,
}

/// « 6 demandes, dont 1 corrigée ».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Solo {
    pub count: u64,
    pub corrected: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub at: i64,
    pub text: String,
    pub status: Status,
    /// Ce que l’aiguilleur a proposé, même arrivé après le délai.
    pub proposed: Option<Named>,
    pub confidence: Option<f64>,
    pub error: Option<String>,
    /// Exemples appris et minimum pour confier seul, pendant l’entraînement.
    pub examples: Option<usize>,
    pub min_examples: Option<usize>,
    /// Le choix final, comme l’aiguilleur l’apprend (un agent, ou `alfred`) ; `None` tant qu’Alfred n’a pas fini.
    pub choice: Option<String>,
    /// Les agents choisis par Alfred ; vide s’il a traité la demande lui-même.
    #[serde(default)]
    pub chosen: Vec<Named>,
    pub example: Option<Learned>,
    pub weight: Option<f32>,
    /// L’aiguilleur avait-il proposé ce choix ? `None` : rien à comparer.
    pub same: Option<bool>,
    #[serde(default)]
    pub gesture: Option<GestureDone>,
    /// La suite de l’échange avec celui qui la reçoit (AP-127).
    #[serde(default)]
    pub follows: bool,
    /// Le poids du sujet en main a joué (AP-141) : `confidence` est la confiance après lui.
    #[serde(default)]
    pub subject_weight: bool,
    /// L’agent a dit que la demande n’était pas pour lui (`reroute`) ; pour un geste, l’utilisateur l’a repris.
    #[serde(default)]
    pub refused: bool,
    pub correction: Option<Correction>,
    /// Son choix vient de `learned_correct` : la fin du tour d’Alfred ne le remplace pas.
    #[serde(default)]
    pub by_tool: bool,
    /// Le message de la demande dans le fil d’Alfred, quand Alfred l’a reçue.
    pub turn: Option<String>,
    /// La trace « Alfred → Mails » d’une demande confiée seule (`agent_traces`).
    pub trace: Option<String>,
    #[serde(default)]
    pub rate: Rate,
    #[serde(default)]
    pub solo: Solo,
}

impl Entry {
    pub fn new(id: &str, at: i64, text: &str, status: Status) -> Self {
        Self {
            id: id.into(),
            at,
            text: text.chars().take(MAX_TEXT).collect(),
            status,
            proposed: None,
            confidence: None,
            error: None,
            examples: None,
            min_examples: None,
            choice: None,
            chosen: Vec::new(),
            example: None,
            weight: None,
            same: None,
            gesture: None,
            follows: false,
            subject_weight: false,
            refused: false,
            correction: None,
            by_tool: false,
            turn: None,
            trace: None,
            rate: Rate::default(),
            solo: Solo::default(),
        }
    }
}

/// Le choix d’Alfred sur une demande.
pub struct Choice {
    pub label: String,
    pub chosen: Vec<Named>,
    /// Ce choix est-il un de ceux de l’aiguilleur ? Sinon (Builder), il n’aurait pas pu le proposer.
    pub known: bool,
    /// Poids de l’exemple rangé ; `None` : pas d’exemple.
    pub weight: Option<f32>,
    /// `learned_correct`.
    pub by_tool: bool,
    /// L’agent a rendu la demande avant.
    pub rerouted: bool,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Verified {
    id: String,
    same: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Journal {
    entries: Vec<Entry>,
    /// Les dernières demandes vérifiées, gardées à part : leur ligne a pu partir.
    verified: Vec<Verified>,
    solo: Solo,
}

impl Journal {
    fn rate(&self) -> Rate {
        Rate { same: self.verified.iter().filter(|verified| verified.same).count(), of: self.verified.len() }
    }

    fn add(&mut self, mut entry: Entry) {
        if entry.status == Status::Solo {
            self.solo.count += 1;
        }
        entry.rate = self.rate();
        entry.solo = self.solo;
        self.entries.push(entry);
        let extra = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..extra);
    }

    fn update(&mut self, id: &str, change: impl FnOnce(&mut Entry)) -> bool {
        let Some(entry) = self.entries.iter_mut().rev().find(|entry| entry.id == id) else { return false };
        let before = entry.clone();
        change(entry);
        *entry != before
    }

    /// Compare la proposition au choix d’Alfred, puis note les comptes du moment.
    fn verify(&mut self, id: &str) {
        let Some(entry) = self.entries.iter_mut().rev().find(|entry| entry.id == id) else { return };
        let (Some(proposed), Some(choice)) = (&entry.proposed, &entry.choice) else { return };
        let same = proposed.id == *choice;
        entry.same = Some(same);
        match self.verified.iter_mut().find(|verified| verified.id == id) {
            Some(known) => known.same = same,
            None => self.verified.push(Verified { id: id.to_string(), same }),
        }
        let extra = self.verified.len().saturating_sub(VERIFIED);
        self.verified.drain(..extra);
        let (rate, solo) = (self.rate(), self.solo);
        self.update(id, |entry| {
            entry.rate = rate;
            entry.solo = solo;
        });
    }

    fn choose(&mut self, id: &str, choice: Choice) -> bool {
        let Some(entry) = self.entries.iter_mut().rev().find(|entry| entry.id == id) else { return false };
        // La correction d’Alfred pendant son tour l’emporte sur la fin de ce tour.
        if entry.by_tool && !choice.by_tool && !choice.rerouted {
            return false;
        }
        let solo = entry.status == Status::Solo;
        let was_corrected = entry.correction.is_some();
        let wrong = solo && entry.proposed.as_ref().is_some_and(|proposed| proposed.id != choice.label);
        entry.correction = wrong.then(|| Correction {
            by: Named { id: pastille::ALFRED.into(), name: "Alfred".into() },
            to: choice.chosen.clone(),
            at: choice.at,
        });
        entry.choice = Some(choice.label);
        entry.chosen = choice.chosen;
        entry.example = choice.weight.map(|_| Learned::Kept);
        entry.weight = choice.weight;
        entry.by_tool = choice.by_tool;
        match (was_corrected, wrong) {
            (false, true) => self.solo.corrected += 1,
            (true, false) => self.solo.corrected = self.solo.corrected.saturating_sub(1),
            _ => {}
        }
        // Un choix que l’aiguilleur ne connaît pas ne le juge pas, sauf s’il avait confié la demande à un autre.
        if choice.known || wrong {
            self.verify(id);
        }
        true
    }

    /// La lecture arrivée après le délai complète la ligne.
    fn late(&mut self, id: &str, proposed: Named, confidence: f64) -> bool {
        let changed = self.update(id, |entry| {
            entry.proposed = Some(proposed);
            entry.confidence = Some(confidence);
        });
        // Sans exemple rangé, le choix d’Alfred n’est pas un de ceux de l’aiguilleur.
        if changed && self.entries.iter().any(|entry| entry.id == id && entry.example.is_some()) {
            self.verify(id);
        }
        changed
    }

    /// Un apprentissage a pris ces exemples (texte, choix).
    fn learned(&mut self, taken: &HashSet<(String, String)>, report: &Report) -> bool {
        let mut changed = false;
        for entry in self.entries.iter_mut().filter(|entry| entry.example == Some(Learned::Kept)) {
            let Some(choice) = &entry.choice else { continue };
            if !taken.contains(&(normal(&entry.text), choice.clone())) {
                continue;
            }
            entry.example = Some(Learned::Learned);
            if entry.status == Status::Training {
                entry.min_examples = Some(report.min_examples);
                entry.examples = Some(report.examples.min(report.min_examples));
            }
            changed = true;
        }
        changed
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fichier
// ---------------------------------------------------------------------------------------------------------------

/// Journaux lus, par dossier de décision : lus une fois sur le disque.
fn journals() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Journal>> {
    static JOURNALS: OnceLock<Mutex<HashMap<PathBuf, Journal>>> = OnceLock::new();
    JOURNALS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn loaded<'a>(journals: &'a mut HashMap<PathBuf, Journal>, store: &Store) -> AppResult<&'a mut Journal> {
    let key = store.journal_path();
    if !journals.contains_key(&key) {
        journals.insert(key.clone(), store.journal()?);
    }
    Ok(journals.entry(key).or_default())
}

/// Change le journal, l’écrit et l’annonce. Une panne se note et ne retient jamais la demande.
fn change(state: &AppState, work: impl FnOnce(&mut Journal) -> bool) {
    let result = (|| -> AppResult<bool> {
        let store = super::store(state, pastille::ID)?;
        let mut journals = journals();
        let journal = loaded(&mut journals, &store)?;
        if !work(journal) {
            return Ok(false);
        }
        store.save_journal(journal)?;
        Ok(true)
    })();
    match result {
        Ok(true) => state.emit(EVENT, Value::Null),
        Ok(false) => {}
        Err(error) => log::warn!("Journal de l’aiguilleur non écrit : {}", error.message),
    }
}

pub fn add(state: &AppState, entry: Entry) {
    change(state, |journal| {
        journal.add(entry);
        true
    });
}

pub fn choose(state: &AppState, id: &str, choice: Choice) {
    change(state, |journal| journal.choose(id, choice));
}

pub fn late(state: &AppState, id: &str, proposed: Named, confidence: f64) {
    change(state, |journal| journal.late(id, proposed, confidence));
}

pub fn failed(state: &AppState, id: &str, error: &str) {
    change(state, |journal| {
        journal.update(id, |entry| {
            entry.status = Status::Failed;
            entry.error = Some(error.to_string());
        })
    });
}

/// L’agent rend la demande : Alfred va la reprendre.
pub fn refused(state: &AppState, id: &str) {
    change(state, |journal| journal.update(id, |entry| entry.refused = true));
}

/// Le message de la demande dans le fil d’Alfred.
pub fn in_turn(state: &AppState, id: &str, turn: &str) {
    change(state, |journal| journal.update(id, |entry| entry.turn = Some(turn.to_string())));
}

/// La trace de la demande confiée seule.
pub fn in_trace(state: &AppState, id: &str, trace: &str) {
    change(state, |journal| journal.update(id, |entry| entry.trace = Some(trace.to_string())));
}

pub fn learned(state: &AppState, taken: &HashSet<(String, String)>, report: &Report) {
    change(state, |journal| journal.learned(taken, report));
}

/// `learned.journal` : les dernières demandes, de la plus ancienne à la plus récente, et l’état du modèle, en une
/// lecture. Un journal illisible est une erreur, jamais un journal vide.
pub fn read(state: &AppState, args: &Value) -> AppResult<Value> {
    let limit = opt_arg::<usize>(args, "limit")?.unwrap_or(100).clamp(1, KEPT);
    let store = super::store(state, pastille::ID)?;
    let entries: Vec<Entry> = {
        let mut journals = journals();
        let journal = loaded(&mut journals, &store)?;
        journal.entries[journal.entries.len().saturating_sub(limit)..].to_vec()
    };
    Ok(json!({ "entries": entries, "model": model::status(state) }))
}

impl Store {
    fn journal(&self) -> AppResult<Journal> {
        self.read_json("journal.json")
    }

    fn save_journal(&self, journal: &Journal) -> AppResult<()> {
        self.write_atomic("journal.json", &serde_json::to_vec(journal)?)
    }

    fn journal_path(&self) -> PathBuf {
        self.file("journal.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(id: &str) -> Named {
        Named { id: id.into(), name: id.to_uppercase() }
    }

    fn proposed(id: &str, status: Status, agent: &str) -> Entry {
        Entry { proposed: Some(named(agent)), ..Entry::new(id, 1, id, status) }
    }

    fn choice(label: &str) -> Choice {
        Choice { label: label.into(), chosen: vec![named(label)], known: true, weight: Some(1.0), by_tool: false, rerouted: false, at: 2 }
    }

    fn entry<'a>(journal: &'a Journal, id: &str) -> &'a Entry {
        journal.entries.iter().find(|entry| entry.id == id).unwrap()
    }

    #[test]
    fn a_request_sent_alone_is_counted_apart_until_alfred_corrects_it() {
        let mut journal = Journal::default();
        journal.add(proposed("a", Status::Solo, "mails"));
        journal.add(proposed("b", Status::Solo, "mails"));
        assert_eq!((journal.rate(), journal.solo), (Rate { same: 0, of: 0 }, Solo { count: 2, corrected: 0 }), "personne ne les a vérifiées");
        journal.choose("b", Choice { by_tool: true, ..choice("agenda") });
        assert_eq!((journal.rate(), journal.solo), (Rate { same: 0, of: 1 }, Solo { count: 2, corrected: 1 }));
        let fixed = entry(&journal, "b");
        assert_eq!((fixed.same, fixed.solo.corrected, fixed.rate.of), (Some(false), 1, 1), "les comptes du moment");
        assert_eq!(fixed.correction.as_ref().map(|correction| (correction.by.id.as_str(), correction.to[0].id.as_str())), Some(("alfred", "agenda")));
        // Une seconde correction de la même demande ne compte pas deux fois.
        journal.choose("b", Choice { by_tool: true, ..choice("alfred") });
        assert_eq!((journal.rate(), journal.solo.corrected), (Rate { same: 0, of: 1 }, 1));
        // Revenue à l’agent proposé : l’aiguilleur avait raison.
        journal.choose("b", Choice { by_tool: true, ..choice("mails") });
        assert_eq!((journal.rate(), journal.solo.corrected, entry(&journal, "b").correction.is_none()), (Rate { same: 1, of: 1 }, 0, true));
        assert_eq!(entry(&journal, "a").rate.of, 0, "une ligne garde le taux du moment de sa décision");
    }

    #[test]
    fn a_late_reading_completes_the_line_before_or_after_alfred() {
        let mut journal = Journal::default();
        journal.add(Entry::new("avant", 1, "avant", Status::Slow));
        assert!(journal.late("avant", named("mails"), 0.6));
        assert_eq!(journal.rate().of, 0, "Alfred n’a pas encore choisi");
        journal.choose("avant", choice("mails"));
        journal.add(Entry::new("après", 1, "après", Status::Cold));
        journal.choose("après", choice("agenda"));
        assert_eq!(journal.rate(), Rate { same: 1, of: 1 }, "rien n’était proposé");
        journal.late("après", named("mails"), 0.6);
        assert_eq!(journal.rate(), Rate { same: 1, of: 2 });
        assert_eq!((entry(&journal, "après").rate, entry(&journal, "avant").rate), (Rate { same: 1, of: 2 }, Rate { same: 1, of: 1 }));
        assert_eq!(entry(&journal, "après").status, Status::Cold);
    }

    #[test]
    fn a_choice_outside_the_list_judges_only_a_request_sent_alone() {
        let mut journal = Journal::default();
        let outside = || Choice { known: false, weight: None, ..choice("builder") };
        journal.add(proposed("a", Status::Doubt, "mails"));
        journal.choose("a", outside());
        assert_eq!((journal.rate().of, entry(&journal, "a").example), (0, None));
        journal.add(proposed("b", Status::Solo, "mails"));
        journal.choose("b", Choice { rerouted: true, ..outside() });
        assert_eq!((journal.rate(), journal.solo.corrected), (Rate { same: 0, of: 1 }, 1));
    }

    #[test]
    fn the_end_of_the_turn_does_not_undo_a_correction() {
        let mut journal = Journal::default();
        journal.add(proposed("a", Status::Solo, "mails"));
        journal.choose("a", Choice { by_tool: true, weight: Some(3.0), ..choice("agenda") });
        assert!(!journal.choose("a", choice("alfred")));
        assert_eq!(entry(&journal, "a").choice.as_deref(), Some("agenda"));
        assert!(journal.choose("a", Choice { rerouted: true, ..choice("alfred") }), "Agenda l’a rendue : Alfred choisit encore");
    }

    #[test]
    fn the_journal_is_bounded_and_its_counts_do_not_drop() {
        let mut journal = Journal::default();
        for index in 0..KEPT + 40 {
            let id = format!("d{index}");
            let solo = index % 2 == 0;
            journal.add(proposed(&id, if solo { Status::Solo } else { Status::Doubt }, "mails"));
            if !solo {
                journal.choose(&id, choice(if index % 20 == 1 { "agenda" } else { "mails" }));
            }
        }
        assert_eq!((journal.entries.len(), journal.solo.count), (KEPT, (KEPT as u64 + 40) / 2));
        assert_eq!(journal.rate(), Rate { same: 45, of: VERIFIED }, "les 50 derniers");
    }

    #[test]
    fn a_line_written_before_the_subject_weight_still_reads() {
        let mut old = serde_json::to_value(Entry::new("a", 1, "a", Status::Doubt)).unwrap();
        old.as_object_mut().unwrap().remove("subjectWeight");
        assert!(!serde_json::from_value::<Entry>(old).unwrap().subject_weight);
    }

    #[test]
    fn an_example_is_kept_then_learned() {
        let mut journal = Journal::default();
        journal.add(Entry::new("a", 1, "Mes  Mails", Status::Training));
        journal.choose("a", choice("mails"));
        assert_eq!(entry(&journal, "a").example, Some(Learned::Kept));
        let report = Report { examples: 12, min_examples: 25, ..Default::default() };
        assert!(!journal.learned(&HashSet::from([("mes mails".to_string(), "agenda".to_string())]), &report));
        assert!(journal.learned(&HashSet::from([("mes mails".to_string(), "mails".to_string())]), &report));
        let learned = entry(&journal, "a");
        assert_eq!((learned.example, learned.examples, learned.min_examples), (Some(Learned::Learned), Some(12), Some(25)));
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_an_unreadable_one_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), pastille::ID).unwrap();
        assert_eq!(store.journal().unwrap(), Journal::default());
        let path = store.journal_path();
        assert!(path.starts_with(dir.path().join(".alfred")), "local, jamais versionné");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ abîmé").unwrap();
        assert_eq!(store.journal().unwrap(), Journal::default());
        assert_eq!(std::fs::read_to_string(path.with_extension("abime")).unwrap(), "{ abîmé", "gardé à côté");
        std::fs::create_dir(&path).unwrap();
        assert!(store.journal().is_err());
    }
}
