//! Ouvrir une adresse, un dossier ou un fichier avec l’application du système : la coquille donne les fonctions au
//! démarrage, le cœur les appelle.

use std::path::Path;
use std::sync::OnceLock;

use crate::error::{AppError, AppResult};

pub struct Opener {
    pub url: fn(&str) -> Result<(), String>,
    pub path: fn(&Path) -> Result<(), String>,
    /// Montre le fichier dans son dossier ; hors de Windows, `open_with_system` le fait par commande.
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

/// Extensions qu’ouvrir revient à exécuter : programmes, scripts, paquets d’installation, raccourcis.
const RUNNABLE: [&str; 44] = [
    "app", "command", "tool", "terminal", "sh", "bash", "zsh", "csh", "ksh", "fish", "py", "pl", "rb", "php",
    "scpt", "scptd", "applescript", "workflow", "action", "pkg", "mpkg", "dmg", "jar", "exe", "bat", "cmd", "com",
    "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "lnk", "scr", "url", "webloc", "inetloc", "fileloc",
    "desktop", "appimage", "mobileconfig",
];

/// Ouvrir ce chemin lancerait du code : un lien cité par un agent ne doit pas pouvoir le faire d’un clic.
pub(crate) fn runs_when_opened(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
    if extension.as_deref().is_some_and(|extension| {
        RUNNABLE.contains(&extension)
            || matches!(extension, "bundle" | "framework" | "plugin" | "prefpane" | "kext" | "osax" | "qlgenerator")
    }) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(path) {
            return metadata.is_file() && metadata.permissions().mode() & 0o111 != 0;
        }
    }
    false
}

pub(crate) fn open_with_system(path: &Path, reveal: bool) -> AppResult<()> {
    if !path.exists() {
        return Err(AppError::new(format!("Fichier introuvable : {}", path.display())));
    }
    // Un fichier qui s’exécuterait est montré dans le Finder (ou l’Explorateur) au lieu d’être ouvert.
    let reveal = reveal || runs_when_opened(path);
    // Sous Windows, `explorer "/select,C:\dossier avec espace\a.pdf"` ouvre « Documents » au lieu du fichier, et un
    // chemin à barres obliques échoue : le Shell est appelé directement (SHOpenFolderAndSelectItems, ShellExecuteW).
    #[cfg(target_os = "windows")]
    {
        let opened = if reveal {
            crate::host_open::reveal(path)
        } else {
            crate::host_open::path(path)
        };
        opened.map_err(|error| AppError::new(format!("Impossible d’ouvrir le fichier : {error}")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut command;
        #[cfg(target_os = "macos")]
        {
            command = std::process::Command::new("open");
            if reveal {
                command.arg("-R");
            }
            command.arg(path);
        }
        #[cfg(not(target_os = "macos"))]
        {
            command = std::process::Command::new("xdg-open");
            command.arg(if reveal { path.parent().unwrap_or(path) } else { path });
        }
        command.spawn().map_err(|error| AppError::new(format!("Impossible d’ouvrir le fichier : {error}")))?;
        Ok(())
    }
}
