//! Ce qui tient Alfred éveillé, seulement pendant qu’il travaille (AP-148) : une demande à la page (script, fonction,
//! automatisation), un tour d’agent, le micro ouvert (dictée, conversation, réunion).
//!
//! Chacun garde un [`Busy`] tant qu’il dure. Au premier, le Mac reçoit une activité contre App Nap et chaque webview
//! reste au premier plan (`busy.m`) ; au dernier lâché, tout est rendu. Au repos, rien n’est tenu, et rien n’empêche
//! jamais le Mac de dormir. Ailleurs que sur macOS, rien n’est fait.

#[cfg(all(target_os = "macos", not(test)))]
static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

#[cfg(not(test))]
static HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// Un compte par essai : ils tournent ensemble, chacun sur son fil.
#[cfg(test)]
thread_local! {
    static HELD: std::sync::atomic::AtomicUsize = const { std::sync::atomic::AtomicUsize::new(0) };
}

fn count<R>(read: impl FnOnce(&std::sync::atomic::AtomicUsize) -> R) -> R {
    #[cfg(not(test))]
    return read(&HELD);
    #[cfg(test)]
    return HELD.with(read);
}

/// Alfred travaille tant que cette valeur vit.
#[must_use]
pub struct Busy(());

pub fn hold() -> Busy {
    count(|held| held.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
    apply();
    Busy(())
}

impl Drop for Busy {
    fn drop(&mut self) {
        if count(|held| held.fetch_sub(1, std::sync::atomic::Ordering::SeqCst)) == 1 {
            apply();
        }
    }
}

/// Combien de travaux tiennent Alfred éveillé.
#[cfg(test)]
pub fn held() -> usize {
    count(|held| held.load(std::sync::atomic::Ordering::SeqCst))
}

/// L’application dont les webviews sont à tenir : posée au démarrage.
#[cfg_attr(any(test, not(target_os = "macos")), allow(unused_variables))]
pub fn install(app: &tauri::AppHandle) {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let _ = APP.set(app.clone());
        apply();
    }
}

/// Met le Mac dans l’état du compte, sur le fil principal. L’état se lit au moment d’agir : deux demandes arrivées dans
/// le désordre finissent au même point. Chaque nouveau travail redemande le maintien, pour une fenêtre neuve ou rechargée.
fn apply() {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        use tauri::Manager;
        extern "C" {
            fn alfred_busy_process(busy: bool);
            fn alfred_busy_webview(view: *mut std::ffi::c_void, busy: bool);
        }
        let Some(app) = APP.get() else { return };
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let busy = count(|held| held.load(std::sync::atomic::Ordering::SeqCst)) > 0;
            // SAFETY : sur le fil principal.
            unsafe { alfred_busy_process(busy) };
            for window in handle.webview_windows().into_values() {
                // SAFETY : `inner` est la WKWebView de la fenêtre, vivante pendant l’appel.
                let _ = window.with_webview(move |webview| unsafe { alfred_busy_webview(webview.inner().cast(), busy) });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alfred_stays_awake_while_one_work_lives_and_rests_after_the_last() {
        assert_eq!(held(), 0);
        let (first, second) = (hold(), hold());
        drop(first);
        assert_eq!(held(), 1, "un travail finit, l’autre dure");
        drop(second);
        assert_eq!(held(), 0);
        // Une panne relâche aussi.
        let panicked = std::panic::catch_unwind(|| {
            let _busy = hold();
            panic!("panne");
        });
        assert!(panicked.is_err());
        assert_eq!(held(), 0);
    }
}
