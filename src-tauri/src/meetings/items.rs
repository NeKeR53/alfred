//! Ce que la transcription d’une réunion reçoit de l’enregistrement.

use tokio::sync::oneshot;

use super::chunker::Chunk;

/// Ce que la transcription d’une réunion reçoit, dans l’ordre.
pub enum Item {
    /// Un morceau de son à transcrire.
    Audio(Chunk),
    /// Tout ce qui précède est traité : prévenir celui qui a demandé la coupe.
    Mark(oneshot::Sender<()>),
    /// L’écho a été reconnu après ce son : les passages du micro qui répètent la visio s’y retirent.
    Unsure { from_ms: u64, to_ms: u64 },
    /// La réponse dite par Alfred, à écrire en son nom.
    Said { start_ms: u64, end_ms: u64, text: String },
}

impl From<Chunk> for Item {
    fn from(chunk: Chunk) -> Self {
        Item::Audio(chunk)
    }
}
