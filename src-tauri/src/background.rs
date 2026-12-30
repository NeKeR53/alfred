//! Alfred en arrière-plan (AP-1, `docs/agents-et-pastille.md`) : une icône dans la barre des menus (macOS) ou la zone
//! de notification (Windows), avec Ouvrir Alfred, Parler à Alfred, Parler en continu (AP-12) et Quitter. Un clic gauche
//! montre ce qu’Alfred a à dire, sinon ses agents (AP-103, `pill/icon.rs`) ; un clic droit ouvre le menu ; sous Windows, un
//! double clic ouvre Alfred. Fermer la fenêtre principale la cache au lieu de quitter, si le réglage le permet (allumé par défaut) : le cœur, les automatisations, les planifications
//! et les conversations continuent, fenêtre cachée. « Quitter » et Cmd+Q arrêtent vraiment Alfred.
//!
//! - Le réglage « Garder Alfred en arrière-plan » vit dans la base d’Alfred (`background.keepOnClose`) ; sa valeur est
//!   gardée en mémoire, si bien que la fermeture ne lit jamais la base sur le fil principal.
//! - « Ouvrir Alfred à l’ouverture de session » est l’état du système (plugin autostart : agent de lancement sous
//!   macOS, clé Run sous Windows), lu et écrit à la demande : l’utilisateur peut aussi le retirer dans les réglages du
//!   système. Lancé ainsi, Alfred reçoit `--hidden` et démarre caché.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_autostart::ManagerExt;

use crate::error::{opt_arg, AppError, AppResult};
use crate::i18n::tr;
use crate::pill::home_life;
use crate::state::AppState;

/// Réglage « Garder Alfred en arrière-plan quand je ferme la fenêtre ».
pub const KEEP_SETTING: &str = "background.keepOnClose";

/// Argument du démarrage à l’ouverture de session : Alfred démarre sans montrer sa fenêtre.
pub const HIDDEN_FLAG: &str = "--hidden";

/// Événement « Parler à Alfred », émis vers toutes les fenêtres ; la pastille (AP-2) s’ouvre en même temps.
pub const TALK_EVENT: &str = "alfred:talk";

const MAIN: &str = "main";
/// Préfixe des étiquettes des fenêtres de page (`page_windows`) ; les capacités (`capabilities/default.json`) l’autorisent.
pub const PAGE_PREFIX: &str = "page-";
/// La seule icône d’Alfred près de l’heure.
pub const TRAY_ID: &str = "alfred";
const OPEN_ITEM: &str = "background.open";
const TALK_ITEM: &str = "background.talk";
const LIVE_ITEM: &str = "background.live";
const QUIT_ITEM: &str = "background.quit";
/// Préfixe des lignes d’activité du menu (AP-10) : la suite est l’identifiant de l’activité.
const ACTIVITY_ITEM: &str = "background.activity:";

static KEEP_ON_CLOSE: AtomicBool = AtomicBool::new(true);
static APP: OnceLock<AppHandle> = OnceLock::new();

/// Ce que devient une fenêtre dont on demande la fermeture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnClose {
    /// Elle se cache : Alfred continue en arrière-plan.
    Hide,
    /// Elle se ferme vraiment.
    Close,
}

/// Seule la fenêtre principale se cache, et seulement si le réglage le demande. Les fenêtres de page et la fenêtre
/// Agent détachée se ferment comme avant.
pub fn on_close(label: &str, keep_on_close: bool) -> OnClose {
    if label == MAIN && keep_on_close {
        OnClose::Hide
    } else {
        OnClose::Close
    }
}

/// Une fenêtre vient d’être détruite : reste-t-il de quoi se servir d’Alfred ? Les fenêtres cachées de la pastille ne
/// comptent pas : elles gardaient en vie un Alfred sans fenêtre principale, que rien ne pouvait rouvrir.
pub fn nothing_left<'a>(destroyed: &str, mut windows: impl Iterator<Item = &'a str>) -> bool {
    !windows.any(|label| label != destroyed && (label == MAIN || label.starts_with(PAGE_PREFIX)))
}

