//! Journal des paniques. En release, `panic = "abort"` : une panique ferme Alfred, et le rapport de macOS ne garde
//! ni son message ni ses symboles. Le crochet écrit d’abord message, emplacement, fil et pile dans `panics.log`, au
//! dossier des journaux de l’app (`~/Library/Logs/app.alfred.desktop` sur un Mac), puis laisse faire le crochet par
//! défaut.
//!
//! macOS : une exception Objective-C (AppKit, WebKit) ferme aussi Alfred, de deux façons. Elle traverse une fonction
//! Rust : la panique dit seulement « panic in a function that cannot unwind ». Ou personne ne la rattrape : le système
//! arrête Alfred sans panique. Le journal donne alors son nom, sa raison et sa pile, prise là où elle est levée.

use std::io::Write;
use std::path::Path;

pub fn install(log_dir: &Path) {
    let path = log_dir.join("panics.log");
    #[cfg(target_os = "macos")]
    objc::install(path.clone());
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
        let name = thread.name().unwrap_or("sans nom");
        write(&path, &format!("panique sur le fil « {name} » à {location}\n{message}\n{backtrace}"));
        // Après la panique, déjà écrite : lire l’exception appelle Objective-C.
        #[cfg(target_os = "macos")]
        if let Some(exception) = objc::last() {
            write(&path, &format!("dernière exception Objective-C du fil « {name} », {exception}"));
        }
        default(info);
    }));
}

/// Ajoute une entrée datée. Rien ici ne doit paniquer à son tour : chaque erreur d’écriture est ignorée.
fn write(path: &Path, entry: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f %z");
        let _ = writeln!(file, "{now} Alfred {} : {entry}\n", env!("CARGO_PKG_VERSION"));
    }
}

#[cfg(target_os = "macos")]
mod objc {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::time::Instant;

    type Preprocessor = unsafe extern "C-unwind" fn(*mut AnyObject) -> *mut AnyObject;
    type Uncaught = unsafe extern "C-unwind" fn(*mut AnyObject);
    extern "C" {
        fn objc_setExceptionPreprocessor(new: Preprocessor) -> Option<Preprocessor>;
        fn objc_setUncaughtExceptionHandler(new: Uncaught) -> Option<Uncaught>;
    }

    static PATH: OnceLock<PathBuf> = OnceLock::new();
    static NEXT_PREPROCESSOR: OnceLock<Option<Preprocessor>> = OnceLock::new();
    static NEXT_UNCAUGHT: OnceLock<Option<Uncaught>> = OnceLock::new();

    thread_local! {
        /// La dernière exception levée sur ce fil, même rattrapée : elle ne s’écrit qu’avec une panique.
        static LAST: RefCell<Option<(Instant, Retained<AnyObject>)>> = const { RefCell::new(None) };
    }

    pub fn install(path: PathBuf) {
        if PATH.set(path).is_err() {
            return;
        }
        // SAFETY : les deux fonctions gardent la signature du système et passent la main à celles d’avant.
        unsafe {
            let _ = NEXT_PREPROCESSOR.set(objc_setExceptionPreprocessor(remember));
            let _ = NEXT_UNCAUGHT.set(objc_setUncaughtExceptionHandler(uncaught));
        }
    }

    /// À chaque exception levée. Celle du système passe d’abord : elle range la pile dans l’exception.
    unsafe extern "C-unwind" fn remember(exception: *mut AnyObject) -> *mut AnyObject {
        // SAFETY : l’exception est vivante pendant l’appel ; `retain` la garde ensuite.
        unsafe {
            let exception = match NEXT_PREPROCESSOR.get().copied().flatten() {
                Some(next) => next(exception),
                None => exception,
            };
            if let Some(kept) = Retained::retain(exception) {
                // L’ancienne se libère après l’emprunt : sa libération peut lever à son tour.
                let old = LAST.try_with(|last| last.try_borrow_mut().ok().and_then(|mut last| last.replace((Instant::now(), kept))));
                drop(old);
            }
            exception
        }
    }

    /// Personne n’a rattrapé l’exception : Alfred va s’arrêter, sans panique.
    unsafe extern "C-unwind" fn uncaught(exception: *mut AnyObject) {
        // SAFETY : l’exception est vivante pendant l’appel.
        unsafe {
            if let (Some(path), Some(exception)) = (PATH.get(), exception.as_ref()) {
                super::write(path, &format!("exception Objective-C non rattrapée\n{}", describe(exception)));
            }
            if let Some(next) = NEXT_UNCAUGHT.get().copied().flatten() {
                next(exception);
            }
        }
    }

    /// La dernière exception de ce fil, avec son âge : une vieille exception, rattrapée, n’explique pas la panique.
    pub fn last() -> Option<String> {
        let (at, exception) = LAST.try_with(|last| last.try_borrow().ok().and_then(|last| last.clone())).ok().flatten()?;
        Some(format!("{} ms plus tôt\n{}", at.elapsed().as_millis(), describe(&exception)))
    }

    /// Nom, raison et pile. La pile donne des décalages dans le binaire quand les symboles manquent.
    fn describe(exception: &AnyObject) -> String {
        // SAFETY : ces messages existent pour toute `NSException` ; `text` accepte nul.
        unsafe {
            let known: bool = msg_send![exception, isKindOfClass: class!(NSException)];
            if !known {
                return format!("objet {}", exception.class().name().to_string_lossy());
            }
            let name: *const AnyObject = msg_send![exception, name];
            let reason: *const AnyObject = msg_send![exception, reason];
            let symbols: *const AnyObject = msg_send![exception, callStackSymbols];
            let stack: *const AnyObject = match symbols.as_ref() {
                Some(symbols) => msg_send![symbols, description],
                None => std::ptr::null(),
            };
            format!("{} : {}\n{}", text(name), text(reason), text(stack))
        }
    }

    /// Texte d’une `NSString`, vide si elle manque.
    unsafe fn text(string: *const AnyObject) -> String {
        // SAFETY : `string` est nul ou une `NSString` vivante ; ses octets vivent autant qu’elle.
        unsafe {
            let Some(string) = string.as_ref() else { return String::new() };
            let bytes: *const std::ffi::c_char = msg_send![string, UTF8String];
            if bytes.is_null() {
                return String::new();
            }
            std::ffi::CStr::from_ptr(bytes).to_string_lossy().into_owned()
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use objc2::{class, msg_send, runtime::AnyObject};

    /// Le rapport d’une panique due à AppKit dit laquelle : nom, raison et pile, pas seulement « cannot unwind ».
    #[test]
    fn an_objective_c_exception_keeps_its_name_and_reason() {
        let dir = std::env::temp_dir().join(format!("alfred-panics-{}", std::process::id()));
        super::objc::install(dir.join("panics.log"));
        let caught = objc2::exception::catch(|| unsafe {
            let empty: *mut AnyObject = msg_send![class!(NSArray), array];
            let _: *mut AnyObject = msg_send![empty, objectAtIndex: 3usize];
        });
        assert!(caught.is_err());
        let last = super::objc::last().expect("exception retenue");
        assert!(last.contains("NSRangeException : ") && last.contains("index 3"), "{last}");
        assert!(last.contains("objc_exception_throw"), "{last}");
        assert!(std::thread::spawn(|| super::objc::last().is_none()).join().unwrap(), "chaque fil a la sienne");
    }
}
