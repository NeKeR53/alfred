//! Fenêtres de la pastille (AP-2, AP-103) et du calque « Montre-moi » (AP-4).
//!
//! - **Pastille** : transparente, sans bordure ni ombre, toujours au premier plan, hors de la barre des tâches, sur
//!   tous les bureaux (sous macOS, aussi par-dessus une app en plein écran). `stage.rs` la pose autour de l’icône d’Alfred
//!   près de l’heure, et la cache quand il n’a rien à montrer. Elle s’ouvre **sans prendre le focus** : la dictée ne le
//!   vole pas à l’app en cours. Seule la saisie au clavier le lui donne.
//! - **Calque** : plein écran sur l’écran actif, transparent, avec l’effet de flou du système (macOS : `hudWindow` ;
//!   Windows : Acrylic). Il prend le focus : Échap et les touches y répondent. La pastille reste, nette, par-dessus
//!   (AP-90) : un niveau plus haut sous macOS ; remise devant à l’ouverture et à chaque activation du calque sous Windows.
//! - macOS : les deux sont des panneaux qui n’activent pas Alfred (`NSPanel`), sur tous les espaces, plein écran
//!   compris. Une fenêtre ordinaire d’une app ordinaire n’entre pas dans l’espace d’une autre app en plein écran : la
//!   dictée partait, mais la pastille restait invisible (mesuré sous macOS 27).
//! - La pastille est créée au démarrage, cachée : son premier mot n’attend pas une page qui se charge. Cachée, elle ne
//!   dessine rien. Le calque n’est monté qu’à l’ouverture et détruit à la fermeture. Les deux chargent `pill.html`, une
//!   entrée légère, sans la coquille.
//! - Elles reprennent les arguments de WebView2 de la fenêtre principale (GPU, WebRTC) : toutes les vues du processus
//!   partagent un environnement, qui refuse des arguments différents.

#[cfg(target_os = "macos")]
use std::sync::Mutex;

use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use super::{stage, veil};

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
    /// Alfred parle de lui-même : il attend que la notification posée dans son coin parte.
    pub patient: bool,
    /// Le calque s’ouvre sans geste : il ne prend pas le clavier (AP-150).
    pub quiet: bool,
}

impl Change {
    pub const NONE: Change = Change { shown: None, focus: false, patient: false, quiet: false };

