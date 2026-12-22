//! Fenêtres de la pastille (AP-2) et du calque « Montre-moi » (AP-4).
//!
//! - **Pastille** : transparente, sans bordure ni ombre, toujours au premier plan, hors de la barre des tâches, sur
//!   tous les bureaux (sous macOS, aussi par-dessus une app en plein écran), en bas au centre de l’écran actif (celui du pointeur). Elle s’ouvre **sans prendre le focus** :
//!   la dictée ne le vole pas à l’app en cours. Seule la saisie au clavier le lui donne. Sa taille suit son contenu
//!   (`pill.resize`) : la barre où l’on parle garde sa place, le reste grandit de l’autre côté. L’utilisateur la prend
//!   n’importe où et la pose où il veut (AP-50) : elle y reste, et y revient à la prochaine ouverture, sur cet écran.
//!   Posée dans la moitié haute, elle grandit vers le bas et l’ordre s’inverse (AP-58).
//! - **Calque** : plein écran sur l’écran actif, transparent, avec l’effet de flou du système (macOS : `hudWindow` ;
//!   Windows : Acrylic). Il prend le focus : Échap et les touches y répondent. La pastille reste, nette, par-dessus
//!   (AP-90) : un niveau plus haut sous macOS ; remise devant à l’ouverture et à chaque activation du calque sous Windows.
//! - macOS : les deux sont des panneaux qui n’activent pas Alfred (`NSPanel`), sur tous les espaces, plein écran
//!   compris. Une fenêtre ordinaire d’une app ordinaire n’entre pas dans l’espace d’une autre app en plein écran : la
//!   dictée partait, mais la pastille restait invisible (mesuré sous macOS 27).
//! - Les deux ne sont montées qu’à l’ouverture et détruites à la fermeture (AGENTS.md : ne jamais monter ce qui est
//!   caché). Elles chargent `pill.html`, une entrée légère, sans la coquille.
//! - Elles reprennent les arguments de WebView2 de la fenêtre principale (GPU, WebRTC) : toutes les vues du processus
//!   partagent un environnement, qui refuse des arguments différents.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use tauri::utils::config::{WindowEffectsConfig, WindowConfig};
use tauri::window::{Effect, EffectState};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

pub const PILL: &str = "pastille";
pub const OVERLAY: &str = "calque";
/// Entrée de la pastille et du calque (`pill.html`, `src/features/pill/main.tsx`).
pub const ENTRY: &str = "pill.html";

/// Ce que la pastille demande à ses fenêtres. Des demandes qui s’accumulent n’en font qu’une : la dernière compte.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Change {
    /// (pastille, calque) voulus ; `None` : inchangé.
    pub shown: Option<(bool, bool)>,
    /// La pastille prend le clavier.
    pub focus: bool,
    /// Taille du contenu.
    pub size: Option<(f64, f64)>,
}

impl Change {
    pub fn merge(&mut self, newer: Change) {
        if let Some(shown) = newer.shown {
            // La demande de clavier d’une pastille refermée depuis ne vaut plus.
            self.focus = shown.0 && (self.focus || newer.focus);
            // Fermée puis rouverte sans que rien n’ait été fait : la même fenêtre, sa dernière taille compte.
            self.shown = Some(shown);
        }
        self.size = newer.size.or(self.size);
    }

    pub fn is_empty(&self) -> bool {
        *self == Change::default()
    }
}

/// Fait la demande. Une fenêtre détruite garde son nom un court moment : la rouvrir attend qu’il soit libre, sinon la
/// pastille ne revient pas.
pub async fn apply(app: &AppHandle, change: Change) {
    match change.shown {
        Some((pill, overlay)) => {
            if overlay {
                show_overlay(app);
            } else {
                close(app, OVERLAY).await;
            }
            // Après le calque, qui prend le clavier : la saisie dans la pastille le reprend.
            if pill {
                show_pill(app, change.focus);
                raise_pill(app);
            } else {
                close(app, PILL).await;
            }
        }
        None => {}
    }
    if let Some((width, height)) = change.size {
        resize_pill(app, width, height);
    }
}

/// Détruit la fenêtre et attend que son nom soit libre, une seconde au plus.
async fn close(app: &AppHandle, label: &str) {
    let Some(window) = app.get_webview_window(label) else { return };
    let _ = window.destroy();
    for _ in 0..50 {
        if app.get_webview_window(label).is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    log::warn!("Fenêtre « {label} » toujours là une seconde après sa fermeture");
}

/// Taille d’ouverture de la pastille, avant que son contenu ne la mesure.
pub const PILL_SIZE: (f64, f64) = (REST + 2.0 * MARGIN, BAR);
/// Écart entre le bas de la pastille et le bas de la zone utile de l’écran (au-dessus du Dock ou de la barre des
/// tâches).
const BOTTOM_GAP: f64 = 16.0;
/// Marge de la fenêtre, de chaque côté de la pastille.
const MARGIN: f64 = 16.0;
/// Bornes de la taille demandée par le contenu : la pastille la plus large et ses marges.
const MAX_PILL: (f64, f64) = (WIDEST + 2.0 * MARGIN, 720.0);
/// Largeur d’un texte à lire : réponse, tâches, carte. La barre, plus courte, s’allonge avec son contenu (AP-60).
const WIDEST: f64 = 560.0;
/// Largeur de la barre au repos.
const REST: f64 = 280.0;
const MIN_PILL: (f64, f64) = (120.0, 40.0);

/// Ce qui distingue une fenêtre de l’autre : vérifié par les tests, appliqué par `builder`.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub label: &'static str,
    pub role: &'static str,
    pub transparent: bool,
    pub decorations: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub focused: bool,
    pub resizable: bool,
    pub shadow: bool,
    pub all_workspaces: bool,
    /// Visible aussi par-dessus une app en plein écran (macOS : panneau, `fullScreenAuxiliary`).
    pub above_full_screen: bool,
    pub effects: Vec<Effect>,
}

