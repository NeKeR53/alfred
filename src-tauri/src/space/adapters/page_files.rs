//! Les fichiers des pages et des icônes d’un module.

use std::fs;
use std::io;
use std::path::Path;

pub(in crate::space) fn has_folder_entry(module_dir: &Path, name: &str) -> bool {
    module_dir.join(name).exists()
}

pub(in crate::space) fn remove_module(module_dir: &Path) -> io::Result<()> {
    fs::remove_dir_all(module_dir)
}

/// Le dossier des icônes dans un module.
pub(in crate::space) fn icons_folder() -> &'static str {
    crate::platform::section_icons::ICONS_DIR
}

/// Écrit l’image `icon` (chemin dans le module), dans le dossier des icônes.
pub(in crate::space) fn write_icon(module_dir: &Path, icon: &str, content: &[u8]) -> io::Result<()> {
    fs::create_dir_all(module_dir.join(icons_folder()))?;
    fs::write(module_dir.join(icon), content)
}

/// Le code d’une page ou d’une fonction.
pub(in crate::space) fn code(file: &Path) -> io::Result<String> {
    fs::read_to_string(file)
}

/// L’empreinte du code d’un module.
pub(in crate::space) fn module_print(module_dir: &Path) -> String {
    crate::platform::files::code_fingerprint(module_dir)
}

pub(in crate::space) fn names_image(icon: &str) -> bool {
    crate::platform::section_icons::is_image(icon)
}

/// L’adresse `data:` d’une icône image du module.
pub(in crate::space) fn icon_data_url(module_dir: &Path, icon: &str) -> Result<String, String> {
    crate::platform::section_icons::data_url(module_dir, icon)
}

/// Efface un fichier au mieux ; un échec est noté au journal.
pub(in crate::space) fn discard(path: &Path) {
    crate::kernel::adapters::best_effort::remove_file(path);
}
