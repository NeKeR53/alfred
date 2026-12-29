//! Le temps d’éveil du poste (AP-185) : il avance quand le poste travaille, pas pendant sa veille. Une échéance
//! comptée ainsi ne coupe rien au réveil d’une nuit, et arrive quand même après assez de temps éveillé.

use std::time::Duration;

/// Temps passé éveillé depuis le démarrage du poste.
pub fn now() -> Duration {
    #[cfg(unix)]
    {
        // macOS : `UPTIME_RAW` s’arrête pendant la veille. Linux : `MONOTONIC` aussi.
        #[cfg(target_os = "macos")]
        const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
        #[cfg(not(target_os = "macos"))]
        const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY : `time` est une structure valide, écrite par le système.
        unsafe { libc::clock_gettime(CLOCK, &mut time) };
        Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
    }
    #[cfg(windows)]
    {
        let mut ticks = 0u64;
        // SAFETY : `ticks` est un entier valide, écrit par le système (dizaines de nanosecondes, veille exclue).
        unsafe { windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime(&mut ticks) };
        Duration::from_nanos(ticks.saturating_mul(100))
    }
}
