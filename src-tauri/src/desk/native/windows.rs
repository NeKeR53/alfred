//! Windows, par ses interfaces natives : Core Audio, les commandes de lecture du système, le dossier Applications du
//! menu Démarrer, WMI puis DDC/CI pour la luminosité, GDI, l’état d’alimentation et les rendez-vous de Windows. Aucune
//! autorisation n’est demandée.

use std::path::{Path, PathBuf};

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

use super::super::{App, Battery, Event, Machine, Playback, Sound};
use crate::kernel::error::{AppError, AppResult};

pub(crate) struct Native;

/// COM ouvert pour la vie d’Alfred.
fn com() -> AppResult<()> {
    if crate::platform::windows_env::keep_com_open() {
        Ok(())
    } else {
        Err(AppError::new("COM de Windows est indisponible."))
    }
}

/// Le texte d’une chaîne rendue par le Shell, libérée.
unsafe fn taken(text: PWSTR) -> String {
    let found = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0 as *const _));
    found
}

// ---- Son ----

fn endpoint() -> AppResult<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    com()?;
    // SAFETY : COM est ouvert ; chaque objet est rendu par sa portée.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(no_sound)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).map_err(no_sound)?;
        device.Activate(CLSCTX_ALL, None).map_err(no_sound)
    }
}

fn no_sound(error: windows::core::Error) -> AppError {
    log::warn!("Sortie son de Windows indisponible : {error}");
    AppError::new("Aucune sortie son sur cet ordinateur.")
}

// ---- Luminosité ----

const NO_BRIGHTNESS: &str = "La luminosité de cet écran ne se règle pas d’ici : utilisez ses boutons.";

/// La luminosité de l’écran intégré, par WMI (`root\WMI`).
mod wmi {
    use windows::core::{w, BSTR, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
    use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Wmi::{IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE};

    unsafe fn services() -> windows::core::Result<IWbemServices> {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let empty = BSTR::new();
        let services = locator.ConnectServer(&BSTR::from("ROOT\\WMI"), &empty, &empty, &empty, 0, &empty, None)?;
        CoSetProxyBlanket(&services, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        Ok(services)
    }

    unsafe fn first(services: &IWbemServices, query: &str) -> windows::core::Result<Option<IWbemClassObject>> {
        let found = services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
        let mut objects = [None];
        let mut count = 0;
        found.Next(WBEM_INFINITE, &mut objects, &mut count).ok()?;
        let [object] = objects;
        Ok(object)
    }

    unsafe fn get(object: &IWbemClassObject, name: PCWSTR) -> windows::core::Result<VARIANT> {
        let mut value = VARIANT::default();
        object.Get(name, 0, &mut value, None, None)?;
        Ok(value)
    }

    pub(super) fn read() -> windows::core::Result<Option<u8>> {
        // SAFETY : COM est ouvert par l’appelant.
        unsafe {
            let services = services()?;
            let Some(object) = first(&services, "SELECT CurrentBrightness FROM WmiMonitorBrightness")? else { return Ok(None) };
            let value = get(&object, w!("CurrentBrightness"))?;
            Ok(Some(u32::try_from(&value)?.min(100) as u8))
        }
    }

    /// `false` : aucun écran réglable par WMI.
    pub(super) fn write(level: u8) -> windows::core::Result<bool> {
        // SAFETY : COM est ouvert par l’appelant.
        unsafe {
            let services = services()?;
            let Some(monitor) = first(&services, "SELECT * FROM WmiMonitorBrightnessMethods")? else { return Ok(false) };
            let path = get(&monitor, w!("__PATH"))?;
            let path = BSTR::try_from(&path)?;
            let mut class = None;
            services.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), Default::default(), None, Some(&mut class), None)?;
            let Some(class) = class else { return Ok(false) };
            let (mut wanted, mut given) = (None, None);
            class.GetMethod(w!("WmiSetBrightness"), 0, &mut wanted, &mut given)?;
            let Some(wanted) = wanted else { return Ok(false) };
            let arguments = wanted.SpawnInstance(0)?;
            arguments.Put(w!("Timeout"), 0, &VARIANT::from(1i32), 0)?;
            arguments.Put(w!("Brightness"), 0, &VARIANT::from(level), 0)?;
            services.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), Default::default(), None, &arguments, None, None)?;
            Ok(true)
        }
    }
}

/// L’écran externe principal, par DDC/CI. `set` : le niveau à poser. Rend le niveau lu avant.
fn ddc(set: Option<u8>) -> Option<u8> {
    use windows::Win32::Devices::Display::{DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR};
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    // SAFETY : les moniteurs ouverts sont rendus avant le retour.
    unsafe {
        let screen = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(screen, &mut count).ok()?;
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(screen, &mut monitors).ok()?;
        let found = monitors.first().and_then(|monitor| {
            let (mut min, mut current, mut max) = (0, 0, 0);
            if GetMonitorBrightness(monitor.hPhysicalMonitor, &mut min, &mut current, &mut max) == 0 || max <= min {
                return None;
            }
            if let Some(level) = set {
                if SetMonitorBrightness(monitor.hPhysicalMonitor, min + (max - min) * u32::from(level) / 100) == 0 {
                    return None;
                }
            }
            Some(((current.saturating_sub(min)) * 100 / (max - min)).min(100) as u8)
        });
        if let Err(error) = DestroyPhysicalMonitors(&monitors) {
            log::debug!("Écran non rendu : {error}");
        }
        found
    }
}

