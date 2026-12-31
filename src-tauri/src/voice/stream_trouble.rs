//! Un incident d’un flux audio (micro, haut-parleur, pont de réunion) : l’arrête-t-il ?

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Surcharge passagère, fréquente pendant le calcul de la voix.
    Overload,
    /// Changement de périphérique suivi par le système.
    DeviceChanged,
    /// Priorité refusée au fil audio.
    NoRealtime,
    Broken,
}

/// Le flux est-il perdu ? Le fermer pour un incident passager tronquerait la phrase.
pub fn stops_stream(trouble: Trouble) -> bool {
    matches!(trouble, Trouble::Broken)
}
