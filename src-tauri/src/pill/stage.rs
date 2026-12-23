//! La scène de la pastille (AP-103) : une fenêtre transparente, de taille fixe, posée autour de l’icône d’Alfred près de
//! l’heure. Le système dit où est la barre et l’icône ; la page y dessine (`Companion` de socle-ui).
//!
//! - **Dans la barre**, à gauche de l’icône, quand la place suffit ; sinon **au-dessus** (au-dessous sur le Mac) : barre
//!   masquée, icône rangée dans « ^ », autre écran, menu Démarrer ouvert, trop d’applications ouvertes.
//! - Rien à dire : la fenêtre se cache, sans se fermer. Il ne reste que l’icône.
//! - Hors de ce qu’Alfred montre, les clics traversent la fenêtre. Elle ne prend le clavier que pour la saisie.
//! - Tant qu’elle est là, et seulement là, une ronde suit le pointeur, garde la fenêtre devant la barre de Windows et
//!   relit la place, qui peut changer (autre échelle, icônes voisines, barre masquée).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::windows::PILL;

/// La place, vers la fenêtre de la pastille.
pub const PLACE_EVENT: &str = "pill:place";
/// La souris a quitté les zones de la pastille, ou y revient : la page, traversée par les clics, ne le voit pas.
const POINTER_EVENT: &str = "pill:pointer";

/// Place de l’icône dans la fenêtre, en pixels CSS : `CompanionPlace` de socle-ui.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// La fenêtre est à l’écran : la page montre son contenu dès cet instant, ses animations se voient entières.
    pub visible: bool,
    pub layout: Layout,
    pub side: Side,
    pub x: f64,
    pub y: f64,
    pub bar: f64,
    pub room: f64,
    pub width: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    Inline,
    Outside,
}

/// Bord de l’écran qui porte la barre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Bottom,
    Top,
}

/// Rectangle dans l’unité du système : pixels sous Windows, points sur le Mac.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    fn holds(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Ce que le système dit de sa barre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// L’écran où l’on travaille : celui du pointeur.
    pub screen: Rect,
    /// Unités du système pour un pixel CSS.
    pub scale: f64,
    pub side: Side,
    /// Épaisseur de la barre ; 0 : cachée.
    pub thickness: f64,
    /// Centre de l’icône ; `None` : elle ne se voit pas dans cette barre.
    pub icon: Option<f64>,
    /// Bord gauche de la place libre.
    pub free: f64,
    /// Le système refuse une fenêtre dans sa barre en ce moment.
    pub refused: bool,
}

/// La scène, en pixels CSS : la pastille la plus longue tient à gauche de l’icône, un éventail d’agents à droite.
const LEFT: f64 = 460.0;
const RIGHT: f64 = 240.0;
const HEIGHT: f64 = 720.0;
/// Il faut cette place dans la barre pour y écrire ; en dessous, le texte sort.
const MIN_ROOM: f64 = 170.0;
/// Sans icône visible, Alfred parle dans le coin, près de l’heure.
const CORNER: f64 = 60.0;

/// La fenêtre, et la place de l’icône dedans.
pub fn stage(bar: &Bar) -> (Rect, Place) {
    let (screen, scale) = (bar.screen, bar.scale);
    let icon = bar.icon.unwrap_or(screen.right() - CORNER * scale);
    let left = (icon - LEFT * scale).max(screen.x).round();
    let right = (icon + RIGHT * scale).min(screen.right()).round();
    let height = (HEIGHT * scale).min(screen.height).round();
    let top = match bar.side {
        Side::Bottom => screen.bottom() - height,
        Side::Top => screen.y,
    };
    let room = (icon - bar.free.max(screen.x)).max(0.0) / scale;
    let inline = bar.icon.is_some() && bar.thickness > 0.0 && room >= MIN_ROOM && !bar.refused;
    let thickness = bar.thickness / scale;
    // Sans barre, un éventail part d’un peu plus loin que le bord.
    let from_edge = if thickness > 0.0 { thickness / 2.0 } else { 24.0 };
    let place = Place {
        visible: true,
        layout: if inline { Layout::Inline } else { Layout::Outside },
        side: bar.side,
        x: (icon - left) / scale,
        y: match bar.side {
            Side::Bottom => height / scale - from_edge,
            Side::Top => from_edge,
        },
        bar: thickness,
        room,
        width: (right - left) / scale,
    };
    (Rect { x: left, y: top, width: right - left, height }, place)
}

