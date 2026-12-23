//! Banc temporaire (branche `banc-windows`, jamais sur main) : repères du démarrage et compteurs du repos.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

static MARKS: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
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

    /// `alfred --banc <dossier>` : le dossier doit être neuf.
    pub fn run(root: &Path) {
        for count in [10, 40] {
            let space = space(&root.join(count.to_string()), count);
            let label = |text: &str| format!("{count} modules : {text}");
            let select = "SELECT id, titre, fait FROM banc0_notes WHERE fait = 1 ORDER BY id DESC LIMIT 50";
            opening(&space, &label("base au repos"), 300);
            for kept in [false, true] {
                let _other = kept.then(|| {
                    let db = space_db::open(&space).unwrap();
                    db.query_row("SELECT count(*) FROM _alfred_migrations", [], |row| row.get::<_, i64>(0)).unwrap();
                    db
                });
                let label = |text: &str| label(&format!("{} : {text}", if kept { "autre connexion ouverte" } else { "base au repos" }));
                if kept {
                    opening(&space, &label(""), 300);
                }
                repeat(&label("requête de module, lecture"), 300, || {
                    space_db::run_as(&space, "banc0", "banc", select, &[], false).unwrap();
                });
                repeat(&label("requête de module, écriture"), 300, || {
                    space_db::run_as(&space, "banc0", "banc", "UPDATE banc0_notes SET fait = 1 - fait WHERE id = 7", &[], true).unwrap();
                });
                repeat(&label("dont migrations relues"), 300, || space_db::apply_pending_for(&space, "banc0").unwrap());
                repeat(&label("tâches de fond : ouverture"), 200, || drop(crate::jobs::open(&space).unwrap()));
                repeat(&label("événements : ouverture"), 200, || drop(crate::module_events::open(&space).unwrap()));
                repeat(&label("délégations : ouverture"), 200, || drop(crate::agents::delegation::open(&space).unwrap()));
            }
            // Ce que coûterait la requête sur une connexion gardée, droits reposés à chaque fois.
            let db = space_db::open(&space).unwrap();
            repeat(&label("connexion gardée : lecture, droits reposés"), 500, || {
                space_db::restrict(&db, &space, "banc0", space_db::Scope::Data);
                let mut statement = db.prepare(select).unwrap();
                let rows: Vec<i64> = statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
                assert_eq!(rows.len(), 50);
            });
            repeat(&label("connexion gardée : lecture seule"), 500, || {
                let mut statement = db.prepare_cached(select).unwrap();
                let rows: Vec<i64> = statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
                assert_eq!(rows.len(), 50);
            });
            drop(db);
            // Lot 2 : les manifestes.
            repeat(&label("liste des modules"), 300, || assert_eq!(space.module_ids().len(), count));
            repeat(&label("tous les module.json relus (comme chaque seconde)"), 200, || {
                for id in space.module_ids() {
                    space.module(&id).unwrap();
                }
            });
            let files: Vec<_> = space.module_ids().iter().map(|id| space.module_dir(id).join("module.json")).collect();
            repeat(&label("tous les module.json : lecture sans analyse"), 200, || {
                for file in &files {
                    std::fs::read(file).unwrap();
                }
            });
            repeat(&label("tous les module.json : date et taille seulement"), 200, || {
                for file in &files {
                    let known = std::fs::metadata(file).unwrap();
                    std::hint::black_box((known.modified().unwrap(), known.len()));
                }
            });
        }
    }
}
