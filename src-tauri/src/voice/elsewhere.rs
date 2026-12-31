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

#[cfg(any(target_os = "macos", windows))]
use super::adapters::other_apps;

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

pub use super::api::Hush;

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
    let ours = other_apps::ours(&pids);
    pids.iter().any(|pid| !ours.contains(pid))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn read() -> Elsewhere {
    Elsewhere::default()
}

#[cfg(target_os = "macos")]
fn read() -> Elsewhere {
    let running = other_apps::macos::processes();
    let using = |pick: fn(&other_apps::macos::Process) -> bool| others(running.iter().filter(|p| pick(p)).map(|p| p.pid).collect());
    Elsewhere {
        mic: using(|process| process.input),
        sound: using(|process| process.output),
        call: using(|process| process.input && process.output),
        quiet: false,
    }
}

#[cfg(windows)]
fn read() -> Elsewhere {
    if !other_apps::com_ready() {
        log::warn!("COM de Windows indisponible : micro et son des autres applications non lus.");
        return Elsewhere::default();
    }
    let mut found = other_apps::sessions().map(|sessions| heard(&sessions)).unwrap_or_else(|error| {
        log::warn!("Sessions audio de Windows non lues : {error}");
        Elsewhere::default()
    });
    // Une version de Windows sans cette lecture : Alfred parle comme avant.
    found.quiet = other_apps::do_not_disturb().unwrap_or(false);
    found
}

/// Ce que les sessions audio actives disent des autres applications.
#[cfg(windows)]
fn heard(sessions: &other_apps::Sessions) -> Elsewhere {
    let mic = others(sessions.capturing.clone());
    // Micro pris : Alfred se tait déjà, le niveau du son n’apprend rien de plus. Un appel : la même application a aussi
    // une session de sortie active.
    if mic {
        let call = others(sessions.playing.iter().copied().filter(|pid| sessions.capturing.contains(pid)).collect());
        return Elsewhere { mic, sound: false, call, quiet: false };
    }
    let ours = other_apps::ours(&sessions.playing);
    Elsewhere { sound: sessions.audible(&ours, SOUND_CHECKS, SOUND_EVERY, AUDIBLE), ..Elsewhere::default() }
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
            let mode = std::thread::spawn(other_apps::do_not_disturb).join().expect("aucune panique");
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
            if other_apps::macos::processes().iter().any(|process| process.pid == pid && process.output) {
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
