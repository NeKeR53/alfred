//! Les durées et les tailles de la pastille.

use std::time::Duration;

/// Une réponse plus longue ne tient pas dans la pastille : elle se lit dans sa carte (AP-54).
pub const SHORT_REPLY: usize = 140;
/// Délai d’« Annuler » après un accord (D-688 de socle-ui).
pub const UNDO_MS: i64 = 5_000;
/// Une réponse courte reste ce temps, et tant que la voix la dit ; puis elle rentre dans l’icône.
pub(super) const REPLY_MS: u64 = 6_000;
/// « J’écoute la réunion », ou sa panne.
pub(super) const HEARING_MS: u64 = 4_500;
/// « Fait », « Mails s’en occupe ».
pub(super) const BRIEF_MS: u64 = 2_600;
/// Une réponse rentrée se retrouve d’un clic sur l’icône pendant ce temps.
pub(super) const RECENT: Duration = Duration::from_secs(5 * 60);
/// Le pointeur est parti : la ligne des agents se referme.
pub(super) const AGENTS_AFTER: Duration = Duration::from_secs(3);
/// Une question posée depuis moins longtemps est fraîche : les mots de l’utilisateur y répondent (AP-117).
pub(super) const FRESH: Duration = Duration::from_secs(2 * 60);
/// Ce qu’une carte montre au plus d’une réponse ; la suite se lit dans la conversation.
pub(super) const MAX_SHOWN: usize = 12_000;
/// Texte tapé ou dit, au plus.
pub(super) const MAX_TEXT: usize = 4_000;

pub(super) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Le texte d’une réponse tel que la carte le montre : entier, et coupé avec « … » au-delà de `MAX_SHOWN`, sans signe
/// ouvert.
pub(super) fn shown_text(text: &str) -> String {
    crate::kernel::inline_text::cut(text, MAX_SHOWN)
}
