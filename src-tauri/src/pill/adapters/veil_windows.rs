//! Le fond de la grande vue sous Windows (AP-124).
//!
//! Avant : l’acrylique de `DWMWA_SYSTEMBACKDROP_TYPE`. Windows 11 le remplace par un gris uni dès que la fenêtre n’est pas
//! active, et Windows refuse souvent d’activer une fenêtre ouverte sans clic. Mica ne montre que le fond d’écran, pas les
//! fenêtres. Ici : le flou de `SetWindowCompositionAttribute`, qui reste avec ou sans le clavier et accepte une teinte.
//! Cette fonction n’est pas documentée ; absente, la fenêtre reste transparente.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;

use windows_sys::core::{s, BOOL};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};

use crate::pill::veil::Veil;

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    /// `0xAABBGGRR`
    color: u32,
    animation: u32,
}

#[repr(C)]
struct CompositionAttribute {
    attribute: u32,
    data: *mut c_void,
    size: usize,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: u32 = 2;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
/// La couleur de `AccentPolicy` compte.
const USES_COLOR: u32 = 2;

type SetComposition = unsafe extern "system" fn(HWND, *mut CompositionAttribute) -> BOOL;

fn set_composition() -> Option<SetComposition> {
    static FOUND: OnceLock<Option<SetComposition>> = OnceLock::new();
    *FOUND.get_or_init(|| unsafe {
        let user32 = GetModuleHandleA(s!("user32.dll"));
        let found = GetProcAddress(user32, s!("SetWindowCompositionAttribute"));
        if found.is_none() {
            log::warn!("Grande vue : ce Windows n’a pas de flou à donner");
        }
        found.map(|found| std::mem::transmute::<unsafe extern "system" fn() -> isize, SetComposition>(found))
    })
}

/// L’état et la couleur que Windows attend pour ce fond.
fn accent(veil: Veil) -> (u32, u32) {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u32;
    let (alpha, white) = (byte(veil.alpha), byte(veil.white));
    let state = match (veil.blur > 0.0, alpha) {
        (true, _) => ACCENT_ENABLE_BLURBEHIND,
        (false, 0) => ACCENT_DISABLED,
        (false, _) => ACCENT_ENABLE_TRANSPARENTGRADIENT,
    };
    (state, alpha << 24 | white << 16 | white << 8 | white)
}

pub fn paint(window: HWND, veil: Veil) {
    let Some(set) = set_composition() else { return };
    let (state, color) = accent(veil);
    let mut policy = AccentPolicy { state, flags: USES_COLOR, color, animation: 0 };
    let mut asked = CompositionAttribute {
        attribute: WCA_ACCENT_POLICY,
        data: (&raw mut policy).cast(),
        size: std::mem::size_of::<AccentPolicy>(),
    };
    unsafe { set(window, &mut asked) };
}

/// Windows ne dessine plus de transparence : réglage « Effets de transparence » coupé, économie d’énergie, bureau à
/// distance. Le flou serait un aplat gris : un voile uni le remplace.
pub fn plain() -> bool {
    use windows::UI::ViewManagement::UISettings;
    match UISettings::new().and_then(|settings| settings.AdvancedEffectsEnabled()) {
        Ok(enabled) => !enabled,
        Err(error) => {
            log::warn!("Grande vue : réglage de transparence illisible, flou gardé : {error}");
            false
        }
    }
}

/// La fenêtre qui avait le clavier avant la grande vue.
static BEFORE: AtomicIsize = AtomicIsize::new(0);

/// Avant de montrer la fenêtre : Windows n’ajoute pas son animation d’ouverture à celle d’Alfred.
pub fn opening(window: HWND) {
    let off: BOOL = 1;
    let size = std::mem::size_of::<BOOL>() as u32;
    let refused = unsafe { DwmSetWindowAttribute(window, DWMWA_TRANSITIONS_FORCEDISABLED as u32, (&raw const off).cast(), size) };
    if refused != 0 {
        log::warn!("Grande vue : animation de Windows gardée ({refused:#x})");
    }
    BEFORE.store(unsafe { GetForegroundWindow() } as isize, Ordering::Relaxed);
}

/// Avant de détruire la fenêtre : le clavier revient à celle d’avant. Sinon, Windows choisit la prochaine fenêtre
/// d’Alfred, et l’application passe devant sans demande.
pub fn closing(window: HWND) {
    let before = BEFORE.swap(0, Ordering::Relaxed) as HWND;
    unsafe {
        if GetForegroundWindow() == window && !before.is_null() && IsWindow(before) != 0 {
            SetForegroundWindow(before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_gets_a_blur_or_a_plain_veil() {
        assert_eq!(accent(Veil { blur: 32.0, alpha: 1.0, white: 1.0 }), (ACCENT_ENABLE_BLURBEHIND, 0xffff_ffff));
        assert_eq!(accent(Veil { blur: 0.0, alpha: 0.5, white: 0.0 }), (ACCENT_ENABLE_TRANSPARENTGRADIENT, 0x8000_0000));
        assert_eq!(accent(Veil { blur: 0.0, alpha: 0.0, white: 1.0 }).0, ACCENT_DISABLED);
    }
}
