//! L’empreinte du code d’un module sur le disque.

use std::path::{Path, PathBuf};

/// Sans les fichiers `skipped` (chemins complets).
pub(in crate::studio) fn without(module_dir: &Path, skipped: &[PathBuf]) -> String {
    crate::platform::files::code_fingerprint_without(module_dir, skipped)
}
