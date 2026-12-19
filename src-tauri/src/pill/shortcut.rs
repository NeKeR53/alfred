//! Raccourci global de la pastille (AP-2) : maintenu, il dicte ; un appui court ouvre la saisie au clavier.
//!
//! - Défaut : Alt+Espace (⌥ Espace sous macOS). Écrit comme socle-ui l’écrit (« Mod+Shift+Space »). Réglable dans Réglages › Vous › Arrière-plan, gardé dans la base
//!   d’Alfred (`pill.shortcut`). Une chaîne vide le coupe.
//! - Un raccourci déjà pris par une autre app (Raycast, Handy) ne s’enregistre pas : l’erreur est gardée et dite dans
//!   les réglages, sans arrêter Alfred.
//! - L’appui et le relâchement arrivent par le plugin `global-shortcut` ; un appui répété par le clavier (touche tenue)
//!   ne relance rien.

use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::error::{AppError, AppResult};

pub const SETTING: &str = "pill.shortcut";
pub const DEFAULT: &str = "Alt+Space";
/// En deçà, un appui est court : la pastille s’ouvre en saisie au clavier, sans dicter.
pub const HOLD_MS: u128 = 350;

struct Registered {
    /// Le raccourci voulu (forme canonique), vide s’il est coupé.
    wanted: String,
    /// Celui que le système a accepté.
    active: Option<Shortcut>,
    /// Pourquoi le voulu n’a pas pu être pris.
    error: Option<String>,
}

static REGISTERED: Mutex<Registered> = Mutex::new(Registered { wanted: String::new(), active: None, error: None });

/// Touches reconnues, sous leur nom canonique.
fn key_name(key: &str) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    let named = match lower.as_str() {
        "space" | "espace" | " " => "Space",
        "enter" | "return" | "entrée" | "entree" => "Enter",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "escape" | "esc" => "Escape",
        "up" | "arrowup" => "ArrowUp",
        "down" | "arrowdown" => "ArrowDown",
        "left" | "arrowleft" => "ArrowLeft",
        "right" | "arrowright" => "ArrowRight",
        "comma" | "," => "Comma",
        "period" | "." => "Period",
        "slash" | "/" => "Slash",
        "semicolon" | ";" => "Semicolon",
        "quote" | "'" => "Quote",
        "backquote" | "`" => "Backquote",
        "minus" | "-" => "Minus",
        "equal" | "=" => "Equal",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_string());
    }
    if let Some(number) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(format!("F{number}"));
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase().to_string()),
        _ => None,
    }
}

/// Forme canonique d’un raccourci, celle de socle-ui (`shortcutFromEvent`, D-463) : modificateurs dans l’ordre Mod
/// (⌘ sous macOS, Ctrl ailleurs), Ctrl, Alt, Shift, puis une touche. Au moins un modificateur : une touche seule
/// gênerait toute saisie.
pub fn normalize(input: &str) -> AppResult<String> {
    let parts: Vec<&str> = input.split('+').map(str::trim).filter(|part| !part.is_empty()).collect();
    let refused = || {
        AppError::new(format!(
            "Raccourci invalide : « {input} ». Un ou plusieurs modificateurs (Ctrl, Alt, Shift, Cmd) et une touche : Alt+Space."
        ))
    };
    let Some((key, modifiers)) = parts.split_last() else { return Err(refused()) };
    let mut flags = [false; 4];
    for modifier in modifiers {
        let index = match modifier.to_ascii_lowercase().as_str() {
            "mod" | "super" | "cmd" | "command" | "meta" | "win" | "commandorcontrol" | "cmdorctrl" => 0,
            "ctrl" | "control" => 1,
            "alt" | "option" | "opt" => 2,
            "shift" | "maj" => 3,
            _ => return Err(refused()),
        };
        flags[index] = true;
    }
    if !flags.iter().any(|flag| *flag) {
        return Err(refused());
    }
    let key = key_name(key).ok_or_else(refused)?;
    let names = ["Mod", "Ctrl", "Alt", "Shift"];
    let mut canonical: Vec<String> = names.iter().zip(flags).filter(|(_, on)| *on).map(|(name, _)| name.to_string()).collect();
    canonical.push(key);
    let text = canonical.join("+");
    to_hotkey(&text).parse::<Shortcut>().map_err(|_| refused())?;
    Ok(text)
}

/// Le raccourci tel que le plugin le lit : « Mod » devient ⌘ sous macOS, Ctrl ailleurs.
pub fn to_hotkey(canonical: &str) -> String {
    canonical.split('+').map(|part| if part == "Mod" { "CmdOrCtrl" } else { part }).collect::<Vec<_>>().join("+")
}

/// Le raccourci gardé : absent, le défaut ; vide, coupé ; illisible, le défaut.
pub fn stored(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str) {
        Some("") => String::new(),
        Some(text) => normalize(text).unwrap_or_else(|_| DEFAULT.to_string()),
        None => DEFAULT.to_string(),
    }
}

