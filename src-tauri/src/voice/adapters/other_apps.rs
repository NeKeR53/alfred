//! Les flux audio des autres applications, et « Ne pas déranger » : seul leur état est lu.

use std::collections::HashSet;

/// Lesquels de ces processus sont à Alfred.
pub fn ours(pids: &[u32]) -> HashSet<u32> {
    crate::platform::process_tree::ours(pids)
}

#[cfg(target_os = "macos")]
pub(crate) mod macos {
    use std::ffi::c_void;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32) -> i32;
        fn AudioObjectGetPropertyData(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    }

    const fn code(text: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*text)
    }

    const SYSTEM_OBJECT: u32 = 1;
    const PROCESSES: u32 = code(b"prs#");
    const PID: u32 = code(b"ppid");
    const RUNNING_INPUT: u32 = code(b"piri");
    const RUNNING_OUTPUT: u32 = code(b"piro");

    pub struct Process {
        pub pid: u32,
        pub input: bool,
        pub output: bool,
    }

    /// Une propriété faite d’entiers de 32 bits ; vide si le système ne la connaît pas (avant macOS 14).
    fn values(object: u32, selector: u32) -> Vec<u32> {
        let address = Address { selector, scope: code(b"glob"), element: 0 };
        let mut size = 0u32;
        // SAFETY : adresse et taille valides pendant l’appel.
        if unsafe { AudioObjectGetPropertyDataSize(object, &address, 0, std::ptr::null(), &mut size) } != 0 {
            return Vec::new();
        }
        let mut found = vec![0u32; size as usize / 4];
        let mut size = (found.len() * 4) as u32;
        // SAFETY : le tampon a la taille annoncée ; le système rend la taille écrite, jamais plus grande.
        if unsafe { AudioObjectGetPropertyData(object, &address, 0, std::ptr::null(), &mut size, found.as_mut_ptr().cast()) } != 0 {
            return Vec::new();
        }
        found.truncate(size as usize / 4);
        found
    }

    pub fn processes() -> Vec<Process> {
        let on = |object, selector| values(object, selector).first().is_some_and(|value| *value != 0);
        values(SYSTEM_OBJECT, PROCESSES)
            .into_iter()
            .filter_map(|object| {
                let pid = *values(object, PID).first()?;
                Some(Process { pid, input: on(object, RUNNING_INPUT), output: on(object, RUNNING_OUTPUT) })
            })
            .collect()
    }
}

#[cfg(windows)]
pub use windows_sessions::{com_ready, do_not_disturb, sessions, Sessions};

#[cfg(windows)]
mod windows_sessions {
    use std::collections::HashSet;
    use std::time::Duration;

    use windows::core::Interface;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        eCapture, eRender, AudioSessionStateActive, EDataFlow, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    /// COM ouvert pour la vie d’Alfred : les lectures de ce module en ont besoin.
    pub fn com_ready() -> bool {
        crate::platform::windows_env::keep_com_open()
    }

    /// Le mode « Ne pas déranger » de Windows, lu par son API publique.
    pub fn do_not_disturb() -> windows::core::Result<bool> {
        use windows::UI::Notifications::{ToastNotificationManager, ToastNotificationMode};
        Ok(ToastNotificationManager::GetDefault()?.NotificationMode()? != ToastNotificationMode::Unrestricted)
    }

    /// Les sessions audio actives : les processus qui tiennent un micro, ceux qui ont une sortie. Objets COM : à lâcher sur
    /// le fil qui les a lus.
    pub struct Sessions {
        pub capturing: Vec<u32>,
        pub playing: Vec<u32>,
        outputs: Vec<(u32, IAudioSessionControl)>,
    }

    impl Sessions {
        /// Une sortie d’un processus hors de `except` dépasse-t-elle `above` sur l’un des `checks` relevés ?
        pub fn audible(&self, except: &HashSet<u32>, checks: u32, every: Duration, above: f32) -> bool {
            let meters: Vec<IAudioMeterInformation> =
                self.outputs.iter().filter(|(pid, _)| !except.contains(pid)).filter_map(|(_, session)| session.cast().ok()).collect();
            if meters.is_empty() {
                return false;
            }
            for _ in 0..checks {
                // SAFETY : COM reste ouvert pour la vie d’Alfred.
                if meters.iter().any(|meter| unsafe { meter.GetPeakValue() }.is_ok_and(|peak| peak > above)) {
                    return true;
                }
                std::thread::sleep(every);
            }
            false
        }
    }

    /// Appeler après [`com_ready`].
    pub fn sessions() -> windows::core::Result<Sessions> {
        // SAFETY : COM reste ouvert pour la vie d’Alfred ; les objets sont rendus avec leur valeur.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            // Les sessions actives d’un sens, avec leur processus. Un périphérique qui refuse ne cache pas les autres.
            let active = |flow: EDataFlow| -> windows::core::Result<Vec<(u32, IAudioSessionControl)>> {
                let mut found = Vec::new();
                let endpoints = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
                for index in 0..endpoints.GetCount()? {
                    let one = || -> windows::core::Result<Vec<(u32, IAudioSessionControl)>> {
                        let manager: IAudioSessionManager2 = endpoints.Item(index)?.Activate(CLSCTX_ALL, None)?;
                        let list = manager.GetSessionEnumerator()?;
                        let mut sessions = Vec::new();
                        for rank in 0..list.GetCount()? {
                            let session = list.GetSession(rank)?;
                            if session.GetState()? != AudioSessionStateActive {
                                continue;
                            }
                            // 0 : les sons du système.
                            let pid = session.cast::<IAudioSessionControl2>()?.GetProcessId().unwrap_or(0);
                            if pid != 0 {
                                sessions.push((pid, session));
                            }
                        }
                        Ok(sessions)
                    };
                    match one() {
                        Ok(sessions) => found.extend(sessions),
                        Err(error) => log::debug!("Périphérique audio non lu : {error}"),
                    }
                }
                Ok(found)
            };
            let capturing = active(eCapture)?.iter().map(|(pid, _)| *pid).collect();
            let outputs = active(eRender)?;
            Ok(Sessions { capturing, playing: outputs.iter().map(|(pid, _)| *pid).collect(), outputs })
        }
    }
}
