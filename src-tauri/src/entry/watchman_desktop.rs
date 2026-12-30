//! Ce que le gardien des verrous (`watchman.rs`) fait à cette application : notifier, puis la relancer.

use std::sync::Arc;

use crate::kernel::state::AppState;
use crate::entry::watchman::{self, bounded, Effects};

struct Desktop {
    app: tauri::AppHandle,
    state: Arc<AppState>,
}

/// Les arguments du redémarrage : sans grande fenêtre.
fn hide(args: &mut Vec<std::ffi::OsString>) {
    if !crate::entry::background::starts_hidden(args.iter()) {
        args.push(crate::entry::background::HIDDEN_FLAG.into());
    }
}

impl Effects for Desktop {
    fn notify(&mut self, title: &str, body: &str) {
        let identifier = tauri::Manager::config(&self.app).identifier.clone();
        let dev = tauri::is_dev();
        let (title, body) = (title.to_string(), body.to_string());
        let sent = bounded(vec![Box::new(move || {
            if let Err(error) = crate::platform::system_notifications::show_now(&identifier, dev, &title, &body) {
                log::warn!("blocage non notifié : {}", error.message);
            }
        })]);
        if !sent {
            log::warn!("blocage : la notification du système n’est pas partie à temps");
        }
    }

    fn running(&mut self) -> Vec<String> {
        crate::automations::running_ids()
    }

    /// Ni par la boucle de la fenêtre ni par sa fin normale : le fil principal attend peut-être le verrou bloqué.
    fn restart(&mut self) {
        let app = self.app.clone();
        watchman::stop_work(&self.state);
        tauri_plugin_single_instance::destroy(&app);
        let mut env = tauri::Manager::env(&app);
        hide(&mut env.args_os);
        #[cfg(target_os = "macos")]
        if relaunch(&env.args_os) {
            std::process::exit(0);
        }
        tauri::process::restart(&env);
    }
}

/// Relance par macOS, comme le fait Tauri, mais sans passer devant (`-g`) : l’utilisateur regarde peut-être une vidéo.
#[cfg(target_os = "macos")]
fn relaunch(args: &[std::ffi::OsString]) -> bool {
    let Ok(program) = std::env::current_exe() else { return false };
    let Some(bundle) = program.ancestors().find(|folder| folder.extension().is_some_and(|extension| extension == "app")) else { return false };
    std::process::Command::new("/usr/bin/open")
        .args(["-g", "-n"])
        .arg(bundle)
        .arg("--args")
        .args(args.iter().skip(1))
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Lance le gardien ; appelé une fois au démarrage.
pub fn start(app: tauri::AppHandle, state: Arc<AppState>, data_dir: &std::path::Path) {
    let identifier = tauri::Manager::config(&app).identifier.clone();
    let effects = Desktop { app, state: state.clone() };
    watchman::start(&identifier, effects, state, data_dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_hides_the_window_with_one_flag() {
        let mut args: Vec<std::ffi::OsString> = vec!["alfred".into()];
        hide(&mut args);
        hide(&mut args);
        assert_eq!(args.len(), 2, "le drapeau une seule fois");
        assert!(crate::entry::background::starts_hidden(args.iter()));
    }
}