/// Le réglage en cours (allumé tant qu’il n’a jamais été changé).
pub fn keeps_running() -> bool {
    KEEP_ON_CLOSE.load(Ordering::Relaxed)
}

/// Applique la valeur enregistrée : absente ou illisible, le défaut (allumé).
pub fn apply_setting(value: Option<&Value>) {
    KEEP_ON_CLOSE.store(value.and_then(Value::as_bool).unwrap_or(true), Ordering::Relaxed);
}

/// Alfred a-t-il été lancé caché (ouverture de session) ? Le premier argument est l’exécutable.
pub fn starts_hidden<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    args.into_iter().skip(1).any(|arg| arg.as_ref() == HIDDEN_FLAG)
}

/// Pourquoi la grande fenêtre vient devant : un geste, jamais de soi-même (AP-149). Écrit au journal, sans donnée privée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// L’icône du Dock, ou `open`.
    #[cfg(target_os = "macos")]
    Dock,
    /// « Ouvrir Alfred », au menu de l’icône.
    Menu,
    SecondLaunch,
    /// Double clic sur Alfred.
    DoubleClick,
    /// « Ouvrir la conversation », ou la page d’une carte.
    Conversation,
    /// « Ouvre Alfred », dit ou écrit.
    Voice,
    /// Une activité, au menu de l’icône ou sur sa carte.
    Activity,
    /// Une conversation choisie dans la fenêtre Agent détachée.
    DetachedWindow,
}

/// Montre la fenêtre principale et la met au premier plan. La seule porte.
pub fn reveal_main<R: Runtime>(app: &AppHandle<R>, reason: Reason) {
    crate::journal_local::main_window(&format!("ouverte, {reason:?}"), None);
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Cache la fenêtre principale à la place de la fermer.
pub fn hide_main<R: Runtime>(window: &tauri::Window<R>) {
    let _ = window.hide();
}

/// « Parler à Alfred » : l’événement part vers toutes les fenêtres, et la pastille s’ouvre en saisie au clavier (AP-2).
fn talk<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit(TALK_EVENT, ());
    crate::pill::talk();
}

fn tray_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let open = MenuItem::with_id(app, OPEN_ITEM, tr("Ouvrir Alfred"), true, None::<&str>)?;
    let talk = MenuItem::with_id(app, TALK_ITEM, tr("Parler à Alfred"), true, None::<&str>)?;
    // Conversation vocale continue (AP-12) : on parle, Alfred répond à voix haute, puis réécoute.
    let live = MenuItem::with_id(app, LIVE_ITEM, tr("Parler en continu"), true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, QUIT_ITEM, tr("Quitter Alfred"), true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &talk, &live, &separator])?;
    // Activités en cours (AP-10) : un titre, puis une ligne par activité ; un clic l’ouvre.
    let activities = crate::pill::activities::menu_entries();
    if !activities.is_empty() {
        menu.append(&MenuItem::with_id(app, "activities", tr("En cours"), false, None::<&str>)?)?;
        for (id, label) in activities {
            menu.append(&MenuItem::with_id(app, format!("{ACTIVITY_ITEM}{id}"), label, true, None::<&str>)?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&quit)?;
    Ok(menu)
}

/// Montre la fenêtre principale, depuis la pastille.
pub fn open(reason: Reason) {
    if let Some(app) = APP.get() {
        reveal_main(app, reason);
    }
}

/// Les processus qui parlent pour une notification cliquée.
#[cfg(any(target_os = "macos", test))]
const NOTIFIERS: [&str; 3] = ["NotificationCenter", "UserNotificationCenter", "usernoted"];

/// macOS redemande Alfred. `sender` : le processus qui le demande, s’il est connu. Une notification montre la pile, pas la
/// grande fenêtre ; tout le reste, inconnu compris, ouvre comme avant.
#[cfg(any(target_os = "macos", test))]
pub fn from_a_notification(sender: Option<&str>) -> bool {
    sender.is_some_and(|sender| NOTIFIERS.contains(&sender))
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn alfred_event_sender(name: *mut std::ffi::c_char, size: usize);
    fn alfred_watch_front();
    fn alfred_give_front_back();
}

/// Retient, en mémoire seulement, l’application devant : un clic sur une notification active Alfred avant de le lui dire.
pub fn watch_front() {
    // SAFETY : appelée au démarrage, sur le fil principal.
    #[cfg(target_os = "macos")]
    unsafe {
        alfred_watch_front();
    }
}

/// Clic sur l’icône du Dock, `open`, ou clic sur une notification (AP-149).
#[cfg(target_os = "macos")]
pub fn reopen<R: Runtime>(app: &AppHandle<R>) {
    let mut name = [0 as std::ffi::c_char; 256];
    // SAFETY : sur le fil principal, pendant la demande ; `name` a la taille annoncée et finit par un zéro.
    unsafe { alfred_event_sender(name.as_mut_ptr(), name.len()) };
    // SAFETY : la fonction écrit toujours son zéro final.
    let sender = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }.to_string_lossy().into_owned();
    if from_a_notification(Some(&sender)) {
        crate::journal_local::main_window("fermée, clic sur une notification", Some(&sender));
        // SAFETY : sur le fil principal.
        unsafe { alfred_give_front_back() };
        crate::pill::show_news();
    } else {
        crate::journal_local::main_window("redemandée par le système", Some(&sender));
        reveal_main(app, Reason::Dock);
    }
}

