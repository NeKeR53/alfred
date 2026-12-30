//! Ouvrir une adresse, un dossier ou un fichier avec l’application du système : la coquille donne les fonctions au
//! démarrage, le cœur les appelle.

use std::path::Path;
use std::sync::OnceLock;

pub struct Opener {
    pub url: fn(&str) -> Result<(), String>,
    pub path: fn(&Path) -> Result<(), String>,
    /// Montre le fichier dans son dossier ; hors de Windows, `conversations::open_with_system` le fait par commande.
    #[cfg(windows)]
    pub reveal: fn(&Path) -> Result<(), String>,
}

static OPENER: OnceLock<Opener> = OnceLock::new();

pub fn install(opener: Opener) {
    let _ = OPENER.set(opener);
}

fn opener() -> Result<&'static Opener, String> {
    OPENER.get().ok_or_else(|| "aucune application pour l’ouvrir".to_string())
}

pub fn url(url: &str) -> Result<(), String> {
    (opener()?.url)(url)
}

pub fn path(path: &Path) -> Result<(), String> {
    (opener()?.path)(path)
}

#[cfg(windows)]
pub fn reveal(path: &Path) -> Result<(), String> {
    (opener()?.reveal)(path)
}
