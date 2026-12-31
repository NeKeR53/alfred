/// Où la page est placée : ses règles en dépendent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Une page d’une section, dans la zone principale.
    Page,
    /// Une page des Réglages (`placement: { kind: "settings" }`).
    Settings,
    /// Une page du panneau de droite d’une autre page (`placement: { kind: "panel" }`).
    Panel,
}
