//! La barre des tâches de Windows (AP-103), en pixels. Mesuré sous Windows 11 et Windows Server 2025, le 2026-12-22 :
//! une fenêtre au premier plan se pose dans la barre sans prendre le clavier ; un clic sur la barre la couvre, et la
//! remettre devant suffit ; avec le menu Démarrer ou la recherche ouverts, la barre passe devant tout, et le texte sort.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::AppHandle;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_SWITCHDESKTOP};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible, SetWindowPos, GW_HWNDPREV, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
};

use super::super::home::Button;
use super::{Bar, Buttons, Glance, Rect, Side};

/// La fenêtre de la pastille : la ronde la relit 25 fois par seconde sans passer par le fil principal.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Tours de suite où la barre est restée devant malgré tout.
static UNDER: AtomicU32 = AtomicU32::new(0);
/// Au-delà, la barre refuse la pastille.
const REFUSED: u32 = 4;
/// Bord droit des boutons de la barre, gardé d’une ouverture à l’autre.
static BUTTONS: Mutex<Option<f64>> = Mutex::new(None);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn class_of(window: HWND) -> String {
    let mut name = [0u16; 128];
    // SAFETY : le tampon a la taille annoncée ; une fenêtre fermée donne une longueur nulle.
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

fn rect_of(window: HWND) -> Option<Rect> {
    let mut found = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY : une fenêtre fermée donne une erreur, sans effet.
    (unsafe { GetWindowRect(window, &mut found) } != 0).then(|| area(&found))
}

fn area(found: &RECT) -> Rect {
    Rect {
        x: f64::from(found.left),
        y: f64::from(found.top),
        width: f64::from(found.right - found.left),
        height: f64::from(found.bottom - found.top),
    }
}

/// Nom du programme d’une fenêtre, en minuscules, et son processus.
fn program_of(window: HWND) -> (u32, String) {
    let mut process = 0;
    let mut path = [0u16; 512];
    let mut length = path.len() as u32;
    // SAFETY : la poignée du processus est fermée ici ; le tampon a la taille annoncée.
    unsafe {
        GetWindowThreadProcessId(window, &mut process);
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return (process, String::new());
        }
        if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length) == 0 {
            length = 0;
        }
        CloseHandle(handle);
    }
    let path = String::from_utf16_lossy(&path[..length as usize]).to_lowercase();
    (process, path.rsplit('\\').next().unwrap_or_default().to_string())
}

/// La barre des tâches de cet écran, et si c’est la principale : elle seule porte les icônes.
fn taskbar(monitor: HMONITOR) -> Option<(HWND, bool)> {
    // SAFETY : recherches de fenêtres par classe, sans effet.
    unsafe {
        if let Some(main) = main_bar().filter(|main| MonitorFromWindow(*main, MONITOR_DEFAULTTONEAREST) == monitor) {
            return Some((main, true));
        }
        let class = wide("Shell_SecondaryTrayWnd");
        let mut other = std::ptr::null_mut();
        loop {
            other = FindWindowExW(std::ptr::null_mut(), other, class.as_ptr(), std::ptr::null());
            if other.is_null() {
                return None;
            }
            if MonitorFromWindow(other, MONITOR_DEFAULTTONEAREST) == monitor {
                return Some((other, false));
            }
        }
    }
}

/// La barre principale : elle porte l’heure, et Alfred quand il y vit.
fn main_bar() -> Option<HWND> {
    // SAFETY : recherche d’une fenêtre par classe, sans effet.
    let found = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null()) };
    (!found.is_null()).then_some(found)
}

/// L’écran et son échelle.
fn monitor_area(monitor: HMONITOR) -> Option<(Rect, f64)> {
    // SAFETY : la structure a sa taille, et ne sert que si l’appel a réussi.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        let (mut dpi, mut same) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        Some((area(&info.rcMonitor), f64::from(dpi.max(96)) / 96.0))
    }
}

/// Ce qui se voit d’une barre horizontale. Masquée automatiquement, elle laisse deux pixels : 0.
fn seen(bar: &Rect, screen: &Rect, scale: f64) -> f64 {
    let shown = bar.bottom().min(screen.bottom()) - bar.y.max(screen.y);
    if shown > 20.0 * scale {
        shown
    } else {
        0.0
    }
}

