//! L’espace : le dossier où vit l’application que l’utilisateur construit. Tout y est rangé par module ; la
//! navigation affichée est calculée à partir des manifestes des modules et des réglages de l’espace.

pub mod api;
pub mod provide;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};


use crate::error::{AppError, AppResult};
use crate::transpile;

mod pages;
mod snapshot;
mod store;
#[cfg(test)]
mod tests;
pub mod types;

pub use api::*;
pub use snapshot::*;
pub use store::*;
pub use types::*;
pub(crate) use types::dashed;
use types::check_id;
