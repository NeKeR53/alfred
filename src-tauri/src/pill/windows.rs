//! Fenêtres de la pastille (AP-2) et du calque « Montre-moi » (AP-4).
//!
//! - **Pastille** : transparente, sans bordure ni ombre, toujours au premier plan, hors de la barre des tâches, sur
//!   tous les bureaux, en bas au centre de l’écran actif (celui du pointeur). Elle s’ouvre **sans prendre le focus** :
//!   la dictée ne le vole pas à l’app en cours. Seule la saisie au clavier le lui donne. Sa taille suit son contenu
//!   (`pill.resize`), ancrée par le bas : la carte grandit vers le haut. L’utilisateur la prend n’importe où et la
//!   pose où il veut (AP-50) : elle y reste, et y revient à la prochaine ouverture sur cet écran.
//! - **Calque** : plein écran sur l’écran actif, transparent, avec l’effet de flou du système (macOS : `hudWindow` ;
//!   Windows : Acrylic). Il prend le focus : Échap et les touches y répondent.
//! - Les deux ne sont montées qu’à l’ouverture et détruites à la fermeture (AGENTS.md : ne jamais monter ce qui est
//!   caché). Elles chargent `pill.html`, une entrée légère, sans la coquille.
//! - Elles reprennent les arguments de WebView2 de la fenêtre principale (GPU, WebRTC) : toutes les vues du processus
//!   partagent un environnement, qui refuse des arguments différents.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use tauri::utils::config::{WindowEffectsConfig, WindowConfig};
use tauri::window::{Effect, EffectState};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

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
        Some((_, true)) => {
            close(app, PILL).await;
            show_overlay(app);
        }
        Some((true, false)) => {
            close(app, OVERLAY).await;
            show_pill(app, change.focus);
        }
        Some((false, false)) => {
            close(app, OVERLAY).await;
            close(app, PILL).await;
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
pub const PILL_SIZE: (f64, f64) = (432.0, 72.0);
/// Écart entre le bas de la pastille et le bas de la zone utile de l’écran (au-dessus du Dock ou de la barre des
/// tâches).
const BOTTOM_GAP: f64 = 16.0;
/// Bornes de la taille demandée par le contenu : 400 px de pastille (socle-ui, D-709) et 16 px de marge de chaque côté.
const MAX_PILL: (f64, f64) = (432.0, 720.0);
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

/// Écran retenu à l’ouverture de la pastille : elle y reste quand sa taille change.
static SCREEN: Mutex<Option<Area>> = Mutex::new(None);

/// Où l’utilisateur a posé la pastille : le milieu de son bord bas, en parts de la zone utile. Des parts, pas des points :
/// la place vaut pour un autre écran et une autre résolution.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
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

fn anchor() -> Option<Anchor> {
    ANCHOR.lock().ok().and_then(|anchor| *anchor)
}

/// Position de la pastille, ancrée par le bas : où l’utilisateur l’a posée, sinon en bas au centre de la zone utile.
/// Elle reste toujours entière dans l’écran.
pub fn pill_position(area: Area, anchor: Option<Anchor>, width: f64, height: f64) -> (f64, f64) {
    let (middle, bottom) = match anchor {
        Some(anchor) => (area.x + anchor.x * area.width, area.y + anchor.y * area.height),
        None => (area.x + area.width / 2.0, area.y + area.height - BOTTOM_GAP),
    };
    let x = (middle - width / 2.0).clamp(area.x, area.x + (area.width - width).max(0.0));
    let y = (bottom - height).clamp(area.y, area.y + (area.height - height).max(0.0));
    (x.round(), y.round())
}

/// La place d’une pastille posée là, en parts de l’écran.
pub fn anchor_at(area: Area, x: f64, y: f64, width: f64, height: f64) -> Anchor {
    Anchor {
        x: ((x + width / 2.0 - area.x) / area.width.max(1.0)).clamp(0.0, 1.0),
        y: ((y + height - area.y) / area.height.max(1.0)).clamp(0.0, 1.0),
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

/// L’utilisateur a pris cette fenêtre : ses déplacements sont les siens, pas ceux d’un écran débranché.
static DRAGGED: AtomicBool = AtomicBool::new(false);
/// Sans mouvement pendant ce temps, la pastille est posée.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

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
        if MOVES.load(Ordering::Relaxed) != mine {
            return;
        }
        if let Some(anchor) = moved(&app) {
            super::keep_anchor(anchor);
        }
    });
}

/// L’utilisateur vient de lâcher la pastille : sa place est retenue. `None` : la fenêtre n’est plus là.
pub fn moved(app: &AppHandle) -> Option<Anchor> {
    let window = app.get_webview_window(PILL)?;
    let monitor = window.current_monitor().ok().flatten()?;
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.outer_size().ok()?.to_logical::<f64>(scale);
    let area = area_of(&monitor);
    let anchor = anchor_at(area, position.x, position.y, size.width, size.height);
    set_anchor(Some(anchor));
    if let Ok(mut screen) = SCREEN.lock() {
        *screen = Some(area);
    }
    // Lâchée à moitié hors de l’écran : elle revient entière.
    resize_pill(app, size.width, size.height);
    Some(anchor)
}

