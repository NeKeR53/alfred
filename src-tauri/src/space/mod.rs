//! L’espace : le dossier où vit l’application que l’utilisateur construit. Tout y est rangé par module ; la
//! navigation affichée est calculée à partir des manifestes des modules et des réglages de l’espace.

mod adapters;
mod manifests;
mod backup_copies;
pub(crate) mod backups;
pub(crate) mod badges;
pub(crate) mod composants;
pub(crate) mod coquille;
mod db_rights;
pub(crate) mod docs;
pub(crate) mod menu;
pub(crate) mod menu_sections;
pub(crate) mod menu_zones;
pub(crate) mod reorganize;
mod reorganize_refs;
mod reorganize_split;
pub(crate) mod space_db;
pub(crate) mod space_snapshots;
pub(crate) mod spaces;
pub(crate) mod turn_photos;
pub(crate) mod user_themes;

pub mod api;
pub mod provide;

mod pages;
mod snapshot;
#[cfg(test)]
mod tests;

pub use api::*;
pub use manifests::forget_manifests;
pub use crate::kernel::space::*;
