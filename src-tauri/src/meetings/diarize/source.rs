//! D’où vient une voix, et les deux pistes d’un enregistrement.

/// Piste du micro (à gauche) et du son du système (à droite) dans `tracks.wav`.
pub const MIC: usize = 0;
pub const SYSTEM: usize = 1;

/// D’où vient une voix, d’après les deux pistes de l’enregistrement (`tracks.wav` : micro à gauche, son du système à
/// droite). Une voix du micro et une voix du son du système ne sont jamais la même personne : elles ne se regroupent
/// jamais. Une voix d’origine inconnue reste libre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Unknown,
    Mic,
    System,
}

impl Source {
    /// La source d’une piste de `tracks.wav`.
    pub fn of_track(track: usize) -> Source {
        if track == MIC { Source::Mic } else { Source::System }
    }

    /// Micro d’un côté, son du système de l’autre.
    pub fn conflicts(self, other: Source) -> bool {
        matches!((self, other), (Source::Mic, Source::System) | (Source::System, Source::Mic))
    }

    /// La source d’un groupe qui réunit les deux : la connue l’emporte sur l’inconnue.
    pub fn join(self, other: Source) -> Source {
        if self == Source::Unknown {
            other
        } else {
            self
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Unknown => "inconnue",
            Source::Mic => "micro",
            Source::System => "son du système",
        }
    }
}
