//! Les raccourcis globaux de la pastille, un par geste.






use crate::kernel::error::{AppError, AppResult};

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
