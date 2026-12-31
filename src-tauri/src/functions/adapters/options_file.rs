//! Le fichier d’options d’un outil en ligne de commande : lisible par l’utilisateur seul, effacé avec son dossier
//! quand l’appel finit.

use std::path::PathBuf;

use serde_json::Value;

use crate::kernel::error::AppResult;

pub(in crate::functions) struct OptionsFile {
    dir: PathBuf,
    pub path: PathBuf,
}

impl OptionsFile {
    pub fn write(name: &str, content: &Value) -> AppResult<Self> {
        let dir = std::env::temp_dir().join(format!("alfred-cli-{}", uuid::Uuid::new_v4().simple()));
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir)?;
        #[cfg(not(unix))]
        std::fs::create_dir(&dir)?;
        // Dès ici, une erreur efface le dossier.
        let file = Self { path: dir.join(name), dir };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        std::io::Write::write_all(&mut options.open(&file.path)?, &serde_json::to_vec(content)?)?;
        Ok(file)
    }
}

impl Drop for OptionsFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            log::error!("fichier d’options d’un outil non effacé ({}) : {error}", self.dir.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_options_file_is_private_and_erased() {
        let file = OptionsFile::write("options.json", &json!({ "a": 1 })).unwrap();
        let (dir, path) = (file.path.parent().unwrap().to_path_buf(), file.path.clone());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":1}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        drop(file);
        assert!(!dir.exists());
    }
}
