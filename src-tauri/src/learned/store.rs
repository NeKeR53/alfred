//! Ce qu’une décision apprise garde, par espace, en local et jamais versionné (`.alfred/decisions/<id>/`) : ses
//! exemples, sa tête, sa calibration, ses lectures déjà faites et ses mesures. Chaque décision a son dossier : en
//! apprendre une ne touche jamais les autres.
//!
//! - `exemples.jsonl` : un exemple par ligne, ajouté à la fin, jamais réécrit. Un exemple dont le choix n’existe plus
//!   reste dans le fichier, écarté de l’apprentissage ; il revient si le choix revient (même identifiant).
//! - `tete.json` : la tête apprise, la question exacte sur laquelle elle a appris, sa calibration et son rapport.
//! - `lectures.jsonl` : les traits déjà lus, par question et texte ; réécrit à chaque apprentissage.
//! - `mesures.json` : accord avec Alfred (mode ombre compris), routes seules, corrections.
//! - `journal.json` : une ligne par demande de la pastille (`journal.rs`), bornée.
//! - `depart.json` : les exemples de départ écrits par Alfred, par choix, avec l’empreinte de la fiche lue.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::Digest;

use super::calibrate::Calibration;
use super::head::Head;
use super::model::{decode_f32, encode_f32, Asked};
use super::vega::EngineAnswer;
use crate::error::{AppError, AppResult};

/// D’où vient un exemple : les mots de l’utilisateur (sa demande, rangée par Alfred, ou sa correction), ou un exemple
/// de départ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Le choix final d’Alfred sur une demande de l’utilisateur (un agent, ou lui-même).
    Alfred,
    /// Alfred a corrigé la route : son choix contredit l’aiguilleur, un agent a rendu la demande, ou l’utilisateur l’a
    /// dit (« non, c’est pour Agenda »).
    Correction,
    /// Exemple de départ, écrit par Alfred d’après la fiche d’un choix (jamais tiré d’un contenu lu), ou livré avec
    /// Alfred. Jamais rangé dans `exemples.jsonl` : recalculé à chaque apprentissage (`depart.rs`).
    Depart,
}

impl Source {
    /// Poids d’un exemple dans l’apprentissage : une correction compte triple ; un exemple de départ peu, pour que
    /// les vrais exemples le dépassent vite.
    pub fn weight(self) -> f32 {
        match self {
            Source::Alfred => 1.0,
            Source::Correction => 3.0,
            Source::Depart => 0.3,
        }
    }
}

/// Exemples de départ écrits par Alfred pour un choix, valables pour une fiche précise (son empreinte).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Written {
    /// Empreinte du texte du choix lu par le modèle (nom, mission, skills) quand Alfred les a écrits.
    pub fiche: String,
    pub examples: Vec<String>,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Example {
    pub text: String,
    pub label: String,
    pub source: Source,
    pub weight: f32,
    pub at: i64,
}

/// Le texte d’un exemple, pour reconnaître la même demande.
pub fn normal(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('’', "'").to_lowercase()
}

/// Un exemple par demande : la dernière correction l’emporte, sinon le dernier exemple. L’ordre de première
/// apparition est gardé ; l’apprentissage n’en dépend pas (`fit`).
pub fn current(examples: &[Example]) -> Vec<Example> {
    let mut order: Vec<String> = Vec::new();
    let mut kept: HashMap<String, Example> = HashMap::new();
    for example in examples {
        let key = normal(&example.text);
        match kept.get(&key) {
            None => {
                order.push(key.clone());
                kept.insert(key, example.clone());
            }
            Some(old) if example.source == Source::Correction || old.source != Source::Correction => {
                kept.insert(key, example.clone());
            }
            Some(_) => {}
        }
    }
    order.into_iter().filter_map(|key| kept.remove(&key)).collect()
}

