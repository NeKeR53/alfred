//! Journal local d’Alfred : `alfred.log`, à côté de `panics.log` (`~/Library/Logs/app.alfred.desktop` sur un Mac). Il
//! dit quand Alfred a démarré, s’est fermé ou s’est arrêté sans se fermer, et quelles pannes ont eu lieu entre-temps.
//!
//! Aucun contenu privé : les messages du code citent des chemins, des noms, des réponses de services. Le journal n’en
//! écrit donc jamais le texte, seulement son lieu dans le code (`alfred_lib::marketplace:927`, fixé à la compilation,
//! relu avec la version d’Alfred) et le numéro d’erreur du système. Il reste sur l’ordinateur.
//!
//! Quatre lignes portent des mots : un verrou bloqué (`blocked`), fait de mots, de secondes et d’un lieu du code écrits
//! par `watchman.rs` ; la place d’Alfred dans la barre des tâches (`bar_place`), faite de nombres et de mots écrits dans
//! `pill/home.rs` ; la raison d’une grande vue restée vide (`view_failed`), faite de mots de `pill/veil.rs` et d’un lieu
//! du code de la page, relu signe par signe ; et ce qui a fait venir la grande fenêtre (`main_window`), fait de mots de
//! `background.rs` et du nom d’un processus, relu de même.
//!
//! Borné : deux fichiers de 512 Ko au plus, et une même ligne du code au plus une fois par minute, avec son compte.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use log::{Level, LevelFilter, Log, Metadata, Record};

const FILE: &str = "alfred.log";
const OLDER: &str = "alfred.1.log";
const MAX_BYTES: u64 = 512 * 1024;
const REPEAT: Duration = Duration::from_secs(60);
const OPENED: &str = "démarrage";
const CLOSED: &str = "fermeture";

static JOURNAL: OnceLock<Journal> = OnceLock::new();

struct Journal {
    path: PathBuf,
    max: u64,
    /// Dernière écriture de chaque ligne du code, et ses répétitions tues depuis.
    seen: Mutex<HashMap<(&'static str, u32), (Instant, u32)>>,
}

/// Ouvre le journal. Rien ici n’empêche Alfred de démarrer : sans journal, il tourne comme avant.
pub fn install(log_dir: &Path) {
    let journal = JOURNAL.get_or_init(|| Journal::new(log_dir, MAX_BYTES));
    journal.opened();
    if log::set_logger(journal).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
}

/// Alfred se ferme normalement.
pub fn closed() {
    if let Some(journal) = JOURNAL.get() {
        journal.write(CLOSED);
    }
}

/// Un verrou tenu trop longtemps, ou ce que le gardien en fait (AP-185). `line` vient de `watchman.rs` : le nom du verrou
/// et son lieu dans le code, écrits à la compilation, et des secondes.
pub fn blocked(line: &str) {
    if let Some(journal) = JOURNAL.get() {
        journal.write(&format!("erreur {line}"));
    }
}

/// Où Alfred vit dans la barre des tâches, et pourquoi (AP-126). `line` vient de `Follower::log`, qui n’y met aucun nom.
pub fn bar_place(line: &str) {
    if let Some(journal) = JOURNAL.get() {
        journal.bar_place(line);
    }
}

/// Pourquoi la grande vue est restée vide (AP-133). `place` vient de la page : le genre de l’erreur et ses lignes de code.
pub fn view_failed(cause: &'static str, place: &str) {
    if let Some(journal) = JOURNAL.get() {
        journal.view_failed(cause, place);
    }
}

/// Ce qui a fait venir la grande fenêtre, ou l’a laissée fermée (AP-149). `asker` : le nom du processus qui l’a demandée.
pub fn main_window(what: &str, asker: Option<&str>) {
    if let Some(journal) = JOURNAL.get() {
        journal.main_window(what, asker);
    }
}

/// Le genre d’une erreur et des lieux du code (`TypeError pill-Dk3.js:12:345`). Tout autre mot est retiré : un texte ne
/// passe pas.
fn code_places(said: &str) -> String {
    let is_place = |word: &str| {
        let mut parts = word.rsplitn(3, ':');
        let numbers = [parts.next(), parts.next()].into_iter().all(|part| part.is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())));
        numbers && parts.next().is_some_and(|file| file.ends_with(".js") && file.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)))
    };
    let is_kind = |word: &str| word.len() <= 40 && word.ends_with("Error") && word.bytes().all(|byte| byte.is_ascii_alphabetic());
    said.split_whitespace().filter(|word| word.len() <= 120 && (is_place(word) || is_kind(word))).take(8).collect::<Vec<_>>().join(" ")
}

