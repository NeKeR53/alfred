//! Windows 11 range toute nouvelle icône dans « ^ ». Alfred sort la sienne une fois (AP-103), par le réglage que Windows
//! garde pour chaque programme (`HKCU\Control Panel\NotifyIconSettings`, `IsPromoted`). L’utilisateur la range ensuite :
//! son choix reste, et Alfred parle dans le coin de l’écran.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const ICONS: &str = r"Control Panel\NotifyIconSettings";
const PROMOTED: &str = "IsPromoted";

/// Windows avant la version 11 ne garde pas ce réglage : l’icône est là où `Shell_NotifyIconGetRect` la dit.
static VISIBLE: AtomicBool = AtomicBool::new(true);

/// L’icône se voit-elle dans la barre ? Sinon, le système donne la place de « ^ ».
pub fn visible() -> bool {
    if let Some(icon) = ours() {
        VISIBLE.store(icon.get_value::<u32, _>(PROMOTED).is_ok_and(|shown| shown == 1), Ordering::Relaxed);
    }
    VISIBLE.load(Ordering::Relaxed)
}

/// Le réglage de l’icône d’Alfred, si Windows l’a déjà créé.
fn ours() -> Option<RegKey> {
    let me = std::env::current_exe().ok()?.to_string_lossy().to_lowercase();
    let icons = RegKey::predef(HKEY_CURRENT_USER).open_subkey(ICONS).ok()?;
    let found = icons.enum_keys().flatten().find(|id| {
        let path = icons.open_subkey(id).and_then(|icon| icon.get_value::<String, _>("ExecutablePath"));
        path.is_ok_and(|path| same_program(&path, &me))
    })?;
    icons.open_subkey_with_flags(found, KEY_READ | KEY_WRITE).ok()
}

/// Windows écrit parfois le début du chemin par son identifiant de dossier : `{6D809377-…}\Alfred\alfred.exe`.
pub fn same_program(kept: &str, me: &str) -> bool {
    let kept = kept.to_lowercase();
    match kept.strip_prefix('{').and_then(|rest| rest.split_once('}')) {
        Some((_, rest)) => rest.starts_with('\\') && me.ends_with(rest),
        None => kept == me,
    }
}

/// Sort l’icône de « ^ », une seule fois : `done` dit si c’est déjà fait, `keep` le retient. À appeler hors du fil principal.
pub fn promote_once(done: bool, keep: impl FnOnce()) {
    if done {
        return;
    }
    // Windows crée le réglage un instant après l’icône.
    for _ in 0..20 {
        if let Some(icon) = ours() {
            // Déjà réglée, par l’utilisateur ou par une version d’avant : rien à changer.
            if icon.get_value::<u32, _>(PROMOTED).is_err() {
                if let Err(error) = icon.set_value(PROMOTED, &1u32) {
                    log::warn!("Icône d’Alfred laissée dans « ^ » : {error}");
                    return;
                }
            }
            return keep();
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    log::info!("Windows ne garde pas de réglage pour l’icône d’Alfred");
}

/// La barre des tâches est-elle sombre ? Son thème est à part de celui des applications.
pub fn dark_bar() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|theme| theme.get_value::<u32, _>("SystemUsesLightTheme"))
        .is_ok_and(|light| light == 0)
}

#[cfg(test)]
mod tests {
    use super::same_program;

    #[test]
    fn the_icon_is_found_by_its_program() {
        let me = r"c:\program files\alfred\alfred.exe";
        assert!(same_program(r"C:\Program Files\Alfred\Alfred.exe", me));
        assert!(same_program(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Alfred\alfred.exe", me));
        assert!(!same_program(r"C:\Program Files\Autre\autre.exe", me));
        assert!(!same_program(r"{6D809377-6AF0-444B-8957-A3773F02200E}\pas-alfred.exe", me));
    }
}
