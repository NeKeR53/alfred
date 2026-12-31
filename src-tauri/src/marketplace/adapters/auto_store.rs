//! `.alfred/module-updates.json` : le résultat de la dernière mise à jour automatique.

use std::fs;
use std::io;

use crate::kernel::space::Space;

const AUTO_FILE: &str = "module-updates.json";

pub(in crate::marketplace) fn text(space: &Space) -> Option<String> {
    fs::read_to_string(space.local_dir().join(AUTO_FILE)).ok()
}

pub(in crate::marketplace) fn write(space: &Space, text: &str) -> io::Result<()> {
    fs::create_dir_all(space.local_dir())?;
    fs::write(space.local_dir().join(AUTO_FILE), text)
}