impl Journal {
    fn view_failed(&self, cause: &str, place: &str) {
        let place = code_places(place);
        let place = if place.is_empty() { place } else { format!(" ({place})") };
        self.write(&format!("erreur grande vue vide : {cause}{place}"));
    }

    fn main_window(&self, what: &str, asker: Option<&str>) {
        let name = |asker: &str| asker.chars().filter(|c| c.is_alphanumeric() || " ._-".contains(*c)).take(40).collect::<String>();
        let asker = asker.map(|asker| format!(" (demandée par « {} »)", name(asker))).unwrap_or_default();
        self.write(&format!("info grande fenêtre : {what}{asker}"));
    }

    fn new(log_dir: &Path, max: u64) -> Self {
        Self { path: log_dir.join(FILE), max, seen: Mutex::default() }
    }

    fn opened(&self) {
        let before = std::fs::read_to_string(&self.path).unwrap_or_default();
        let last = before.lines().rev().find_map(|line| [OPENED, CLOSED].into_iter().find(|mark| line.contains(mark)));
        if last == Some(OPENED) {
            self.write("la fois d’avant, Alfred s’est arrêté sans se fermer");
        }
        self.write(&format!("{OPENED} d’Alfred {} ({} {})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH));
    }

    fn bar_place(&self, line: &str) {
        self.write(&format!("info {line}"));
    }

    /// Une panne du journal est ignorée : la noter l’appellerait à nouveau.
    fn write(&self, entry: &str) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        rotate(&self.path, OLDER, self.max);
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&self.path) {
            let line = format!("{} {entry}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f %z"));
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// Un fichier de `max` octets ou plus devient `older`, qui remplace le précédent. Une panne est ignorée.
pub fn rotate(path: &Path, older: &str, max: u64) {
    if std::fs::metadata(path).is_ok_and(|file| file.len() >= max) {
        let _ = std::fs::rename(path, path.with_file_name(older));
    }
}

/// `os error 28` dans le texte d’une erreur : un nombre, donc rien de privé.
fn system_code(message: &str) -> Option<i32> {
    let (_, after) = message.rsplit_once("(os error ")?;
    after.split_once(')')?.0.parse().ok()
}

impl Log for Journal {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // Les bibliothèques n’y disent que leurs pannes.
        metadata.level() <= Level::Warn || (metadata.level() == Level::Info && metadata.target().starts_with("alfred_lib"))
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // `_static` : un lieu écrit à la compilation, jamais un texte composé pendant l’exécution.
        let place = (record.module_path_static().unwrap_or("?"), record.line().unwrap_or_default());
        let code = system_code(&record.args().to_string());
        let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let silent = match seen.get_mut(&place) {
            Some((at, silent)) if at.elapsed() < REPEAT => {
                *silent += 1;
                return;
            }
            Some((_, silent)) => *silent,
            None => 0,
        };
        seen.insert(place, (Instant::now(), 0));
        let level = match record.level() {
            Level::Error => "erreur",
            Level::Warn => "alerte",
            _ => "info",
        };
        let mut entry = format!("{level} {}:{}", place.0, place.1);
        if let Some(code) = code {
            entry.push_str(&format!(" (erreur système {code})"));
        }
        if silent > 0 {
            entry.push_str(&format!(" (et {silent} fois depuis la dernière)"));
        }
        self.write(&entry);
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(journal: &Journal, level: Level, module: &'static str, line: u32, message: &str) {
        journal.log(&Record::builder().level(level).target(module).module_path_static(Some(module)).line(Some(line)).args(format_args!("{message}")).build());
    }

    fn read(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(FILE)).unwrap()
    }

    /// AP-149 : la raison et le demandeur se lisent ; un nom de processus ne peut rien ajouter au journal.
    #[test]
    fn the_main_window_says_why_it_came() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path(), MAX_BYTES);
        journal.main_window("ouverte, Dock", None);
        journal.main_window("redemandée par le système", Some("Dock\n2026 erreur « faux » /Users/x"));
        let written = read(dir.path());
        assert!(written.contains("info grande fenêtre : ouverte, Dock\n"), "{written}");
        assert!(written.contains("redemandée par le système (demandée par « Dock2026 erreur  faux  Usersx »)"), "{written}");
        assert_eq!(written.lines().count(), 2, "{written}");
    }

    #[test]
    fn a_failure_is_noted_without_its_text() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path(), MAX_BYTES);
        let message = "dossier non supprimé (/Users/alice/Secret) : No space left on device (os error 28)";
        note(&journal, Level::Warn, "alfred_lib::best_effort", 45, message);
        note(&journal, Level::Error, "alfred_lib::jobs", 286, "tâche « Paie de Bob » (os error de Bob)");
        note(&journal, Level::Info, "hyper::client", 12, "bavardage");
        let text = read(dir.path());
        let lines: Vec<_> = text.lines().map(|line| line.splitn(4, ' ').nth(3).unwrap()).collect();
        assert_eq!(lines, ["alerte alfred_lib::best_effort:45 (erreur système 28)", "erreur alfred_lib::jobs:286"]);
    }

    #[test]
    fn the_place_in_the_taskbar_is_noted_with_its_words() {
        let dir = tempfile::tempdir().unwrap();
        Journal::new(dir.path(), MAX_BYTES).bar_place("Alfred vit près de l’heure. Choix : pas assez de place.");
        assert!(read(dir.path()).ends_with(" info Alfred vit près de l’heure. Choix : pas assez de place.\n"));
    }

    #[test]
    fn an_empty_view_is_noted_with_its_cause_and_never_a_text() {
        let dir = tempfile::tempdir().unwrap();
        Journal::new(dir.path(), MAX_BYTES).view_failed("la page a échoué", "TypeError pill-Dk_3.js:12:345 Bonjour Paul, voici /Users/alice/a.js:1:2 paul@exemple.js:1:2");
        assert!(read(dir.path()).ends_with(" erreur grande vue vide : la page a échoué (TypeError pill-Dk_3.js:12:345)\n"));
        Journal::new(dir.path(), MAX_BYTES).view_failed("la page n’a rien dessiné", "");
        assert!(read(dir.path()).ends_with(" erreur grande vue vide : la page n’a rien dessiné\n"));
    }

    /// Une boucle en panne ne chasse pas le reste du journal, et il ne grossit jamais sans fin.
    #[test]
    fn the_journal_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path(), 2_000);
        for _ in 0..1_000 {
            note(&journal, Level::Error, "alfred_lib::jobs", 286, "en boucle");
        }
        assert_eq!(read(dir.path()).lines().count(), 1);
        for line in 0..1_000 {
            note(&journal, Level::Error, "alfred_lib::jobs", line, "partout");
        }
        let total: u64 = std::fs::read_dir(dir.path()).unwrap().map(|file| file.unwrap().metadata().unwrap().len()).sum();
        assert!(total < 2 * 2_000 + 200, "{total}");
        assert!(read(dir.path()).contains("alfred_lib::jobs:999"), "les dernières lignes restent");
    }

    #[test]
    fn a_session_that_never_closed_is_said_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path(), MAX_BYTES);
        journal.opened();
        assert!(!read(dir.path()).contains("sans se fermer"));
        journal.write(CLOSED);
        journal.opened();
        assert!(!read(dir.path()).contains("sans se fermer"));
        note(&journal, Level::Error, "alfred_lib::jobs", 1, "");
        journal.opened();
        assert_eq!(read(dir.path()).matches("sans se fermer").count(), 1);
    }
}
