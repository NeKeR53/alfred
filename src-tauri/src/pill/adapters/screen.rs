//! La prise des adaptateurs sur l’écran : les fenêtres d’Alfred, son icône et ses raccourcis globaux.

use tauri::AppHandle;

#[derive(Clone)]
pub struct Screen(pub(in crate::pill) AppHandle);

impl Screen {
    pub fn new(app: &AppHandle) -> Self {
        Self(app.clone())
    }
}