/// La pastille : ne prend pas le focus à l’ouverture (sauf pour la saisie au clavier).
pub fn pill_spec(focused: bool) -> Spec {
    Spec {
        label: PILL,
        role: "pill",
        transparent: true,
        decorations: false,
        always_on_top: true,
        skip_taskbar: true,
        focused,
        resizable: false,
        shadow: false,
        all_workspaces: true,
        above_full_screen: true,
        effects: Vec::new(),
    }
}

/// Le calque : flou du système derrière, focus pris.
pub fn overlay_spec() -> Spec {
    Spec {
        label: OVERLAY,
        role: "overlay",
        transparent: true,
        decorations: false,
        always_on_top: true,
        skip_taskbar: true,
        focused: true,
        resizable: false,
        shadow: false,
        all_workspaces: true,
        above_full_screen: true,
        effects: blur_effects(),
    }
}

/// Effet de flou natif du calque, par système.
pub fn blur_effects() -> Vec<Effect> {
    if cfg!(target_os = "macos") {
        vec![Effect::HudWindow]
    } else if cfg!(windows) {
        vec![Effect::Acrylic]
    } else {
        Vec::new()
    }
}

/// Arguments de WebView2 de la fenêtre principale, que toute vue du processus reprend.
pub fn browser_args(main: Option<&WindowConfig>) -> Option<String> {
    main.and_then(|main| main.additional_browser_args.clone())
}

/// Zone d’un écran, en coordonnées logiques.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Écran retenu à l’ouverture de la pastille, et son échelle : elle y reste quand sa taille change.
static SCREEN: Mutex<Option<(Area, f64)>> = Mutex::new(None);

/// Où l’utilisateur a posé la pastille : le milieu de son bord fixe (celui de la barre où l’on parle), en parts de la
/// zone utile. Des parts, pas des points : la place vaut pour un autre écran et une autre résolution.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    /// Posée dans la moitié haute : le bord fixe est celui du haut, la pastille grandit vers le bas.
    #[serde(default)]
    pub down: bool,
    /// Coin de l’écran où elle a été posée : elle s’y rouvre, où que soit le pointeur.
    #[serde(default)]
    pub screen: Option<(f64, f64)>,
}

/// Hauteur de la barre où l’on parle, marges de la fenêtre comprises.
const BAR: f64 = 72.0;

/// Côté où les surfaces s’alignent. Posée près d’un bord de l’écran, la barre n’en bouge pas quand une réponse, plus
/// large, s’ouvre au-dessus d’elle (AP-60).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Start,
    Center,
    End,
}

/// Du bord aligné de la fenêtre au milieu de la barre au repos.
const TO_MIDDLE: f64 = REST / 2.0 + MARGIN;

/// Le côté d’une barre dont le milieu est là.
fn side_of(area: Area, middle: f64) -> Side {
    let half = width_for(area) / 2.0 + MARGIN;
    if middle - half < area.x {
        Side::Start
    } else if middle + half > area.x + area.width {
        Side::End
    } else {
        Side::Center
    }
}

/// Côté de la pastille sur son écran.
pub fn side() -> Side {
    let screen = SCREEN.lock().ok().and_then(|screen| *screen);
    match (screen, anchor()) {
        (Some((area, _)), Some(anchor)) => side_of(area, area.x + anchor.x * area.width),
        _ => Side::Center,
    }
}

/// Réglage qui garde la place choisie.
pub const ANCHOR_SETTING: &str = "pill.anchor";

static ANCHOR: Mutex<Option<Anchor>> = Mutex::new(None);

/// Place choisie, relue au démarrage ; `None` : en bas au centre.
pub fn set_anchor(anchor: Option<Anchor>) {
    if let Ok(mut known) = ANCHOR.lock() {
        *known = anchor.filter(|anchor| anchor.x.is_finite() && anchor.y.is_finite());
    }
}

pub fn anchor() -> Option<Anchor> {
    ANCHOR.lock().ok().and_then(|anchor| *anchor)
}

/// La pastille grandit-elle vers le bas ? L’ordre de ses étages en dépend.
pub fn grows_down() -> bool {
    anchor().is_some_and(|anchor| anchor.down)
}

/// Position de la pastille, son bord fixe à sa place : où l’utilisateur l’a posée, sinon en bas au centre de l’écran.
/// Elle reste toujours entière dans l’écran.
pub fn pill_position(area: Area, anchor: Option<Anchor>, width: f64, height: f64) -> (f64, f64) {
    let (middle, edge) = match anchor {
        Some(anchor) => (area.x + anchor.x * area.width, area.y + anchor.y * area.height),
        None => (area.x + area.width / 2.0, area.y + area.height - BOTTOM_GAP),
    };
    let left = match side_of(area, middle) {
        Side::Start => middle - TO_MIDDLE,
        Side::Center => middle - width / 2.0,
        Side::End => middle + TO_MIDDLE - width,
    };
    let x = left.clamp(area.x, area.x + (area.width - width).max(0.0));
    let y = if anchor.is_some_and(|anchor| anchor.down) { edge } else { edge - height }.clamp(area.y, area.y + (area.height - height).max(0.0));
    (x.round(), y.round())
}

/// La place d’une pastille posée là, en parts de l’écran. `was` : le bord et le côté où est sa barre en ce moment. Le sens se
/// choisit d’après la barre, qui reste sous la main quand il change.
pub fn anchor_at(area: Area, x: f64, y: f64, width: f64, height: f64, was: (bool, Side)) -> Anchor {
    let middle = match was.1 {
        Side::Start => x + TO_MIDDLE,
        Side::Center => x + width / 2.0,
        Side::End => x + width - TO_MIDDLE,
    };
    let top = if was.0 { y } else { y + height - BAR };
    let down = top + BAR / 2.0 < area.y + area.height / 2.0;
    let edge = if down { top } else { top + BAR };
    Anchor {
        x: ((middle - area.x) / area.width.max(1.0)).clamp(0.0, 1.0),
        y: ((edge - area.y) / area.height.max(1.0)).clamp(0.0, 1.0),
        down,
        screen: Some((area.x, area.y)),
    }
}