/// Une zone où la souris agit, en pixels CSS dans la fenêtre.
pub type Zone = Rect;

/// L’état de la scène.
struct Stage {
    /// Posée à l’écran.
    shown: bool,
    window: Rect,
    scale: f64,
    place: Option<Place>,
    /// Ce que la page montre, là où la souris agit.
    zones: Vec<Zone>,
    /// L’icône dans la barre : le survol y dure.
    icon: Option<Rect>,
}

impl Stage {
    fn over(&self, at: (f64, f64)) -> bool {
        let inside = ((at.0 - self.window.x) / self.scale, (at.1 - self.window.y) / self.scale);
        self.zones.iter().any(|zone| zone.holds(inside))
    }

    fn near(&self, at: (f64, f64)) -> bool {
        self.over(at) || self.icon.is_some_and(|icon| icon.holds(at))
    }
}

static STAGE: Mutex<Stage> =
    Mutex::new(Stage { shown: false, window: Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }, scale: 1.0, place: None, zones: Vec::new(), icon: None });
static WATCHED: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, Stage> {
    STAGE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// La place connue, pour une page qui se charge.
pub fn place() -> Option<Place> {
    state().place
}

/// La page dit où la souris agit.
pub fn set_zones(zones: Vec<Zone>) {
    state().zones = zones;
}

/// Le pointeur est sur la pastille, ou sur l’icône à côté d’elle.
pub fn pointed_at() -> bool {
    let state = state();
    state.shown && state.near(native::pointer().0)
}

/// La scène est-elle à l’écran ?
pub fn shown() -> bool {
    state().shown
}

/// Lit la place, y met la fenêtre et la montre, sans prendre le clavier. À appeler hors du fil principal.
pub fn show(app: &AppHandle) {
    let Some(window) = app.get_webview_window(PILL) else { return };
    let Some(bar) = native::read(app, true) else {
        log::warn!("Barre du système illisible : la pastille ne se montre pas");
        return;
    };
    put(&window, &bar, true);
    // Refermée pendant cette lecture : personne ne la cachait, elle n’était pas encore à l’écran.
    if !super::wants_window() {
        return hide(app);
    }
    if !WATCHED.swap(true, Ordering::Relaxed) {
        let app = app.clone();
        super::background(async move { watch(app).await });
    }
}

/// Met la fenêtre à sa place. `opens` : elle s’ouvre ; sinon elle suit la barre, si elle est toujours à l’écran. L’ordre
/// part sous le même verrou que l’état : une fermeture arrivée pendant la lecture de la barre passe après, jamais avant.
fn put(window: &tauri::WebviewWindow, bar: &Bar, opens: bool) {
    let mut state = state();
    let Some((frame, place, changed)) = state.settle(bar, opens) else { return };
    native::place(window, Some(frame));
    drop(state);
    if changed {
        tell(place);
    }
}

impl Stage {
    /// Garde la place lue ; rend `None` si la fenêtre s’est cachée entre-temps.
    fn settle(&mut self, bar: &Bar, opens: bool) -> Option<(Rect, Place, bool)> {
        if !opens && !self.shown {
            return None;
        }
        let (frame, place) = stage(bar);
        let changed = self.place != Some(place);
        let half = 18.0 * bar.scale;
        self.icon = bar.icon.filter(|_| bar.thickness > 0.0).map(|icon| Rect {
            x: icon - half,
            y: if bar.side == Side::Top { bar.screen.y } else { bar.screen.bottom() - bar.thickness },
            width: 2.0 * half,
            height: bar.thickness,
        });
        (self.window, self.scale, self.place, self.shown) = (frame, bar.scale, Some(place), true);
        Some((frame, place, changed))
    }
}

fn tell(place: Place) {
    if let Some(state) = super::shared() {
        state.emit(PLACE_EVENT, serde_json::to_value(place).unwrap_or_default());
    }
}

/// Cache la fenêtre, sans la fermer.
pub fn hide(app: &AppHandle) {
    let place = {
        let mut state = state();
        if !state.shown {
            return;
        }
        state.shown = false;
        state.zones.clear();
        // Sous le verrou, comme `put` : les deux ordres partent dans l’ordre de l’état.
        if let Some(window) = app.get_webview_window(PILL) {
            native::place(&window, None);
        }
        state.place.as_mut().map(|place| {
            place.visible = false;
            *place
        })
    };
    if let Some(place) = place {
        tell(place);
    }
}

/// Un écart de pointeur ou un bouton se voit en deux images.
const TICK: Duration = Duration::from_millis(40);
/// La place se relit deux fois par seconde.
const REREAD: u32 = 12;
/// Le pointeur a quitté l’icône et la pastille depuis ce nombre de tours : le survol est fini.
const LEFT_AFTER: u32 = 6;

/// La ronde, tant que la scène est là.
async fn watch(app: AppHandle) {
    let (mut catching, mut away, mut turn) = (None, 0, 0u32);
    loop {
        tokio::time::sleep(TICK).await;
        let Some(window) = app.get_webview_window(PILL) else { break };
        let (over, near) = {
            let state = state();
            if !state.shown {
                break;
            }
            let (at, _) = native::pointer();
            (state.over(at), state.near(at))
        };
        // Un bouton tenu garde la souris : un texte se sélectionne jusque hors de la bulle.
        if catching != Some(over) && !(catching == Some(true) && native::pointer().1) {
            catching = Some(over);
            let _ = window.set_ignore_cursor_events(!over);
            if let Some(state) = super::shared() {
                state.emit(POINTER_EVENT, serde_json::json!({ "away": !over }));
            }
        }
        native::keep_in_front(&window);
        away = if near { 0 } else { away + 1 };
        if away == LEFT_AFTER {
            super::hovered(false);
        }
        turn += 1;
        if turn % REREAD == 0 {
            let app = app.clone();
            let read = tokio::task::spawn_blocking(move || native::read(&app, false)).await;
            // Elle a pu se cacher pendant la lecture : `put` ne la remontre pas.
            if let Ok(Some(bar)) = read {
                put(&window, &bar, false);
            }
        }
    }
    WATCHED.store(false, Ordering::Relaxed);
    // Remontrée pendant que la ronde finissait.
    if shown() && !WATCHED.swap(true, Ordering::Relaxed) {
        Box::pin(watch(app)).await;
    }
}

/// Le pointeur arrive sur l’icône. Il y reste un instant : Alfred dit ce qu’il fait.
pub fn pointed(icon: Rect) {
    const REST: Duration = Duration::from_millis(300);
    super::background(async move {
        tokio::time::sleep(REST).await;
        if icon.holds(native::pointer().0) {
            super::hovered(true);
        }
    });
}

#[cfg(target_os = "macos")]
#[path = "stage_mac.rs"]
mod native;
#[cfg(windows)]
#[path = "stage_windows.rs"]
mod native;
#[cfg(not(any(target_os = "macos", windows)))]
mod native {
    use super::*;

    pub fn read(_app: &AppHandle, _fresh: bool) -> Option<Bar> {
        None
    }
    pub fn place(_window: &tauri::WebviewWindow, _frame: Option<Rect>) {}
    pub fn pointer() -> ((f64, f64), bool) {
        ((0.0, 0.0), false)
    }
    pub fn keep_in_front(_window: &tauri::WebviewWindow) {}
    pub fn idle() -> Duration {
        Duration::ZERO
    }
    pub fn noticed() -> bool {
        false
    }
    #[cfg_attr(test, allow(dead_code))]
    pub fn full_screen(_app: &AppHandle) -> bool {
        false
    }
}

/// Depuis quand ni souris ni clavier n’ont bougé.
pub fn idle() -> Duration {
    native::idle()
}

pub use native::noticed;

/// Une autre application occupe tout l’écran où l’on travaille : un film, une présentation, un partage. À appeler hors du
/// fil principal.
#[cfg(not(test))]
pub fn full_screen() -> bool {
    super::APP.get().is_some_and(native::full_screen)
}

/// Dans les tests, ce que [`pretend_full_screen`] a posé.
#[cfg(test)]
pub fn full_screen() -> bool {
    FULL_SCREEN.load(Ordering::Relaxed)
}

#[cfg(test)]
static FULL_SCREEN: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
pub fn pretend_full_screen(covered: bool) {
    FULL_SCREEN.store(covered, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(scale: f64) -> Bar {
        let (width, height) = (1920.0, 1080.0);
        Bar {
            screen: Rect { x: 0.0, y: 0.0, width, height },
            scale,
            side: Side::Bottom,
            thickness: 48.0 * scale,
            icon: Some(width - 180.0 * scale),
            free: 1200.0,
            refused: false,
        }
    }

    /// L’icône garde sa place sous la pastille, au pixel près, à chaque échelle.
    #[test]
    fn the_stage_surrounds_the_icon_at_every_scale() {
        for scale in [1.0, 1.25, 1.5] {
            let bar = windows(scale);
            let (frame, place) = stage(&bar);
            assert_eq!(place.layout, Layout::Inline, "{scale}");
            assert!((frame.x + place.x * scale - bar.icon.unwrap()).abs() < 1e-6);
            assert!((frame.y + place.y * scale - (1080.0 - 24.0 * scale)).abs() < 1e-6, "au milieu de la barre");
            assert_eq!((frame.right(), frame.bottom()), (1920.0, 1080.0), "jamais hors de l’écran");
            assert!((place.width * scale - frame.width).abs() < 1e-6);
            assert_eq!([frame.x, frame.y, frame.width, frame.height].map(f64::fract), [0.0; 4], "des pixels entiers");
            assert!((place.bar - 48.0).abs() < 1e-6);
        }
    }

    /// Dans la barre si possible ; sinon au-dessus, sans rien demander.
    /// La fenêtre se cache pendant que la ronde lit la barre : la place lue ne la remontre pas, vide.
    #[test]
    fn a_place_read_too_late_does_not_show_the_window_again() {
        let mut stage = Stage { shown: false, window: Rect::default(), scale: 1.0, place: None, zones: Vec::new(), icon: None };
        assert!(stage.settle(&windows(1.0), true).is_some() && stage.shown);
        assert!(stage.settle(&windows(1.25), false).is_some_and(|(.., changed)| changed), "ouverte, elle suit la barre");
        stage.shown = false;
        assert_eq!(stage.settle(&windows(1.5), false), None);
        assert!(!stage.shown && stage.scale == 1.25, "rien n’a changé");
    }

    #[test]
    fn the_text_leaves_the_bar_when_it_cannot_stay() {
        let layout = |bar: Bar| stage(&bar).1.layout;
        let bar = windows(1.0);
        assert_eq!(layout(bar), Layout::Inline);
        assert_eq!(layout(Bar { free: bar.icon.unwrap() - 100.0, ..bar }), Layout::Outside, "trop d’applications ouvertes");
        assert_eq!(layout(Bar { refused: true, ..bar }), Layout::Outside, "menu Démarrer ouvert");
        let (_, hidden) = stage(&Bar { thickness: 0.0, ..bar });
        assert_eq!((hidden.layout, hidden.bar), (Layout::Outside, 0.0), "barre masquée");
        let (frame, corner) = stage(&Bar { icon: None, ..bar });
        assert_eq!((corner.layout, frame.x + corner.x), (Layout::Outside, 1860.0), "icône rangée : dans le coin");
    }

    /// Mac : sous la barre des menus, depuis le haut de l’écran.
    #[test]
    fn on_a_mac_the_stage_hangs_from_the_menu_bar() {
        let bar = Bar {
            screen: Rect { x: -1512.0, y: 100.0, width: 1512.0, height: 982.0 },
            scale: 1.0,
            side: Side::Top,
            thickness: 33.0,
            icon: Some(-426.0),
            free: -663.5,
            refused: false,
        };
        let (frame, place) = stage(&bar);
        assert_eq!((frame.y, frame.x + place.x, place.y, place.side), (100.0, -426.0, 16.5, Side::Top));
        assert_eq!(place.layout, Layout::Inline);
        assert_eq!(place.room, 237.5, "jusqu’à l’encoche");
    }
}
