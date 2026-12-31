//! Les variables d’environnement que la voix lit.

use std::ffi::OsString;

/// Le dossier personnel de l’utilisateur.
pub fn home_dir() -> Option<OsString> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
}

/// Les fils de calcul imposés par le banc d’essai ; la version livrée ignore la variable.
#[cfg(debug_assertions)]
pub fn bench_threads() -> Option<i32> {
    std::env::var("ALFRED_BANC_FILS").ok().and_then(|n| n.parse().ok())
}