/// Le menu de l’icône, au pointeur, depuis cette fenêtre : Alfred vit dans la barre et son icône est partie (AP-126).
pub fn show_menu(label: &'static str) {
    let Some(app) = APP.get() else { return };
    let main = app.clone();
    let asked = app.run_on_main_thread(move || {
        let Some(window) = main.get_webview_window(label) else { return };
        if let Err(error) = tray_menu(&main).and_then(|menu| window.popup_menu(&menu)) {
            log::warn!("menu d’Alfred non montré : {error}");
        }
    });
    if let Err(error) = asked {
        log::warn!("menu d’Alfred non montré : {error}");
    }
}

/// Pose l’icône et garde l’application pour les réglages. Appelée une fois, au démarrage.
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let _ = APP.set(app.clone());
    watch_front();
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(TOOLTIP)
        .icon(crate::pill::icon::first())
        .icon_as_template(true)
        .menu(&tray_menu(app)?)
        // Le clic gauche est à Alfred ; le menu s’ouvre au clic droit.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN_ITEM => reveal_main(app, Reason::Menu),
            TALK_ITEM => talk(app),
            LIVE_ITEM => crate::pill::talk_live(),
            QUIT_ITEM => app.exit(0),
            other => {
                if let Some(id) = other.strip_prefix(ACTIVITY_ITEM) {
                    crate::pill::activities::open_from_menu(id);
                }
            }
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => crate::pill::icon_pressed(),
            TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                crate::pill::icon_left();
                reveal_main(tray.app_handle(), Reason::DoubleClick);
            }
            TrayIconEvent::Enter { rect, .. } => crate::pill::icon_pointed(icon_rect(rect)),
            _ => {}
        });
    builder.build(app)?;
    crate::pill::icon::start(app);
    Ok(())
}

/// Nom de l’icône ; il s’efface pendant qu’Alfred dit lui-même ce qu’il fait.
const TOOLTIP: &str = "Alfred";

/// L’icône part quand Alfred vit dans la barre, et revient au repli (AP-126).
pub fn show_icon(app: &AppHandle, shown: bool) {
    crate::pill::icon::with_icon(app, move |tray| tray.set_visible(shown).ok());
}

pub fn show_tooltip(app: &AppHandle, shown: bool) {
    crate::pill::icon::with_icon(app, move |tray| tray.set_tooltip(shown.then_some(TOOLTIP)).ok());
}

