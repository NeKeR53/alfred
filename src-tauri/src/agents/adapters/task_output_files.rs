//! Le fichier de sortie d’une tâche de fond, sans rien décider.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub(in crate::agents) async fn size(path: &Path) -> std::io::Result<u64> {
    Ok(tokio::fs::metadata(path).await?.len())
}

/// Les `limit` derniers octets du fichier, et vrai s’il en manque le début.
pub(in crate::agents) fn end(path: &Path, limit: u64) -> std::io::Result<(Vec<u8>, bool)> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let start = size.saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok((bytes, start > 0))
}
