//! Le cache Hugging Face sur le disque, au format de la bibliothèque Python : lire, ranger, lier, effacer.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Une variable d’environnement ; vide vaut absente.
pub(in crate::ai) fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.trim().is_empty())
}

/// La révision notée dans un fichier `refs/…`, rognée.
pub(in crate::ai) fn noted_revision(file: &Path) -> Option<String> {
    std::fs::read_to_string(file).ok().map(|text| text.trim().to_string())
}

/// Le jeton rangé dans un fichier, rogné ; vide vaut absent.
pub(in crate::ai) fn kept_token(file: &Path) -> Option<String> {
    std::fs::read_to_string(file).ok().map(|token| token.trim().to_string()).filter(|token| !token.is_empty())
}

/// Tous les fichiers sont là.
pub(in crate::ai) fn complete(dir: &Path, files: &[&str]) -> bool {
    files.iter().all(|file| dir.join(file).is_file())
}

pub(in crate::ai) fn has_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::ai) fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

/// Les entrées d’un dossier `snapshots`, avec leur nom et leur date.
pub(in crate::ai) fn snapshots(dir: &Path) -> std::io::Result<Vec<(Option<String>, PathBuf, SystemTime)>> {
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_str().map(str::to_string);
            let modified = entry.metadata().and_then(|meta| meta.modified()).unwrap_or(std::time::UNIX_EPOCH);
            (name, entry.path(), modified)
        })
        .collect())
}

/// Ce qu’est un fichier d’une révision.
pub(in crate::ai) enum Pointer {
    /// Un lien ; le contenu qu’il désigne, s’il existe.
    Link(Option<PathBuf>),
    /// Le contenu lui-même, et sa taille (Windows sans lien).
    Content(u64),
}

/// `None` : le fichier n’est pas là.
pub(in crate::ai) fn pointer(path: &Path) -> Option<Pointer> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some(if meta.file_type().is_symlink() { Pointer::Link(std::fs::canonicalize(path).ok()) } else { Pointer::Content(meta.len()) })
}

/// Les contenus que désignent les fichiers sous ces dossiers.
pub(in crate::ai) fn targets(mut stack: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(target) = std::fs::canonicalize(&path) {
                found.push(target);
            }
        }
    }
    found
}

pub(in crate::ai) fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

/// La taille d’un contenu rangé ; `None` s’il n’y est pas.
pub(in crate::ai) fn content_size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().filter(|meta| meta.is_file()).map(|meta| meta.len())
}

/// Le fichier est un vrai fichier, pas un lien.
pub(in crate::ai) fn is_plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

pub(in crate::ai) fn resolved(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

pub(in crate::ai) fn delete(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

pub(in crate::ai) fn sha256_of(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(crate::kernel::hex::encode(&hasher.finalize()))
}

/// Range `revision` dans `refs/main`, d’un coup.
pub(in crate::ai) fn note_revision(refs: &Path, revision: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(refs)?;
    std::fs::write(refs.join("main.incomplete"), revision)?;
    std::fs::rename(refs.join("main.incomplete"), refs.join("main"))
}

/// Un contenu en train d’arriver, et son empreinte au fil de l’eau.
pub(in crate::ai) struct Incoming {
    path: PathBuf,
    file: tokio::fs::File,
    hasher: sha2::Sha256,
}

impl Incoming {
    pub(in crate::ai) async fn create(blobs: &Path, name: &str) -> std::io::Result<Self> {
        use sha2::Digest;
        tokio::fs::create_dir_all(blobs).await?;
        let path = blobs.join(format!("{name}.incomplete"));
        let file = tokio::fs::File::create(&path).await?;
        Ok(Self { path, file, hasher: sha2::Sha256::new() })
    }

    pub(in crate::ai) async fn write(&mut self, chunk: &[u8]) -> std::io::Result<()> {
        use sha2::Digest;
        use tokio::io::AsyncWriteExt;
        self.hasher.update(chunk);
        self.file.write_all(chunk).await
    }

    /// Tout est écrit : le fichier et son empreinte.
    pub(in crate::ai) async fn close(mut self) -> std::io::Result<(PathBuf, String)> {
        use sha2::Digest;
        use tokio::io::AsyncWriteExt;
        self.file.flush().await?;
        Ok((self.path, crate::kernel::hex::encode(&self.hasher.finalize())))
    }

    pub(in crate::ai) async fn discard(self) {
        drop(self.file);
        crate::kernel::adapters::best_effort::remove_file_async(&self.path).await;
    }
}

/// Retire un fichier écarté du cache, sans s’arrêter s’il résiste.
pub(in crate::ai) fn reject_file(path: &Path) {
    crate::kernel::adapters::best_effort::remove_file(path);
}

/// Retire un contenu reçu qui ne sera pas rangé.
pub(in crate::ai) async fn reject(partial: &Path) {
    crate::kernel::adapters::best_effort::remove_file_async(partial).await;
}

/// Met un contenu reçu à sa place, et le fait désigner par `pointer`.
pub(in crate::ai) async fn store(partial: &Path, blob: &Path, pointer: &Path) -> std::io::Result<()> {
    tokio::fs::rename(partial, blob).await?;
    if let Some(parent) = pointer.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    link(blob, pointer)
}

/// Fait désigner un contenu déjà rangé par `pointer`.
pub(in crate::ai) fn point_at(blob: &Path, pointer: &Path) -> std::io::Result<()> {
    if let Some(parent) = pointer.parent() {
        std::fs::create_dir_all(parent)?;
    }
    link_or_copy(blob, pointer)
}

/// Chemin de `blobs/<etag>` vu du dossier de `snapshots/<révision>/<fichier>` : remonter jusqu’au dossier du
/// modèle, puis descendre dans `blobs`.
fn relative_blob(blob: &Path, pointer: &Path) -> PathBuf {
    let model = blob.parent().and_then(Path::parent).unwrap_or(Path::new("."));
    let depth = pointer.parent().and_then(|parent| parent.strip_prefix(model).ok()).map_or(0, |rest| rest.components().count());
    let mut relative = PathBuf::new();
    for _ in 0..depth {
        relative.push("..");
    }
    relative.push("blobs");
    relative.push(blob.file_name().unwrap_or_default());
    relative
}

/// `snapshots/<révision>/<fichier>` désigne `blobs/<etag>` par un lien relatif, comme la bibliothèque Python.
/// Sous Windows, où un lien demande souvent des droits, le contenu est déplacé à la place.
pub(in crate::ai) fn link(blob: &Path, pointer: &Path) -> std::io::Result<()> {
    crate::kernel::adapters::best_effort::remove_file(pointer);
    let relative = relative_blob(blob, pointer);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&relative, pointer)
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_file(&relative, pointer).is_ok() {
            return Ok(());
        }
        std::fs::rename(blob, pointer)
    }
}

/// Un deuxième lien vers un contenu que d’autres révisions désignent déjà : il ne doit pas être déplacé. Sous
/// Windows sans droit de créer un lien symbolique, un lien physique, sinon une copie.
pub(in crate::ai) fn link_or_copy(blob: &Path, pointer: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        link(blob, pointer)
    }
    #[cfg(windows)]
    {
        crate::kernel::adapters::best_effort::remove_file(pointer);
        let relative = relative_blob(blob, pointer);
        if std::os::windows::fs::symlink_file(&relative, pointer).is_ok() || std::fs::hard_link(blob, pointer).is_ok() {
            return Ok(());
        }
        std::fs::copy(blob, pointer).map(|_| ())
    }
}
