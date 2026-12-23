//! `alfred.lock.json`, à la racine de l’espace de travail : ce qu’Alfred sait des modules importés d’un marketplace
//! ou publiés sur l’un d’eux. Pour un import : le marketplace, la version, le commit du marketplace, l’empreinte du
//! contenu installé, et les choix de l’utilisateur (figé, détaché, modifié sur place accepté). Pour une
//! publication : le marketplace, la version, le commit et l’empreinte de ce qui est parti.
//!
//! Le fichier appartient à l’espace (il se versionne avec lui), mais Alfred ne le commite jamais, sauf à la
//! publication d’un module. `module.json` ne porte plus ces informations : il reste identique au dossier du
//! marketplace, si bien qu’un module « modifié sur place » se reconnaît à son empreinte, sans historique git.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};
use crate::space::{Origin, Publication, LOCAL_DIR, MODULES_DIR, MODULE_FILE};

pub const LOCK_FILE: &str = "alfred.lock.json";
/// Jamais copiés ni comptés dans l’empreinte : dépôt imbriqué et fichiers que le système d’exploitation sème.
pub const SKIPPED: [&str; 3] = [".git", ".DS_Store", "Thumbs.db"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Lock {
    pub version: u32,
    pub modules: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    /// Module importé d’un marketplace.
    #[serde(rename = "import", skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Module développé ici : sa dernière publication sur chaque marketplace.
    #[serde(rename = "publications", skip_serializing_if = "Vec::is_empty")]
    pub published: Vec<Publication>,
}

impl Entry {
    fn is_empty(&self) -> bool {
        self.origin.is_none() && self.published.is_empty()
    }
}

/// Une seule écriture du fichier à la fois dans ce processus : lecture, changement et écriture forment un tout.
static WRITING: Mutex<()> = Mutex::new(());

/// Fichiers déjà lus, pour les lectures module par module ; relus dès qu’ils changent.
static LOCKS: crate::kept_json::Kept<Lock> = crate::kept_json::Kept::new();

pub fn forget() {
    LOCKS.forget();
}

fn parse(text: &str) -> AppResult<Lock> {
    serde_json::from_str(text)
        .map_err(|error| AppError::new(format!("Le fichier {LOCK_FILE} de l’espace de travail est illisible : {error}")))
}

/// Toujours relu : une écriture part de ce que dit le disque.
pub fn read(root: &Path) -> AppResult<Lock> {
    match fs::read_to_string(root.join(LOCK_FILE)) {
        Ok(text) => parse(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Lock::default()),
        Err(error) => Err(error.into()),
    }
}

/// Entrée d’un module, s’il en a une ; un fichier illisible vaut une absence (signalée au journal).
pub fn entry(root: &Path, module: &str) -> Option<Entry> {
    let path = root.join(LOCK_FILE);
    // Un espace sans module importé ni publié n’a pas ce fichier.
    match LOCKS.read(&path, parse) {
        Ok(lock) => lock.modules.get(module).cloned(),
        Err(_) if matches!(path.try_exists(), Ok(false)) => None,
        Err(error) => {
            log::warn!("{}", error.message);
            None
        }
    }
}

/// Écrit le fichier d’un seul geste : un fichier temporaire (dans `.alfred/tmp`, hors git) puis un renommage. Un
/// arrêt au milieu laisse l’ancien fichier entier.
fn write(root: &Path, lock: &Lock) -> AppResult<()> {
    let mut lock = lock.clone();
    lock.version = 1;
    lock.modules.retain(|_, entry| !entry.is_empty());
    let path = root.join(LOCK_FILE);
    if lock.modules.is_empty() && !path.exists() {
        return Ok(());
    }
    let staging = root.join(LOCAL_DIR).join("tmp");
    fs::create_dir_all(&staging)?;
    let temporary = staging.join(format!("{LOCK_FILE}-{}", uuid::Uuid::new_v4().simple()));
    let mut text = serde_json::to_string_pretty(&lock)?;
    text.push('\n');
    fs::write(&temporary, text)?;
    let mut attempt = 0;
    loop {
        match fs::rename(&temporary, &path) {
            Ok(()) => return Ok(()),
            // Sous Windows, un antivirus ou un éditeur tient parfois le fichier un instant.
            Err(error) if cfg!(windows) && attempt < 10 && matches!(error.raw_os_error(), Some(5 | 32)) => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(error) => {
                crate::best_effort::remove_file(&temporary);
                return Err(error.into());
            }
        }
    }
}

/// Lit le fichier, le change, et ne l’écrit que s’il a changé.
pub fn update<T>(root: &Path, change: impl FnOnce(&mut Lock) -> T) -> AppResult<T> {
    let _guard = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut lock = read(root)?;
    let before = lock.clone();
    let result = change(&mut lock);
    if lock != before {
        write(root, &lock)?;
    }
    Ok(result)
}

/// Deux écritures de la même adresse (`…/depot`, `…/depot.git`, `…/depot/`) désignent le même dépôt.
pub fn same_url(left: &str, right: &str) -> bool {
    let normalized = |url: &str| {
        let url = url.trim().trim_end_matches('/');
        url.strip_suffix(".git").unwrap_or(url).to_string()
    };
    normalized(left) == normalized(right)
}

// ---------------------------------------------------------------------------------------------------------------
// Empreinte
// ---------------------------------------------------------------------------------------------------------------

/// Contenu d’un dossier de module : chemin relatif (barres obliques) → octets.
pub type Files = BTreeMap<String, Vec<u8>>;
/// Empreinte de chaque fichier : chemin relatif → hachage.
pub type Digests = BTreeMap<String, String>;


/// Un fichier texte (sans octet nul) compte avec des fins de ligne LF : le même module donne la même empreinte sous
/// Windows et sous macOS.
fn normalized(bytes: &[u8]) -> Cow<'_, [u8]> {
    if bytes.contains(&0) || !bytes.windows(2).any(|pair| pair == b"\r\n") {
        return Cow::Borrowed(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
            index += 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    Cow::Owned(out)
}

pub fn digest(bytes: &[u8]) -> String {
    crate::hex::encode(&Sha256::digest(normalized(bytes)))
}

/// Fichiers d’un dossier de module, triés ; les liens symboliques et `SKIPPED` sont ignorés, comme à la copie.
pub fn list_files(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, files: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if SKIPPED.contains(&name.as_str()) {
                continue;
            }
            let relative = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path(), &relative, files),
                Ok(kind) if kind.is_file() => files.push(relative),
                _ => {}
            }
        }
    }
    let mut files = Vec::new();
    walk(root, "", &mut files);
    files.sort();
    files
}