/// Zone utile d’un écran, en coordonnées logiques.
fn area_of(monitor: &tauri::Monitor) -> Area {
    let scale = monitor.scale_factor();
    let work = monitor.work_area();
    Area {
        x: f64::from(work.position.x) / scale,
        y: f64::from(work.position.y) / scale,
        width: f64::from(work.size.width) / scale,
        height: f64::from(work.size.height) / scale,
    }
}

/// L’utilisateur a pris cette fenêtre : un écart avec la place demandée vient de lui, pas d’un écran débranché.
static DRAGGED: AtomicBool = AtomicBool::new(false);
/// Dernière place demandée au système, en pixels, et taille logique. Les fenêtres disent aussi les déplacements faits
/// par Alfred : sans elle, ils passeraient pour ceux de l’utilisateur et la place dériverait (AP-58).
static PLACED: Mutex<Option<Placed>> = Mutex::new(None);
/// Sans mouvement pendant ce temps, la pastille est posée.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Placed {
    position: (i32, i32),
    size: (f64, f64),
}

/// La fenêtre est-elle ailleurs que là où Alfred l’a mise ? Un pixel d’arrondi ne compte pas.
fn strayed(placed: (i32, i32), actual: (i32, i32)) -> bool {
    (placed.0 - actual.0).abs() > 2 || (placed.1 - actual.1).abs() > 2
}

/// L’utilisateur prend la pastille : le système la déplace jusqu’à ce qu’il la lâche.
pub fn drag_pill(app: &AppHandle) {
    let Some(window) = app.get_webview_window(PILL) else { return };
    DRAGGED.store(true, Ordering::Relaxed);
    if let Err(error) = window.start_dragging() {
        log::warn!("Pastille non déplacée : {error}");
    }
}

/// Retient la place une fois la pastille posée ; seul le dernier mouvement compte.
fn settle(app: &AppHandle) {
    static MOVES: AtomicU64 = AtomicU64::new(0);
    let mine = MOVES.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    super::background(async move {
        tokio::time::sleep(SETTLE).await;
        if MOVES.load(Ordering::Relaxed) == mine {
            super::pill_moved(&app);
        }
    });
}

/// Prend la place où l’utilisateur a mis la fenêtre. `None` : elle est là où Alfred l’a mise.
fn follow_hand(window: &tauri::WebviewWindow) -> Option<Anchor> {
    if !DRAGGED.load(Ordering::Relaxed) {
        return None;
    }
    let placed = PLACED.lock().ok().and_then(|placed| *placed)?;
    let position = window.outer_position().ok()?;
    if !strayed(placed.position, (position.x, position.y)) {
        return None;
    }
    let monitor = window.current_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let area = area_of(&monitor);
    let at = position.to_logical::<f64>(scale);
    let anchor = anchor_at(area, at.x, at.y, placed.size.0, placed.size.1, (grows_down(), side()));
    set_anchor(Some(anchor));
    if let Ok(mut screen) = SCREEN.lock() {
        *screen = Some((area, scale));
    }
    Some(anchor)
}

/// L’utilisateur vient de lâcher la pastille : sa place est retenue. `None` : elle n’a pas bougé, ou n’est plus là.
pub fn moved(app: &AppHandle) -> Option<Anchor> {
    let window = app.get_webview_window(PILL)?;
    let anchor = follow_hand(&window)?;
    // Lâchée à moitié hors de l’écran : elle revient entière ; passée dans l’autre moitié, sa barre reste sous la main.
    let size = PLACED.lock().ok().and_then(|placed| *placed)?.size;
    place(&window, size.0, size.1);
    Some(anchor)
}

fn width_for(area: Area) -> f64 {
    // Jamais plus large que l’écran, marges comprises.
    WIDEST.min((area.width - 2.0 * MARGIN).max(MIN_PILL.0))
}

/// Largeur d’un texte à lire sur son écran, sans les marges.
pub fn pill_width() -> f64 {
    SCREEN.lock().ok().and_then(|screen| *screen).map_or(WIDEST, |(area, _)| width_for(area))
}

/// Taille demandée par le contenu, bornée.
pub fn clamp_size(width: f64, height: f64) -> (f64, f64) {
    let valid = |value: f64, fallback: f64| if value.is_finite() && value > 0.0 { value } else { fallback };
    (
        valid(width, PILL_SIZE.0).clamp(MIN_PILL.0, MAX_PILL.0).ceil(),
        valid(height, PILL_SIZE.1).clamp(MIN_PILL.1, MAX_PILL.1).ceil(),
    )
}

/// Écran actif : celui du pointeur, sinon l’écran principal.
fn active_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    app.cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

/// L’écran où l’utilisateur a posé la pastille, s’il est encore branché ; sinon l’écran actif.
fn pill_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    let chosen = anchor().and_then(|anchor| anchor.screen);
    let monitors = app.available_monitors().unwrap_or_default();
    chosen
        .and_then(|(x, y)| {
            monitors.into_iter().find(|monitor| {
                let area = area_of(monitor);
                (area.x - x).abs() < 1.0 && (area.y - y).abs() < 1.0
            })
        })
        .or_else(|| active_monitor(app))
}

fn builder<'a>(app: &'a AppHandle, spec: &Spec) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let init = format!("window.__ALFRED_FLOATING__ = {:?};", spec.role);
    let mut builder = WebviewWindowBuilder::new(app, spec.label, WebviewUrl::App(ENTRY.into()))
        .title("Alfred")
        .initialization_script(&init)
        .decorations(spec.decorations)
        .always_on_top(spec.always_on_top)
        .skip_taskbar(spec.skip_taskbar)
        .focused(spec.focused)
        .resizable(spec.resizable)
        .shadow(spec.shadow)
        .visible_on_all_workspaces(spec.all_workspaces)
        .transparent(spec.transparent)
        .visible(false);
    // macOS : un clic sur la pastille agit tout de suite, sans d’abord activer la fenêtre.
    #[cfg(target_os = "macos")]
    {
        builder = builder.accept_first_mouse(true);
    }
    if !spec.effects.is_empty() {
        builder = builder.effects(WindowEffectsConfig {
            effects: spec.effects.clone(),
            state: Some(EffectState::Active),
            ..Default::default()
        });
    }
    if let Some(arguments) = browser_args(app.config().app.windows.first()) {
        builder = builder.additional_browser_args(&arguments);
    }
    builder
}