/// Le rectangle de l’icône, dans l’unité du système : pixels, ou points sur le Mac.
fn icon_rect(rect: tauri::Rect) -> crate::pill::stage::Rect {
    // tray-icon multiplie les points du Mac par l’échelle : deux fois plus de pixels que de points ici.
    let scale = if cfg!(target_os = "macos") { APP.get().and_then(tray_scale).unwrap_or(1.0) } else { 1.0 };
    let (at, size) = (rect.position.to_physical::<f64>(1.0), rect.size.to_physical::<f64>(1.0));
    crate::pill::stage::Rect { x: at.x / scale, y: at.y / scale, width: size.width / scale, height: size.height / scale }
}

fn tray_scale(app: &AppHandle) -> Option<f64> {
    app.primary_monitor().ok().flatten().map(|monitor| monitor.scale_factor())
}

/// Centre de l’icône dans la barre des tâches, en pixels.
#[cfg(windows)]
pub fn icon_center(app: &AppHandle) -> Option<f64> {
    let rect = icon_rect(crate::pill::icon::with_icon(app, |tray| tray.rect().ok().flatten())?);
    Some(rect.x + rect.width / 2.0)
}

/// La langue a changé, ou les activités en cours (AP-10) : le menu de l’icône se refait. Tout se passe sur le fil
/// principal, recherche de l’icône comprise : `TrayIcon` compte ses copies sans verrou, et une copie prise ou lâchée
/// sur un autre fil abîme la mémoire d’Alfred. L’appelant n’attend pas : il peut tenir un verrou.
pub fn refresh_menu() {
    let Some(app) = APP.get() else { return };
    let main = app.clone();
    let asked = app.run_on_main_thread(move || {
        let Some(tray) = main.tray_by_id(TRAY_ID) else { return };
        if let Err(error) = tray_menu(&main).and_then(|menu| tray.set_menu(Some(menu))) {
            log::warn!("menu de l’icône d’Alfred non refait : {error}");
        }
    });
    if let Err(error) = asked {
        log::warn!("menu de l’icône d’Alfred non refait : {error}");
    }
}

fn autostart_app() -> AppResult<&'static AppHandle> {
    APP.get().ok_or_else(|| AppError::new("Le démarrage avec la session se règle seulement dans l’application."))
}

/// Alfred s’ouvre-t-il à l’ouverture de session ? Lu dans le système à chaque fois.
fn launch_at_login() -> AppResult<bool> {
    autostart_app()?
        .autolaunch()
        .is_enabled()
        .map_err(|error| AppError::new(format!("Le démarrage avec la session n’a pas pu être lu : {error}")))
}

fn set_launch_at_login(enabled: bool) -> AppResult<()> {
    let manager = autostart_app()?.autolaunch();
    let result = if enabled { manager.enable() } else { manager.disable() };
    result.map_err(|error| AppError::new(format!("Le démarrage avec la session n’a pas pu être changé : {error}")))
}

/// Les réglages ; une panne du démarrage avec la session ne cache pas l’autre réglage : elle est dite à part.
fn settings() -> Value {
    let (launch, error) = match launch_at_login() {
        Ok(enabled) => (Some(enabled), None),
        Err(error) => (None, Some(crate::i18n::translate(&error.message))),
    };
    // Où vit Alfred (AP-126) : `null` quand ce système n’a pas ce choix.
    json!({ "keepOnClose": keeps_running(), "launchAtLogin": launch, "launchAtLoginError": error, "home": home_life::setting() })
}

#[track_caller]

fn lock_db(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// `background.settings` lit les réglages ; `background.set` change ceux qu’il reçoit et rend leur état.
/// Le système peut être lent (agent de lancement, registre) : `dispatch` traite déjà la commande hors des fils
/// asynchrones.
pub async fn handle(state: &AppState, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "background.settings" => Some(Ok(settings())),
        "background.set" => Some(set(state, args)),
        _ => None,
    }
}

/// Où vit Alfred : sa place change tout de suite.
pub fn apply_home(value: Option<&Value>) {
    home_life::apply_setting(value);
    if let Some(app) = APP.get() {
        home_life::start(app);
    }
}

