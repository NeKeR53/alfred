//! Mémoire des états sur le disque : `<espace>/.alfred/etats.sqlite`, jamais versionné. Le magasin des états
//! (`states.rs`) reste en mémoire ; ce fichier en garde une copie, pour qu’une page s’affiche tout de suite avec la
//! dernière valeur connue, même après un redémarrage d’Alfred.
//!
//! - **Une ligne par clé** du magasin (état ou entité), sans le chemin de l’espace : déplacer l’espace garde ses
//!   valeurs. Chaque ligne garde sa portée (mode exemple, compte et son client), la version de son contrat, sa valeur,
//!   l’heure de son dernier changement (`at`) et celle de la dernière lecture réussie (`checked`).
//! - **Écriture groupée.** Une opération marque ses clés ; [`flush`] les écrit en une transaction, à la fin.
//! - **Jamais gardé** : une valeur qui porte une référence de secret (`secret_refs`, réponse scellée), ni un état
//!   déclaré `persist: false`. Il vit le temps du lancement, en mémoire.
//! - **Oublié** : une valeur d’une autre version de son contrat, d’un module retiré, d’un état ou d’une entité qui
//!   n’existe plus, d’un compte supprimé ([`forget_client`]).
//! - **Âge maximal choisi par l’utilisateur** (la page Activité), par état : table `overrides`.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

use rusqlite::Connection;

use crate::functions::adapters::states_store as store;
use crate::kernel::error::AppResult;

pub const FILE: &str = "etats.sqlite";
const SEPARATOR: char = '\u{1f}';

/// Une ligne lue ou à écrire. `key` est la clé du magasin, chemin de l’espace compris.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub key: String,
    pub module: String,
    pub client: String,
    pub version: String,
    pub value: String,
    pub at: u64,
    pub checked: Option<u64>,
}

struct Disk {
    connection: Connection,
    overrides: HashMap<String, u64>,
}

#[derive(Default)]
struct Disks {
    /// Une base par espace ouvert (chemin de l’espace → base).
    open: HashMap<String, Disk>,
    /// Clés à écrire (ou à effacer) au prochain [`flush`].
    dirty: HashSet<String>,
}

