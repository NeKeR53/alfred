//! Le fond de la grande vue (AP-124) : le flou du système et son voile, montés puis baissés d’un seul fondu.
//!
//! La fenêtre s’ouvre transparente et vide : elle ne se voit pas. Le fond monte seulement quand la page a son contenu
//! (`pill.drawn`), pendant que les feuilles apparaissent. À la fermeture, les feuilles et le fond s’effacent ensemble,
//! puis la fenêtre est détruite. Avant, le fond se montrait seul, à l’ouverture comme à la fermeture : un éclair.
//!
//! Le journal garde l’ordre des étapes et leurs temps : le défaut a été vu sur un poste Windows, pas ici.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use super::windows::OVERLAY;

/// La durée du fondu des feuilles (`--dur-base` de socle-ui).
const FADE: Duration = Duration::from_millis(200);
const FRAME: Duration = Duration::from_millis(16);
/// La page tarde : sa fenêtre, encore invisible, laisse passer les clics.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Elle ne dessinera plus rien : la vue se ferme et Alfred le dit. Le fond ne monte jamais sans elle.
const GIVE_UP: Duration = Duration::from_secs(5);

/// Ce que le système dessine derrière les feuilles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Veil {
    /// Flou, en unités du système (macOS). Windows n’en a qu’un, fixe : `0` l’éteint.
    pub blur: f32,
    /// Opacité du voile, et sa clarté.
    pub alpha: f32,
    pub white: f32,
}

/// Le fond à ce moment du fondu. `plain` : la transparence est coupée dans le système, un voile uni remplace le flou.
pub fn veil(level: f32, dark: bool, plain: bool) -> Veil {
    let level = level.clamp(0.0, 1.0);
    let (blur, alpha, white) = match (plain, dark) {
        // Un peu moins de flou que `HudWindow` : on devine les fenêtres de derrière, leur texte ne se lit pas.
        (false, false) => (32.0, 0.22, 1.0),
        (false, true) => (32.0, 0.35, 0.0),
        (true, false) => (0.0, 0.85, 0.95),
        (true, true) => (0.0, 0.85, 0.12),
    };
    Veil { blur: blur * level, alpha: alpha * level, white }
}

/// Part vite, arrive doucement.
fn eased(part: f32) -> f32 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

/// Hauteur du fond, de 0 à 1 (bits d’un `f32`).
static LEVEL: AtomicU32 = AtomicU32::new(0);
static DARK: AtomicBool = AtomicBool::new(false);
/// Un seul fondu à la fois : le dernier demandé.
static RUN: AtomicU64 = AtomicU64::new(0);
/// La fenêtre laisse passer les clics : sa page tardait.
static LATE: AtomicBool = AtomicBool::new(false);

