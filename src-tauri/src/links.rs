//! Un lien que l’utilisateur suit (AP-166) : l’application installée qui prend cette adresse, sinon celle par défaut.

use crate::error::{AppError, AppResult};

/// Au-delà, l’application n’a pas répondu : l’utilisateur le sait, et la vue reste.
#[cfg(all(target_os = "macos", not(test)))]
const WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// L’adresse, si elle s’ouvre d’un clic : une page web ou un courriel.
fn followed(address: &str) -> AppResult<url::Url> {
    url::Url::parse(address.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https" | "mailto"))
        .ok_or_else(|| AppError::new("Cette adresse ne s’ouvre pas."))
}

/// L’adresse sort-elle de ce poste ? Une maquette servie sur ce poste n’en sort pas.
pub fn leaves(address: &str) -> bool {
    followed(address).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(name)) => name != "localhost" && !name.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => !ip.is_loopback() && !ip.is_unspecified(),
        Some(url::Host::Ipv6(ip)) => !ip.is_loopback() && !ip.is_unspecified(),
        None => true,
    })
}

/// Ouvre l’adresse au premier plan. Rend la main quand le système a répondu.
pub async fn open(address: &str) -> AppResult<()> {
    let url = followed(address)?;
    if cfg!(test) {
        return Ok(());
    }
    system(url.as_str()).await.map_err(|error| AppError::new(format!("Le lien n’a pas pu être ouvert : {error}")))
}

#[cfg(all(target_os = "macos", not(test)))]
async fn system(url: &str) -> Result<(), String> {
    use std::ffi::{c_char, c_void, CStr, CString};
    type Answer = tokio::sync::oneshot::Sender<Result<(), String>>;
    unsafe extern "C" {
        fn alfred_open_link(url: *const c_char, done: extern "C" fn(*mut c_void, *const c_char), context: *mut c_void);
    }
    extern "C" fn done(context: *mut c_void, error: *const c_char) {
        // SAFETY : `context` est la boîte donnée plus bas, rendue une seule fois.
        let answer = unsafe { Box::from_raw(context.cast::<Answer>()) };
        // SAFETY : une chaîne C valable pendant l’appel, ou nulle.
        let error = (!error.is_null()).then(|| unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned());
        // Plus personne n’attend : le délai est passé.
        let _ = answer.send(error.map_or(Ok(()), Err));
    }
    let (answer, heard) = tokio::sync::oneshot::channel();
    let url = CString::new(url).map_err(|error| error.to_string())?;
    // SAFETY : `url` est copiée pendant l’appel ; `done` reprend la boîte.
    unsafe { alfred_open_link(url.as_ptr(), done, Box::into_raw(Box::<Answer>::new(answer)).cast()) };
    match tokio::time::timeout(WAIT, heard).await {
        Ok(Ok(answer)) => answer,
        _ => Err(crate::i18n::tr("l’application ne répond pas")),
    }
}

/// Ailleurs, le système choisit déjà l’application.
#[cfg(not(all(target_os = "macos", not(test))))]
async fn system(url: &str) -> Result<(), String> {
    let url = url.to_string();
    tokio::task::spawn_blocking(move || tauri_plugin_opener::open_url(url, None::<&str>).map_err(|error| error.to_string()))
        .await
        .unwrap_or_else(|error| Err(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_page_or_a_mail_opens() {
        for good in ["https://app.primevideo.com/detail?gti=amzn1.dv.gti.1", "http://exemple.fr", "mailto:paul@exemple.fr"] {
            open(good).await.unwrap();
        }
        for bad in ["javascript:alert(1)", "file:///etc/hosts", "aiv://x", "films.md", ""] {
            assert!(open(bad).await.is_err(), "{bad}");
        }
    }

    #[test]
    fn a_mockup_served_here_does_not_leave_the_computer() {
        for out in ["https://exemple.fr/a", "mailto:paul@exemple.fr", "http://192.168.1.10/", "https://localhost.exemple.fr"] {
            assert!(leaves(out), "{out}");
        }
        for here in ["http://localhost:5173/a", "http://127.0.0.1:8080", "http://[::1]:3000/", "http://page.localhost/", "films.md"] {
            assert!(!leaves(here), "{here}");
        }
    }
}
