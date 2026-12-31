//! Le presse-papiers du système. L’erreur est la sienne, telle qu’il la donne.

use std::path::Path;

pub(in crate::pill) fn put_text(text: &str) -> Result<(), String> {
    open()?.set_text(text).map_err(|error| error.to_string())
}

pub(in crate::pill) fn put_files<P: AsRef<Path>>(paths: &[P]) -> Result<(), String> {
    open()?.set().file_list(paths).map_err(|error| error.to_string())
}

fn open() -> Result<arboard::Clipboard, String> {
    arboard::Clipboard::new().map_err(|error| error.to_string())
}
