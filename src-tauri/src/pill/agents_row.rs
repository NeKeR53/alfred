//! La ligne des agents, à côté de l’icône.

/// La ligne des agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Agents {
    #[default]
    Closed,
    /// Ouverte d’un clic : elle se referme quand le pointeur s’en va.
    Pointed,
    /// Ouverte par son raccourci : un second appui la referme.
    Kept,
}
