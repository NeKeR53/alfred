//! L’espace : le dossier où vit l’application que l’utilisateur construit. Tout y est rangé par module ; la
//! navigation affichée est calculée à partir des manifestes des modules et des réglages de l’espace.

pub mod api;
pub mod provide;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
pub use crate::scripts::Runtime;
use crate::transpile::{self, Diagnostic};

mod manifest;
mod pages;
mod resolved;
mod snapshot;
mod store;
#[cfg(test)]
mod tests;
pub mod types;

pub use manifest::*;
pub use pages::*;
pub use resolved::*;
pub use snapshot::*;
pub use store::*;
pub use types::*;
pub(crate) use types::dashed;
use types::check_id;