fn disks() -> MutexGuard<'static, Disks> {
    static DISKS: OnceLock<Mutex<Disks>> = OnceLock::new();
    DISKS.get_or_init(Mutex::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Chemin de l’espace d’une clé du magasin (`etat␟<espace>␟…`).
pub(crate) fn space_of(key: &str) -> Option<&str> {
    key.split(SEPARATOR).nth(1)
}

/// La clé sans le chemin de l’espace, telle que rangée sur le disque.
fn stored_key(key: &str) -> Option<String> {
    let mut parts = key.splitn(3, SEPARATOR);
    let kind = parts.next()?;
    let _space = parts.next()?;
    Some(format!("{kind}{SEPARATOR}{}", parts.next()?))
}

fn full_key(root: &str, stored: &str) -> Option<String> {
    let (kind, rest) = stored.split_once(SEPARATOR)?;
    Some(format!("{kind}{SEPARATOR}{root}{SEPARATOR}{rest}"))
}

/// Compte d’une clé : `etat␟espace␟exemples␟module/id␟compte␟…`.
pub(crate) fn instance_of(key: &str) -> Option<&str> {
    key.split(SEPARATOR).nth(4)
}

/// Ouvre la base de l’espace et rend ses lignes. `keep` dit si une ligne vaut encore (module présent, même version) :
/// les autres sont effacées.
pub(crate) fn open(root: &str, dir: &std::path::Path, keep: impl Fn(&Row) -> bool) -> AppResult<Vec<Row>> {
    let connection = store::open(dir, FILE)?;
    let mut rows = Vec::new();
    let mut dropped = Vec::new();
    for row in store::entries(&connection)? {
        let Some(key) = full_key(root, &row.key) else {
            dropped.push(row.key);
            continue;
        };
        let stored = row.key.clone();
        let row = Row { key, ..row };
        if keep(&row) {
            rows.push(row);
        } else {
            dropped.push(stored);
        }
    }
    if !dropped.is_empty() {
        store::delete(&connection, &dropped)?;
    }
    let overrides = store::overrides(&connection)?;
    disks().open.insert(root.to_string(), Disk { connection, overrides });
    Ok(rows)
}

/// Ferme la base d’un espace (un autre espace s’ouvre) ; ses clés en attente sont écrites avant.
pub(crate) fn close(root: &str, rows: impl Fn(&str) -> Option<Option<Row>>) {
    flush(rows);
    disks().open.remove(root);
}

pub(crate) fn is_open(root: &str) -> bool {
    disks().open.contains_key(root)
}

/// Marque une clé : elle sera écrite (ou effacée) au prochain [`flush`].
pub(crate) fn mark(key: &str) {
    if space_of(key).is_some_and(is_open) {
        disks().dirty.insert(key.to_string());
    }
}

/// Écrit les clés marquées. `rows(key)` rend la ligne à garder (`Some(Some)`), à effacer (`Some(None)` : clé
/// absente du magasin, ou valeur qui ne se garde pas), ou rien à faire (`None`).
pub(crate) fn flush(rows: impl Fn(&str) -> Option<Option<Row>>) {
    let dirty: Vec<String> = std::mem::take(&mut disks().dirty).into_iter().collect();
    if dirty.is_empty() {
        return;
    }
    // Les lignes se lisent dans le magasin hors du verrou des bases.
    let mut by_space: HashMap<String, Vec<(String, Option<Row>)>> = HashMap::new();
    for key in dirty {
        let (Some(space), Some(stored)) = (space_of(&key).map(str::to_string), stored_key(&key)) else { continue };
        if let Some(row) = rows(&key) {
            by_space.entry(space).or_default().push((stored, row));
        }
    }
    let disks = disks();
    for (space, rows) in by_space {
        let Some(disk) = disks.open.get(&space) else { continue };
        if let Err(error) = store::write(&disk.connection, &rows) {
            log::error!("états gardés sur le disque, {space} : {error}");
        }
    }
}

/// Les lignes gardées d’un espace que l’on oublie.
pub(crate) enum Gone<'a> {
    Module(&'a str),
    Client(&'a str),
    Account(&'a str, &'a str),
}

/// Efface sur le disque les lignes d’un espace.
pub(crate) fn delete(root: &str, gone: Gone<'_>) {
    let disks = disks();
    let Some(disk) = disks.open.get(root) else { return };
    let deleted = match gone {
        Gone::Module(module) => store::delete_module(&disk.connection, module),
        Gone::Client(client) => store::delete_client(&disk.connection, client),
        Gone::Account(client, instance) => store::delete_account(&disk.connection, client, instance),
    };
    if let Err(error) = deleted {
        log::error!("états gardés sur le disque, {root} : {error}");
    }
}

/// Âge maximal choisi par l’utilisateur pour un état (`module/etat`), en secondes.
pub(crate) fn override_of(root: &str, name: &str) -> Option<u64> {
    disks().open.get(root).and_then(|disk| disk.overrides.get(name).copied())
}

pub(crate) fn overrides(root: &str) -> HashMap<String, u64> {
    disks().open.get(root).map(|disk| disk.overrides.clone()).unwrap_or_default()
}

/// Choisit (ou retire, avec `None`) l’âge maximal d’un état.
pub(crate) fn set_override(root: &str, name: &str, seconds: Option<u64>) -> AppResult<()> {
    let mut disks = disks();
    let Some(disk) = disks.open.get_mut(root) else {
        return Err(crate::kernel::error::AppError::new("Aucun espace de travail ouvert."));
    };
    store::set_override(&disk.connection, name, seconds)?;
    match seconds {
        Some(seconds) => disk.overrides.insert(name.to_string(), seconds),
        None => disk.overrides.remove(name),
    };
    Ok(())
}
