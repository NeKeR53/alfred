//! Construire un module : recettes, relecture, maquettes, essais, librairies, droit de créer.

mod adapters;
pub(crate) mod creator_access;
pub(crate) mod creator_status;
mod deep_stack;
pub(crate) mod design_lint;
pub(crate) mod examples;
pub(crate) mod function_tests;
pub(crate) mod libraries;
pub(crate) mod mockup_gate;
pub(crate) mod mockups;
pub(crate) mod module_features;
mod output_schema;
pub(crate) mod page_brief;
pub(crate) mod page_recipes;
pub(crate) mod page_review;
pub(crate) mod pages;
pub(crate) mod transpile;
pub(crate) mod verify_code;

pub mod api;
pub mod provide;