    pub fn merge(&mut self, newer: Change) {
        if let Some(shown) = newer.shown {
            // La demande de clavier d’une pastille refermée depuis ne vaut plus.
            self.focus = shown.0 && (self.focus || newer.focus);
            self.patient = newer.patient;
            self.quiet = newer.quiet;
            self.shown = Some(shown);
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Change::NONE
    }
}

/// Fait la demande. Un calque détruit garde son nom un court moment : le rouvrir attend qu’il soit libre, sinon il ne
/// revient pas. La pastille, elle, se cache seulement quand la page a fini de se replier (`stage::hide`).
pub async fn apply(app: &AppHandle, change: Change) {
    let Some((pill, overlay)) = change.shown else { return };
    if overlay {
        show_overlay(app, change.quiet);
    } else {
        close_overlay(app).await;
    }
    // Après le calque, qui prend le clavier : la saisie dans la pastille le reprend.
    if pill {
        prepare(app);
        let shown = app.clone();
        // Lire la barre attend le fil principal et UI Automation.
        let _ = tokio::task::spawn_blocking(move || stage::show(&shown)).await;
        raise_pill(app);
        // Refermée pendant qu’elle s’ouvrait : elle ne prend pas le clavier, ou le rend.
        if change.focus && super::wants_window() {
            focus_pill(app);
            if !super::wants_window() {
                release_keyboard(app);
            }
        }
    }
}

/// Les feuilles et le fond s’effacent ensemble, puis la fenêtre est détruite. Rouverte pendant le fondu, elle reste.
async fn close_overlay(app: &AppHandle) {
    if app.get_webview_window(OVERLAY).is_none() {
        return;
    }
    veil::begin();
    veil::fade(app, 0.0).await;
    if super::wants_overlay() {
        return;
    }
    veil::mark("fondu fini");
    #[cfg(windows)]
    if let Some(handle) = app.get_webview_window(OVERLAY).and_then(|window| window.hwnd().ok()) {
        super::veil_windows::closing(handle.0 as _);
    }
    close(app, OVERLAY).await;
    veil::mark("fenêtre détruite");
    veil::end("fermeture");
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
    /// Un clic dessus prend le clavier.
    pub focusable: bool,
    pub resizable: bool,
    pub shadow: bool,
    pub all_workspaces: bool,
    /// Visible aussi par-dessus une app en plein écran (macOS : panneau, `fullScreenAuxiliary`).
    pub above_full_screen: bool,
}

/// La pastille : elle ne prend jamais le clavier d’elle-même, ni par un clic (`focus_pill` le lui donne).
pub fn pill_spec() -> Spec {
    Spec {
        label: PILL,
        role: "pill",
        transparent: true,
        decorations: false,
        always_on_top: true,
        skip_taskbar: true,
        focused: false,
        focusable: false,
        resizable: false,
        shadow: false,
        all_workspaces: true,
        above_full_screen: true,
    }
}

/// Le calque : transparent, focus pris. Son fond flou vient de `veil`, quand la page a son contenu.
pub fn overlay_spec() -> Spec {
    Spec {
        label: OVERLAY,
        role: "overlay",
        transparent: true,
        decorations: false,
        always_on_top: true,
        skip_taskbar: true,
        focused: true,
        focusable: true,
        resizable: false,
        shadow: false,
        all_workspaces: true,
        above_full_screen: true,
    }
}

/// Arguments de WebView2 de la fenêtre principale, que toute vue du processus reprend.
pub fn browser_args(main: Option<&WindowConfig>) -> Option<String> {
    main.and_then(|main| main.additional_browser_args.clone())
}

/// Écran actif : celui du pointeur, sinon l’écran principal.
fn active_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    app.cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

fn builder<'a>(app: &'a AppHandle, spec: &Spec) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let init = format!("window.__ALFRED_FLOATING__ = {:?};", spec.role);
    let mut builder = WebviewWindowBuilder::new(app, spec.label, WebviewUrl::App(ENTRY.into()))
        .title("Alfred")
        .initialization_script(&init)
        .decorations(spec.decorations)
        .always_on_top(spec.always_on_top)
        .skip_taskbar(spec.skip_taskbar)
        .focused(takes_focus_at_birth(spec))
        .focusable(spec.focusable)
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
    if let Some(arguments) = browser_args(app.config().app.windows.first()) {
        builder = builder.additional_browser_args(&arguments);
    }
    builder
}

