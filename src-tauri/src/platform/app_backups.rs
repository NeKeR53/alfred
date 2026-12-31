//! Copies de la base du poste (`alfred.sqlite` : réglages, accords, conversations). Une par jour, dans le dossier
//! `sauvegardes` à côté d’elle, en nombre et en taille bornés. Elles ne quittent pas l’ordinateur. Une base abîmée
//! repart de la dernière copie saine (`app_db::open`). Les données des modules ont les leurs (`backups`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::{params, Connection};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

const DIR: &str = "sauvegardes";
const PREFIX: &str = "alfred-";
const STAMP: &str = "%Y%m%d-%H%M%S";
/// Une semaine de copies.
const KEEP: usize = 7;
/// Au-delà, les plus vieilles partent avant la semaine ; les deux dernières restent toujours.
const MAX_BYTES: u64 = 1_000_000_000;
const KEEP_ALWAYS: usize = 2;
const EVERY: Duration = Duration::from_secs(86_400);
/// Le démarrage passe d’abord : la copie relit toute la base.
const AFTER_START: Duration = Duration::from_secs(120);

fn dir_of(database: &Path) -> PathBuf {
    database.with_file_name(DIR)
}

/// Les copies, la plus récente d’abord, avec leur date.
fn copies(database: &Path) -> Vec<(DateTime<Utc>, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir_of(database)) else { return Vec::new() };
    let mut copies: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stamp = name.strip_prefix(PREFIX)?.strip_suffix(".sqlite")?;
            Some((NaiveDateTime::parse_from_str(stamp, STAMP).ok()?.and_utc(), entry.path()))
        })
        .collect();
    copies.sort_by(|a, b| b.cmp(a));
    copies
}

/// Copie du jour, si la dernière a plus d’un jour (ou une date à venir : l’horloge a reculé).
pub fn ensure_daily(database: &Path, now: DateTime<Utc>) -> AppResult<Option<PathBuf>> {
    let recent = copies(database).first().is_some_and(|(at, _)| (now - *at).to_std().is_ok_and(|age| age < EVERY));
    if recent {
        return Ok(None);
    }
    create(database, now).map(Some)
}

fn create(database: &Path, now: DateTime<Utc>) -> AppResult<PathBuf> {
    let dir = dir_of(database);
    std::fs::create_dir_all(&dir)?;
    // Écrite sous un autre nom puis renommée : une copie interrompue n’est jamais prise pour une vraie.
    let partial = dir.join("en-cours.sqlite");
    crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_file(&partial))?;
    let copied = || -> AppResult<()> {
        // `VACUUM INTO` écrit une copie cohérente pendant qu’Alfred continue d’écrire.
        Connection::open(database)?.execute("VACUUM INTO ?1", params![partial.to_string_lossy()])?;
        if !sound(&partial) {
            return Err(AppError::new("La copie de la base d’Alfred ne se relit pas."));
        }
        Ok(())
    };
    if let Err(error) = copied() {
        crate::kernel::adapters::best_effort::remove_file(&partial);
        return Err(error);
    }
    let copy = dir.join(format!("{PREFIX}{}.sqlite", now.format(STAMP)));
    std::fs::rename(&partial, &copy)?;
    prune(database, &copy);
    Ok(copy)
}

/// Retire les copies en trop, jamais celle qui vient d’être faite.
fn prune(database: &Path, made: &Path) {
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |file| file.len());
    let mut total = size(made);
    for (index, (_, copy)) in copies(database).into_iter().filter(|(_, copy)| copy != made).enumerate() {
        total += size(&copy);
        let rank = index + 1;
        if rank >= KEEP || (rank >= KEEP_ALWAYS && total > MAX_BYTES) {
            crate::kernel::adapters::best_effort::remove_file(&copy);
        }
    }
}