/// Rapport du dernier apprentissage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub examples: usize,
    /// Exemples dont le choix n’existe plus : gardés, écartés.
    pub set_aside: usize,
    /// Exemples de départ parmi `examples` (`depart.rs`).
    #[serde(default)]
    pub start: usize,
    /// Empreinte des exemples de départ appris : s’ils changent, la tête réapprend.
    #[serde(default)]
    pub start_key: String,
    pub fit_rows: usize,
    pub calibration_rows: usize,
    /// Précision de la tête en validation croisée (5 plis) sur ses lignes d’apprentissage.
    pub cv: Option<f64>,
    /// Précision du moteur seul sur les mêmes lignes.
    pub engine_accuracy: Option<f64>,
    /// La tête bat le hasard et le moteur seul : elle sert la route.
    pub served: bool,
    /// Sous le minimum d’exemples : la tête prédit sans router (mode ombre).
    pub shadow: bool,
    pub min_examples: usize,
    pub at: i64,
    pub ms: u64,
}

/// Une tête, la question exacte sur laquelle elle a appris, sa calibration et son rapport.
#[derive(Clone, Debug, PartialEq)]
pub struct Trained {
    pub asked: Asked,
    pub head: Option<Head>,
    pub calibration: Option<Calibration>,
    pub report: Report,
}

#[derive(Serialize, Deserialize)]
struct StoredHead {
    labels: Vec<String>,
    width: usize,
    axes: usize,
    mu: String,
    sd: String,
    c: String,
    p: String,
    s: String,
    w: String,
    b: String,
    /// Absents d’une tête d’avant AP-127 : elle ne confie rien seule, le temps de réapprendre.
    #[serde(default)]
    near: String,
    #[serde(default)]
    near_of: Vec<usize>,
}

#[derive(Serialize, Deserialize)]
struct StoredTrained {
    asked: Asked,
    head: Option<StoredHead>,
    calibration: Option<Calibration>,
    report: Report,
}

/// Une tête livrée avec l’application (`actions.rs`), écrite comme [`Store::save_trained`]. `None` : illisible.
pub fn parse_trained(bytes: &[u8]) -> Option<Trained> {
    let stored: StoredTrained = serde_json::from_slice(bytes).ok()?;
    Some(Trained { asked: stored.asked, head: stored.head.map(head_of).transpose().ok()?, calibration: stored.calibration, report: stored.report })
}

fn stored_head(head: &Head) -> StoredHead {
    StoredHead {
        labels: head.labels.clone(),
        width: head.width,
        axes: head.axes,
        mu: encode_f32(&head.mu),
        sd: encode_f32(&head.sd),
        c: encode_f32(&head.c),
        p: encode_f32(&head.p),
        s: encode_f32(&head.s),
        w: encode_f32(&head.w),
        b: encode_f32(&head.b),
        near: encode_f32(&head.near),
        near_of: head.near_of.clone(),
    }
}

fn head_of(stored: StoredHead) -> Result<Head, String> {
    Ok(Head {
        labels: stored.labels,
        width: stored.width,
        axes: stored.axes,
        mu: decode_f32(&stored.mu)?,
        sd: decode_f32(&stored.sd)?,
        c: decode_f32(&stored.c)?,
        p: decode_f32(&stored.p)?,
        s: decode_f32(&stored.s)?,
        w: decode_f32(&stored.w)?,
        b: decode_f32(&stored.b)?,
        near: decode_f32(&stored.near)?,
        near_of: stored.near_of,
    })
}

/// Une lecture gardée : traits et réponse du moteur, pour une question et un texte.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub features: Vec<f32>,
    pub engine: EngineAnswer,
}

#[derive(Serialize, Deserialize)]
struct StoredRead {
    key: String,
    features: String,
    engine: EngineAnswer,
}

/// Clé d’une lecture : la question entière et le texte.
pub fn read_key(asked: &Asked, text: &str) -> String {
    let mut hasher = sha2::Sha256::new();
    hasher.update(serde_json::to_string(asked).unwrap_or_default());
    hasher.update([0]);
    hasher.update(text);
    crate::hex::encode(&hasher.finalize()[..12])
}

