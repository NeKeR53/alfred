//! Les voix demandées qui n’ont pas pu servir.

use std::sync::{Mutex, PoisonError};

/// Les voix demandées qui n’ont pas pu servir à leur dernière phrase.
static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn failed(id: &str) -> bool {
    FAILED.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|known| known == id)
}

/// Une phrase demandée avec la voix `id` vient d’être dite : `served`, avec elle.
pub fn told_with(id: &str, served: bool) {
    let mut failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    failed.retain(|known| known != id);
    if !served {
        failed.push(id.to_string());
    }
}
