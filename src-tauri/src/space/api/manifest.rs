//! Ce que les fichiers de l’espace déclarent : `alfred.json` et `module.json`, un fichier par sujet.

mod data;
mod functions;
mod layout;
mod module;
mod pages;
mod services;
mod skill_link;

pub use data::*;
pub use functions::*;
pub use layout::*;
pub use module::*;
pub use pages::*;
pub use services::*;
pub use skill_link::*;
