//! Une autre application utilise-t-elle le micro, ou joue-t-elle du son ? (AP-62, AP-72) Alfred se tait alors et montre
//! seulement ce qu’il a à dire : l’utilisateur est en appel, ou écoute quelque chose.
//!
//! Rien n’est écouté ni enregistré : seul l’état des flux est lu, sans permission.
//!
//! - macOS 14 et plus : les processus audio de CoreAudio (entrée ou sortie en marche).
//! - Windows : les sessions audio actives de chaque périphérique ; pour le son, leur niveau, car une application peut
//!   garder une session active sans rien jouer.
//! - Ailleurs, ou si le système ne répond pas : rien n’est détecté, Alfred parle comme avant.
//!
//! Alfred et ses propres processus (sa voix, ses agents) ne comptent pas.

use std::time::Duration;

/// Attente au plus de la réponse du système : CoreAudio peut se bloquer.
#[cfg(not(test))]
const MAX_WAIT: Duration = Duration::from_secs(3);
/// Relevés du niveau du son sous Windows : une voix a des silences courts.
#[cfg(windows)]
const SOUND_CHECKS: u32 = 10;
#[cfg(windows)]
const SOUND_EVERY: Duration = Duration::from_millis(100);
/// Niveau (0 à 1) au-dessus duquel une session joue vraiment du son.
#[cfg(windows)]
const AUDIBLE: f32 = 0.001;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Elsewhere {
    /// Une autre application a le micro ouvert : un appel, une dictée.
    pub mic: bool,
    /// Une autre application joue du son.
    pub sound: bool,
    /// Une même autre application prend le micro et joue du son : un appel.
    pub call: bool,
    /// Windows est en « Ne pas déranger ». macOS ne le dit à aucune application sans l’accès complet au disque.
    pub quiet: bool,
}

/// Pourquoi la voix d’Alfred est coupée, pour l’écran (AP-89).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hush {
    /// Un appel est en cours.
    Call,
    /// Le micro est ouvert par une autre application.
    Mic,
    /// Du son sort des haut-parleurs.
    Sound,
    /// « Ne pas déranger » : Alfred ne parle que si on lui parle.
    Quiet,
}

impl Elsewhere {
    /// Alfred doit-il se taire ? Toujours, même si l’utilisateur attend sa réponse (AP-72).
    pub fn silences(self) -> bool {
        self.mic || self.sound
    }

    /// La raison montrée à l’écran : l’appel d’abord, puis le micro, puis le son.
    pub fn hush(self) -> Option<Hush> {
        if self.call {
            Some(Hush::Call)
        } else if self.mic {
            Some(Hush::Mic)
        } else if self.sound {
            Some(Hush::Sound)
        } else if self.quiet {
            Some(Hush::Quiet)
        } else {
            None
        }
    }
}

/// Écart entre deux relevés. Un son qui ne dure pas jusqu’au second (tintement d’une notification) ne compte pas.
const AGAIN: Duration = Duration::from_millis(500);

/// L’état du moment, sans les sons brefs.
pub async fn settled() -> Elsewhere {
    let found = now().await;
    if found.mic || !found.sound {
        return found;
    }
    tokio::time::sleep(AGAIN).await;
    now().await
}

/// Attend qu’un appel commence, ou qu’une autre application joue du son : à suivre pendant qu’Alfred parle.
pub async fn begins() -> Elsewhere {
    let mut heard = false;
    loop {
        tokio::time::sleep(AGAIN).await;
        let found = now().await;
        if found.mic || (found.sound && heard) {
            return found;
        }
        heard = found.sound;
    }
}

/// L’état du moment, lu hors du fil principal.
#[cfg(not(test))]
pub async fn now() -> Elsewhere {
    match tokio::time::timeout(MAX_WAIT, tokio::task::spawn_blocking(read)).await {
        Ok(Ok(found)) => found,
        _ => {
            log::warn!("Micro et son des autres applications non lus : Alfred parle comme d’habitude.");
            Elsewhere::default()
        }
    }
}

