//! La sortie du son est-elle un casque ou des écouteurs ? (AP-12) Sans annulation d’écho, le micro entend la voix
//! d’Alfred sortir des haut-parleurs et la prendrait pour l’utilisateur : l’interruption par la voix n’est permise
//! qu’au casque.
//!
//! - macOS : sortie par défaut de CoreAudio, transport Bluetooth (AirPods, casque) ou source « casque » de la prise
//!   jack de l’ordinateur.
//! - Windows et Linux : le type du périphérique de sortie par défaut, donné par le système à cpal (facteur de forme
//!   « casque » ou « écouteurs » de Windows, Bluetooth).
//!
//! Une enceinte Bluetooth passe pour un casque : la limite est écrite dans `docs/agents-et-pastille.md` (AP-12).

/// Ce que dit la sortie par défaut : (transport Bluetooth, source « casque », type casque donné par le système).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Output {
    pub bluetooth: bool,
    pub headphones_source: bool,
    pub headset_type: bool,
}

impl Output {
    pub fn is_headset(&self) -> bool {
        self.bluetooth || self.headphones_source || self.headset_type
    }
}

/// La sortie par défaut est-elle un casque ? Lit le système (quelques millisecondes) : à appeler hors du fil principal.
pub fn headset() -> bool {
    super::adapters::default_output::read().is_headset()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_headset_sign_is_enough() {
        assert!(!Output::default().is_headset(), "haut-parleurs : pas d’interruption par la voix");
        assert!(Output { bluetooth: true, ..Output::default() }.is_headset());
        assert!(Output { headphones_source: true, ..Output::default() }.is_headset());
        assert!(Output { headset_type: true, ..Output::default() }.is_headset());
    }

    #[test]
    fn reading_the_system_never_panics() {
        // Sur la machine de test, quelle que soit la sortie : une réponse, jamais une panique ni une attente.
        let started = std::time::Instant::now();
        let _ = headset();
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }
}
