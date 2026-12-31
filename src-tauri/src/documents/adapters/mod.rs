//! La technique du domaine `documents` : processus à part, disque, moteurs de lecture d’images, convertisseurs. Aucune
//! décision (`docs/domaines.md`).

pub(in crate::documents) mod converters;
pub(in crate::documents) mod files;
pub(in crate::documents) mod isolation;
pub(in crate::documents) mod ocr_engine;
pub(in crate::documents) mod vision_engine;
