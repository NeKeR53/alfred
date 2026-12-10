//! Journal des paniques. En release, `panic = "abort"` : une panique ferme Alfred, et le rapport de macOS ne garde
//! ni son message ni ses symboles. Le crochet écrit d’abord message, emplacement, fil et pile dans `panics.log`, au
//! dossier des journaux de l’app (`~/Library/Logs/app.alfred.desktop` sur un Mac), puis laisse faire le crochet par
//! défaut.

use std::io::Write;
use std::path::Path;

pub fn install(log_dir: &Path) {
    let path = log_dir.join("panics.log");
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| text.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(sans message)".into());
        let location = info.location().map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column())).unwrap_or_default();
        let backtrace = std::backtrace::Backtrace::force_capture();
        // Rien ici ne doit paniquer à son tour : chaque erreur d’écriture est ignorée.
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(
                file,
                "{} Alfred {} : panique sur le fil « {} » à {location}\n{message}\n{backtrace}\n",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f %z"),
                env!("CARGO_PKG_VERSION"),
                thread.name().unwrap_or("sans nom"),
            );
        }
        default(info);
    }));
}