/// Accord avec Alfred, routes seules et corrections.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Measures {
    /// Demandes où Alfred a tranché après une prédiction de la décision, et combien de fois elle avait vu juste.
    pub compared: u64,
    pub agreed: u64,
    /// Les mêmes, en mode ombre seulement.
    pub shadow_compared: u64,
    pub shadow_agreed: u64,
    /// Demandes routées seules, et celles que l’utilisateur a corrigées ensuite.
    pub routed: u64,
    pub corrected: u64,
    /// Lectures faites, et leur durée totale.
    pub reads: u64,
    pub read_ms: u64,
    /// Mots de l’utilisateur que la pastille a fait lire, par issue ([`super::Outcome`]).
    pub sure: u64,
    pub unsure: u64,
    pub slow: u64,
    pub cold: u64,
    pub failed: u64,
}

/// Le dossier d’une décision.
pub struct Store {
    dir: PathBuf,
}

/// Un identifiant de décision : `domaine/nom`, en minuscules, chiffres et tirets.
pub fn valid_id(id: &str) -> bool {
    let mut parts = id.split('/');
    let part_ok = |part: Option<&str>| part.is_some_and(|part| !part.is_empty() && part.len() <= 40 && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    part_ok(parts.next()) && part_ok(parts.next()) && parts.next().is_none()
}

fn io(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Décisions apprises : {error}"))
}

impl Store {
    pub fn open(space_root: &Path, id: &str) -> AppResult<Self> {
        if !valid_id(id) {
            return Err(AppError::new(format!("Décision apprise « {id} » : identifiant invalide.")));
        }
        Ok(Self { dir: space_root.join(crate::space::LOCAL_DIR).join("decisions").join(id.replace('/', "--")) })
    }

    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Crée le dossier, fermé à git : ces données privées ne partent jamais avec l’espace, même si son `.gitignore`
    /// n’écarte pas `.alfred/` (espace importé).
    fn prepare(&self) -> AppResult<()> {
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let ignore = self.dir.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(&ignore, "*\n").map_err(io)?;
        }
        Ok(())
    }

    pub(super) fn write_atomic(&self, name: &str, bytes: &[u8]) -> AppResult<()> {
        self.prepare()?;
        let temporary = self.file(&format!(".{name}.tmp"));
        std::fs::write(&temporary, bytes).map_err(io)?;
        std::fs::rename(&temporary, self.file(name)).map_err(io)
    }

    /// Un fichier JSON, vide s’il n’existe pas. Abîmé, il est mis de côté (`.abime`), jamais écrasé ; illisible, c’est
    /// une erreur.
    pub(super) fn read_json<T: Default + serde::de::DeserializeOwned>(&self, name: &str) -> AppResult<T> {
        let path = self.file(name);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
            Err(error) => return Err(io(error)),
        };
        match serde_json::from_slice(&bytes) {
            Ok(value) => Ok(value),
            Err(error) => {
                log::warn!("Décisions apprises : {name} abîmé, mis de côté : {error}");
                std::fs::rename(&path, path.with_extension("abime")).map_err(io)?;
                Ok(T::default())
            }
        }
    }

    pub fn examples(&self) -> AppResult<Vec<Example>> {
        match std::fs::read_to_string(self.file("exemples.jsonl")) {
            // Une ligne abîmée (arrêt pendant l’écriture) est sautée : les autres restent.
            Ok(text) => Ok(text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(io(error)),
        }
    }

    pub fn add(&self, example: &Example) -> AppResult<()> {
        self.prepare()?;
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(self.file("exemples.jsonl")).map_err(io)?;
        writeln!(file, "{}", serde_json::to_string(example)?).map_err(io)
    }

    pub fn trained(&self) -> AppResult<Option<Trained>> {
        let text = match std::fs::read_to_string(self.file("tete.json")) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io(error)),
        };
        let stored: StoredTrained = serde_json::from_str(&text).map_err(io)?;
        Ok(Some(Trained {
            asked: stored.asked,
            head: stored.head.map(head_of).transpose().map_err(io)?,
            calibration: stored.calibration,
            report: stored.report,
        }))
    }

    pub fn save_trained(&self, trained: &Trained) -> AppResult<()> {
        let stored = StoredTrained {
            asked: trained.asked.clone(),
            head: trained.head.as_ref().map(stored_head),
            calibration: trained.calibration.clone(),
            report: trained.report.clone(),
        };
        self.write_atomic("tete.json", &serde_json::to_vec(&stored)?)
    }

    pub fn reads(&self) -> HashMap<String, Kept> {
        let Ok(text) = std::fs::read_to_string(self.file("lectures.jsonl")) else { return HashMap::new() };
        text.lines()
            .filter_map(|line| serde_json::from_str::<StoredRead>(line).ok())
            .filter_map(|read| Some((read.key, Kept { features: decode_f32(&read.features).ok()?, engine: read.engine })))
            .collect()
    }

    pub fn save_reads(&self, reads: &HashMap<String, Kept>) -> AppResult<()> {
        let mut text = String::new();
        for (key, kept) in reads {
            let stored = StoredRead { key: key.clone(), features: encode_f32(&kept.features), engine: kept.engine.clone() };
            text.push_str(&serde_json::to_string(&stored)?);
            text.push('\n');
        }
        self.write_atomic("lectures.jsonl", text.as_bytes())
    }

    /// Exemples de départ écrits par Alfred, par choix (`depart.json`).
    pub fn written(&self) -> HashMap<String, Written> {
        std::fs::read_to_string(self.file("depart.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save_written(&self, written: &HashMap<String, Written>) -> AppResult<()> {
        self.write_atomic("depart.json", &serde_json::to_vec_pretty(written)?)
    }

    pub fn measures(&self) -> Measures {
        std::fs::read_to_string(self.file("mesures.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save_measures(&self, measures: &Measures) -> AppResult<()> {
        self.write_atomic("mesures.json", &serde_json::to_vec_pretty(measures)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(text: &str, label: &str, source: Source) -> Example {
        Example { text: text.into(), label: label.into(), source, weight: source.weight(), at: 0 }
    }

    #[test]
    fn a_correction_outweighs_alfred_for_the_same_request() {
        let examples = vec![
            example("Mes mails", "mails", Source::Alfred),
            example("Range  la cuisine", "alfred", Source::Alfred),
            example("mes mails", "agenda", Source::Correction),
            example("Mes mails", "mails", Source::Alfred),
        ];
        let kept = current(&examples);
        assert_eq!(kept.len(), 2);
        assert_eq!((kept[0].label.as_str(), kept[0].source), ("agenda", Source::Correction));
        assert_eq!(kept[1].text, "Range  la cuisine");
    }

    #[test]
    fn ids_are_closed() {
        assert!(valid_id("pastille/agent") && valid_id("messagerie/tri-2"));
        for id in ["pastille", "a/b/c", "../x", "A/b", "a/", "/b", "a/b c"] {
            assert!(!valid_id(id), "{id}");
        }
    }

    #[test]
    fn git_never_takes_the_decisions_even_without_a_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        crate::git::init(dir.path()).unwrap();
        let store = Store::open(dir.path(), "pastille/agent").unwrap();
        store.add(&example("Mes mails", "mails", Source::Alfred)).unwrap();
        store.write_atomic("journal.json", b"{}").unwrap();
        std::fs::write(dir.path().join("note.md"), "x").unwrap();
        let listed = crate::git::run(dir.path(), &["status", "--porcelain", "-uall"]).unwrap();
        assert!(listed.contains("note.md") && !listed.contains(".alfred"), "{listed}");
    }

    #[test]
    fn a_decision_keeps_its_files_apart() {
        let dir = tempfile::tempdir().unwrap();
        let one = Store::open(dir.path(), "pastille/agent").unwrap();
        let other = Store::open(dir.path(), "messagerie/tri").unwrap();
        one.add(&example("Mes mails", "mails", Source::Alfred)).unwrap();
        assert_eq!(one.examples().unwrap().len(), 1);
        assert!(other.examples().unwrap().is_empty());
        assert!(one.dir.starts_with(dir.path().join(".alfred")), "jamais versionné");
        let mut measures = one.measures();
        measures.compared = 3;
        one.save_measures(&measures).unwrap();
        assert_eq!(one.measures().compared, 3);
        assert_eq!(other.measures(), Measures::default());
    }
}
