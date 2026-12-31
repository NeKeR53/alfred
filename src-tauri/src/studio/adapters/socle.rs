//! La version installée de socle-ui, telle que le build l’a lue.

use crate::platform::socle_ui;

pub(in crate::studio) fn version() -> &'static str {
    socle_ui::VERSION
}

/// Noms exportés par une entrée de socle-ui.
pub(in crate::studio) fn exports(entry: &str) -> &'static [&'static str] {
    socle_ui::exports(entry)
}

/// Nom actuel d’un ancien nom de socle-ui, s’il en est un.
pub(in crate::studio) fn replacement(name: &str) -> Option<&'static str> {
    socle_ui::replacement(name)
}

/// La doc pour l’IA livrée avec socle-ui : chemin et texte.
pub(in crate::studio) fn docs() -> &'static [(&'static str, &'static str)] {
    socle_ui::DOCS
}
