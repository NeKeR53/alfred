//! Maquettes : une page montrée en image dans la conversation, avant l’accord de l’utilisateur. Son code ne vit qu’en
//! mémoire, le temps de la capture : ni module, ni entrée du menu, ni fichier dans l’espace. Le cadre qui la dessine
//! porte le module réservé `MODULE`, que `valid_id` refuse : aucune base, fonction ni client ne lui répond.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use crate::studio::transpile::{self, Diagnostic};

/// Module réservé des cadres de maquette (`src/shell/mockups.ts` porte le même nom).
pub const MODULE: &str = "~maquettes";

fn scripts() -> &'static Mutex<HashMap<String, String>> {
    static SCRIPTS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    SCRIPTS.get_or_init(Default::default)
}

/// Une maquette servie à son cadre ; elle disparaît avec cette valeur, quelle que soit l’issue de la capture.
pub struct Mockup {
    pub id: String,
}

impl Mockup {
    /// Compile le code et le met à disposition du cadre. Les imports relatifs sont refusés : rien d’autre n’est servi.
    pub fn open(source: &str) -> Result<Self, Vec<Diagnostic>> {
        let js = transpile::transpile_in(source, "page.tsx", 1, &BTreeMap::new())?;
        let id = format!("m{}", uuid::Uuid::new_v4().simple());
        if let Ok(mut scripts) = scripts().lock() {
            scripts.insert(id.clone(), js);
        }
        Ok(Self { id })
    }
}

impl Drop for Mockup {
    fn drop(&mut self) {
        if let Ok(mut scripts) = scripts().lock() {
            scripts.remove(&self.id);
        }
    }
}

/// Code d’une maquette en cours de capture, demandé par son cadre (`pages/<id>`).
pub fn script(rest: &str) -> Option<String> {
    let id = rest.strip_prefix("pages/")?;
    scripts().lock().ok()?.get(id).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le code n’est servi que pendant la vie de la maquette, avec la clé de son module réservé.
    #[test]
    fn une_maquette_n_est_servie_que_le_temps_de_sa_capture() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let mockup = Mockup::open("export default function Page() { return null; }").unwrap();
        let key = crate::studio::pages::frame_key(&state, MODULE);
        let path = format!("/m/{MODULE}/{key}/pages/{}", mockup.id);
        let get = |path: &str| crate::studio::pages::respond(&state, path, "", "alfred-page:").status;
        assert_eq!(get(&path), 200);
        let other = crate::studio::pages::frame_key(&state, "notes");
        assert_eq!(get(&format!("/m/{MODULE}/{other}/pages/{}", mockup.id)), 404);
        drop(mockup);
        assert_eq!(get(&path), 404);
        assert!(!crate::space::valid_id(MODULE), "aucun module de l’espace ne peut porter ce nom");
        assert!(Mockup::open("import x from \"inconnue\"; export default x;").is_err());
    }
}