pub fn dir_digests(dir: &Path) -> Digests {
    list_files(dir)
        .into_iter()
        .filter_map(|file| fs::read(dir.join(&file)).ok().map(|bytes| (file, digest(&bytes))))
        .collect()
}

pub fn files_digests(files: &Files) -> Digests {
    files.iter().map(|(file, bytes)| (file.clone(), digest(bytes))).collect()
}

/// Empreinte d’un ensemble de fichiers : chemins triés et contenu de chacun.
pub fn fingerprint(digests: &Digests) -> String {
    let mut hasher = Sha256::new();
    for (file, digest) in digests {
        hasher.update(file.as_bytes());
        hasher.update([0]);
        hasher.update(digest.as_bytes());
        hasher.update(b"\n");
    }
    format!("sha256:{}", crate::hex::encode(&hasher.finalize()))
}

pub fn dir_fingerprint(dir: &Path) -> String {
    fingerprint(&dir_digests(dir))
}

/// Fichiers ajoutés, modifiés ou retirés entre deux états, triés.
pub fn changed_files(before: &Digests, after: &Digests) -> Vec<String> {
    let mut changed: Vec<String> = after
        .iter()
        .filter(|(file, digest)| before.get(*file) != Some(*digest))
        .map(|(file, _)| file.clone())
        .chain(before.keys().filter(|file| !after.contains_key(*file)).cloned())
        .collect();
    changed.sort();
    changed.dedup();
    changed
}