/// macOS : une page née avec le focus active toute l’application, même dans une fenêtre cachée (wry), et la grande
/// fenêtre passait devant (AP-149). Le clavier se prend ensuite, sans activer (`show_focused`).
fn takes_focus_at_birth(spec: &Spec) -> bool {
    spec.focused && !cfg!(target_os = "macos")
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

/// Crée la fenêtre de la pastille, cachée, si elle manque.
pub fn prepare(app: &AppHandle) {
    if app.get_webview_window(PILL).is_some() {
        return;
    }
    match build(app, &pill_spec(), None, Some(FIRST_SIZE)) {
        Ok(window) => {
            crate::platform::webview::harden(&window);
            // Au-dessus du calque, et de la barre des menus où elle se déroule.
            float(&window, &pill_spec(), Some(PILL_LEVEL));
            // Vide, elle laisse passer les clics ; la ronde de la scène les rend là où Alfred montre quelque chose.
            let _ = window.set_ignore_cursor_events(true);
            #[cfg(target_os = "macos")]
            on_panel(&window, |handle| unsafe { alfred_follow_pointer(handle) });
        }
        Err(error) => log::error!("Pastille impossible à ouvrir : {error}"),
    }
}

/// Taille avant la première place : la scène en donne une dès qu’elle se montre.
const FIRST_SIZE: (f64, f64) = (700.0, 720.0);

/// Niveau du calque : celui que tao donne à `always_on_top` (5, et pas le 3 de `NSFloatingWindowLevel`). Alfred le pose
/// lui-même : l’écart avec la pastille ne dépend pas de tao.
const OVERLAY_LEVEL: isize = 5;
/// La pastille passe au-dessus du calque, et de la barre des menus et de ses icônes (`NSStatusWindowLevel`, 25).
const PILL_LEVEL: isize = 26;

/// Comportement d’espace d’un panneau flottant (`NSWindowCollectionBehavior`) : sur tous les espaces
/// (`CanJoinAllSpaces`), y compris celui d’une app en plein écran (`FullScreenAuxiliary`). Retire ce qui les contredit :
/// `MoveToActiveSpace`, `FullScreenPrimary`, `FullScreenNone`.
#[cfg(any(target_os = "macos", test))]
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

/// La classe des panneaux flottants : un `NSPanel` qui peut prendre le clavier (Échap du calque ; la pastille, seulement
/// pour la saisie), comme la fenêtre de tao. Elle a la taille d’objet de la fenêtre de tao (`size`), dont le code lit et écrit
/// ses variables au même endroit. Des variables de remplissage comblent l’écart (`TaoWindow` ajoute un booléen à
/// `NSWindow`). `None` : écart impossible à combler, la fenêtre reste ordinaire.
#[cfg(target_os = "macos")]
fn panel_class(size: usize) -> Option<&'static objc2::runtime::AnyClass> {
    use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
    use objc2::{class, sel};
    static CLASSES: Mutex<Vec<&'static AnyClass>> = Mutex::new(Vec::new());
    extern "C-unwind" fn can_become_key(this: &AnyObject, _cmd: Sel) -> Bool {
        // SAFETY : `level` rend un entier et ne prend pas d’argument.
        let level: isize = unsafe { objc2::msg_send![this, level] };
        Bool::new(level != PILL_LEVEL || WRITES.load(std::sync::atomic::Ordering::Relaxed))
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

/// La pastille a-t-elle le droit de prendre le clavier ? Seulement pour la saisie.
static WRITES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Donne le clavier à la pastille, pour y écrire.
pub fn focus_pill(app: &AppHandle) {
    WRITES.store(true, std::sync::atomic::Ordering::Relaxed);
    let Some(window) = app.get_webview_window(PILL) else { return };
    #[cfg(target_os = "macos")]
    on_panel(&window, |handle| unsafe { alfred_take_keyboard(handle) });
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window.set_focusable(true);
        let _ = window.set_focus();
    }
}

/// La saisie est finie : le clavier revient à l’app en cours, et un clic sur la pastille ne le reprend plus.
pub fn release_keyboard(app: &AppHandle) {
    if !WRITES.swap(false, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(window) = app.get_webview_window(PILL) else { return };
    #[cfg(target_os = "macos")]
    on_panel(&window, |handle| unsafe { alfred_release_keyboard(handle) });
    #[cfg(not(target_os = "macos"))]
    let _ = window.set_focusable(false);
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn alfred_follow_pointer(window: *mut std::ffi::c_void);
    fn alfred_hover_panel(window: *mut std::ffi::c_void, over: bool);
    fn alfred_take_keyboard(window: *mut std::ffi::c_void);
    fn alfred_release_keyboard(window: *mut std::ffi::c_void);
    fn alfred_show_quietly(window: *mut std::ffi::c_void);
}

/// Un appel d’AppKit sur la fenêtre, sur le fil principal (`mac_bar.m`).
#[cfg(target_os = "macos")]
fn on_panel(window: &tauri::WebviewWindow, act: impl FnOnce(*mut std::ffi::c_void) + Send + 'static) {
    let held = window.clone();
    let _ = window.run_on_main_thread(move || {
        if let Some(handle) = held.ns_window().ok().filter(|handle| !handle.is_null()) {
            act(handle);
        }
    });
}

/// Ouvre le calque plein écran sur l’écran actif. Déjà ouvert, il ne reprend pas le clavier : l’utilisateur écrit
/// peut-être dans la pastille.
pub fn show_overlay(app: &AppHandle, quiet: bool) {
    if app.get_webview_window(OVERLAY).is_some() {
        return;
    }
    veil::begin();
    veil::reset();
    let screen = active_monitor(app).map(|monitor| {
        let scale = monitor.scale_factor();
        let (at, size) = (monitor.position().to_logical::<f64>(scale), monitor.size().to_logical::<f64>(scale));
        ((at.x, at.y), (size.width, size.height))
    });
    // Ouvert sans geste, il naît sans le focus (Windows) ; un clic dedans le lui donne.
    let spec = Spec { focused: !quiet, ..overlay_spec() };
    match build(app, &spec, screen.map(|(at, _)| at), screen.map(|(_, size)| size)) {
        Ok(window) => {
            crate::platform::webview::harden(&window);
            float(&window, &overlay_spec(), Some(OVERLAY_LEVEL));
            let handle = app.clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Focused(true)) {
                    raise_pill(&handle);
                }
            });
            #[cfg(windows)]
            if let Ok(handle) = window.hwnd() {
                super::veil_windows::opening(handle.0 as _);
            }
            veil::mark("fenêtre créée");
            // Transparente et vide, elle ne se voit pas encore.
            if quiet {
                show_quietly(&window);
            } else {
                show_focused(&window);
            }
            // La grande vue couvre l’écran : la souris est toujours sur elle. Ouverte sans geste (AP-150), elle n’a pas
            // le clavier, et WebKit ne lui donnerait ni survol ni info-bulle.
            #[cfg(target_os = "macos")]
            on_panel(&window, |handle| unsafe {
                alfred_follow_pointer(handle);
                alfred_hover_panel(handle, true);
            });
            veil::mark("fenêtre montrée");
            let app = app.clone();
            super::background(async move { veil::watch(&app).await });
        }
        Err(error) => log::error!("Calque impossible à ouvrir : {error}"),
    }
}

