//! Raccourcis globaux de la pastille, tous réglables dans Réglages › Raccourcis (AP-2, AP-13, AP-34).
//!
//! Chacun fait une seule chose (AP-71), et tous sont là dès l’installation :
//!
//! - `pill` (Alt+Espace, ⌥ Espace sous macOS) : dicter. Maintenu, relâcher envoie ; un appui court ouvre le micro, un
//!   second envoie.
//! - `write` (Alt+Maj+E) : écrire. `live` (Alt+Maj+C) : parler en continu, un second appui arrête.
//! - `meeting` (Alt+Maj+Espace) : « Répondre en réunion » (AP-13).
//! - `bar` (Alt+Maj+P) : afficher ou masquer la pastille (AP-69).
//! - `dictate` : une seconde touche pour dicter, gardée pour qui l’a choisie (AP-34).
//! - Écrits comme socle-ui les écrit (« Mod+Shift+Space »), gardés dans la base d’Alfred. Une chaîne vide coupe.
//! - Un raccourci déjà pris par une autre app (Raycast, Handy) ne s’enregistre pas : l’erreur est gardée et dite dans
//!   les réglages, sans arrêter Alfred.
//! - L’appui et le relâchement arrivent par le plugin `global-shortcut` ; un appui répété par le clavier (touche tenue)
//!   ne relance rien.
//! - Prendre ou rendre un raccourci passe par le fil principal, qui lit aussi `STATE` à chaque appui : `STATE` n’est
//!   jamais tenu pendant cet appel, sinon les deux s’attendraient.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::kernel::error::{AppError, AppResult};

/// En deçà, un appui est court : le micro reste ouvert, la touche relâchée (AP-34, AP-41).
pub const HOLD_MS: u128 = 350;
/// Une saisie de touches laissée ouverte (fenêtre fermée, interface en panne) rend les raccourcis après ce délai.
pub const PAUSE_MAX: Duration = Duration::from_secs(30);

/// Les raccourcis globaux de la pastille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Slot {
    /// Dicter : maintenu, ou un appui pour commencer et un autre pour envoyer (AP-2, AP-71).
    #[default]
    Pill,
    /// Une seconde touche pour dicter (AP-34).
    Dictate,
    /// Écrire à Alfred (AP-34).
    Write,
    /// Parler en continu (AP-34).
    Live,
    /// Afficher ou masquer la pastille (AP-69).
    Bar,
    /// Répondre en réunion (AP-13).
    Meeting,
}

/// Nombre de raccourcis.
const COUNT: usize = Slot::ALL.len();

impl Slot {
    pub const ALL: [Slot; 6] = [Slot::Pill, Slot::Dictate, Slot::Write, Slot::Live, Slot::Bar, Slot::Meeting];

    /// Son nom pour l’interface.
    pub fn id(self) -> &'static str {
        match self {
            Slot::Pill => "pill",
            Slot::Dictate => "dictate",
            Slot::Write => "write",
            Slot::Live => "live",
            Slot::Bar => "bar",
            Slot::Meeting => "meeting",
        }
    }

    pub fn from_id(id: &str) -> AppResult<Slot> {
        Slot::ALL
            .into_iter()
            .find(|slot| slot.id() == id)
            .ok_or_else(|| AppError::new(format!("Raccourci inconnu : « {id} ».")))
    }

    pub fn setting(self) -> &'static str {
        match self {
            Slot::Pill => "pill.shortcut",
            Slot::Dictate => "pill.dictateShortcut",
            Slot::Write => "pill.writeShortcut",
            Slot::Live => "pill.liveShortcut",
            Slot::Bar => "pill.barShortcut",
            Slot::Meeting => "pill.meetingShortcut",
        }
    }

    /// Actif dès l’installation. Vide : pas de raccourci tant que l’utilisateur n’en choisit pas.
    pub fn default_shortcut(self) -> &'static str {
        match self {
            Slot::Pill => "Alt+Space",
            Slot::Bar => "Alt+Shift+P",
            Slot::Meeting => "Alt+Shift+Space",
            Slot::Write => "Alt+Shift+E",
            Slot::Live => "Alt+Shift+C",
            Slot::Dictate => "",
        }
    }
}