/// Les étapes d’une ouverture ou d’une fermeture, avec leur temps depuis le début.
struct Steps {
    since: Instant,
    seen: Vec<(&'static str, u128)>,
}

static STEPS: Mutex<Option<Steps>> = Mutex::new(None);

fn steps() -> std::sync::MutexGuard<'static, Option<Steps>> {
    STEPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Commence le relevé d’une ouverture ou d’une fermeture.
pub fn begin() {
    *steps() = Some(Steps { since: Instant::now(), seen: Vec::new() });
}

pub fn mark(step: &'static str) {
    if let Some(steps) = steps().as_mut() {
        let at = steps.since.elapsed().as_millis();
        steps.seen.push((step, at));
    }
}

/// Écrit le relevé, une fois.
pub fn end(what: &str) {
    let Some(steps) = steps().take() else { return };
    log::info!("Grande vue, {what} : {}", told(&steps.seen));
}

fn told(seen: &[(&'static str, u128)]) -> String {
    seen.iter().map(|(step, at)| format!("{step} {at} ms")).collect::<Vec<_>>().join(", ")
}

/// La fenêtre vient d’être créée : son fond part de rien.
pub fn reset() {
    RUN.fetch_add(1, Ordering::Relaxed);
    LEVEL.store(0f32.to_bits(), Ordering::Relaxed);
    LATE.store(false, Ordering::Relaxed);
}

/// La page a son contenu : le fond monte. Redit quand le mode clair ou sombre change.
pub async fn drawn(app: &AppHandle, dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
    mark("page dessinée");
    if LATE.swap(false, Ordering::Relaxed) {
        let_through(app, false);
    }
    if fade(app, 1.0).await {
        mark(if plain() { "voile uni" } else { "flou en place" });
        end("ouverture");
    }
}

/// Pourquoi la vue est restée vide, en mots d’Alfred : seuls ceux-là vont au journal.
pub fn cause(said: &str) -> &'static str {
    match said {
        "render" => "la page a échoué en dessinant",
        "empty" => "la page n’a pas reçu le contenu à montrer",
        "state" => "la page n’a pas pu lire l’état de la pastille",
        _ => "cause inconnue",
    }
}

/// Attend la page. Elle tarde : les clics passent au travers. Elle ne vient pas : la vue se ferme.
pub async fn watch(app: &AppHandle) {
    let run = RUN.load(Ordering::Relaxed);
    let waits = || RUN.load(Ordering::Relaxed) == run && app.get_webview_window(OVERLAY).is_some();
    tokio::time::sleep(PATIENCE).await;
    if !waits() {
        return;
    }
    log::warn!("Grande vue : la page n’a encore rien dessiné en {} ms", PATIENCE.as_millis());
    LATE.store(true, Ordering::Relaxed);
    let_through(app, true);
    tokio::time::sleep(GIVE_UP - PATIENCE).await;
    if waits() {
        super::opening::failed("la page n’a rien dessiné en 5 s", "");
    }
}

fn let_through(app: &AppHandle, through: bool) {
    let Some(window) = app.get_webview_window(OVERLAY) else { return };
    if let Err(error) = window.set_ignore_cursor_events(through) {
        log::warn!("Clics de la grande vue inchangés : {error}");
    }
}

/// Mène le fond à cette hauteur. `false` : un autre fondu a pris la suite.
pub async fn fade(app: &AppHandle, to: f32) -> bool {
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    let from = f32::from_bits(LEVEL.load(Ordering::Relaxed));
    let still = (to - from).abs() < 0.001;
    let plain = plain();
    let since = Instant::now();
    loop {
        let part = if still { 1.0 } else { since.elapsed().as_secs_f32() / FADE.as_secs_f32() };
        let level = from + (to - from) * eased(part);
        if RUN.load(Ordering::Relaxed) != run {
            return false;
        }
        LEVEL.store(level.to_bits(), Ordering::Relaxed);
        paint(app, veil(level, DARK.load(Ordering::Relaxed), plain));
        if part >= 1.0 {
            return true;
        }
        tokio::time::sleep(FRAME).await;
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn alfred_veil(window: *mut std::ffi::c_void, blur: std::ffi::c_int, alpha: f64, white: f64);
    fn alfred_reduces_transparency() -> bool;
}

#[cfg(target_os = "macos")]
fn plain() -> bool {
    unsafe { alfred_reduces_transparency() }
}

#[cfg(target_os = "macos")]
fn paint(app: &AppHandle, veil: Veil) {
    let Some(window) = app.get_webview_window(OVERLAY) else { return };
    let held = window.clone();
    let _ = window.run_on_main_thread(move || {
        if let Some(handle) = held.ns_window().ok().filter(|handle| !handle.is_null()) {
            unsafe { alfred_veil(handle, veil.blur.round() as i32, veil.alpha.into(), veil.white.into()) };
        }
    });
}

#[cfg(windows)]
fn plain() -> bool {
    super::veil_windows::plain()
}

#[cfg(windows)]
fn paint(app: &AppHandle, veil: Veil) {
    let Some(window) = app.get_webview_window(OVERLAY) else { return };
    if let Ok(handle) = window.hwnd() {
        super::veil_windows::paint(handle.0 as _, veil);
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn plain() -> bool {
    true
}

#[cfg(not(any(target_os = "macos", windows)))]
fn paint(_app: &AppHandle, _veil: Veil) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_starts_and_ends_invisible() {
        for (dark, plain) in [(false, false), (true, false), (false, true), (true, true)] {
            let gone = veil(0.0, dark, plain);
            assert_eq!((gone.blur, gone.alpha), (0.0, 0.0));
            let mut last = gone;
            for step in 1..=10 {
                let next = veil(step as f32 / 10.0, dark, plain);
                assert!(next.alpha > last.alpha && next.blur >= last.blur, "un seul fondu, sans retour");
                assert_eq!(next.white, last.white, "aucune teinte intermédiaire");
                last = next;
            }
        }
        assert!(veil(1.0, false, false).alpha < 0.5, "on devine ce qu’il y a derrière");
        assert_eq!(veil(1.0, false, true).blur, 0.0, "transparence coupée : un voile uni");
        assert_eq!((eased(0.0), eased(1.0), eased(4.0)), (0.0, 1.0, 1.0));
    }

    #[test]
    fn the_journal_tells_the_steps_in_order() {
        assert_eq!(told(&[("fenêtre créée", 31), ("page dessinée", 240)]), "fenêtre créée 31 ms, page dessinée 240 ms");
    }
}