/// Montre la fenêtre et lui donne le clavier. macOS : sans activer Alfred (AP-149). `set_focus` active toute
/// l’application (tao : `activateIgnoringOtherApps`), et la grande fenêtre passait devant. Le panneau non activant prend
/// le clavier seul ; détruit, il le rend à l’app en cours. Windows : prendre le clavier active le processus, pas la
/// fenêtre principale.
fn show_focused(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    on_panel(window, |handle| unsafe { alfred_take_keyboard(handle) });
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Montre la fenêtre devant, sans toucher au clavier : il continue d’écrire dans son application.
fn show_quietly(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    on_panel(window, |handle| unsafe { alfred_show_quietly(handle) });
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
        if let Ok(handle) = window.hwnd() {
            // SAFETY : la poignée vient de la fenêtre qui vient d’être créée.
            unsafe { ShowWindow(handle.0 as _, SW_SHOWNOACTIVATE) };
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = window.show();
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

    /// Les demandes qui s’accumulent : la dernière compte, pas l’ordre des tâches.
    #[test]
    fn the_last_window_request_wins() {
        let mut wanted = Change::default();
        assert!(wanted.is_empty());
        wanted.merge(Change { shown: Some((true, false)), focus: true, patient: false, quiet: false });
        // Un état redit sans focus ne retire pas le clavier demandé.
        wanted.merge(Change { shown: Some((true, true)), ..Change::default() });
        assert_eq!(wanted, Change { shown: Some((true, true)), focus: true, patient: false, quiet: false });
        wanted.merge(Change { shown: Some((false, false)), ..Change::default() });
        assert_eq!((wanted.shown, wanted.focus), (Some((false, false)), false));
    }

    #[test]
    fn the_pill_is_a_floating_window_that_does_not_take_the_focus() {
        let pill = pill_spec();
        assert_eq!(pill.label, "pastille");
        assert!(pill.transparent && !pill.decorations && pill.always_on_top && pill.skip_taskbar);
        assert!(!pill.focused && !pill.focusable, "ni la dictée ni un clic ne volent le clavier");
        assert!(!pill.resizable && !pill.shadow && pill.all_workspaces);
        assert!(pill.above_full_screen, "visible aussi par-dessus une app en plein écran");
        assert!(PILL_LEVEL > 25 && PILL_LEVEL > OVERLAY_LEVEL, "devant la barre des menus et le calque");
    }

    #[test]
    fn the_overlay_opens_transparent_and_takes_the_focus() {
        let overlay = overlay_spec();
        assert_eq!(overlay.label, "calque");
        assert!(overlay.transparent && !overlay.decorations && overlay.always_on_top && overlay.skip_taskbar);
        assert!(overlay.focused);
        assert_eq!(takes_focus_at_birth(&overlay), cfg!(not(target_os = "macos")), "sur Mac, rien n’active Alfred");
        assert!(overlay.above_full_screen, "« Montre-moi » se voit aussi par-dessus une app en plein écran");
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

    /// macOS : l’animation d’ouverture d’AppKit laissait un fil par ouverture de la pastille, jusqu’à remplir la file du
    /// système. Une fausse fenêtre note le réglage : une vraie ne se crée que sur le fil principal.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_floating_window_has_no_system_animation() {
        use objc2::runtime::{AnyObject, ClassBuilder, Sel};
        use objc2::{class, msg_send, sel};
        use std::sync::atomic::{AtomicIsize, Ordering};
        static ANIMATION: AtomicIsize = AtomicIsize::new(0);
        extern "C-unwind" fn animation(_: &AnyObject, _: Sel, value: isize) {
            ANIMATION.store(value, Ordering::SeqCst);
        }
        extern "C-unwind" fn level(_: &AnyObject, _: Sel, _: isize) {}
        let mut builder = ClassBuilder::new(c"AlfredTestFloating", class!(NSObject)).unwrap();
        // SAFETY : les deux signatures sont celles de `NSWindow`.
        unsafe {
            builder.add_method(sel!(setAnimationBehavior:), animation as extern "C-unwind" fn(_, _, _));
            builder.add_method(sel!(setLevel:), level as extern "C-unwind" fn(_, _, _));
        }
        let class = builder.register();
        // SAFETY : l’objet répond aux seuls messages envoyés à une fenêtre ordinaire.
        let done = unsafe {
            let window: *mut AnyObject = msg_send![class, new];
            set_floating(window.cast(), true, Some(PILL_LEVEL))
        };
        assert_eq!(done, Ok(false));
        assert_eq!(ANIMATION.load(Ordering::SeqCst), 2, "NSWindowAnimationBehaviorNone");
    }

    /// macOS : fermer une carte ouvrait la grande fenêtre. Le style non activant posé après la création ne suffit pas : le
    /// système doit l’apprendre par `_setPreventsActivation:`. Un faux panneau note l’appel : un vrai ne se crée que sur
    /// le fil principal.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_click_on_a_floating_panel_never_activates_alfred() {
        use objc2::runtime::{AnyObject, Bool, ClassBuilder, Sel};
        use objc2::{class, msg_send, sel};
        use std::sync::atomic::{AtomicBool, Ordering};
        static PREVENTED: AtomicBool = AtomicBool::new(false);
        extern "C-unwind" fn prevents(_: &AnyObject, _: Sel, value: Bool) {
            PREVENTED.store(value.as_bool(), Ordering::SeqCst);
        }
        extern "C-unwind" fn read(_: &AnyObject, _: Sel) -> usize {
            0
        }
        extern "C-unwind" fn write(_: &AnyObject, _: Sel, _: usize) {}
        extern "C-unwind" fn hides(_: &AnyObject, _: Sel, _: Bool) {}
        // Le vrai panneau d’AppKit connaît l’appel : s’il disparaît d’un macOS, cet essai le dit.
        let known: bool = unsafe { msg_send![class!(NSPanel), instancesRespondToSelector: sel!(_setPreventsActivation:)] };
        assert!(known, "AppKit n’a plus _setPreventsActivation:");
        let mut builder = ClassBuilder::new(c"AlfredTestPanel", class!(NSPanel)).unwrap();
        // SAFETY : les signatures sont celles de `NSPanel`.
        unsafe {
            builder.add_method(sel!(_setPreventsActivation:), prevents as extern "C-unwind" fn(_, _, _));
            for name in [sel!(styleMask), sel!(collectionBehavior)] {
                builder.add_method(name, read as extern "C-unwind" fn(_, _) -> _);
            }
            for name in [sel!(setStyleMask:), sel!(setCollectionBehavior:), sel!(setAnimationBehavior:), sel!(setLevel:)] {
                builder.add_method(name, write as extern "C-unwind" fn(_, _, _));
            }
            for name in [sel!(setHidesOnDeactivate:), sel!(setCanHide:)] {
                builder.add_method(name, hides as extern "C-unwind" fn(_, _, _));
            }
        }
        let class = builder.register();
        // SAFETY : allouée sans `init`, aucune fenêtre ne s’ouvre ; l’objet répond à tous les messages envoyés.
        let done = unsafe {
            let window: *mut AnyObject = msg_send![class, alloc];
            set_floating(window.cast(), true, Some(PILL_LEVEL))
        };
        assert_eq!(done, Ok(true));
        assert!(PREVENTED.load(Ordering::SeqCst), "un clic sur la pastille activerait Alfred");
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
}
