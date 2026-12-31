//! La sortie son par défaut, telle que le système la décrit.

use crate::voice::output::Output;

#[cfg(target_os = "macos")]
pub fn read() -> Output {
    let mut output = macos::read();
    output.headset_type = by_cpal();
    output
}

#[cfg(not(target_os = "macos"))]
pub fn read() -> Output {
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

    use super::Output;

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

    pub(super) fn read() -> Output {
        let Some(device) = property(SYSTEM_OBJECT, DEFAULT_OUTPUT, GLOBAL).filter(|device| *device != 0) else {
            return Output::default();
        };
        let transport = property(device, TRANSPORT, GLOBAL);
        Output {
            bluetooth: matches!(transport, Some(BLUETOOTH | BLUETOOTH_LE)),
            headphones_source: property(device, DATA_SOURCE, OUTPUT_SCOPE) == Some(HEADPHONES),
            headset_type: false,
        }
    }
}
