//! Les fichiers portent « tests » dans leur nom : le cliquet de chargement (`loading_ratchet.rs`) les reconnaît
//! ainsi comme des essais.

#[path = "tests_parcours.rs"]
mod parcours;
#[path = "tests_redaction.rs"]
mod redaction;
#[path = "tests_rules.rs"]
mod rules;
#[path = "tests_testing.rs"]
pub mod testing;