// ---- Rendez-vous ----

/// Secondes entre 1601 (les dates de Windows) et 1970.
const EPOCH_GAP: i64 = 11_644_473_600;

fn appointments() -> windows::core::Result<Option<Event>> {
    use windows::ApplicationModel::Appointments::{AppointmentManager, AppointmentStoreAccessType, FindAppointmentsOptions};
    use windows::Foundation::{DateTime, TimeSpan};
    let store = AppointmentManager::RequestStoreAsync(AppointmentStoreAccessType::AllCalendarsReadOnly)?.join()?;
    let now = chrono::Utc::now().timestamp_millis();
    let ticks = |millis: i64| (millis + EPOCH_GAP * 1000) * 10_000;
    let options = FindAppointmentsOptions::new()?;
    let wanted = options.FetchProperties()?;
    for name in ["Appointment.Subject", "Appointment.StartTime", "Appointment.Location", "Appointment.AllDay"] {
        wanted.Append(&HSTRING::from(name))?;
    }
    let fortnight = TimeSpan { Duration: 14 * 86_400 * 10_000_000 };
    let found = store.FindAppointmentsAsyncWithOptions(DateTime { UniversalTime: ticks(now) }, fortnight, &options)?.join()?;
    let mut next: Option<Event> = None;
    for appointment in found {
        let at = appointment.StartTime()?.UniversalTime / 10_000 - EPOCH_GAP * 1000;
        if appointment.AllDay()? || at <= now || next.as_ref().is_some_and(|next| next.at <= at) {
            continue;
        }
        let location = appointment.Location()?.to_string();
        next = Some(Event { title: appointment.Subject()?.to_string(), at, location: (!location.is_empty()).then_some(location) });
    }
    Ok(next)
}

// ---- Capture ----

/// Tous les écrans, en points RGBA.
fn screen() -> Option<image::RgbaImage> {
    use windows_sys::Win32::Graphics::Gdi::{BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    // SAFETY : chaque objet GDI créé ici est rendu avant le retour ; le tampon a la taille demandée.
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (width, height) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if width <= 0 || height <= 0 {
            return None;
        }
        let desktop = GetDC(std::ptr::null_mut());
        if desktop.is_null() {
            return None;
        }
        let memory = CreateCompatibleDC(desktop);
        let bitmap = CreateCompatibleBitmap(desktop, width, height);
        let before = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, width, height, desktop, x, y, SRCCOPY | CAPTUREBLT) != 0;
        SelectObject(memory, before);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let read = copied && GetDIBits(memory, bitmap, 0, height as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) != 0;
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), desktop);
        if !read {
            return None;
        }
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        image::RgbaImage::from_raw(width as u32, height as u32, pixels)
    }
}

// ---- Applications ----

/// Le dossier « Applications » de Windows : ce que montre le menu Démarrer, applications du Store comprises.
fn start_menu() -> windows::core::Result<Vec<App>> {
    use windows::Win32::UI::Shell::{BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING};
    let mut apps = Vec::new();
    // SAFETY : COM est ouvert par l’appelant ; les chaînes rendues sont libérées.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let entries: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            let mut count = 0;
            entries.Next(&mut one, Some(&mut count))?;
            let [Some(entry)] = one else { break };
            let name = taken(entry.GetDisplayName(SIGDN_NORMALDISPLAY)?);
            let id = taken(entry.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)?);
            // Le menu Démarrer porte aussi des désinstalleurs, des fichiers et des liens : jamais ceux-là.
            let lower = (name.to_lowercase(), id.to_lowercase());
            let file = [".txt", ".url", ".chm", ".htm", ".html", ".pdf", ".rtf", ".md"].iter().any(|end| lower.1.ends_with(end)) || lower.1.starts_with("http");
            if file || lower.0.contains("uninstall") || lower.0.contains("désinstall") || name.is_empty() || id.is_empty() {
                continue;
            }
            apps.push(App { id, name, names: Vec::new() });
        }
    }
    Ok(apps)
}

impl Machine for Native {
    fn sound(&self) -> AppResult<Sound> {
        let endpoint = endpoint()?;
        // SAFETY : objet vivant.
        unsafe {
            let level = endpoint.GetMasterVolumeLevelScalar().map_err(no_sound)?;
            let muted = endpoint.GetMute().map_err(no_sound)?.as_bool();
            Ok(Sound { level: (level.clamp(0.0, 1.0) * 100.0).round() as u8, muted })
        }
    }