/// La barre principale d’un coup d’œil, sans lire ses boutons (AP-126).
pub fn glance() -> Option<Glance> {
    let window = main_bar()?;
    let bar = rect_of(window)?;
    // SAFETY : lectures sans effet.
    let (monitor, front) = unsafe { (MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), GetForegroundWindow()) };
    let (screen, scale) = monitor_area(monitor)?;
    let hidden = bar.width > bar.height && seen(&bar, &screen, scale) == 0.0;
    Some(Glance { screen, bar, scale, centered: centered(), covered: hidden || covered(&screen), front: front as isize })
}

/// Démarrer est-il au centre ? Windows 11 le met là tant que l’utilisateur n’a rien choisi ; avant, il est à gauche.
fn centered() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    let chosen = winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced")
        .and_then(|bar| bar.get_value::<u32, _>("TaskbarAl"));
    chosen.map_or(true, |side| side != 0)
}

/// Les boutons de la barre principale et la zone de l’heure. Peut attendre Windows : à appeler sur un fil à part.
pub fn buttons() -> Buttons {
    let bar = main_bar().ok_or("barre des tâches introuvable")?;
    // SAFETY : recherche d’une fenêtre fille, sans effet.
    let clock = rect_of(unsafe { FindWindowExW(bar, std::ptr::null_mut(), wide("TrayNotifyWnd").as_ptr(), std::ptr::null()) });
    if !crate::platform::windows_env::keep_com_open() {
        return Err("COM de Windows indisponible".into());
    }
    let buttons = all_buttons(bar).map_err(|error| format!("UI Automation : {}", error.code()))?;
    Ok((buttons, clock))
}

/// Tous les boutons de la barre, en une seule demande à Explorer : nom technique, classe et rectangle.
fn all_buttons(bar: HWND) -> windows::core::Result<Vec<Button>> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation8, IUIAutomation, IUIAutomation2, TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId,
        UIA_ButtonControlTypeId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
    };
    /// Explorer ne répond pas : la lecture échoue d’elle-même.
    const WAIT_MS: u32 = 1500;
    // SAFETY : COM reste ouvert pour la vie d’Alfred.
    unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        if let Ok(patient) = automation.cast::<IUIAutomation2>() {
            let _ = patient.SetConnectionTimeout(WAIT_MS);
            let _ = patient.SetTransactionTimeout(WAIT_MS);
        }
        let bar = automation.ElementFromHandle(windows::Win32::Foundation::HWND(bar))?;
        let wanted = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        let kept = automation.CreateCacheRequest()?;
        for property in [UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId, UIA_BoundingRectanglePropertyId] {
            kept.AddProperty(property)?;
        }
        let found = bar.FindAllBuildCache(TreeScope_Descendants, &wanted, &kept)?;
        let mut buttons = Vec::new();
        for index in 0..found.Length()? {
            let element = found.GetElement(index)?;
            // Un bouton qui disparaît pendant la lecture ne fait pas échouer les autres.
            let Ok(at) = element.CachedBoundingRectangle() else { continue };
            let text = |read: windows::core::Result<windows::core::BSTR>| read.map(|text| text.to_string()).unwrap_or_default();
            buttons.push(Button {
                id: text(element.CachedAutomationId()),
                class: text(element.CachedClassName()),
                at: Rect {
                    x: f64::from(at.left),
                    y: f64::from(at.top),
                    width: f64::from(at.right - at.left),
                    height: f64::from(at.bottom - at.top),
                },
            });
        }
        Ok(buttons)
    }
}

/// Une autre application occupe tout l’écran : la barre est dessous.
fn covered(screen: &Rect) -> bool {
    // SAFETY : lecture de la fenêtre active.
    let front = unsafe { GetForegroundWindow() };
    if front.is_null() || matches!(class_of(front).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Windows.UI.Core.CoreWindow") {
        return false;
    }
    program_of(front).0 != std::process::id()
        && rect_of(front).is_some_and(|front| {
            front.x <= screen.x && front.y <= screen.y && front.right() >= screen.right() && front.bottom() >= screen.bottom()
        })
}

/// Le menu Démarrer, la recherche ou un panneau de Windows est ouvert : la barre passe devant tout.
fn system_panel() -> bool {
    // SAFETY : lecture de la fenêtre active.
    let front = unsafe { GetForegroundWindow() };
    class_of(front) == "Windows.UI.Core.CoreWindow"
        && matches!(
            program_of(front).1.as_str(),
            "startmenuexperiencehost.exe" | "searchhost.exe" | "searchapp.exe" | "shellexperiencehost.exe"
        )
}