fn set(state: &AppState, args: &Value) -> AppResult<Value> {
    if let Some(keep) = opt_arg::<bool>(args, "keepOnClose")? {
        crate::app_db::set_setting(&*lock_db(state)?, KEEP_SETTING, &Value::Bool(keep))?;
        KEEP_ON_CLOSE.store(keep, Ordering::Relaxed);
    }
    if let Some(launch) = opt_arg::<bool>(args, "launchAtLogin")? {
        set_launch_at_login(launch)?;
    }
    if let Some(home) = opt_arg::<String>(args, "home")? {
        let home = Value::String(home);
        crate::app_db::set_setting(&*lock_db(state)?, home_life::SETTING, &home)?;
        apply_home(Some(&home));
    }
    Ok(settings())
}

/// La fenêtre principale demande ce que fait sa croix (`src/shell/windowClose.ts`) : la cacher (le cœur l’a déjà
/// cachée, il ne reste qu’à enregistrer les conversations) ou la fermer vraiment.
#[tauri::command]
pub async fn alfred_close_hides() -> bool {
    on_close(MAIN, keeps_running()) == OnClose::Hide
}

#[cfg(test)]
mod tests {
    /// Seul le centre de notifications est détourné : un expéditeur inconnu ouvre la grande fenêtre, comme avant.
    #[test]
    fn only_a_notification_keeps_the_main_window_closed() {
        for sender in super::NOTIFIERS {
            assert!(super::from_a_notification(Some(sender)), "{sender}");
        }
        for sender in [None, Some(""), Some("Dock"), Some("open"), Some("launchservicesd"), Some("Finder")] {
            assert!(!super::from_a_notification(sender), "{sender:?}");
        }
    }

