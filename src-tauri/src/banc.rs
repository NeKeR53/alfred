//! Banc temporaire (branche `banc-windows`, jamais sur main) : repères du démarrage et compteurs du repos.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

static MARKS: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
/// Comportement d’avant, pour comparer dans le même programme.
pub static OLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static COUNTS: Mutex<BTreeMap<&'static str, (u64, u64)>> = Mutex::new(BTreeMap::new());

/// Repère du démarrage : microsecondes depuis 1970, comparables à l’heure du lanceur et de la webview.
pub fn mark(name: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_micros() as u64).unwrap_or_default();
    if let Ok(mut marks) = MARKS.lock() {
        marks.push((name.to_string(), now));
    }
}

/// Compte un passage et sa durée, à la fin de la portée.
pub struct Count(&'static str, Instant);

pub fn count(name: &'static str) -> Count {
    Count(name, Instant::now())
}

impl Drop for Count {
    fn drop(&mut self) {
        let spent = self.1.elapsed().as_nanos() as u64;
        if let Ok(mut counts) = COUNTS.lock() {
            let entry = counts.entry(self.0).or_default();
            entry.0 += 1;
            entry.1 += spent;
        }
    }
}

pub fn report() -> Value {
    let marks = MARKS.lock().map(|marks| marks.clone()).unwrap_or_default();
    let counts = COUNTS.lock().map(|counts| counts.clone()).unwrap_or_default();
    json!({ "marks": marks, "counts": counts })
}

#[cfg(feature = "verify")]
pub mod base {
    use std::path::Path;
    use std::time::Instant;

    use rusqlite::Connection;
    use serde_json::json;

    use crate::space::Space;
    use crate::space_db;

    fn show(name: &str, mut samples: Vec<f64>) {
        samples.sort_by(f64::total_cmp);
        let at = |part: f64| samples[((samples.len() - 1) as f64 * part).round() as usize];
        println!("BANC | {name} | n={} | médiane {:.3} ms | p95 {:.3} | max {:.3}", samples.len(), at(0.5), at(0.95), at(1.0));
    }

    fn time<T>(work: impl FnOnce() -> T) -> (f64, T) {
        let start = Instant::now();
        let value = work();
        (start.elapsed().as_secs_f64() * 1000.0, value)
    }

    fn repeat(name: &str, times: usize, mut work: impl FnMut()) {
        for _ in 0..5 {
            work();
        }
        show(name, (0..times).map(|_| time(&mut work).0).collect());
    }

    /// `count` modules : manifeste d’environ 6 Ko, trois migrations, un état et une planification ; 1 000 lignes au premier.
    fn space(root: &Path, count: usize) -> Space {
        let space = Space::open_or_create(root, Some("Banc")).unwrap();
        for index in 0..count {
            let id = format!("banc{index}");
            let dir = space.module_dir(&id);
            std::fs::create_dir_all(dir.join("migrations")).unwrap();
            let functions: Vec<_> = (0..12)
                .map(|n| json!({ "id": format!("fonction-{n}"), "description": "Lit les éléments du service et les range dans la base du module. ".repeat(5) }))
                .collect();
            let manifest = json!({
                "id": id, "name": format!("Banc {index}"), "version": "1.0.0", "description": "Module du banc.", "functions": functions,
                "states": [{ "id": "liste", "description": "Liste", "schema": { "type": "array" } }],
            });
            std::fs::write(dir.join("module.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
            for (n, sql) in [
                format!("CREATE TABLE {id}_notes (id INTEGER PRIMARY KEY, titre TEXT, fait INTEGER);"),
                format!("CREATE INDEX {id}_notes_fait ON {id}_notes (fait);"),
                format!("ALTER TABLE {id}_notes ADD COLUMN corps TEXT;"),
            ]
            .iter()
            .enumerate()
            {
                std::fs::write(dir.join("migrations").join(format!("000{n}.sql")), sql).unwrap();
            }
        }
        assert!(space_db::apply_migrations(&space).unwrap().is_empty());
        let fill = "INSERT INTO banc0_notes (titre, fait, corps) WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM s WHERE i < 1000) SELECT 'note ' || i, i % 2, 'texte' FROM s";
        space_db::run_as(&space, "banc0", "banc", fill, &[], true).unwrap();
        space
    }

    /// L’ouverture, étape par étape ; `kept` : une autre connexion reste ouverte, donc le journal WAL survit.
    fn opening(space: &Space, label: &str, times: usize) {
        let path = space.root.join(".alfred").join("data.sqlite");
        let mut steps: [Vec<f64>; 6] = Default::default();
        for _ in 0..times {
            let (dir, ()) = time(|| std::fs::create_dir_all(space.root.join(".alfred")).unwrap());
            let (open, db) = time(|| Connection::open(&path).unwrap());
            let (pragma, ()) = time(|| db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;").unwrap());
            let (table, _) = time(|| {
                db.execute_batch("CREATE TABLE IF NOT EXISTS _alfred_migrations (module TEXT NOT NULL, name TEXT NOT NULL, applied_at TEXT NOT NULL, PRIMARY KEY (module, name));").unwrap();
                db.prepare("SELECT 1 FROM pragma_table_info('_alfred_migrations') WHERE name = 'checksum'").unwrap().exists([]).unwrap()
            });
            let (actor, ()) = time(|| space_db::set_actor(&db, "alfred").unwrap());
            let (close, ()) = time(|| drop(db));
            for (samples, value) in steps.iter_mut().zip([dir, open, pragma, table, actor, close]) {
                samples.push(value);
            }
        }
        for (name, samples) in ["dossier", "fichier", "WAL et réglages", "lecture du schéma", "auteur", "fermeture"].iter().zip(steps) {
            show(&format!("{label} : étape {name}"), samples);
        }
        repeat(&format!("{label} : ouverture et fermeture entières"), times, || drop(space_db::open(space).unwrap()));
    }

    /// Avant et après, une fois chacun à tour de rôle : la charge du poste pèse autant sur les deux.
    fn compare(name: &str, times: usize, mut work: impl FnMut(bool)) {
        let mut found = [Vec::new(), Vec::new()];
        for turn in 0..times + 5 {
            for old in [turn % 2 == 0, turn % 2 != 0] {
                super::OLD.store(old, std::sync::atomic::Ordering::Relaxed);
                let taken = time(|| work(old)).0;
                if turn >= 5 {
                    found[usize::from(!old)].push(taken);
                }
            }
        }
        super::OLD.store(false, std::sync::atomic::Ordering::Relaxed);
        let [before, after] = found;
        show(&format!("{name} | avant"), before);
        show(&format!("{name} | après"), after);
    }

    /// `alfred --banc <dossier>` : le dossier doit être neuf.
    pub fn run(root: &Path) {
        for count in [10, 40] {
            let space = space(&root.join(count.to_string()), count);
            // Les fichiers écrits à l’instant ne se gardent pas.
            std::thread::sleep(std::time::Duration::from_secs(4));
            let select = "SELECT id, titre, fait FROM banc0_notes WHERE fait = 1 ORDER BY id DESC LIMIT 50";
            for kept in [false, true] {
                let _other = kept.then(|| {
                    let db = space_db::open(&space).unwrap();
                    db.query_row("SELECT count(*) FROM _alfred_migrations", [], |row| row.get::<_, i64>(0)).unwrap();
                    db
                });
                let label = |text: &str| format!("{count} modules, {} : {text}", if kept { "autre connexion ouverte" } else { "base au repos" });
                opening(&space, &label("base"), 300);
                compare(&label("requête, lecture"), 300, |_| {
                    space_db::run_as(&space, "banc0", "banc", select, &[], false).unwrap();
                });
                compare(&label("requête, écriture"), 300, |_| {
                    space_db::run_as(&space, "banc0", "banc", "UPDATE banc0_notes SET fait = 1 - fait WHERE id = 7", &[], true).unwrap();
                });
                let db = space_db::open(&space).unwrap();
                let mut own = Some(space_db::open(&space).unwrap());
                repeat(&label("migrations vérifiées, base déjà ouverte"), 300, || space_db::apply_pending_for(&space, "banc0", &mut own).unwrap());
                drop(own);
                repeat(&label("connexion gardée : lecture, droits reposés"), 300, || {
                    space_db::restrict(&db, &space, "banc0", space_db::Scope::Data);
                    let mut statement = db.prepare(select).unwrap();
                    let rows: Vec<i64> = statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
                    assert_eq!(rows.len(), 50);
                });
            }
            // Un réveil des tâches de fond sans rien à faire. Le premier crée la table, les dates vieillissent ensuite.
            drop(crate::jobs::open(&space).unwrap());
            std::thread::sleep(std::time::Duration::from_secs(4));
            let quiet = crate::quiet::Quiet::new();
            compare(&format!("{count} modules : réveil sans travail"), 300, |old| {
                quiet
                    .look(&space, "", old, || -> crate::error::AppResult<bool> {
                        let db = crate::jobs::open(&space)?;
                        let found = db.prepare("SELECT 1 FROM _alfred_jobs WHERE status IN ('running', 'queued')")?.exists([])?;
                        Ok(!found)
                    })
                    .unwrap();
            });
            compare(&format!("{count} modules : tous les module.json, comme chaque seconde"), 300, |old| {
                if old {
                    crate::space::forget_manifests();
                }
                for id in space.module_ids() {
                    space.module(&id).unwrap();
                }
            });
            repeat(&format!("{count} modules : tous les module.json gardés"), 300, || {
                for id in space.module_ids() {
                    space.module(&id).unwrap();
                }
            });
            repeat(&format!("{count} modules : liste des modules"), 300, || assert_eq!(space.module_ids().len(), count));
        }
    }
}
