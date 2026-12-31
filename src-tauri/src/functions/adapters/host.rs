//! Ce que le poste dit à Alfred : son PATH, ses variables de session et les fichiers présents.

use std::path::Path;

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
