//! L’espace : le dossier où vit l’application que l’utilisateur construit. Tout y est rangé par module ; la
//! navigation affichée est calculée à partir des manifestes des modules et des réglages de l’espace.

pub(crate) mod backups;
mod backups_store;
pub(crate) mod badges;
pub(crate) mod composants;
pub(crate) mod coquille;
pub(crate) mod docs;
pub(crate) mod menu;
pub(crate) mod menu_sections;
pub(crate) mod menu_zones;
pub(crate) mod reorganize;
mod reorganize_store;
pub(crate) mod space_db;
pub(crate) mod space_snapshots;
pub(crate) mod spaces;
pub(crate) mod turn_photos;
pub(crate) mod user_themes;

pub mod api;
pub mod provide;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};


use crate::kernel::error::{AppError, AppResult};

mod pages;
mod snapshot;
mod store;
#[cfg(test)]
mod tests;

pub use api::*;
pub use store::*;
pub use crate::kernel::space::*;
use crate::kernel::space::check_id;
