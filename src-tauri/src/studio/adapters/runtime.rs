//! L’environnement d’exécution des pages : relu sur le disque en développement, embarqué dans la release.

#[cfg(not(debug_assertions))]
static RUNTIME: include_dir::Dir<'static> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/runtime");

// Sert seulement à la release : le développement relit le disque. Cargo ne sait pas limiter une dépendance à un profil,
// et la signalerait comme inutilisée.
#[cfg(debug_assertions)]
use include_dir as _;

/// En développement l’environnement d’exécution est relu sur le disque : le reconstruire ne demande pas de
/// recompiler Rust.
pub(in crate::studio) fn file(path: &str) -> Option<Vec<u8>> {
    #[cfg(debug_assertions)]
    {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join(path)).ok()
    }
    #[cfg(not(debug_assertions))]
    {
        RUNTIME.get_file(path).map(|file| file.contents().to_vec())
    }
}