/// Dans les tests, ce que [`tests::pretend`] a posé : le son de la machine de test ne change pas leur résultat.
#[cfg(test)]
pub async fn now() -> Elsewhere {
    *tests::PRETEND.lock().unwrap()
}

/// Garde les processus qui ne sont pas à Alfred.
#[cfg(any(target_os = "macos", windows))]
fn others(pids: Vec<u32>) -> bool {
    if pids.is_empty() {
        return false;
    }
    let ours = crate::process_tree::ours(&pids);
    pids.iter().any(|pid| !ours.contains(pid))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn read() -> Elsewhere {
    Elsewhere::default()
}

#[cfg(target_os = "macos")]
fn read() -> Elsewhere {
    let running = macos::processes();
    let using = |pick: fn(&macos::Process) -> bool| others(running.iter().filter(|p| pick(p)).map(|p| p.pid).collect());
    Elsewhere {
        mic: using(|process| process.input),
        sound: using(|process| process.output),
        call: using(|process| process.input && process.output),
        quiet: false,
    }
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

    pub(super) struct Process {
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

    pub(super) fn processes() -> Vec<Process> {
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
fn read() -> Elsewhere {
    if !keep_com_open() {
        log::warn!("COM de Windows indisponible : micro et son des autres applications non lus.");
        return Elsewhere::default();
    }
    // SAFETY : COM reste ouvert pour la vie d’Alfred ; les objets de `sessions` sont rendus avant son retour.
    let mut found = unsafe { sessions() }.unwrap_or_else(|error| {
        log::warn!("Sessions audio de Windows non lues : {error}");
        Elsewhere::default()
    });
    // Une version de Windows sans cette lecture : Alfred parle comme avant.
    found.quiet = do_not_disturb().unwrap_or(false);
    found
}

/// COM reste ouvert pour la vie d’Alfred, sur tous les fils qui ne l’ouvrent pas eux-mêmes. Le fermer après chaque
/// lecture déchargeait les bibliothèques de Windows, alors que la fabrique des notifications reste gardée en mémoire :
/// la lecture suivante appelait du code parti.
#[cfg(windows)]
pub(crate) fn keep_com_open() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // SAFETY : un seul appel, jamais rendu.
    *OPEN.get_or_init(|| unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }.is_ok())
}

/// Le mode « Ne pas déranger » de Windows, lu par son API publique.
#[cfg(windows)]
fn do_not_disturb() -> windows::core::Result<bool> {
    use windows::UI::Notifications::{ToastNotificationManager, ToastNotificationMode};
    Ok(ToastNotificationManager::GetDefault()?.NotificationMode()? != ToastNotificationMode::Unrestricted)
}

#[cfg(windows)]
unsafe fn sessions() -> windows::core::Result<Elsewhere> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        eCapture, eRender, AudioSessionStateActive, EDataFlow, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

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
    let capturing: Vec<u32> = active(eCapture)?.iter().map(|(pid, _)| *pid).collect();
    let mic = others(capturing.clone());
    let playing = active(eRender)?;
    // Micro pris : Alfred se tait déjà, le niveau du son n’apprend rien de plus. Un appel : la même application a aussi
    // une session de sortie active.
    if mic {
        let call = others(playing.iter().map(|(pid, _)| *pid).filter(|pid| capturing.contains(pid)).collect());
        return Ok(Elsewhere { mic, sound: false, call, quiet: false });
    }
    let ours = crate::process_tree::ours(&playing.iter().map(|(pid, _)| *pid).collect::<Vec<_>>());
    let meters: Vec<IAudioMeterInformation> =
        playing.iter().filter(|(pid, _)| !ours.contains(pid)).filter_map(|(_, session)| session.cast().ok()).collect();
    if meters.is_empty() {
        return Ok(Elsewhere::default());
    }
    for _ in 0..SOUND_CHECKS {
        if meters.iter().any(|meter| meter.GetPeakValue().is_ok_and(|peak| peak > AUDIBLE)) {
            return Ok(Elsewhere { mic, sound: true, call: false, quiet: false });
        }
        std::thread::sleep(SOUND_EVERY);
    }
    Ok(Elsewhere::default())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) static PRETEND: std::sync::Mutex<Elsewhere> = std::sync::Mutex::new(Elsewhere { mic: false, sound: false, call: false, quiet: false });

    /// Un test à la fois pose ce que font les autres applications.
    pub(crate) static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    pub(crate) fn pretend(mic: bool, sound: bool) {
        *PRETEND.lock().unwrap() = Elsewhere { mic, sound, call: false, quiet: false };
    }

    /// Un appel : la même application prend le micro et joue du son.
    pub(crate) fn pretend_call() {
        *PRETEND.lock().unwrap() = Elsewhere { mic: true, sound: true, call: true, quiet: false };
    }

    pub(crate) fn pretend_quiet() {
        *PRETEND.lock().unwrap() = Elsewhere { quiet: true, ..Default::default() };
    }

    /// Windows rend son mode sans erreur ni panique, sur la version de la CI.
    #[cfg(windows)]
    #[test]
    fn windows_says_whether_it_is_in_do_not_disturb() {
        // Un fil neuf à chaque lecture, comme `spawn_blocking` : la fabrique gardée doit rester vivante de l’un à l’autre.
        for _ in 0..5 {
            std::thread::spawn(read).join().expect("aucune panique");
            let mode = std::thread::spawn(do_not_disturb).join().expect("aucune panique");
            assert!(mode.is_ok(), "{mode:?}");
        }
    }

    #[test]
    fn a_call_or_a_sound_always_silences_alfred() {
        let (mic, music) = (Elsewhere { mic: true, ..Default::default() }, Elsewhere { sound: true, ..Default::default() });
        assert!(mic.silences() && music.silences());
        assert!(!Elsewhere::default().silences());
        // La raison montrée : un appel avant le micro seul, le micro avant le son.
        let call = Elsewhere { mic: true, sound: true, call: true, quiet: true };
        assert_eq!((call.hush(), mic.hush(), music.hush(), Elsewhere::default().hush()), (Some(Hush::Call), Some(Hush::Mic), Some(Hush::Sound), None));
        assert_eq!(serde_json::to_value(Hush::Sound).unwrap(), serde_json::json!("sound"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_short_sound_does_not_count() {
        let _one = ONE.lock().await;
        // Un tintement : fini au second relevé.
        pretend(false, true);
        let (found, ()) = tokio::join!(settled(), async {
            tokio::time::sleep(AGAIN / 2).await;
            pretend(false, false);
        });
        assert!(!found.silences());
        // De la musique dure, un appel compte tout de suite.
        pretend(false, true);
        assert!(settled().await.sound);
        pretend(true, false);
        let asked = tokio::time::Instant::now();
        assert!(settled().await.mic && asked.elapsed() < AGAIN);
        pretend(false, false);
    }

    #[test]
    fn reading_the_system_never_panics() {
        // Quelle que soit la machine : une réponse, jamais une panique ni une longue attente.
        let started = std::time::Instant::now();
        let _ = read();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// Un lecteur lancé par Alfred ne compte pas : c’est la forme de sa propre voix.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_player_is_seen_by_the_system() {
        let mut player = std::process::Command::new("/usr/bin/afplay").args(["-v", "0", "/System/Library/Sounds/Submarine.aiff"]).spawn().unwrap();
        let pid = player.id();
        let mut seen = false;
        for _ in 0..40 {
            if macos::processes().iter().any(|process| process.pid == pid && process.output) {
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mine = !others(vec![pid]);
        let _ = player.kill();
        let _ = player.wait();
        // Une machine sans sortie audio (CI) ne joue rien.
        if cpal::traits::HostTrait::default_output_device(&cpal::default_host()).is_some() {
            assert!(seen, "CoreAudio dit quel processus joue du son");
        }
        assert!(mine, "un processus d’Alfred n’est pas une autre application");
    }
}