    /// Une seule porte pour la grande fenêtre (AP-149) : `set_focus` et `reveal_main` ne servent qu’ici, chacun pour sa
    /// raison. Un nouvel appel fait venir Alfred devant : il demande un geste de l’utilisateur.
    #[test]
    fn nothing_else_brings_alfred_to_the_front() {
        let allowed: &[(&str, &str, usize, &str)] = &[
            ("background.rs", "reveal_main(", 4, "`open`, le Dock, le menu et le double clic sur l’icône"),
            ("background.rs", ".set_focus()", 1, "la porte elle-même"),
            ("lib.rs", "reveal_main(", 1, "second lancement"),
            ("pill/activities.rs", "reveal_main(", 1, "une activité choisie"),
            ("agents/window.rs", "reveal_main(", 1, "une conversation choisie dans la fenêtre Agent"),
            ("agents/window.rs", ".set_focus()", 1, "la fenêtre Agent, demandée"),
            ("page_windows.rs", ".set_focus()", 1, "une fenêtre de page, demandée"),
            ("pill/windows.rs", ".set_focus()", 2, "hors macOS : saisie dans la pastille et grande vue, jamais la grande fenêtre"),
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let (mut found, mut folders) = (std::collections::BTreeMap::new(), vec![root.clone()]);
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                    let source = std::fs::read_to_string(&path).unwrap();
                    let code = source.split("#[cfg(test)]\nmod tests").next().unwrap();
                    for line in code.lines().map(str::trim_start).filter(|line| !line.starts_with("//")) {
                        for call in ["reveal_main(", ".set_focus()"] {
                            let count = line.matches(call).count();
                            if count > 0 {
                                *found.entry((name.clone(), call)).or_insert(0) += count;
                            }
                        }
                    }
                }
            }
        }
        let expected: std::collections::BTreeMap<_, _> = allowed.iter().map(|(file, call, count, _)| ((file.to_string(), *call), *count)).collect();
        // `pub fn reveal_main<R: Runtime>(` ne compte pas : le nom y est suivi de ses paramètres de type.
        assert_eq!(found, expected, "un appel de plus fait venir Alfred devant : quel geste le demande ?");
    }

    use super::*;

    #[test]
    fn alfred_ends_when_only_hidden_pill_windows_are_left() {
        let left = |destroyed: &str, windows: &[&str]| nothing_left(destroyed, windows.iter().copied());
        assert!(left("main", &["main", "pill", "pill-agents"]));
        assert!(!left("main", &["main", "page-agents", "pill"]), "une page se ferme encore");
        assert!(left("page-agents", &["page-agents", "pill"]));
        assert!(!left("page-notes", &["main", "page-notes", "pill"]));
        assert!(!left("pill", &["main", "pill"]));
    }

    #[test]
    fn closing_the_main_window_hides_it_only_when_the_setting_is_on() {
        assert_eq!(on_close("main", true), OnClose::Hide);
        assert_eq!(on_close("main", false), OnClose::Close);
        // Fenêtres de page et fenêtre Agent détachée : elles se ferment, quel que soit le réglage.
        assert_eq!(on_close("page-notes-liste", true), OnClose::Close);
        assert_eq!(on_close(crate::agents::window::LABEL, true), OnClose::Close);
        assert_eq!(on_close("page-notes-liste", false), OnClose::Close);
    }

    #[test]
    fn the_setting_is_on_until_turned_off() {
        apply_setting(None);
        assert!(keeps_running());
        apply_setting(Some(&Value::Null));
        assert!(keeps_running());
        apply_setting(Some(&json!("oui")));
        assert!(keeps_running());
        apply_setting(Some(&json!(false)));
        assert!(!keeps_running());
        apply_setting(Some(&json!(true)));
        assert!(keeps_running());
    }

    /// `TrayIcon` contient un `Rc`, que Tauri déclare à tort utilisable sur tout fil : l’icône ne se cherche que dans
    /// une fermeture envoyée au fil principal. Aucun essai ne le provoque à coup sûr : la source est relue.
    #[test]
    fn the_tray_icon_is_only_touched_on_the_main_thread() {
        let source = include_str!("background.rs").split("mod tests {").next().unwrap();
        let refresh = source.split("pub fn refresh_menu()").nth(1).unwrap().split("\n}\n").next().unwrap();
        let (before, inside) = refresh.split_once("run_on_main_thread(move || {").expect("le menu se refait sur le fil principal");
        assert!(!before.contains("tray_by_id"));
        assert!(inside.split("\n    });").next().unwrap().contains("tray_by_id(TRAY_ID)"));
        assert_eq!(source.matches("tray_by_id").count(), 1, "une seule recherche de l’icône");
    }

    #[test]
    fn the_login_launch_starts_hidden() {
        assert!(starts_hidden(["/Applications/Alfred.app/Contents/MacOS/alfred", HIDDEN_FLAG]));
        assert!(!starts_hidden(["/Applications/Alfred.app/Contents/MacOS/alfred"]));
        // L’exécutable lui-même ne compte pas, et seul l’argument exact compte.
        assert!(!starts_hidden([HIDDEN_FLAG]));
        assert!(!starts_hidden(["alfred", "--hidden-extra", "hidden"]));
    }

    /// La fenêtre principale naît cachée dans les deux configurations : `setup` la montre, sauf au démarrage à
    /// l’ouverture de session. Visible dès sa création, elle apparaîtrait un instant au démarrage caché.
    #[test]
    fn the_main_window_is_created_hidden_and_shown_by_setup() {
        for (name, source) in [
            ("tauri.conf.json", include_str!("../tauri.conf.json")),
            ("tauri.windows.conf.json", include_str!("../tauri.windows.conf.json")),
        ] {
            let config: Value = serde_json::from_str(source).expect("configuration lisible");
            let main = &config["app"]["windows"][0];
            assert_eq!(main["label"], "main", "{name}");
            assert_eq!(main["visible"], false, "{name}");
        }
        let setup = include_str!("lib.rs");
        assert!(setup.contains("if !background::starts_hidden(std::env::args_os())"));
    }

    #[test]
    fn without_the_app_the_login_launch_is_said_unreadable_not_off() {
        let value = settings();
        assert_eq!(value["launchAtLogin"], Value::Null);
        assert!(value["launchAtLoginError"].as_str().is_some_and(|error| !error.is_empty()));
    }
}
