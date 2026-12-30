//! macOS (`mac.m`). Autorisations : Calendrier pour l’agenda, Enregistrement de l’écran pour la capture, demandées à
//! l’usage. Rien pour le reste. La musique (MediaRemote), le verrouillage (login) et la luminosité (DisplayServices)
//! passent par des interfaces privées, chargées à l’exécution.

use std::ffi::{c_char, c_int, CStr, CString};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::super::{App, Battery, Event, Machine, Playback, Sound};
use crate::kernel::error::{AppError, AppResult};

unsafe extern "C" {
    fn alfred_desk_free(text: *mut c_char);
    fn alfred_desk_sound(level: *mut f32, muted: *mut c_int) -> c_int;
    fn alfred_desk_set_level(level: f32) -> c_int;
    fn alfred_desk_set_muted(muted: c_int) -> c_int;
    fn alfred_desk_media(command: c_int) -> c_int;
    fn alfred_desk_apps() -> *mut c_char;
    fn alfred_desk_open(path: *const c_char) -> *mut c_char;
    fn alfred_desk_lock() -> c_int;
    fn alfred_desk_brightness(level: *mut f32) -> c_int;
    fn alfred_desk_set_brightness(level: f32) -> c_int;
    fn alfred_desk_capture_allowed() -> c_int;
    fn alfred_desk_capture_folder() -> *mut c_char;
    fn alfred_desk_battery(level: *mut c_int, plugged: *mut c_int, charging: *mut c_int, minutes: *mut c_int) -> c_int;
    fn alfred_desk_next_event() -> *mut c_char;
    fn alfred_desk_chime();
}

/// Le texte rendu par `mac.m`, libéré.
fn taken(text: *mut c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY : une chaîne C allouée par `mac.m`, lue puis libérée une fois.
    unsafe {
        let found = CStr::from_ptr(text).to_string_lossy().into_owned();
        alfred_desk_free(text);
        Some(found)
    }
}

fn json(text: *mut c_char) -> AppResult<Value> {
    let text = taken(text).ok_or_else(|| AppError::new("macOS n’a pas répondu."))?;
    Ok(serde_json::from_str(&text)?)
}

fn sound_done(code: c_int) -> AppResult<()> {
    match code {
        0 => Ok(()),
        1 => Err(AppError::new("Aucune sortie son sur cet ordinateur.")),
        _ => Err(AppError::new("Cette sortie son ne se règle pas d’ici : son volume se change sur l’appareil.")),
    }
}

fn brightness_done(code: c_int) -> AppResult<()> {
    match code {
        0 => Ok(()),
        1 => Err(AppError::new("Cette version de macOS ne donne pas la luminosité à Alfred : réglez-la au clavier.")),
        _ => Err(AppError::new("La luminosité de cet écran ne se règle pas d’ici : utilisez ses boutons.")),
    }
}

