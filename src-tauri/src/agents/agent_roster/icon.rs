//! L’icône d’un agent : celle de sa fiche, sinon celle de son métier.

use serde::Deserialize;
use crate::agents::api::Definition;

/// Icônes que peut prendre un agent, et les mots de son métier qui les choisissent : la même liste que l’interface.
#[derive(Deserialize)]
pub(super) struct IconChoice {
    name: String,
    words: Vec<String>,
}

pub(super) fn icon_choices() -> &'static [IconChoice] {
    static CHOICES: std::sync::OnceLock<Vec<IconChoice>> = std::sync::OnceLock::new();
    CHOICES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../src/features/roster/agentIcons.json")).expect("agentIcons.json lisible")
    })
}

pub(super) fn icon_names() -> Vec<&'static str> {
    icon_choices().iter().map(|choice| choice.name.as_str()).collect()
}

impl Definition {
    /// Icône de l’agent (AP-52) : celle de la fiche, sinon celle de son métier, lue dans son nom puis sa mission.
    pub fn icon(&self) -> &str {
        // Une image (D-722) se lit à part (`iconUrl`) : l’icône reste celle du métier, montrée si l’image manque.
        if let Some(icon) = self.icon.as_deref().filter(|icon| !is_image(icon)) {
            return icon;
        }
        [&self.name, &self.mission]
            .into_iter()
            .map(|text| text.to_lowercase())
            .find_map(|text| {
                // Le premier mot de métier du texte l’emporte : « Trie les mails et classe les factures » → mails.
                icon_choices()
                    .iter()
                    .filter_map(|choice| choice.words.iter().filter_map(|word| text.find(word.as_str())).min().map(|at| (at, choice)))
                    .min_by_key(|(at, _)| *at)
                    .map(|(_, choice)| choice.name.as_str())
            })
            .unwrap_or("bot")
    }

}

/// Une icône image d’agent : `icon.<svg|png|webp|ico>`, rien d’autre.
pub fn is_image(icon: &str) -> bool {
    icon.strip_prefix("icon.").is_some_and(|extension| ["svg", "png", "webp", "ico"].contains(&extension))
}
