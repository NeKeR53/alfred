//! `.alfred/update-policy.json`, sur le disque de l’espace.

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::kernel::space::Space;

const SPACE_FILE: &str = "update-policy.json";

pub(in crate::marketplace) fn path(space: &Space) -> PathBuf {
    space.local_dir().join(SPACE_FILE)
}

pub(in crate::marketplace) fn text(space: &Space) -> io::Result<String> {
    fs::read_to_string(path(space))
}

pub(in crate::marketplace) fn write(space: &Space, text: &str) -> io::Result<()> {
    fs::create_dir_all(space.local_dir())?;
    fs::write(path(space), text)
}
