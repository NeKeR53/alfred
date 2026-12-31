//! Ce que le poste dit à Alfred : son PATH, ses variables de session et les fichiers présents.

use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;

pub(in crate::functions) fn search_path() -> &'static str {
    crate::platform::programs::search_path()
}

/// Les variables de la session d’Alfred parmi `names`, quand elles ont une valeur lisible.
pub(in crate::functions) fn inherited(names: &[&str]) -> Vec<(String, String)> {
    names.iter().filter_map(|name| std::env::var(name).ok().map(|value| (name.to_string(), value))).collect()
}

pub(in crate::functions) fn session_has(name: &str) -> bool {
    std::env::var_os(name).is_some()
}

pub(in crate::functions) fn file_at(path: &Path) -> bool {
    path.is_file()
}

/// Le programme `name` du poste.
pub(in crate::functions) fn resolve(name: &str) -> AppResult<PathBuf> {
    crate::platform::programs::resolve(name)
}

/// `file`, liens suivis, reste sous `folder`.
pub(in crate::functions) fn leads_inside(file: &Path, folder: &Path) -> bool {
    crate::platform::programs::real(file).starts_with(crate::platform::programs::real(folder))
}

pub(in crate::functions) fn make_folder(folder: &Path) -> AppResult<()> {
    Ok(std::fs::create_dir_all(folder)?)
}

/// Le programme du nom donné, dans le PATH de connexion et les dossiers usuels.
pub(in crate::functions) fn find_program(name: &str) -> Option<PathBuf> {
    crate::platform::programs::resolve_program(name)
}

pub(in crate::functions) fn temp_dir() -> PathBuf {
    std::env::temp_dir()
}

/// Les variables de la session d’Alfred dont le nom commence par `prefix`.
pub(in crate::functions) fn inherited_starting(prefix: &str) -> Vec<(String, String)> {
    std::env::vars().filter(|(name, _)| name.starts_with(prefix)).collect()
}

pub(in crate::functions) fn uv() -> Option<PathBuf> {
    crate::platform::programs::uv()
}

/// Une variable de proxy est réglée parmi celles que `value` connaît.
pub(in crate::functions) fn names_proxy(value: impl Fn(&str) -> Option<String>) -> bool {
    crate::platform::git_network::env_proxy(value)
}

/// Le proxy que le système impose à cette adresse.
pub(in crate::functions) fn system_proxy_for(url: &str, no_proxy: Option<&str>) -> Option<String> {
    crate::platform::git_network::proxy_for(url, false, &crate::platform::git_network::system_proxy(), no_proxy)
}

/// La valeur d’une variable de la session d’Alfred.
pub(in crate::functions) fn session_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Charge moyenne de la dernière minute ; Windows n’en donne pas.
pub(in crate::functions) fn load_average() -> Option<f64> {
    #[cfg(unix)]
    {
        let mut load = [0f64; 3];
        // SAFETY : `getloadavg` écrit au plus 1 valeur dans le tableau donné.
        let read = unsafe { libc::getloadavg(load.as_mut_ptr(), 1) };
        (read == 1).then_some(load[0])
    }
    #[cfg(not(unix))]
    {
        None
    }
}