/// Taille demandée par le contenu, bornée.
pub fn clamp_size(width: f64, height: f64) -> (f64, f64) {
    let valid = |value: f64, fallback: f64| if value.is_finite() && value > 0.0 { value } else { fallback };
    (
        valid(width, PILL_SIZE.0).clamp(MIN_PILL.0, MAX_PILL.0).ceil(),
        valid(height, PILL_SIZE.1).clamp(MIN_PILL.1, MAX_PILL.1).ceil(),
    )
}

/// Écran actif : celui du pointeur, sinon l’écran principal. `work` : la zone utile (sans Dock ni barre des tâches).
fn active_screen(app: &AppHandle, work: bool) -> Option<Area> {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor();
    let (position, size) = if work {
        let area = monitor.work_area();
        (area.position, area.size)
    } else {
        (*monitor.position(), *monitor.size())
    };
    Some(Area {
        x: f64::from(position.x) / scale,
        y: f64::from(position.y) / scale,
        width: f64::from(size.width) / scale,
        height: f64::from(size.height) / scale,
    })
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

/// Ouvre la pastille sur l’écran actif, ou la garde où elle est. `focus` : la saisie au clavier la demande.
pub fn show_pill(app: &AppHandle, focus: bool) {
    if let Some(window) = app.get_webview_window(PILL) {
        if focus {
            let _ = window.set_focus();
        }
        return;
    }
    let area = active_screen(app, true);
    if let Ok(mut screen) = SCREEN.lock() {
        *screen = area;
    }
    let (width, height) = PILL_SIZE;
    let mut builder = builder(app, &pill_spec(focus)).inner_size(width, height);
    if let Some(area) = area {
        let (x, y) = pill_position(area, anchor(), width, height);
        builder = builder.position(x, y);
    }
    match builder.build() {
        Ok(window) => {
            crate::webview::harden(&window);
            DRAGGED.store(false, Ordering::Relaxed);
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

/// Donne le clavier à la pastille (saisie, réponse au clavier).
pub fn focus_pill(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(PILL) {
        let _ = window.set_focus();
    }
}

/// La pastille suit la taille de son contenu : son bord bas ne bouge pas.
pub fn resize_pill(app: &AppHandle, width: f64, height: f64) {
    let Some(window) = app.get_webview_window(PILL) else { return };
    let (width, height) = clamp_size(width, height);
    let _ = window.set_size(LogicalSize::new(width, height));
    let area = SCREEN.lock().ok().and_then(|screen| *screen);
    if let Some(area) = area {
        let (x, y) = pill_position(area, anchor(), width, height);
        let _ = window.set_position(LogicalPosition::new(x, y));
    }
}

/// Ouvre le calque plein écran sur l’écran actif.
pub fn show_overlay(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(OVERLAY) {
        let _ = window.set_focus();
        return;
    }
    let mut builder = builder(app, &overlay_spec());
    if let Some(area) = active_screen(app, false) {
        builder = builder.position(area.x, area.y).inner_size(area.width, area.height);
    }
    match builder.build() {
        Ok(window) => {
            crate::webview::harden(&window);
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
        assert!(pill.effects.is_empty(), "la pastille dessine sa propre surface sombre");
        assert!(pill_spec(true).focused, "la saisie au clavier prend le focus");
    }

    #[test]
    fn the_overlay_blurs_the_screen_with_the_system_effect() {
        let overlay = overlay_spec();
        assert_eq!(overlay.label, "calque");
        assert!(overlay.transparent && !overlay.decorations && overlay.always_on_top && overlay.skip_taskbar);
        assert!(overlay.focused);
        #[cfg(target_os = "macos")]
        assert_eq!(overlay.effects, vec![Effect::HudWindow]);
        #[cfg(windows)]
        assert_eq!(overlay.effects, vec![Effect::Acrylic]);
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
        // La pastille la plus large de socle-ui tient avec ses marges.
        assert_eq!(clamp_size(432.0, 72.0), (432.0, 72.0));
        assert_eq!(clamp_size(f64::NAN, -1.0), PILL_SIZE);
    }

    /// Posée ailleurs, la pastille y reste quand elle grandit, tient dans l’écran, et suit un écran plus petit.
    #[test]
    fn the_pill_stays_where_the_user_put_it() {
        let screen = Area { x: 0.0, y: 25.0, width: 1440.0, height: 820.0 };
        let anchor = anchor_at(screen, 900.0, 100.0, 432.0, 72.0);
        assert_eq!(pill_position(screen, Some(anchor), 432.0, 72.0), (900.0, 100.0));
        assert_eq!(pill_position(screen, Some(anchor), 432.0, 110.0), (900.0, 62.0), "le bas ne bouge pas");
        assert_eq!(pill_position(screen, Some(anchor), 432.0, 400.0), (900.0, 25.0), "elle ne sort pas par le haut");
        let small = Area { x: 0.0, y: 0.0, width: 1000.0, height: 600.0 };
        assert_eq!(pill_position(small, Some(anchor), 432.0, 72.0).0, 559.0);
        let edge = anchor_at(screen, 1400.0, 830.0, 432.0, 72.0);
        assert_eq!(pill_position(screen, Some(edge), 432.0, 72.0), (1008.0, 773.0), "elle revient entière");
    }
}