/// Crée la fenêtre, cachée, à cette place et à cette taille logiques.
#[cfg(not(target_os = "macos"))]
fn build(app: &AppHandle, spec: &Spec, at: Option<(f64, f64)>, size: Option<(f64, f64)>) -> tauri::Result<tauri::WebviewWindow> {
    placed(builder(app, spec), at, size).build()
}

/// Crée la fenêtre, cachée, à cette place et à cette taille logiques. Tout se fait d’un trait sur le fil principal :
/// aucune autre fenêtre ne peut prendre la classe du panneau préparée pour celle-ci.
#[cfg(target_os = "macos")]
fn build(app: &AppHandle, spec: &Spec, at: Option<(f64, f64)>, size: Option<(f64, f64)>) -> tauri::Result<tauri::WebviewWindow> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let (handle, spec) = (app.clone(), spec.clone());
    app.run_on_main_thread(move || {
        let _panel = spec.above_full_screen.then(NextWindowIsPanel::arm);
        let _ = sender.send(placed(builder(&handle, &spec), at, size).build());
    })?;
    receiver.recv().unwrap_or_else(|_| Err(std::io::Error::other("le fil principal n’a pas répondu").into()))
}

fn placed<'a>(
    mut builder: WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
    at: Option<(f64, f64)>,
    size: Option<(f64, f64)>,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    if let Some((x, y)) = at {
        builder = builder.position(x, y);
    }
    if let Some((width, height)) = size {
        builder = builder.inner_size(width, height);
    }
    builder
}

/// Ouvre la pastille sur l’écran actif, ou la garde où elle est. `focus` : la saisie au clavier la demande.
pub fn show_pill(app: &AppHandle, focus: bool) {
    if let Some(window) = app.get_webview_window(PILL) {
        if focus {
            let _ = window.set_focus();
        }
        return;
    }
    let screen = pill_monitor(app).map(|monitor| (area_of(&monitor), monitor.scale_factor()));
    if let Ok(mut known) = SCREEN.lock() {
        *known = screen;
    }
    let (width, height) = PILL_SIZE;
    let at = screen.map(|(area, _)| pill_position(area, anchor(), width, height));
    match build(app, &pill_spec(focus), at, Some((width, height))) {
        Ok(window) => {
            crate::webview::harden(&window);
            // Un niveau au-dessus du calque : activer le calque ne couvre pas la pastille.
            float(&window, &pill_spec(focus), Some(PILL_LEVEL));
            DRAGGED.store(false, Ordering::Relaxed);
            // En pixels : sur un écran d’une autre échelle, la place logique du constructeur tombe à côté.
            place(&window, width, height);
            let handle = app.clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Moved(_)) && DRAGGED.load(Ordering::Relaxed) {
                    settle(&handle);
                }
            });
            // Montrée sans `set_focus` : la fenêtre passe devant sans prendre le clavier de l’app en cours.
            let _ = window.show();
            if focus {
                let _ = window.set_focus();
            }
        }
        Err(error) => log::error!("Pastille impossible à ouvrir : {error}"),
    }
}

/// Niveau du calque : celui que tao donne à `always_on_top` (5, et pas le 3 de `NSFloatingWindowLevel`). Alfred le pose
/// lui-même : l’écart avec la pastille ne dépend pas de tao.
const OVERLAY_LEVEL: isize = 5;
/// La pastille passe au-dessus du calque.
const PILL_LEVEL: isize = OVERLAY_LEVEL + 1;

/// Comportement d’espace d’un panneau flottant (`NSWindowCollectionBehavior`) : sur tous les espaces
/// (`CanJoinAllSpaces`), y compris celui d’une app en plein écran (`FullScreenAuxiliary`). Retire ce qui les contredit :
/// `MoveToActiveSpace`, `FullScreenPrimary`, `FullScreenNone`.
pub fn floating_behavior(current: usize) -> usize {
    const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
    const MOVE_TO_ACTIVE_SPACE: usize = 1 << 1;
    const FULL_SCREEN_PRIMARY: usize = 1 << 7;
    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
    const FULL_SCREEN_NONE: usize = 1 << 9;
    (current & !(MOVE_TO_ACTIVE_SPACE | FULL_SCREEN_PRIMARY | FULL_SCREEN_NONE)) | CAN_JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY
}

/// macOS : règle le panneau flottant (`above_full_screen`) : il n’active pas Alfred, se montre sur tous les espaces,
/// plein écran compris, et prend son niveau (`level`). À faire avant `show`.
///
/// Une fenêtre ordinaire d’une app ordinaire n’entre jamais dans l’espace d’une autre app en plein écran, même avec
/// `FullScreenAuxiliary` ; un `NSPanel` non activant, si. La fenêtre naît donc panneau (`NextWindowIsPanel`).
///
/// Une exception d’AppKit se note et n’arrête pas Alfred (`float_panel.m`). Ce filet n’entoure que des appels AppKit :
/// une exception qui traverse tao ou Tauri arrête toujours Alfred, et `panics.log` en donne la raison.
#[cfg(target_os = "macos")]
fn float(window: &tauri::WebviewWindow, spec: &Spec, level: Option<isize>) {
    let above_full_screen = spec.above_full_screen;
    let floating = window.clone();
    let done = window.run_on_main_thread(move || {
        let Ok(handle) = floating.ns_window() else { return };
        if handle.is_null() {
            return;
        }
        // SAFETY : fenêtre AppKit vivante (tenue par `floating`), sur le fil principal.
        match unsafe { set_floating(handle, above_full_screen, level) } {
            Ok(true) => {}
            Ok(false) => log::warn!("Fenêtre flottante ordinaire : elle ne se verra pas par-dessus une app en plein écran"),
            Err(exception) => log::error!("Fenêtre flottante mal réglée, exception d’AppKit : {exception}"),
        }
    });
    if let Err(error) = done {
        log::warn!("Fenêtre flottante sans panneau ni niveau : {error}");
    }
}