fn sound(copy: &Path) -> bool {
    let read = || -> rusqlite::Result<bool> {
        let db = Connection::open_with_flags(copy, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.query_row("SELECT count(*) FROM settings", [], |_| Ok(()))?;
        db.query_row("PRAGMA quick_check(1)", [], |row| Ok(row.get::<_, String>(0)? == "ok"))
    };
    read().unwrap_or(false)
}

/// Remet la dernière copie saine à la place de la base, absente. Rend sa date ; `None` sans copie utilisable.
pub fn restore(database: &Path) -> Option<DateTime<Utc>> {
    let (at, copy) = copies(database).into_iter().find(|(_, copy)| sound(copy))?;
    let partial = dir_of(database).join("reprise.sqlite");
    match std::fs::copy(&copy, &partial).and_then(|_| std::fs::rename(&partial, database)) {
        Ok(()) => Some(at),
        Err(error) => {
            log::error!("copie de la base d’Alfred non reprise : {error}");
            crate::kernel::adapters::best_effort::remove_file(&partial);
            None
        }
    }
}

/// La copie du jour, peu après le démarrage puis vérifiée chaque heure.
pub fn start(state: &Arc<AppState>) {
    let database = state.data_dir.join("alfred.sqlite");
    crate::kernel::blocking::spawn(async move {
        tokio::time::sleep(AFTER_START).await;
        let mut wake = tokio::time::interval(Duration::from_secs(3_600));
        wake.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            wake.tick().await;
            let database = database.clone();
            if let Ok(Err(error)) = tokio::task::spawn_blocking(move || ensure_daily(&database, Utc::now())).await {
                log::error!("copie de la base d’Alfred impossible : {}", error.message);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::app_db::{get_setting, set_setting};
    use serde_json::json;

    fn at(day: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).unwrap() + chrono::Duration::days(day)
    }

    fn damage(path: &Path) {
        std::fs::write(path, b"ceci est abime ".repeat(400)).unwrap();
    }

    /// Sans copie, une base abîmée emportait tous les réglages, accords et conversations du poste.
    #[test]
    fn a_damaged_database_starts_again_from_its_last_sound_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alfred.sqlite");
        let (db, _) = crate::entry::assembly::open_database(&path).unwrap();
        set_setting(&db, "essai", &json!("lundi")).unwrap();
        // Copiée pendant que la base est ouverte, écritures encore dans le `-wal`.
        ensure_daily(&path, at(0)).unwrap().unwrap();
        set_setting(&db, "essai", &json!("mardi")).unwrap();
        let abimee = ensure_daily(&path, at(1)).unwrap().unwrap();
        drop(db);
        // La dernière copie est abîmée aussi : celle d’avant sert.
        damage(&abimee);
        damage(&path);
        let (db, damaged) = crate::entry::assembly::open_database(&path).unwrap();
        let damaged = damaged.unwrap();
        assert!(damaged.kept.is_file());
        assert_eq!(damaged.restored, Some(at(0)));
        assert_eq!(get_setting(&db, "essai").unwrap(), Some(json!("lundi")));
        drop(db);
        assert!(crate::entry::assembly::open_database(&path).unwrap().1.is_none(), "au lancement suivant, plus rien à dire");
    }

    #[test]
    fn one_copy_a_day_and_a_week_of_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alfred.sqlite");
        drop(crate::entry::assembly::open_database(&path).unwrap());
        for day in 0..10 {
            assert!(ensure_daily(&path, at(day)).unwrap().is_some());
            assert!(ensure_daily(&path, at(day) + chrono::Duration::hours(23)).unwrap().is_none());
        }
        let kept: Vec<_> = copies(&path).into_iter().map(|(at, _)| at).collect();
        assert_eq!(kept, (3..10).rev().map(at).collect::<Vec<_>>());
        // L’horloge a reculé : la copie se fait, et reste.
        let made = ensure_daily(&path, at(-30)).unwrap().unwrap();
        assert!(made.is_file());
        assert_eq!(copies(&path).len(), KEEP);
    }

    /// Une base abîmée pendant la session ne chasse pas les bonnes copies, et ne laisse pas de fichier à moitié écrit.
    #[test]
    fn a_failed_copy_leaves_the_others_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alfred.sqlite");
        drop(crate::entry::assembly::open_database(&path).unwrap());
        let good = ensure_daily(&path, at(0)).unwrap().unwrap();
        damage(&path);
        assert!(ensure_daily(&path, at(1)).is_err());
        let names: Vec<_> = std::fs::read_dir(good.parent().unwrap()).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(names, [good]);
    }
}
