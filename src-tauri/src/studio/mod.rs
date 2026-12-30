//! Construire un module : recettes, relecture, maquettes, essais, librairies, droit de créer.

pub(crate) mod creator_access;
pub(crate) mod creator_status;
pub(crate) mod design_lint;
pub(crate) mod examples;
pub(crate) mod function_tests;
mod trials_store;
pub(crate) mod libraries;
pub(crate) mod mockup_gate;
mod mockup_gate_store;
pub(crate) mod mockups;
pub(crate) mod module_features;
pub(crate) mod page_brief;
pub(crate) mod page_recipes;
pub(crate) mod page_review;
pub(crate) mod pages;
pub(crate) mod transpile;
pub(crate) mod verify_code;

pub mod api;
pub mod provide;
