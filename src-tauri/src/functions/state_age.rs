//! L’âge d’une valeur : les périodes et l’âge maximal que le fournisseur d’un état déclare.

use std::time::Duration;

/// Période minimale d’un rafraîchissement.
pub const MIN_EVERY: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(10) };

/// Âge maximal d’une valeur quand le fournisseur n’en dit rien (ni `maxAge`, ni `refresh.every`).
pub const DEFAULT_MAX_AGE: Duration = Duration::from_secs(600);

/// « Jamais » : une échéance lointaine.
pub(super) const FAR: Duration = Duration::from_secs(86_400 * 365);

/// Une période déclarée, en secondes. Une valeur démesurée (`every: 9e18` pour dire « jamais ») vaut [`FAR`] : ajoutée
/// à une heure, elle déborderait.
pub(super) fn period(seconds: u64) -> Duration {
    Duration::from_secs(seconds.min(FAR.as_secs())).max(MIN_EVERY)
}

/// Âge maximal choisi par le fournisseur.
pub(crate) fn provider_max_age(declared: &crate::space::api::StateDecl) -> Duration {
    declared
        .max_age
        .or(declared.refresh.as_ref().map(|refresh| refresh.every))
        .map_or(DEFAULT_MAX_AGE, period)
}