/// `Ok(false)` : un panneau était demandé, la fenêtre n’en est pas un. `Err` : nom et raison de l’exception.
///
/// # Safety
/// `window` est une fenêtre AppKit vivante ; l’appel se fait sur le fil principal.
#[cfg(target_os = "macos")]
unsafe fn set_floating(window: *mut std::ffi::c_void, panel: bool, level: Option<isize>) -> Result<bool, String> {
    use std::ffi::{c_char, c_int, c_void, CStr};
    extern "C" {
        fn alfred_float_panel(
            window: *mut c_void,
            panel: bool,
            level: isize,
            behavior: extern "C" fn(usize) -> usize,
            reason: *mut c_char,
            size: usize,
        ) -> c_int;
    }
    extern "C" fn behavior(current: usize) -> usize {
        floating_behavior(current)
    }
    let mut reason = [0 as c_char; 512];
    // SAFETY : `reason` a la taille annoncée, et la fonction l’écrit avec son zéro final.
    unsafe {
        match alfred_float_panel(window, panel, level.unwrap_or(isize::MIN), behavior, reason.as_mut_ptr(), reason.len()) {
            0 => Ok(true),
            1 => Ok(false),
            _ => Err(CStr::from_ptr(reason.as_ptr()).to_string_lossy().into_owned()),
        }
    }
}

/// Tant qu’il vit, la prochaine fenêtre de tao créée sur ce fil naît panneau (`panel_class`).
///
/// La classe se choisit à l’allocation, avant tout observateur. AppKit et WebKit observent une fenêtre dès sa création
/// (KVO) : sa classe devient alors `NSKVONotifying_TaoWindow`. La remplacer après coup perdait ces observateurs ; leur
/// retrait, à la fermeture, levait `NSRangeException` (« Cannot remove an observer ») dans la destruction de la fenêtre,
/// et Alfred se fermait (2026-12-22).
#[cfg(target_os = "macos")]
struct NextWindowIsPanel;

#[cfg(target_os = "macos")]
thread_local! {
    static NEXT_IS_PANEL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(target_os = "macos")]
impl NextWindowIsPanel {
    fn arm() -> Self {
        // tao enregistre sa classe à sa première fenêtre : la fenêtre principale, créée au démarrage.
        if let Some(window) = objc2::runtime::AnyClass::get(c"TaoWindow") {
            allocate_panels_for(window);
            NEXT_IS_PANEL.set(true);
        }
        Self
    }
}

#[cfg(target_os = "macos")]
impl Drop for NextWindowIsPanel {
    fn drop(&mut self) {
        NEXT_IS_PANEL.set(false);
    }
}

/// Donne à cette classe de fenêtre une allocation qui rend un panneau quand `NEXT_IS_PANEL` le demande, une fois ;
/// sinon, celle d’AppKit.
#[cfg(target_os = "macos")]
fn allocate_panels_for(window: &'static objc2::runtime::AnyClass) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{ffi, sel};
    unsafe extern "C-unwind" fn allocate(class: &'static AnyClass, _cmd: Sel, zone: *mut std::ffi::c_void) -> *mut AnyObject {
        let panel = if NEXT_IS_PANEL.replace(false) { panel_class(class.instance_size()) } else { None };
        let class = panel.unwrap_or(class);
        // SAFETY : l’allocation d’AppKit, héritée de `NSWindow` (ou de `NSPanel`), pour une classe de même taille.
        unsafe {
            let parent = class.superclass().expect("une fenêtre a une classe parente").metaclass();
            let mut to = ffi::objc_super { receiver: (class as *const AnyClass).cast_mut().cast(), super_class: parent };
            let send: unsafe extern "C-unwind" fn(*mut ffi::objc_super, Sel, *mut std::ffi::c_void) -> *mut AnyObject =
                std::mem::transmute(ffi::objc_msgSendSuper as unsafe extern "C-unwind" fn());
            send(&mut to, sel!(allocWithZone:), zone)
        }
    }
    // SAFETY : même signature que `+[NSObject allocWithZone:]`. Déjà ajoutée, la méthode reste (`class_addMethod` rend non).
    unsafe {
        let method: Imp = std::mem::transmute(
            allocate as unsafe extern "C-unwind" fn(&'static AnyClass, Sel, *mut std::ffi::c_void) -> *mut AnyObject,
        );
        let metaclass = (window.metaclass() as *const AnyClass).cast_mut();
        ffi::class_addMethod(metaclass, sel!(allocWithZone:), method, c"@@:^v".as_ptr());
    }
}

/// La classe des panneaux flottants : un `NSPanel` qui peut prendre le clavier (saisie dans la pastille, Échap du
/// calque), comme la fenêtre de tao. Elle a la taille d’objet de la fenêtre de tao (`size`), dont le code lit et écrit
/// ses variables au même endroit. Des variables de remplissage comblent l’écart (`TaoWindow` ajoute un booléen à
/// `NSWindow`). `None` : écart impossible à combler, la fenêtre reste ordinaire.
#[cfg(target_os = "macos")]
fn panel_class(size: usize) -> Option<&'static objc2::runtime::AnyClass> {
    use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
    use objc2::{class, sel};
    static CLASSES: Mutex<Vec<&'static AnyClass>> = Mutex::new(Vec::new());
    extern "C-unwind" fn can_become_key(_this: &AnyObject, _cmd: Sel) -> Bool {
        Bool::YES
    }
    let mut classes = CLASSES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(known) = classes.iter().find(|class| class.instance_size() == size) {
        return Some(known);
    }
    let panel = class!(NSPanel);
    let padding = size.checked_sub(panel.instance_size()).filter(|gap| gap % 8 == 0)? / 8;
    let name = std::ffi::CString::new(format!("AlfredFloatingPanel{size}")).ok()?;
    let mut builder = ClassBuilder::new(&name, panel)?;
    for index in 0..padding {
        let ivar = std::ffi::CString::new(format!("_alfredPadding{index}")).ok()?;
        builder.add_ivar::<u64>(&ivar);
    }
    // SAFETY : `canBecomeKeyWindow` rend un BOOL et ne prend pas d’argument.
    unsafe {
        builder.add_method(sel!(canBecomeKeyWindow), can_become_key as extern "C-unwind" fn(_, _) -> _);
    }
    let class = builder.register();
    if class.instance_size() != size {
        log::warn!("Panneau flottant de {} octets au lieu de {size}", class.instance_size());
        return None;
    }
    classes.push(class);
    Some(class)
}