/// Une autre application occupe tout l’écran du pointeur.
#[cfg_attr(test, allow(dead_code))]
pub fn full_screen(_app: &AppHandle) -> bool {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY : chaque structure a sa taille, et ne sert que si l’appel a réussi.
    let screen = unsafe {
        GetCursorPos(&mut at);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info) != 0).then(|| area(&info.rcMonitor))
    };
    screen.is_some_and(|screen| covered(&screen))
}

/// Session verrouillée : Windows ne donne plus son bureau.
#[cfg_attr(test, allow(dead_code))]
pub fn away() -> bool {
    // SAFETY : le bureau n’est ouvert que pour savoir s’il se donne, puis refermé.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if desktop.is_null() {
            return true;
        }
        CloseDesktop(desktop);
    }
    false
}

/// `fresh` : la pastille s’ouvre, la place libre se relit ; sinon la dernière connue suffit.
pub fn read(_app: &AppHandle, fresh: bool) -> Option<Bar> {
    // Chez lui dans la barre (AP-126), il y reste : sur l’écran principal, où que soit la souris.
    let spot = crate::pill::home_life::spot();
    let at_home = spot.and_then(|_| main_bar());
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY : lectures sans effet.
    let monitor = unsafe {
        GetCursorPos(&mut at);
        at_home.map_or_else(|| MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), |bar| MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST))
    };
    let (screen, scale) = monitor_area(monitor)?;
    let mut home = None;
    let found = taskbar(monitor).and_then(|(window, main)| rect_of(window).map(|rect| (window, main, rect)));
    let (mut side, mut thickness, mut icon, mut free) = (Side::Bottom, 0.0, None, screen.x);
    // Une barre posée sur un côté (Windows 10) n’a pas de place pour une phrase : Alfred parle dans le coin.
    if let Some((window, main, rect)) = found.filter(|(_, _, rect)| rect.width > rect.height) {
        side = if rect.y <= screen.y && rect.bottom() < screen.bottom() { Side::Top } else { Side::Bottom };
        if !covered(&screen) {
            thickness = seen(&rect, &screen, scale);
        }
        home = spot.filter(|_| main && thickness > 0.0);
        if main && thickness > 0.0 && home.is_none() {
            icon = crate::kernel::state::AppState::running().and_then(|state| state.port::<dyn crate::kernel::contracts::app::TrayMenu>().icon_center()).filter(|_| super::super::promotion::visible());
        }
        if icon.is_some() {
            let known = BUTTONS.lock().ok().and_then(|known| *known);
            free = known.filter(|_| !fresh).unwrap_or_else(|| buttons_end(window, &rect));
            if let Ok(mut known) = BUTTONS.lock() {
                *known = Some(free);
            }
        }
    }
    Some(Bar { screen, scale, side, thickness, icon, free, refused: UNDER.load(Ordering::Relaxed) >= REFUSED || system_panel(), home })
}

/// Où finissent les boutons de la barre : UI Automation le dit ; sinon, une barre centrée se devine par symétrie.
fn buttons_end(bar: HWND, rect: &Rect) -> f64 {
    match automation(bar) {
        Ok(Some(end)) => return end,
        Ok(None) => {}
        Err(error) => log::warn!("Boutons de la barre des tâches non lus : {error}"),
    }
    // SAFETY : recherche d’une fenêtre fille, sans effet.
    let start = unsafe { FindWindowExW(bar, std::ptr::null_mut(), wide("Start").as_ptr(), std::ptr::null()) };
    match rect_of(start).filter(|start| start.x > rect.x + rect.width / 8.0) {
        Some(start) => rect.right() - (start.x - rect.x),
        // Rien n’est sûr : le texte sort de la barre.
        None => rect.right(),
    }
}

