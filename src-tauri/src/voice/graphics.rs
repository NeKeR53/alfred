//! La carte graphique de l’ordinateur : la voix d’Alfred en a besoin pour parler sans attendre.
//!
//! Mesuré sans elle : une phrase courte demande plus de 80 s de calcul au processeur. Sur ces ordinateurs, la voix du
//! système est le réglage de départ ; un choix déjà fait ne change jamais.

use super::config::{TTS_QWEN, TTS_SYSTEM};

/// Mémoire propre à la carte, au moins (Mo) : le modèle de la voix en prend 2 016. Une puce intégrée au processeur n’en
/// a presque pas.
#[cfg(any(windows, test))]
const MIN_MEMORY_MB: u64 = 3_000;

/// Une carte vue par Windows.
#[cfg(any(windows, test))]
struct Adapter {
    /// Carte simulée par le processeur (« Microsoft Basic Render Driver »).
    software: bool,
    memory_mb: u64,
}

#[cfg(any(windows, test))]
fn strong_enough(adapters: &[Adapter]) -> bool {
    adapters.iter().any(|adapter| !adapter.software && adapter.memory_mb >= MIN_MEMORY_MB)
}

/// La voix d’Alfred parle-t-elle sans attendre sur cet ordinateur ? Lu une fois : la carte ne change pas en route.
pub fn fits_alfred_voice() -> bool {
    static FITS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FITS.get_or_init(|| qwentts_sys::available() && has_card())
}

/// Les Mac pris en charge ont tous une puce graphique qui suffit.
#[cfg(not(windows))]
fn has_card() -> bool {
    true
}

#[cfg(windows)]
fn has_card() -> bool {
    match adapters() {
        Ok(adapters) => strong_enough(&adapters),
        Err(error) => {
            // Une lecture impossible n’est pas une absence : le réglage de départ reste celui de toujours.
            log::warn!("[voix] cartes graphiques illisibles : {error}");
            true
        }
    }
}

#[cfg(windows)]
fn adapters() -> windows::core::Result<Vec<Adapter>> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND};
    // SAFETY : interfaces COM rendues par DXGI, libérées avec leur valeur ; aucun pointeur gardé.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut found = Vec::new();
        loop {
            let adapter = match factory.EnumAdapters1(found.len() as u32) {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => return Ok(found),
                Err(error) => return Err(error),
            };
            let desc = adapter.GetDesc1()?;
            found.push(Adapter {
                software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
                memory_mb: desc.DedicatedVideoMemory as u64 / (1024 * 1024),
            });
        }
    }
}

/// La voix qui sert : celle des réglages, sauf la voix d’Alfred quand elle n’est ni téléchargée, ni demandée, et que
/// l’ordinateur n’a pas la carte qu’il lui faut. Les réglages enregistrés ne sont jamais réécrits.
pub fn backend_in_use(stored: &str, installed: bool, wanted: bool, fits: bool) -> &str {
    if stored == TTS_QWEN && !installed && !wanted && !fits { TTS_SYSTEM } else { stored }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_card_with_its_own_memory_counts() {
        let card = |software, memory_mb| Adapter { software, memory_mb };
        assert!(!strong_enough(&[]));
        // Puce intégrée, puis carte simulée.
        assert!(!strong_enough(&[card(false, 128), card(true, 8_000)]));
        assert!(strong_enough(&[card(false, 128), card(false, 8_000)]));
    }

    #[test]
    fn the_system_voice_is_the_default_without_a_card_and_a_choice_never_changes() {
        // Jamais touché, sans carte : la voix du système. Avec une carte : comme avant.
        assert_eq!(backend_in_use(TTS_QWEN, false, false, false), TTS_SYSTEM);
        assert_eq!(backend_in_use(TTS_QWEN, false, false, true), TTS_QWEN);
        // Déjà téléchargée, ou demandée : la voix d’Alfred reste, même sans carte.
        assert_eq!(backend_in_use(TTS_QWEN, true, false, false), TTS_QWEN);
        assert_eq!(backend_in_use(TTS_QWEN, false, true, false), TTS_QWEN);
        for (fits, choice) in [(true, "kokoro"), (false, "kokoro"), (true, TTS_SYSTEM), (false, TTS_SYSTEM)] {
            assert_eq!(backend_in_use(choice, false, false, fits), choice);
        }
    }

    /// Windows répond, sur une machine avec ou sans carte.
    #[cfg(windows)]
    #[test]
    fn windows_lists_its_graphics_cards() {
        for adapter in adapters().unwrap() {
            println!("carte : simulée {}, {} Mo", adapter.software, adapter.memory_mb);
        }
    }
}