// ---------------------------------------------------------------------------------------------------------------
// Ancien format : origine et publications dans module.json
// ---------------------------------------------------------------------------------------------------------------

/// Manifeste sans les champs qui ne décrivent pas le module lui-même.
fn comparable(text: &[u8], ignored: &[&str]) -> Option<Map<String, Value>> {
    let mut map: Map<String, Value> = serde_json::from_slice(text).ok()?;
    for key in ignored {
        map.remove(*key);
    }
    Some(map)
}

/// Déplace l’origine et les publications d’un `module.json` de l’ancien format vers `alfred.lock.json`, sans commit.
/// `reference(adresse, commit)` rend le dossier du module tel qu’il est dans le marketplace à ce commit, s’il est
/// lisible : l’empreinte d’un import est alors celle de ce contenu (une retouche faite avant la migration reste
/// visible), et `module.json` reprend exactement le fichier du marketplace quand rien d’autre n’a changé. Sans
/// référence, l’empreinte est celle du dossier actuel. Rend vrai si le module était à l’ancien format.
pub fn migrate_module(root: &Path, module: &str, reference: &dyn Fn(&str, &str) -> Option<Files>) -> AppResult<bool> {
    let dir = root.join(MODULES_DIR).join(module);
    let manifest_path = dir.join(MODULE_FILE);
    let Ok(text) = fs::read(&manifest_path) else { return Ok(false) };
    let Ok(mut map) = serde_json::from_slice::<Map<String, Value>>(&text) else { return Ok(false) };
    let legacy_origin = map.remove("origin");
    let legacy_published = map.remove("published");
    if legacy_origin.is_none() && legacy_published.is_none() {
        return Ok(false);
    }
    let origin: Option<Origin> = legacy_origin.and_then(|value| serde_json::from_value(value).ok());
    let published: Vec<Publication> =
        legacy_published.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();

    let mut new_manifest = serde_json::to_string_pretty(&Value::Object(map.clone()))?.into_bytes();
    new_manifest.push(b'\n');
    let origin_reference =
        origin.as_ref().filter(|origin| !origin.commit.is_empty()).and_then(|origin| reference(&origin.marketplace, &origin.commit));
    // Rien d’autre que l’origine n’avait changé dans le manifeste : il redevient l’octet près celui du marketplace.
    if let Some(original) = origin_reference.as_ref().and_then(|files| files.get(MODULE_FILE)) {
        if comparable(original, &["origin"]).as_ref() == Some(&map) {
            new_manifest = original.clone();
        }
    }
    let mut local = dir_digests(&dir);
    local.insert(MODULE_FILE.to_string(), digest(&new_manifest));

    let origin = origin.map(|mut origin| {
        origin.fingerprint =
            origin_reference.as_ref().map(|files| fingerprint(&files_digests(files))).unwrap_or_else(|| fingerprint(&local));
        origin
    });
    let published: Vec<Publication> = published
        .into_iter()
        .map(|mut publication| {
            let reference = (!publication.commit.is_empty()).then(|| reference(&publication.marketplace, &publication.commit)).flatten();
            publication.fingerprint = match reference {
                // Le journal des versions du marketplace diffère toujours (il reçoit l’entrée de la publication) ; le
                // manifeste publié porte en plus l’identifiant. Le reste doit être identique.
                Some(files) => {
                    let ignored = ["id", "origin", "published"];
                    let theirs = files_digests(&files);
                    let same_manifest = files
                        .get(MODULE_FILE)
                        .and_then(|bytes| comparable(bytes, &ignored))
                        .zip(comparable(&new_manifest, &ignored))
                        .is_some_and(|(theirs, ours)| theirs == ours);
                    let others = |digests: &Digests| -> Digests {
                        digests.iter().filter(|(file, _)| *file != MODULE_FILE && *file != "CHANGELOG.md").map(|(k, v)| (k.clone(), v.clone())).collect()
                    };
                    if same_manifest && others(&theirs) == others(&local) {
                        fingerprint(&local)
                    } else {
                        fingerprint(&theirs)
                    }
                }
                None => fingerprint(&local),
            };
            publication
        })
        .collect();

    update(root, |lock| {
        let entry = lock.modules.entry(module.to_string()).or_default();
        if entry.origin.is_none() {
            entry.origin = origin;
        }
        for publication in published {
            if !entry.published.iter().any(|known| same_url(&known.marketplace, &publication.marketplace)) {
                entry.published.push(publication);
            }
        }
    })?;
    // Le fichier verrouillé d’abord : interrompue ici, la migration reprend à la lecture suivante sans rien perdre.
    fs::write(&manifest_path, new_manifest)?;
    Ok(true)
}

