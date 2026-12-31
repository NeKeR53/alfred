//! La fin d’un processus ouvrier (voix ou dictée).

/// Sort sans passer par les destructeurs globaux du moteur : un calcul peut encore être en cours.
pub fn quit() -> ! {
    #[cfg(unix)]
    // SAFETY : termine le processus, sans rien d'autre.
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}