#[cfg(not(target_os = "macos"))]
fn float(_window: &tauri::WebviewWindow, _spec: &Spec, _level: Option<isize>) {}

/// Windows : remet la pastille devant le calque, sans prendre le clavier. Activée, une fenêtre passe devant ses égales.
#[cfg(windows)]
fn raise_pill(app: &AppHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    if app.get_webview_window(OVERLAY).is_none() {
        return;
    }
    let Some(handle) = app.get_webview_window(PILL).and_then(|window| window.hwnd().ok()) else { return };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY : la poignée vient de la fenêtre ouverte ; une fenêtre détruite entre-temps donne une erreur, sans effet.
    if unsafe { SetWindowPos(handle.0 as _, HWND_TOPMOST, 0, 0, 0, 0, flags) } == 0 {
        log::warn!("Pastille non remise devant : {}", std::io::Error::last_os_error());
    }
}

#[cfg(not(windows))]
fn raise_pill(_app: &AppHandle) {}

/// Donne le clavier à la pastille (saisie, réponse au clavier).
pub fn focus_pill(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(PILL) {
        let _ = window.set_focus();
    }
}

/// La pastille suit la taille de son contenu : la barre où l’on parle ne bouge pas.
pub fn resize_pill(app: &AppHandle, width: f64, height: f64) {
    let Some(window) = app.get_webview_window(PILL) else { return };
    let (width, height) = clamp_size(width, height);
    // Tenue par l’utilisateur ou lâchée à l’instant : sa nouvelle place compte, pas l’ancienne.
    let _ = follow_hand(&window);
    place(&window, width, height);
}

/// Met la fenêtre à sa place et à sa taille, d’un seul geste : en deux temps, la barre sautait à chaque réponse.
fn place(window: &tauri::WebviewWindow, width: f64, height: f64) {
    let Some((area, scale)) = SCREEN.lock().ok().and_then(|screen| *screen) else {
        let _ = window.set_size(LogicalSize::new(width, height));
        return;
    };
    let (x, y) = pill_position(area, anchor(), width, height);
    let position = PhysicalPosition::new((x * scale).round() as i32, (y * scale).round() as i32);
    let size = PhysicalSize::new((width * scale).ceil() as u32, (height * scale).ceil() as u32);
    if let Ok(mut placed) = PLACED.lock() {
        *placed = Some(Placed { position: (position.x, position.y), size: (width, height) });
    }
    set_bounds(window, position, size);
}

#[cfg(windows)]
fn set_bounds(window: &tauri::WebviewWindow, position: PhysicalPosition<i32>, size: PhysicalSize<u32>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER};
    let Ok(handle) = window.hwnd() else { return };
    // SAFETY : la poignée vient de la fenêtre ouverte ; une fenêtre détruite entre-temps donne une erreur, sans effet.
    let done = unsafe {
        SetWindowPos(
            handle.0 as _,
            std::ptr::null_mut(),
            position.x,
            position.y,
            size.width as i32,
            size.height as i32,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    };
    if done == 0 {
        log::warn!("Pastille non placée : {}", std::io::Error::last_os_error());
    }
}

#[cfg(not(windows))]
fn set_bounds(window: &tauri::WebviewWindow, position: PhysicalPosition<i32>, size: PhysicalSize<u32>) {
    let _ = window.set_size(size);
    let _ = window.set_position(position);
}

/// Ouvre le calque plein écran sur l’écran actif. Déjà ouvert, il ne reprend pas le clavier : l’utilisateur écrit
/// peut-être dans la pastille.
pub fn show_overlay(app: &AppHandle) {
    if app.get_webview_window(OVERLAY).is_some() {
        return;
    }
    // Le contenu s’ouvre au centre de l’écran où est la pastille.
    let screen = pill_monitor(app).map(|monitor| {
        let scale = monitor.scale_factor();
        let (at, size) = (monitor.position().to_logical::<f64>(scale), monitor.size().to_logical::<f64>(scale));
        ((at.x, at.y), (size.width, size.height))
    });
    match build(app, &overlay_spec(), screen.map(|(at, _)| at), screen.map(|(_, size)| size)) {
        Ok(window) => {
            crate::webview::harden(&window);
            float(&window, &overlay_spec(), Some(OVERLAY_LEVEL));
            let handle = app.clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Focused(true)) {
                    raise_pill(&handle);
                }
            });
            let _ = window.show();
            let _ = window.set_focus();
        }
        Err(error) => log::error!("Calque impossible à ouvrir : {error}"),
    }
}

