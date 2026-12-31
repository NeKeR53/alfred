//! Les dates et tailles des fichiers d’une base, sans l’ouvrir.

use std::io::ErrorKind;
use std::path::Path;

use super::kept_json::Signature;

/// La base et son journal WAL : une écriture change l’un ou l’autre.
#[derive(Clone, PartialEq)]
pub(in crate::kernel) struct Stamp {
    base: Signature,
    journal: Option<Signature>,
}

impl Stamp {
    /// `None` : un fichier illisible, ou écrit à l’instant (l’écriture suivante pourrait porter la même date).
    pub(in crate::kernel) fn of(local_dir: &Path) -> Option<Self> {
        let known = |path: &Path| match std::fs::metadata(path) {
            Ok(known) => Signature::of(&known).filter(Signature::settled).map(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(None),
            Err(_) => None,
        };
        let base = local_dir.join("data.sqlite");
        Some(Self { base: known(&base)??, journal: known(&base.with_extension("sqlite-wal"))? })
    }
}
