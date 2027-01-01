//! La file du travail d’APM sur le projet.


/// Un seul travail d’APM à la fois sur le projet : installation, retrait, vérification, mise à jour, retour.
pub(super) fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static WORK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WORK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
