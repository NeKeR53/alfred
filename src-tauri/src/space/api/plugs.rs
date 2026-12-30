//! Ce que l’espace demande aux autres domaines quand il lit ou écrit ses fichiers. Ces lectures n’ont pas d’état sous la
//! main (un `Space` se passe seul) : chaque domaine branche ici son contrat au démarrage (`provide.rs`).

use std::sync::{Arc, OnceLock};

use crate::accounts::api::Services;
use crate::agents::api::{ModuleAgents, Runs};
use crate::ai::api::Engines;
use crate::functions::api::{ModuleData, Programs};
use crate::marketplace::api::ModuleOrigins;
use crate::skills::api::ModuleSkills;
use crate::studio::api::Code;

/// Une prise : le premier branchement reste.
pub struct Plug<T: ?Sized + 'static>(OnceLock<Arc<T>>);

impl<T: ?Sized> Plug<T> {
    const fn empty() -> Self {
        Self(OnceLock::new())
    }

    pub fn plug(&self, held: Arc<T>) {
        let _ = self.0.set(held);
    }

    /// Une prise vide est une faute d’assemblage.
    pub fn get(&self) -> &T {
        plug_for_tests();
        self.0.get().map(|held| &**held).unwrap_or_else(|| panic!("contrat sans domaine : {}", std::any::type_name::<T>()))
    }
}

pub static SERVICES: Plug<dyn Services> = Plug::empty();
pub static RUNS: Plug<dyn Runs> = Plug::empty();
pub static MODULE_AGENTS: Plug<dyn ModuleAgents> = Plug::empty();
pub static CODE: Plug<dyn Code> = Plug::empty();
pub static ENGINES: Plug<dyn Engines> = Plug::empty();
pub static PROGRAMS: Plug<dyn Programs> = Plug::empty();
pub static DATA: Plug<dyn ModuleData> = Plug::empty();
pub static SKILLS: Plug<dyn ModuleSkills> = Plug::empty();
pub static ORIGINS: Plug<dyn ModuleOrigins> = Plug::empty();

#[cfg(not(test))]
fn plug_for_tests() {}

#[cfg(test)]
use for_tests::plug_for_tests;

/// Les essais lisent un espace sans démarrer Alfred : les domaines se branchent à la première lecture.
#[cfg(test)]
mod for_tests {
    pub(super) fn plug_for_tests() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let ports = crate::kernel::ports::Ports::default();
            crate::accounts::provide::register(&ports);
            crate::agents::provide::register(&ports);
            crate::ai::provide::register(&ports);
            crate::functions::provide::register(&ports);
            crate::marketplace::provide::register(&ports);
            crate::skills::provide::register(&ports);
            crate::studio::provide::register(&ports);
        });
    }
}