/// Bord droit du dernier bouton d’application ; `None` : aucun ne se lit.
fn automation(bar: HWND) -> windows::core::Result<Option<f64>> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ClassNamePropertyId};
    let read = || -> windows::core::Result<Option<f64>> {
        // SAFETY : COM reste ouvert pour la vie d’Alfred.
        unsafe {
            let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let bar = automation.ElementFromHandle(windows::Win32::Foundation::HWND(bar))?;
            let mut end: Option<f64> = None;
            // Les applications ; sur une barre vide, Démarrer et la recherche.
            for class in ["Taskbar.TaskListButtonAutomationPeer", "ToggleButton"] {
                let wanted = automation.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(class))?;
                let found = bar.FindAll(TreeScope_Descendants, &wanted)?;
                for index in 0..found.Length()? {
                    let right = f64::from(found.GetElement(index)?.CurrentBoundingRectangle()?.right);
                    end = Some(end.map_or(right, |known| known.max(right)));
                }
                if end.is_some() {
                    break;
                }
            }
            Ok(end)
        }
    };
    if !crate::platform::windows_env::keep_com_open() {
        return Ok(None);
    }
    read()
}

/// Pose et montre la fenêtre ; `None` : la cache.
pub fn place(window: &tauri::WebviewWindow, frame: Option<Rect>) {
    let placed = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Some(at) = frame else {
            let _ = placed.hide();
            return;
        };
        let Ok(handle) = placed.hwnd() else { return };
        let handle = handle.0 as HWND;
        if WINDOW.swap(handle as isize, Ordering::Relaxed) != handle as isize {
            UNDER.store(0, Ordering::Relaxed);
        }
        if rect_of(handle) != Some(at) {
            // SAFETY : fenêtre vivante, tenue par `placed`.
            unsafe {
                SetWindowPos(handle, HWND_TOPMOST, at.x as i32, at.y as i32, at.width as i32, at.height as i32, SWP_NOACTIVATE);
            }
        }
        // Montrée par tao : il garde le fil de sa visibilité. Née sans focus, elle ne prend pas le clavier.
        if !placed.is_visible().unwrap_or(false) {
            let _ = placed.show();
        }
    });
}

/// Le pointeur, et s’il tient un bouton.
pub fn pointer() -> ((f64, f64), bool) {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY : lectures sans effet.
    let pressed = unsafe {
        GetCursorPos(&mut at);
        [VK_LBUTTON, VK_RBUTTON].iter().any(|button| GetAsyncKeyState(i32::from(*button)) < 0)
    };
    ((f64::from(at.x), f64::from(at.y)), pressed)
}

/// Depuis quand ni souris ni clavier n’ont bougé.
pub fn idle() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY : la structure a sa taille ; les deux compteurs reviennent à zéro ensemble.
    unsafe {
        if GetLastInputInfo(&mut last) == 0 {
            return Duration::ZERO;
        }
        Duration::from_millis(u64::from(GetTickCount().wrapping_sub(last.dwTime)))
    }
}

/// Un clic sur la barre la met devant la pastille : elle repasse devant, sans prendre le clavier.
/// WebView2 suit le survol sans le clavier.
pub fn hover(_window: &tauri::WebviewWindow, _over: bool) {}

pub fn keep_in_front(_window: &tauri::WebviewWindow) {
    let ours = WINDOW.load(Ordering::Relaxed) as HWND;
    if ours.is_null() {
        return;
    }
    // SAFETY : parcours des fenêtres du bureau ; une fenêtre fermée entre-temps arrête le parcours.
    unsafe {
        let mut above = GetWindow(ours, GW_HWNDPREV);
        let mut left = 512;
        while !above.is_null() && left > 0 {
            if matches!(class_of(above).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                SetWindowPos(ours, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                UNDER.fetch_add(1, Ordering::Relaxed);
                return;
            }
            above = GetWindow(above, GW_HWNDPREV);
            left -= 1;
        }
    }
    UNDER.store(0, Ordering::Relaxed);
}

/// Une notification de Windows est dans le coin de la pastille : une question attend qu’elle parte.
pub fn noticed() -> bool {
    unsafe extern "system" fn look(window: HWND, found: isize) -> i32 {
        let mut cloaked = 0u32;
        // SAFETY : `found` est le drapeau de l’appelant, vivant pendant le parcours.
        unsafe {
            if IsWindowVisible(window) == 0 || class_of(window) != "Windows.UI.Core.CoreWindow" {
                return 1;
            }
            DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
            if cloaked == 0 && program_of(window).1 == "shellexperiencehost.exe" {
                *(found as *mut bool) = true;
                return 0;
            }
        }
        1
    }
    let mut found = false;
    // SAFETY : `found` vit pendant tout le parcours.
    unsafe { EnumWindows(Some(look), (&raw mut found) as isize) };
    found
}