struct Registered {
    /// Le raccourci voulu (forme canonique), vide s’il est coupé.
    wanted: String,
    /// Celui que le système a accepté.
    active: Option<Shortcut>,
    /// Pourquoi le voulu n’a pas pu être pris.
    error: Option<String>,
}

impl Registered {
    const EMPTY: Registered = Registered { wanted: String::new(), active: None, error: None };
}

static STATE: Mutex<[Registered; COUNT]> = Mutex::new([Registered::EMPTY; COUNT]);
/// Un seul changement à la fois auprès du système ; la valeur est le numéro de la pause en cours (`None` : aucune).
static APPLYING: Mutex<Pause> = Mutex::new(Pause { current: None, last: 0 });

struct Pause {
    current: Option<u64>,
    last: u64,
}

fn state() -> MutexGuard<'static, [Registered; COUNT]> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn applying() -> MutexGuard<'static, Pause> {
    APPLYING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "insert" => "Insert",
        "delete" => "Delete",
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
/// (⌘ sous macOS, Ctrl ailleurs), Ctrl, Alt, Shift, puis une touche. Au moins un modificateur, sauf pour une touche de
/// fonction : une autre touche seule gênerait toute saisie.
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
    let key = key_name(key).ok_or_else(refused)?;
    let function_key = key.len() > 1 && key.starts_with('F');
    if !function_key && !flags.iter().any(|flag| *flag) {
        return Err(refused());
    }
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

/// Le raccourci choisi par l’utilisateur ; vide, il l’a coupé. `None` : jamais choisi, ou illisible.
fn chosen(value: Option<&Value>) -> Option<String> {
    match value.and_then(Value::as_str)? {
        "" => Some(String::new()),
        text => normalize(text).ok(),
    }
}

/// Le raccourci de chaque emplacement au démarrage, dans l’ordre de [`Slot::ALL`]. Un choix de l’utilisateur est gardé ;
/// sinon, le raccourci d’office. Celui-ci cède quand l’utilisateur a déjà donné sa touche à une autre action, de la
/// pastille ou de la fenêtre d’Alfred (`window`, `shell.shortcuts`).
pub fn resolve(stored: impl Fn(Slot) -> Option<Value>, window: Option<&Value>) -> [String; COUNT] {
    let mine = Slot::ALL.map(|slot| chosen(stored(slot).as_ref()));
    let mut taken: Vec<String> = mine.iter().flatten().cloned().collect();
    let window = window.and_then(Value::as_object).into_iter().flat_map(|keys| keys.values());
    taken.extend(window.filter_map(|keys| chosen(Some(keys))));
    Slot::ALL.map(|slot| {
        mine[slot as usize].clone().unwrap_or_else(|| {
            let default = slot.default_shortcut();
            if taken.iter().any(|keys| keys == default) { String::new() } else { default.to_string() }
        })
    })
}

/// Le raccourci voulu d’un emplacement, vide s’il est coupé.
pub fn wanted(slot: Slot) -> String {
    state()[slot as usize].wanted.clone()
}

/// Tous les raccourcis pour les réglages : le voulu, le défaut, et pourquoi le système l’a refusé.
pub fn statuses() -> Value {
    let state = state();
    Slot::ALL
        .into_iter()
        .map(|slot| {
            let registered = &state[slot as usize];
            let status = json!({
                "shortcut": registered.wanted,
                "default": slot.default_shortcut(),
                "active": registered.active.is_some(),
                "error": registered.error.as_deref().map(crate::kernel::i18n::translate),
            });
            (slot.id().to_string(), status)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// L’emplacement du raccourci reçu.
pub fn slot_of(shortcut: &Shortcut) -> Option<Slot> {
    let state = state();
    Slot::ALL.into_iter().find(|slot| state[*slot as usize].active.is_some_and(|active| active.id() == shortcut.id()))
}

/// Un autre emplacement veut-il déjà `wanted` ? Deux actions ne partagent pas une touche.
pub fn taken_by_other(slot: Slot, wanted: &str) -> bool {
    let state = state();
    !wanted.is_empty() && Slot::ALL.into_iter().any(|other| other != slot && state[other as usize].wanted == wanted)
}

/// Le raccourci voulu, sans rien prendre au système : avant [`apply`], et pour les tests.
pub fn remember(slot: Slot, wanted: &str) {
    state()[slot as usize].wanted = wanted.to_string();
}

/// Prend au système les raccourcis voulus, à la place des précédents, et finit la pause. Un refus est gardé avec sa
/// raison.
pub fn apply<R: Runtime>(app: &AppHandle<R>) {
    let mut pause = applying();
    pause.current = None;
    take_all(app);
}

fn take_all<R: Runtime>(app: &AppHandle<R>) {
    // Tous rendus d’abord : une touche peut passer d’une action à l’autre.
    release_all(app);
    for slot in Slot::ALL {
        let wanted = wanted(slot);
        let (active, error) = if wanted.is_empty() { (None, None) } else { take(app, &wanted) };
        let mut state = state();
        state[slot as usize].active = active;
        state[slot as usize].error = error;
    }
}

fn release_all<R: Runtime>(app: &AppHandle<R>) {
    let active: Vec<Shortcut> = state().iter_mut().filter_map(|registered| registered.active.take()).collect();
    for shortcut in active {
        let _ = app.global_shortcut().unregister(shortcut);
    }
    // Un raccourci rendu ne dira pas son relâchement : aucun appui ne reste en cours.
    *presses() = [Press::NONE; COUNT];
}

fn take<R: Runtime>(app: &AppHandle<R>, wanted: &str) -> (Option<Shortcut>, Option<String>) {
    let Ok(shortcut) = to_hotkey(wanted).parse::<Shortcut>() else {
        return (None, Some(crate::kernel::i18n::tr(&format!("Raccourci invalide : « {wanted} »."))));
    };
    match app.global_shortcut().register(shortcut) {
        Ok(()) => (Some(shortcut), None),
        Err(error) => (
            None,
            Some(crate::kernel::i18n::tr(&format!(
                "Le raccourci {wanted} n’a pas pu être pris : une autre app l’utilise peut-être ({error})."
            ))),
        ),
    }
}

/// Pendant qu’on saisit des touches dans les Réglages, les raccourcis sont rendus au système : sinon la combinaison
/// pressée lancerait son action au lieu d’être lue. Rend le numéro de la pause, à finir par [`resume`].
pub fn pause<R: Runtime>(app: &AppHandle<R>) -> u64 {
    let mut pause = applying();
    pause.last += 1;
    pause.current = Some(pause.last);
    release_all(app);
    pause.last
}

/// Finit la pause (`only` : seulement si c’est encore celle-là). Sans pause en cours, rien ne change.
pub fn resume<R: Runtime>(app: &AppHandle<R>, only: Option<u64>) {
    let mut pause = applying();
    if pause.current.is_none() || (only.is_some() && pause.current != only) {
        return;
    }
    pause.current = None;
    take_all(app);
}

/// Ce que le raccourci retient d’un appui à l’autre.
#[derive(Debug, Default)]
struct Press {
    /// Appui en cours : son début, pour séparer l’appui court du maintien ; `None` au repos.
    down: Option<std::time::Instant>,
    /// Le relâchement de l’appui en cours ne fait rien (il vient d’envoyer une dictée).
    swallow: bool,
}

impl Press {
    const NONE: Press = Press { down: None, swallow: false };
}

static PRESSES: Mutex<[Press; COUNT]> = Mutex::new([Press::NONE; COUNT]);

fn presses() -> MutexGuard<'static, [Press; COUNT]> {
    PRESSES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Ce que fait un événement du raccourci.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// Début d’un appui : la dictée commence tout de suite.
    Start,
    /// Relâché après un maintien : la dictée part.
    Hold,
    /// Relâché tôt : la dictée continue sans tenir la touche.
    Tap,
    /// Appui répété par le clavier, ou relâchement sans appui : rien.
    Ignore,
}

/// Classe un événement d’après l’appui en cours.
pub fn gesture(slot: Slot, pressed: bool, now: std::time::Instant) -> Gesture {
    classify(&mut presses()[slot as usize], pressed, now)
}

/// Le relâchement de l’appui en cours ne fera rien.
pub fn swallow_release(slot: Slot) {
    presses()[slot as usize].swallow = true;
}

fn classify(press: &mut Press, pressed: bool, now: std::time::Instant) -> Gesture {
    match (pressed, press.down) {
        (true, Some(_)) => Gesture::Ignore,
        (true, None) => {
            press.down = Some(now);
            Gesture::Start
        }
        (false, Some(since)) => {
            press.down = None;
            if std::mem::take(&mut press.swallow) {
                Gesture::Ignore
            } else if now.duration_since(since).as_millis() < HOLD_MS {
                Gesture::Tap
            } else {
                Gesture::Hold
            }
        }
        (false, None) => Gesture::Ignore,
    }
}

/// Échap global pendant la conversation vocale (AP-12), la réponse en réunion (AP-13) et la dictée mains libres
/// (AP-34) : la pastille n’a pas le focus, Échap doit pourtant finir. Pris au début, rendu à la fin ; un refus du
/// système est noté sans rien arrêter.
static ESCAPE: Mutex<Option<Shortcut>> = Mutex::new(None);

pub fn escape(on: bool) {
    let Some(app) = super::APP.get() else { return };
    let held = || ESCAPE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = held().take();
    if let Some(previous) = previous {
        let _ = app.global_shortcut().unregister(previous);
    }
    if !on {
        return;
    }
    match "Escape".parse::<Shortcut>() {
        Ok(shortcut) => match app.global_shortcut().register(shortcut) {
            Ok(()) => *held() = Some(shortcut),
            Err(error) => log::warn!("Échap de la pastille non pris : {error}"),
        },
        Err(error) => log::warn!("Échap illisible : {error}"),
    }
}

/// Le raccourci reçu est-il l’Échap de la pastille ?
pub fn is_escape(shortcut: &Shortcut) -> bool {
    ESCAPE.lock().ok().and_then(|held| *held).is_some_and(|held| held.id() == shortcut.id())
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
        assert_eq!(normalize("F8").unwrap(), "F8", "une touche de fonction suffit");
        assert_eq!(normalize("Alt+PageUp").unwrap(), "Alt+PageUp");
        assert_eq!(to_hotkey("Mod+Shift+Space"), "CmdOrCtrl+Shift+Space");
        for refused in ["", "Space", "K", "F", "F25", "Alt+", "Alt+Espace+Q", "Hyper+K", "Alt+Délai"] {
            assert!(normalize(refused).is_err(), "{refused}");
        }
    }

    /// AP-71 : tous actifs dès l’installation, chacun sa touche.
    #[test]
    fn every_action_has_its_own_shortcut_from_the_start() {
        let fresh = resolve(|_| None, None);
        let of = |slot: Slot| fresh[slot as usize].as_str();
        assert_eq!(of(Slot::Pill), "Alt+Space");
        assert_eq!(of(Slot::Write), "Alt+Shift+E");
        assert_eq!(of(Slot::Live), "Alt+Shift+C");
        assert_eq!(of(Slot::Bar), "Alt+Shift+P");
        assert_eq!(of(Slot::Meeting), "Alt+Shift+Space");
        assert_eq!(of(Slot::Dictate), "", "une seconde touche pour dicter : seulement si l’utilisateur en veut une");
        let set: std::collections::HashSet<&String> = fresh.iter().collect();
        assert_eq!(set.len(), COUNT, "deux actions ne partagent pas une touche");
        for slot in Slot::ALL {
            let default = slot.default_shortcut();
            if !default.is_empty() {
                assert_eq!(normalize(default).unwrap(), default);
            }
            assert_eq!(Slot::from_id(slot.id()).unwrap(), slot);
        }
        assert!(Slot::from_id("autre").is_err());
    }

    #[test]
    fn a_choice_of_the_user_is_kept_and_a_default_gives_way_to_it() {
        let kept = |slot: Slot, value: Value| resolve(|one| (one == slot).then(|| value.clone()), None)[slot as usize].clone();
        for slot in Slot::ALL {
            assert_eq!(kept(slot, json!("Mod+Shift+D")), "Mod+Shift+D");
            assert_eq!(kept(slot, json!("")), "", "coupé, il le reste");
            assert_eq!(kept(slot, json!("n’importe quoi")), slot.default_shortcut());
            assert_eq!(kept(slot, json!(42)), slot.default_shortcut());
        }
        // L’utilisateur avait déjà donné Alt+Maj+C à la saisie : elle le garde, le continu attend une touche.
        let mine = resolve(|slot| (slot == Slot::Write).then(|| json!("Alt+Shift+C")), None);
        assert_eq!((mine[Slot::Write as usize].as_str(), mine[Slot::Live as usize].as_str()), ("Alt+Shift+C", ""));
        assert_eq!(mine[Slot::Bar as usize], "Alt+Shift+P", "les autres ne changent pas");
        // De même pour un raccourci de la fenêtre d’Alfred.
        let window = json!({ "dictation": "Alt+Shift+E", "palette": null });
        let mine = resolve(|_| None, Some(&window));
        assert_eq!((mine[Slot::Write as usize].as_str(), mine[Slot::Live as usize].as_str()), ("", "Alt+Shift+C"));
    }

    #[test]
    fn the_slot_order_is_the_state_order() {
        for (index, slot) in Slot::ALL.into_iter().enumerate() {
            assert_eq!(slot as usize, index);
        }
    }

    /// AP-71 : deux appuis, même rapides, commencent puis envoient ; aucun geste caché.
    #[test]
    fn two_quick_presses_have_no_hidden_meaning() {
        let base = Instant::now();
        let at = |ms: u64| base + Duration::from_millis(ms);
        for slot in [Slot::Pill, Slot::Dictate] {
            assert_eq!(gesture(slot, true, at(0)), Gesture::Start);
            assert_eq!(gesture(slot, false, at(100)), Gesture::Tap);
            assert_eq!(gesture(slot, true, at(250)), Gesture::Start);
            // Cet appui a envoyé la dictée : son relâchement ne fait rien.
            swallow_release(slot);
            assert_eq!(gesture(slot, false, at(900)), Gesture::Ignore);
        }
    }

    #[test]
    fn holding_dictates_and_a_short_press_keeps_listening() {
        let start = Instant::now();
        let mut down = Press::default();
        assert_eq!(classify(&mut down, true, start), Gesture::Start);
        // Le clavier répète l’appui tant que la touche est tenue : rien ne se relance.
        assert_eq!(classify(&mut down, true, start + Duration::from_millis(100)), Gesture::Ignore);
        assert_eq!(classify(&mut down, false, start + Duration::from_millis(900)), Gesture::Hold);
        assert_eq!(classify(&mut down, false, start + Duration::from_millis(950)), Gesture::Ignore);
        assert_eq!(classify(&mut down, true, start + Duration::from_secs(2)), Gesture::Start);
        assert_eq!(classify(&mut down, false, start + Duration::from_millis(2200)), Gesture::Tap);
    }
}
