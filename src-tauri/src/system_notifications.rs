//! Notification envoyée sans la fenêtre, et la coupe de ses textes. La commande de `shell.notify` est dans
//! `notify_command.rs`.

use crate::error::{AppError, AppResult};

/// Envoyée tout de suite, par le système et sur ce fil (gardien des verrous, AP-185) : la voie habituelle part sur
/// tokio, que le blocage peut tenir entier, et un redémarrage la couperait.
pub(crate) fn show_now(identifier: &str, dev: bool, title: &str, body: &str) -> AppResult<()> {
    // Comme le greffon : en développement, l’identifiant n’est pas connu du système.
    #[cfg(target_os = "macos")]
    let _ = notify_rust::set_application(if dev { "com.apple.Terminal" } else { identifier });
    let (title, body) = (crate::inline_text::plain(title), crate::inline_text::plain(body));
    let mut notification = notify_rust::Notification::new();
    notification.summary(&clip(&title, 120)).body(&clip(&body, 400));
    #[cfg(windows)]
    if !dev {
        notification.app_id(identifier);
    }
    #[cfg(not(windows))]
    let _ = identifier;
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = dev;
    notification.show().map(drop).map_err(|error| AppError::new(format!("La notification du système n’a pas pu partir : {error}")))
}

/// Coupe un texte trop long au dernier caractère entier.
<<<<<<< HEAD
pub(crate) fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(max - 1).collect();
    clipped.push('…');
    clipped
=======
fn clip(text: &str, max: usize) -> String {
    crate::text::shorten(text.trim(), max)
>>>>>>> archi/defauts
}

#[cfg(test)]
mod tests {
    use super::clip;

    #[test]
    fn clips_long_texts() {
        assert_eq!(clip("  Bonjour ", 10), "Bonjour");
        assert_eq!(clip("éééééé", 4), "ééé…");
    }
}
