//! Un fichier passager, lisible par l’utilisateur seul.

use std::path::PathBuf;

/// Effacé avec son dossier quand il est abandonné.
pub(in crate::accounts) struct PrivateFile {
    dir: PathBuf,
    pub path: PathBuf,
}

/// Écrit `content` dans un dossier neuf du dossier temporaire du poste, nommé d’après `prefix`.
pub(in crate::accounts) fn private_file(prefix: &str, name: &str, content: &[u8]) -> std::io::Result<PrivateFile> {
    let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4().simple()));
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir)?;
    #[cfg(not(unix))]
    std::fs::create_dir(&dir)?;
    // Dès ici, une erreur efface le dossier.
    let file = PrivateFile { path: dir.join(name), dir };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&file.path)?, content)?;
    Ok(file)
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            log::error!("fichier d’options d’un outil non effacé ({}) : {error}", self.dir.display());
        }
    }
}