/// État pour les réglages : le raccourci voulu, le défaut, et pourquoi le système l’a refusé.
pub fn status() -> Value {
    let registered = REGISTERED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    json!({
        "shortcut": registered.wanted,
        "default": DEFAULT,
        "active": registered.active.is_some(),
        "error": registered.error.as_deref().map(crate::i18n::translate),
    })
}

/// Le raccourci reçu est-il celui de la pastille ?
pub fn is_ours(shortcut: &Shortcut) -> bool {
    REGISTERED
        .lock()
        .ok()
        .and_then(|registered| registered.active)
        .is_some_and(|active| active.id() == shortcut.id())
}

/// Remplace le raccourci enregistré auprès du système. Le voulu est gardé même s’il est refusé, avec la raison.
pub fn apply<R: Runtime>(app: &AppHandle<R>, wanted: &str) {
    let mut registered = REGISTERED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(previous) = registered.active.take() {
        let _ = app.global_shortcut().unregister(previous);
    }
    registered.wanted = wanted.to_string();
    registered.error = None;
    if wanted.is_empty() {
        return;
    }
    match to_hotkey(wanted).parse::<Shortcut>() {
        Ok(shortcut) => match app.global_shortcut().register(shortcut) {
            Ok(()) => registered.active = Some(shortcut),
            Err(error) => {
                registered.error = Some(crate::i18n::tr(&format!(
                    "Le raccourci {wanted} n’a pas pu être pris : une autre app l’utilise peut-être ({error})."
                )))
            }
        },
        Err(_) => registered.error = Some(crate::i18n::tr(&format!("Raccourci invalide : « {wanted} »."))),
    }
}

/// Le raccourci voulu (hors application : pour les tests et le pont de développement).
pub fn remember(wanted: &str) {
    REGISTERED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).wanted = wanted.to_string();
}

/// Appui en cours : son début, pour séparer l’appui court du maintien ; `None` au repos.
static DOWN_SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Ce que fait un événement du raccourci.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// Début d’un appui : la dictée commence tout de suite.
    Start,
    /// Relâché après un maintien : la dictée part.
    Hold,
    /// Relâché tôt : saisie au clavier.
    Tap,
    /// Appui répété par le clavier, ou relâchement sans appui : rien.
    Ignore,
}

/// Classe un événement d’après l’appui en cours.
pub fn gesture(pressed: bool, now: std::time::Instant) -> Gesture {
    let mut down = DOWN_SINCE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    classify(&mut down, pressed, now)
}

fn classify(down: &mut Option<std::time::Instant>, pressed: bool, now: std::time::Instant) -> Gesture {
    match (pressed, *down) {
        (true, Some(_)) => Gesture::Ignore,
        (true, None) => {
            *down = Some(now);
            Gesture::Start
        }
        (false, Some(since)) => {
            *down = None;
            if now.duration_since(since).as_millis() < HOLD_MS {
                Gesture::Tap
            } else {
                Gesture::Hold
            }
        }
        (false, None) => Gesture::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_shortcut_is_written_one_way_and_needs_a_modifier() {
        assert_eq!(normalize("Alt+Space").unwrap(), "Alt+Space");
        assert_eq!(normalize("option + espace").unwrap(), "Alt+Space");
        assert_eq!(normalize("Shift+Cmd+k").unwrap(), "Mod+Shift+K");
        assert_eq!(normalize("Mod+Shift+Space").unwrap(), "Mod+Shift+Space", "la forme de socle-ui passe telle quelle");
        assert_eq!(normalize("ctrl+alt+F5").unwrap(), "Ctrl+Alt+F5");
        assert_eq!(to_hotkey("Mod+Shift+Space"), "CmdOrCtrl+Shift+Space");
        for refused in ["", "Space", "K", "Alt+", "Alt+Espace+Q", "Hyper+K", "Alt+Délai"] {
            assert!(normalize(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_stored_shortcut_falls_back_to_the_default() {
        assert_eq!(stored(None), DEFAULT);
        assert_eq!(stored(Some(&json!("Mod+Shift+D"))), "Mod+Shift+D");
        assert_eq!(stored(Some(&json!(""))), "", "une chaîne vide coupe le raccourci");
        assert_eq!(stored(Some(&json!("n’importe quoi"))), DEFAULT);
        assert_eq!(stored(Some(&json!(42))), DEFAULT);
    }

    #[test]
    fn holding_dictates_and_a_short_press_types() {
        let start = Instant::now();
        let mut down = None;
        assert_eq!(classify(&mut down, true, start), Gesture::Start);
        // Le clavier répète l’appui tant que la touche est tenue : rien ne se relance.
        assert_eq!(classify(&mut down, true, start + Duration::from_millis(100)), Gesture::Ignore);
        assert_eq!(classify(&mut down, false, start + Duration::from_millis(900)), Gesture::Hold);
        assert_eq!(classify(&mut down, false, start + Duration::from_millis(950)), Gesture::Ignore);
        assert_eq!(classify(&mut down, true, start + Duration::from_secs(2)), Gesture::Start);
        assert_eq!(classify(&mut down, false, start + Duration::from_millis(2200)), Gesture::Tap);
    }
}
