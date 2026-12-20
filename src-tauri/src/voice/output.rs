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
    read().is_headset()
}

#[cfg(target_os = "macos")]
fn read() -> Output {
    let mut output = macos::read();
    output.headset_type = by_cpal();
    output
}

#[cfg(not(target_os = "macos"))]
fn read() -> Output {
    Output { headset_type: by_cpal(), ..Output::default() }
}

/// Type du périphérique de sortie par défaut, tel que cpal le donne (Windows : facteur de forme de l’extrémité audio).
fn by_cpal() -> bool {
    use cpal::traits::{DeviceTrait, HostTrait};
    let Some(device) = cpal::default_host().default_output_device() else { return false };
    let Ok(description) = device.description() else { return false };
    matches!(description.device_type(), cpal::DeviceType::Headphones | cpal::DeviceType::Headset)
        || matches!(description.interface_type(), cpal::InterfaceType::Bluetooth)
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    const fn code(text: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*text)
    }

    const SYSTEM_OBJECT: u32 = 1;
    const DEFAULT_OUTPUT: u32 = code(b"dOut");
    const TRANSPORT: u32 = code(b"tran");
    const DATA_SOURCE: u32 = code(b"ssrc");
    const GLOBAL: u32 = code(b"glob");
    const OUTPUT_SCOPE: u32 = code(b"outp");
    const BLUETOOTH: u32 = code(b"blue");
    const BLUETOOTH_LE: u32 = code(b"blea");
    const HEADPHONES: u32 = code(b"hdpn");

    fn property(object: u32, selector: u32, scope: u32) -> Option<u32> {
        let address = Address { selector, scope, element: 0 };
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY : adresse et tampon valides pendant l’appel ; la taille annoncée est celle du tampon (un UInt32).
        let status = unsafe {
            AudioObjectGetPropertyData(object, &address, 0, std::ptr::null(), &mut size, (&mut value as *mut u32).cast())
        };
        (status == 0 && size as usize == std::mem::size_of::<u32>()).then_some(value)
    }

    pub(super) fn read() -> super::Output {
        let Some(device) = property(SYSTEM_OBJECT, DEFAULT_OUTPUT, GLOBAL).filter(|device| *device != 0) else {
            return super::Output::default();
        };
        let transport = property(device, TRANSPORT, GLOBAL);
        super::Output {
            bluetooth: matches!(transport, Some(BLUETOOTH | BLUETOOTH_LE)),
            headphones_source: property(device, DATA_SOURCE, OUTPUT_SCOPE) == Some(HEADPHONES),
            headset_type: false,
        }
    }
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