/// Inscrit l’origine et les publications portées par un manifeste écrit par le code (et non lu du disque) quand elles
/// diffèrent de celles du fichier verrouillé. N’efface jamais rien : retirer une entrée est l’affaire du retrait du
/// module.
pub fn record(root: &Path, module: &str, origin: Option<&Origin>, published: &[Publication]) -> AppResult<()> {
    let dir = root.join(MODULES_DIR).join(module);
    update(root, |lock| {
        let entry = lock.modules.entry(module.to_string()).or_default();
        if let Some(origin) = origin {
            let mut origin = origin.clone();
            if origin.fingerprint.is_empty() {
                origin.fingerprint = entry
                    .origin
                    .as_ref()
                    .filter(|known| known.commit == origin.commit && !known.fingerprint.is_empty())
                    .map(|known| known.fingerprint.clone())
                    .unwrap_or_else(|| dir_fingerprint(&dir));
            }
            if entry.origin.as_ref() != Some(&origin) {
                entry.origin = Some(origin);
            }
        }
        for publication in published {
            let mut publication = publication.clone();
            let known = entry.published.iter().position(|known| same_url(&known.marketplace, &publication.marketplace));
            if publication.fingerprint.is_empty() {
                publication.fingerprint = known
                    .map(|at| &entry.published[at])
                    .filter(|known| known.commit == publication.commit && !known.fingerprint.is_empty())
                    .map(|known| known.fingerprint.clone())
                    .unwrap_or_else(|| dir_fingerprint(&dir));
            }
            match known {
                Some(at) => entry.published[at] = publication,
                None => entry.published.push(publication),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le même module, écrit avec des fins de ligne Windows ou Unix, a la même empreinte ; un vrai changement la
    /// change, un fichier binaire est pris tel quel, et ce que le système sème n’y entre pas.
    #[test]
    fn the_fingerprint_ignores_line_endings_and_system_files() {
        let root = tempfile::tempdir().unwrap();
        let unix = root.path().join("unix");
        let windows = root.path().join("windows");
        for (dir, eol) in [(&unix, "\n"), (&windows, "\r\n")] {
            fs::create_dir_all(dir.join("pages")).unwrap();
            fs::write(dir.join(MODULE_FILE), format!("{{{eol}  \"name\": \"Suivi\"{eol}}}{eol}")).unwrap();
            fs::write(dir.join("pages").join("vue.tsx"), format!("export default 1;{eol}// fin{eol}")).unwrap();
        }
        fs::write(windows.join(".DS_Store"), "bruit").unwrap();
        fs::write(windows.join("Thumbs.db"), "bruit").unwrap();
        assert_eq!(dir_fingerprint(&unix), dir_fingerprint(&windows));
        assert!(dir_fingerprint(&unix).starts_with("sha256:"));

        fs::write(unix.join("image.bin"), [0u8, b'\r', b'\n', 1]).unwrap();
        fs::write(windows.join("image.bin"), [0u8, b'\n', 1]).unwrap();
        assert_ne!(dir_fingerprint(&unix), dir_fingerprint(&windows), "un fichier binaire n’est pas normalisé");
        fs::write(windows.join("image.bin"), [0u8, b'\r', b'\n', 1]).unwrap();
        assert_eq!(dir_fingerprint(&unix), dir_fingerprint(&windows));

        let before = dir_digests(&unix);
        fs::write(unix.join("pages").join("vue.tsx"), "export default 2;\n").unwrap();
        fs::write(unix.join("nouveau.md"), "texte").unwrap();
        fs::remove_file(unix.join("image.bin")).unwrap();
        assert_eq!(changed_files(&before, &dir_digests(&unix)), ["image.bin", "nouveau.md", "pages/vue.tsx"]);
    }

    /// Ancien format : l’origine quitte module.json pour alfred.lock.json, sans commit ; le manifeste redevient
    /// celui du marketplace, et une retouche faite avant la migration reste visible.
    #[test]
    fn an_old_manifest_moves_its_origin_into_the_lock_file() {
        let root = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&root.path().join("espace"), Some("Essai")).unwrap();
        let marketplace_manifest = "{\n  \"name\": \"Suivi\",\n  \"version\": \"1.0.0\"\n}\n";
        let page = "export default 1;\n";
        let dir = space.module_dir("suivi");
        fs::create_dir_all(dir.join("pages")).unwrap();
        fs::write(
            dir.join(MODULE_FILE),
            "{\"version\":\"1.0.0\",\"name\":\"Suivi\",\"origin\":{\"marketplace\":\"https://exemple.fr/mp.git\",\"version\":\"1.0.0\",\"commit\":\"abc\",\"pinned\":true}}",
        )
        .unwrap();
        fs::write(dir.join("pages").join("vue.tsx"), page).unwrap();
        let reference = |url: &str, commit: &str| {
            (url == "https://exemple.fr/mp.git" && commit == "abc").then(|| {
                Files::from([
                    (MODULE_FILE.to_string(), marketplace_manifest.as_bytes().to_vec()),
                    ("pages/vue.tsx".to_string(), page.as_bytes().to_vec()),
                ])
            })
        };
        let commits = || crate::git::run(&space.root, &["rev-list", "--all", "--count"]).unwrap_or_default();
        let before = commits();
        assert!(migrate_module(&space.root, "suivi", &reference).unwrap());
        assert!(!migrate_module(&space.root, "suivi", &reference).unwrap(), "une seule fois");
        assert_eq!(fs::read_to_string(dir.join(MODULE_FILE)).unwrap(), marketplace_manifest);
        let origin = read(&space.root).unwrap().modules["suivi"].origin.clone().unwrap();
        assert!(origin.pinned && origin.commit == "abc" && origin.version == "1.0.0");
        assert_eq!(origin.fingerprint, dir_fingerprint(&dir), "installé tel que dans le marketplace");
        assert_eq!(commits(), before, "aucun commit");
        let manifest = space.module("suivi").unwrap();
        assert!(manifest.read_only() && manifest.origin.as_ref().unwrap().pinned);

        // Retouché avant la migration : l’empreinte est celle du marketplace, la différence se voit.
        let other = space.module_dir("autre");
        fs::create_dir_all(&other).unwrap();
        fs::write(
            other.join(MODULE_FILE),
            "{\"name\":\"Autre\",\"version\":\"1.0.0\",\"origin\":{\"marketplace\":\"https://exemple.fr/mp.git\",\"version\":\"1.0.0\",\"commit\":\"abc\"}}",
        )
        .unwrap();
        fs::write(other.join("pages.tsx"), "retouche").unwrap();
        migrate_module(&space.root, "autre", &reference).unwrap();
        let origin = read(&space.root).unwrap().modules["autre"].origin.clone().unwrap();
        assert_ne!(origin.fingerprint, dir_fingerprint(&other));

        // Sans référence lisible (lecture paresseuse de l’espace) : l’empreinte du dossier actuel.
        let third = space.module_dir("trois");
        fs::create_dir_all(&third).unwrap();
        fs::write(third.join(MODULE_FILE), "{\"name\":\"Trois\",\"published\":[{\"marketplace\":\"m\",\"version\":\"2.0.0\",\"commit\":\"c\"}]}").unwrap();
        let read_back = space.module("trois").unwrap();
        assert_eq!(read_back.published[0].version, "2.0.0");
        assert!(!fs::read_to_string(third.join(MODULE_FILE)).unwrap().contains("published"));
        assert_eq!(read(&space.root).unwrap().modules["trois"].published[0].fingerprint, dir_fingerprint(&third));
    }
}