    fn set_level(&self, level: u8) -> AppResult<()> {
        let endpoint = endpoint()?;
        // SAFETY : objet vivant ; aucun contexte d’événement.
        unsafe { endpoint.SetMasterVolumeLevelScalar(f32::from(level) / 100.0, std::ptr::null()).map_err(no_sound) }
    }

    fn set_muted(&self, muted: bool) -> AppResult<()> {
        let endpoint = endpoint()?;
        // SAFETY : objet vivant ; aucun contexte d’événement.
        unsafe { endpoint.SetMute(muted, std::ptr::null()).map_err(no_sound) }
    }

    fn playback(&self, key: Playback) -> AppResult<()> {
        use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Sessions;
        com()?;
        let pressed = (|| -> windows::core::Result<bool> {
            let session = Sessions::RequestAsync()?.join()?.GetCurrentSession()?;
            let done = match key {
                Playback::Play => session.TryPlayAsync()?.join()?,
                Playback::Pause => session.TryPauseAsync()?.join()?,
                Playback::Next => session.TrySkipNextAsync()?.join()?,
                Playback::Previous => session.TrySkipPreviousAsync()?.join()?,
            };
            Ok(done)
        })();
        match pressed {
            Ok(true) => Ok(()),
            _ => Err(AppError::new("Aucune application ne joue de musique.")),
        }
    }

    fn apps(&self) -> AppResult<Vec<App>> {
        com()?;
        start_menu().map_err(|error| AppError::new(format!("La liste des applications n’a pas pu être lue : {error}")))
    }

    fn open(&self, app: &App) -> AppResult<()> {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        com()?;
        let target = HSTRING::from(format!("shell:AppsFolder\\{}", app.id));
        // SAFETY : chaînes valides pendant l’appel.
        let opened = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        // Au-delà de 32 : lancé.
        if opened.0 as usize > 32 {
            Ok(())
        } else {
            let error = windows::core::Error::from_thread();
            Err(AppError::new(format!("L’application ne s’est pas ouverte : {error}")))
        }
    }

    fn lock(&self) -> AppResult<()> {
        // SAFETY : appel sans paramètre.
        if unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } == 0 {
            Err(AppError::new("Windows n’a pas verrouillé l’écran : faites Windows, L."))
        } else {
            Ok(())
        }
    }

    fn brightness(&self) -> AppResult<u8> {
        com()?;
        let own = wmi::read().unwrap_or_else(|error| {
            log::debug!("Luminosité WMI non lue : {error}");
            None
        });
        own.or_else(|| ddc(None)).ok_or_else(|| AppError::new(NO_BRIGHTNESS))
    }

    fn set_brightness(&self, level: u8) -> AppResult<()> {
        com()?;
        let own = wmi::write(level).unwrap_or_else(|error| {
            log::debug!("Luminosité WMI non posée : {error}");
            false
        });
        if own || ddc(Some(level)).is_some() {
            Ok(())
        } else {
            Err(AppError::new(NO_BRIGHTNESS))
        }
    }

    fn may_capture(&self) -> AppResult<()> {
        Ok(())
    }

    fn capture_folder(&self) -> AppResult<PathBuf> {
        use windows::Win32::UI::Shell::{FOLDERID_Screenshots, SHGetKnownFolderPath, KF_FLAG_CREATE};
        com()?;
        // SAFETY : la chaîne rendue est libérée.
        let folder = unsafe { SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None).map(|path| taken(path)) };
        folder.map(PathBuf::from).map_err(|error| AppError::new(format!("Le dossier des captures est introuvable : {error}")))
    }

    fn capture(&self, to: &Path) -> AppResult<()> {
        let image = screen().ok_or_else(|| AppError::new("La capture d’écran n’a pas été écrite."))?;
        image.save(to).map_err(|error| AppError::new(format!("La capture d’écran a échoué : {error}")))
    }

    fn battery(&self) -> AppResult<Option<Battery>> {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        // SAFETY : une sortie valide pendant l’appel.
        let status = unsafe {
            let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
            if GetSystemPowerStatus(&mut status) == 0 {
                return Err(AppError::new("Windows ne donne pas l’état de la batterie."));
            }
            status
        };
        // 128 : pas de batterie ; 255 : inconnu.
        if status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100 {
            return Ok(None);
        }
        let seconds = status.BatteryLifeTime;
        Ok(Some(Battery {
            level: status.BatteryLifePercent,
            plugged: status.ACLineStatus == 1,
            charging: status.BatteryFlag & 8 != 0,
            minutes: (seconds != u32::MAX).then_some(seconds / 60),
        }))
    }

    fn next_event(&self) -> AppResult<Option<Event>> {
        com()?;
        appointments().map_err(|error| {
            log::warn!("Rendez-vous de Windows non lus : {error}");
            AppError::new("Windows ne donne pas son calendrier à Alfred : demandez à Alfred de lire votre agenda en ligne.")
        })
    }

    fn chime(&self) {
        use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
        // SAFETY : appel sans pointeur.
        unsafe { MessageBeep(MB_ICONASTERISK) };
    }
}