fn percent(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

pub(crate) struct Native;

impl Machine for Native {
    fn sound(&self) -> AppResult<Sound> {
        let (mut level, mut muted) = (0.0, 0);
        // SAFETY : deux sorties valides pendant l’appel.
        sound_done(unsafe { alfred_desk_sound(&mut level, &mut muted) })?;
        Ok(Sound { level: percent(level), muted: muted != 0 })
    }

    fn set_level(&self, level: u8) -> AppResult<()> {
        // SAFETY : appel sans pointeur.
        sound_done(unsafe { alfred_desk_set_level(f32::from(level) / 100.0) })
    }

    fn set_muted(&self, muted: bool) -> AppResult<()> {
        // SAFETY : appel sans pointeur.
        sound_done(unsafe { alfred_desk_set_muted(c_int::from(muted)) })
    }

    fn playback(&self, key: Playback) -> AppResult<()> {
        let command = match key {
            Playback::Play => 0,
            Playback::Pause => 1,
            Playback::Next => 4,
            Playback::Previous => 5,
        };
        // SAFETY : appel sans pointeur.
        match unsafe { alfred_desk_media(command) } {
            0 => Ok(()),
            1 => Err(AppError::new("Cette version de macOS ne laisse pas Alfred piloter la musique : utilisez les touches du clavier.")),
            _ => Err(AppError::new("Aucune application ne joue de musique.")),
        }
    }

    fn apps(&self) -> AppResult<Vec<App>> {
        // SAFETY : rend une chaîne C ou nul.
        let found = json(unsafe { alfred_desk_apps() })?;
        Ok(found
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|app| {
                let text = |value: &Value| value.as_str().map(str::to_string);
                Some(App { id: text(&app["id"])?, name: text(&app["name"])?, names: app["names"].as_array().into_iter().flatten().filter_map(text).collect() })
            })
            .collect())
    }

    fn open(&self, app: &App) -> AppResult<()> {
        let path = CString::new(app.id.as_str()).map_err(|_| AppError::new("Chemin d’application illisible."))?;
        // SAFETY : chaîne C valide pendant l’appel ; rend nul ou la panne.
        match taken(unsafe { alfred_desk_open(path.as_ptr()) }) {
            None => Ok(()),
            Some(error) => Err(AppError::new(format!("L’application ne s’est pas ouverte : {error}"))),
        }
    }

    fn lock(&self) -> AppResult<()> {
        // SAFETY : appel sans pointeur.
        match unsafe { alfred_desk_lock() } {
            0 => Ok(()),
            _ => Err(AppError::new("Cette version de macOS ne laisse pas Alfred verrouiller l’écran : faites Contrôle, Commande, Q.")),
        }
    }

    fn brightness(&self) -> AppResult<u8> {
        let mut level = 0.0;
        // SAFETY : une sortie valide pendant l’appel.
        brightness_done(unsafe { alfred_desk_brightness(&mut level) })?;
        Ok(percent(level))
    }

    fn set_brightness(&self, level: u8) -> AppResult<()> {
        // SAFETY : appel sans pointeur.
        brightness_done(unsafe { alfred_desk_set_brightness(f32::from(level) / 100.0) })
    }

    fn may_capture(&self) -> AppResult<()> {
        // SAFETY : appel sans pointeur ; montre la fenêtre de macOS si l’autorisation manque.
        match unsafe { alfred_desk_capture_allowed() } {
            0 => Err(AppError::new("Autorisez l’enregistrement de l’écran pour Alfred dans Réglages Système, puis redites-le.")),
            _ => Ok(()),
        }
    }

    fn capture_folder(&self) -> AppResult<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| AppError::new("Dossier personnel introuvable."))?;
        // SAFETY : rend une chaîne C ou nul.
        let chosen = taken(unsafe { alfred_desk_capture_folder() }).filter(|folder| !folder.is_empty());
        let folder = match chosen {
            Some(folder) => folder.strip_prefix("~/").map_or_else(|| PathBuf::from(&folder), |rest| home.join(rest)),
            None => home.join("Desktop"),
        };
        Ok(if folder.is_dir() { folder } else { home.join("Desktop") })
    }

    fn capture(&self, to: &Path) -> AppResult<()> {
        let done = Command::new("/usr/sbin/screencapture").arg("-x").arg(to).output().map_err(|error| AppError::new(format!("La capture d’écran a échoué : {error}")))?;
        if done.status.success() {
            Ok(())
        } else {
            let why = String::from_utf8_lossy(&done.stderr).trim().to_string();
            Err(AppError::new(format!("La capture d’écran a échoué : {why}")))
        }
    }

    fn battery(&self) -> AppResult<Option<Battery>> {
        let (mut level, mut plugged, mut charging, mut minutes) = (0, 0, 0, -1);
        // SAFETY : quatre sorties valides pendant l’appel.
        let code = unsafe { alfred_desk_battery(&mut level, &mut plugged, &mut charging, &mut minutes) };
        Ok((code == 0).then(|| Battery { level: level.clamp(0, 100) as u8, plugged: plugged != 0, charging: charging != 0, minutes: u32::try_from(minutes).ok().filter(|minutes| *minutes > 0) }))
    }

    fn next_event(&self) -> AppResult<Option<Event>> {
        // SAFETY : rend une chaîne C ou nul.
        let found = json(unsafe { alfred_desk_next_event() })?;
        if found["access"] != "granted" {
            return Err(AppError::new("Autorisez le calendrier pour Alfred dans Réglages Système, puis redites-le."));
        }
        let event = &found["event"];
        Ok(event["at"].as_i64().map(|at| Event {
            title: event["title"].as_str().unwrap_or_default().to_string(),
            at,
            location: event["location"].as_str().map(str::to_string),
        }))
    }

    fn chime(&self) {
        // SAFETY : appel sans pointeur.
        unsafe { alfred_desk_chime() }
    }
}
