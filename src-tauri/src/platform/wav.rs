//! Les WAV mono 16 bits qu’Alfred écrit, lus par tranches.

/// Taille de l’en-tête écrit par hound pour du PCM 16 bits (sans bloc d’extension).
pub const WAV_HEADER: u64 = 44;

/// Lit les échantillons `[start, end)` d’un WAV mono 16 bits écrit par Alfred (même en cours d’écriture).
pub fn read_range(path: &std::path::Path, start: u64, end: u64) -> Result<Vec<f32>, String> {
    let mut file = std::fs::File::open(path).map_err(|error| crate::kernel::i18n::fr(format!("lecture du son impossible : {error}")))?;
    let available = file.metadata().map(|meta| meta.len().saturating_sub(WAV_HEADER) / 2).unwrap_or(0);
    let end = end.min(available);
    if end <= start {
        return Ok(Vec::new());
    }
    use std::io::{Read, Seek, SeekFrom};
    file.seek(SeekFrom::Start(WAV_HEADER + start * 2)).map_err(|error| error.to_string())?;
    let mut bytes = vec![0u8; ((end - start) * 2) as usize];
    file.read_exact(&mut bytes).map_err(|error| crate::kernel::i18n::fr(format!("lecture du son impossible : {error}")))?;
    Ok(bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect())
}