/// Une fenêtre d’Alfred a-t-elle le focus ? Sinon, l’utilisateur est ailleurs : la pastille double les cartes
/// d’accord (AP-5).
pub fn alfred_focused(app: &AppHandle) -> bool {
    app.webview_windows()
        .iter()
        .any(|(label, window)| label != PILL && label != OVERLAY && window.is_focused().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les demandes qui s’accumulent : la dernière taille et la dernière ouverture comptent, pas l’ordre des tâches.
    #[test]
    fn the_last_window_request_wins() {
        let mut wanted = Change::default();
        assert!(wanted.is_empty());
        wanted.merge(Change { size: Some((200.0, 72.0)), ..Change::default() });
        wanted.merge(Change { shown: Some((true, false)), focus: true, size: None });
        wanted.merge(Change { size: Some((472.0, 250.0)), ..Change::default() });
        assert_eq!(wanted, Change { shown: Some((true, false)), focus: true, size: Some((472.0, 250.0)) });
        // Un état redit sans focus ne retire pas le clavier demandé.
        wanted.merge(Change { shown: Some((true, false)), ..Change::default() });
        assert!(wanted.focus);
        wanted.merge(Change { shown: Some((false, false)), ..Change::default() });
        assert_eq!((wanted.shown, wanted.focus), (Some((false, false)), false));
    }

    #[test]
    fn the_pill_is_a_floating_window_that_does_not_take_the_focus() {
        let pill = pill_spec(false);
        assert_eq!(pill.label, "pastille");
        assert!(pill.transparent && !pill.decorations && pill.always_on_top && pill.skip_taskbar);
        assert!(!pill.focused, "la dictée ne vole pas le focus");
        assert!(!pill.resizable && !pill.shadow && pill.all_workspaces);
        assert!(pill.above_full_screen, "visible aussi par-dessus une app en plein écran");
        assert!(pill.effects.is_empty(), "la pastille dessine sa propre surface sombre");
        assert!(pill_spec(true).focused, "la saisie au clavier prend le focus");
    }

    #[test]
    fn the_overlay_blurs_the_screen_with_the_system_effect() {
        let overlay = overlay_spec();
        assert_eq!(overlay.label, "calque");
        assert!(overlay.transparent && !overlay.decorations && overlay.always_on_top && overlay.skip_taskbar);
        assert!(overlay.focused);
        assert!(overlay.above_full_screen, "« Montre-moi » se voit aussi par-dessus une app en plein écran");
        #[cfg(target_os = "macos")]
        assert_eq!(overlay.effects, vec![Effect::HudWindow]);
        #[cfg(windows)]
        assert_eq!(overlay.effects, vec![Effect::Acrylic]);
    }

    /// macOS : la dictée partait, mais la pastille restait invisible par-dessus une app en plein écran. Une fenêtre
    /// ordinaire n’y entre pas : seul un panneau non activant, sur tous les espaces et `FullScreenAuxiliary`, s’y montre.
    #[test]
    fn floating_windows_join_every_space_even_a_full_screen_app() {
        let can_join_all_spaces = 1 << 0;
        let full_screen_auxiliary = 1 << 8;
        for current in [0, 1 << 1, 1 << 7, 1 << 9, (1 << 4) | (1 << 7)] {
            let behavior = floating_behavior(current);
            assert_eq!(behavior & can_join_all_spaces, can_join_all_spaces, "{current:#b}");
            assert_eq!(behavior & full_screen_auxiliary, full_screen_auxiliary, "{current:#b}");
            assert_eq!(behavior & ((1 << 1) | (1 << 7) | (1 << 9)), 0, "rien qui contredise : {current:#b}");
        }
        assert_eq!(floating_behavior(1 << 4) & (1 << 4), 1 << 4, "le reste est gardé");
    }

    /// macOS : la classe d’une fenêtre ne change plus après coup (ses observateurs étaient perdus, et sa fermeture
    /// fermait Alfred). La fenêtre annoncée naît panneau ; les autres restent ordinaires.
    #[cfg(target_os = "macos")]
    #[test]
    fn only_the_announced_window_is_born_a_panel() {
        use objc2::runtime::{AnyClass, AnyObject, ClassBuilder};
        use objc2::{class, msg_send};
        let mut builder = ClassBuilder::new(c"AlfredTestWindow", class!(NSWindow)).unwrap();
        builder.add_ivar::<u8>(c"_focusable");
        let window: &'static AnyClass = builder.register();
        allocate_panels_for(window);
        // Allouée sans `init` : aucune fenêtre ne s’ouvre, et l’objet n’est pas rendu.
        let allocate = || -> &'static AnyObject {
            // SAFETY : `alloc` rend un objet neuf.
            unsafe { &*{ let new: *mut AnyObject = msg_send![window, alloc]; new } }
        };
        assert_eq!(allocate().class(), window);
        NEXT_IS_PANEL.set(true);
        let panel = allocate().class();
        assert_eq!(panel.superclass(), Some(class!(NSPanel)));
        assert_eq!(panel.instance_size(), window.instance_size());
        assert_eq!(allocate().class(), window, "une seule fenêtre par annonce");
        assert!(!include_str!("windows.rs").contains(concat!("set_", "class(")), "jamais de classe changée après coup");
    }

    /// Une exception d’AppKit revient avec son nom et sa raison, sans traverser Rust.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_appkit_exception_is_reported_not_fatal() {
        use objc2::{class, msg_send, runtime::AnyObject};
        // Pas une fenêtre : `setLevel:` lève.
        let error = unsafe {
            let object: *mut AnyObject = msg_send![class!(NSObject), new];
            set_floating(object.cast(), true, Some(PILL_LEVEL)).unwrap_err()
        };
        assert!(error.starts_with("NSInvalidArgumentException : ") && error.contains("setLevel:"), "{error}");
    }

    /// Comme les fenêtres de page : les arguments de WebView2 de la fenêtre principale (GPU, WebRTC), dans les deux
    /// configurations.
    #[test]
    fn floating_windows_draw_with_the_gpu() {
        for source in [include_str!("../../tauri.conf.json"), include_str!("../../tauri.windows.conf.json")] {
            let config: serde_json::Value = serde_json::from_str(source).unwrap();
            let main: WindowConfig = serde_json::from_value(config["app"]["windows"][0].clone()).unwrap();
            let args = browser_args(Some(&main)).expect("arguments de la fenêtre principale");
            assert!(args.contains("--enable-gpu-rasterization") && args.contains("--ignore-gpu-blocklist"), "{args}");
        }
        let source = include_str!("windows.rs");
        assert!(source.contains(".additional_browser_args(&arguments)"));
    }

    /// La transparence demande l’API privée de macOS : la configuration et la fonctionnalité de Tauri vont ensemble.
    #[test]
    fn transparency_is_allowed_on_macos() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["macOSPrivateApi"], true);
        assert!(include_str!("../../Cargo.toml").contains("\"macos-private-api\""));
    }

    /// Les deux fenêtres ont les droits de la coquille (événements, commandes) : leurs étiquettes sont dans la
    /// capacité par défaut.
    #[test]
    fn floating_windows_have_the_shell_capability() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
        let windows: Vec<&str> = capability["windows"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        assert!(windows.contains(&PILL) && windows.contains(&OVERLAY), "{windows:?}");
    }

    #[test]
    fn the_pill_sits_at_the_bottom_center_and_grows_upwards() {
        let screen = Area { x: 0.0, y: 25.0, width: 1440.0, height: 820.0 };
        assert_eq!(pill_position(screen, None, 600.0, 64.0), (420.0, 765.0));
        // Plus haute, la carte garde son bas au même endroit.
        assert_eq!(pill_position(screen, None, 440.0, 300.0), (500.0, 529.0));
        // Second écran à gauche du principal.
        let left = Area { x: -1920.0, y: 0.0, width: 1920.0, height: 1080.0 };
        assert_eq!(pill_position(left, None, 600.0, 64.0), (-1260.0, 1000.0));
        assert_eq!(clamp_size(10.0, 5000.0), (120.0, 720.0));
        // Un texte à lire a la même largeur partout, sauf sur un écran plus étroit que lui.
        let wide = |width: f64| width_for(Area { width, ..screen });
        assert_eq!([1440.0, 3840.0, 480.0].map(wide), [560.0, 560.0, 448.0]);
        // La pastille la plus large de socle-ui tient avec ses marges.
        assert_eq!(clamp_size(432.0, 72.0), (432.0, 72.0));
        assert_eq!(clamp_size(f64::NAN, -1.0), PILL_SIZE);
    }

    /// Posée dans la moitié basse, la pastille y reste quand elle grandit, tient dans l’écran, et suit un écran plus petit.
    #[test]
    fn the_pill_stays_where_the_user_put_it() {
        let screen = Area { x: 0.0, y: 25.0, width: 1440.0, height: 820.0 };
        let anchor = anchor_at(screen, 900.0, 600.0, 432.0, 72.0, (false, Side::Center));
        assert!(!anchor.down && anchor.screen == Some((0.0, 25.0)));
        assert_eq!(pill_position(screen, Some(anchor), 432.0, 72.0), (900.0, 600.0));
        assert_eq!(pill_position(screen, Some(anchor), 432.0, 300.0), (900.0, 372.0), "le bas ne bouge pas");
        assert_eq!(pill_position(screen, Some(anchor), 432.0, 72.0), (900.0, 600.0), "elle revient au même point");
        let small = Area { x: 0.0, y: 0.0, width: 1000.0, height: 600.0 };
        assert_eq!(pill_position(small, Some(anchor), 432.0, 72.0).0, 499.0, "près du bord droit, son côté droit reste en place");
        let edge = anchor_at(screen, 1400.0, 830.0, 432.0, 72.0, (false, Side::Center));
        assert_eq!(pill_position(screen, Some(edge), 432.0, 72.0), (1008.0, 773.0), "elle revient entière");
    }

    /// Posée près d’un bord, la barre ne bouge pas quand une réponse s’ouvre, et sa place se relit pareil.
    #[test]
    fn near_a_side_the_bar_keeps_its_place() {
        let screen = Area { x: 0.0, y: 0.0, width: 1440.0, height: 900.0 };
        let (rest, wide) = (REST + 2.0 * MARGIN, WIDEST + 2.0 * MARGIN);
        for (x, side) in [(4.0, Side::Start), (564.0, Side::Center), (1120.0, Side::End)] {
            let anchor = anchor_at(screen, x, 700.0, rest, BAR, (false, side));
            assert_eq!(side_of(screen, anchor.x * screen.width), side);
            assert_eq!(pill_position(screen, Some(anchor), rest, BAR), (x, 700.0));
            // Ouverte en grand : le bord aligné reste où il est.
            let (left, _) = pill_position(screen, Some(anchor), wide, 200.0);
            let bar = match side {
                Side::Start => left,
                Side::Center => left + (wide - rest) / 2.0,
                Side::End => left + wide - rest,
            };
            assert_eq!(bar, x, "{side:?}");
            let again = anchor_at(screen, left, 572.0, wide, 200.0, (false, side));
            assert!((again.x - anchor.x).abs() < 0.001, "{side:?}");
        }
    }

    /// Posée dans la moitié haute, la pastille grandit vers le bas ; la barre reste sous la main quand le sens change.
    #[test]
    fn at_the_top_of_the_screen_the_pill_grows_downwards() {
        let screen = Area { x: 0.0, y: 0.0, width: 1440.0, height: 900.0 };
        // Fenêtre de 300 px dont la barre, en bas, est à 100 px du haut de l’écran.
        let up = anchor_at(screen, 500.0, -128.0, 432.0, 300.0, (false, Side::Center));
        assert!(up.down);
        assert_eq!(pill_position(screen, Some(up), 432.0, 300.0), (500.0, 100.0));
        assert_eq!(pill_position(screen, Some(up), 432.0, 72.0), (500.0, 100.0), "le haut ne bouge pas");
        // Reprise et posée en bas : la barre, en haut de la fenêtre, passe en bas sans bouger.
        let back = anchor_at(screen, 500.0, 700.0, 432.0, 300.0, (true, Side::Center));
        assert!(!back.down);
        assert_eq!(pill_position(screen, Some(back), 432.0, 72.0), (500.0, 700.0));
    }

    /// Les déplacements faits par Alfred ne passent pas pour ceux de l’utilisateur ; une place d’avant AP-58 se relit.
    #[test]
    fn only_the_hand_changes_the_place() {
        assert!(!strayed((100, 200), (101, 199)));
        assert!(strayed((100, 200), (100, 240)));
        let old: Anchor = serde_json::from_str(r#"{"x":0.5,"y":0.9}"#).unwrap();
        assert_eq!(old, Anchor { x: 0.5, y: 0.9, down: false, screen: None });
    }
}
