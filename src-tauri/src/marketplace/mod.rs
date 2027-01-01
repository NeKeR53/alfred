//! Marketplaces : modules partagés et mis à jour par des dépôts git.
//!
//! Un marketplace est un dépôt git ordinaire contenant un dossier par module. Il est cloné hors de l’espace, dans
//! les données d’Alfred, et ce clone n’est jamais modifié à la main : il suit la branche par défaut du distant.
//! Installer un module copie son dossier dans l’espace, identique à celui du marketplace, et note d’où il vient dans
//! `alfred.lock.json` (`module_lock`) ; il reste en lecture seule tant qu’il n’est pas détaché ou que l’utilisateur
//! n’a pas accepté de le modifier sur place (il reste alors lié à son marketplace, marqué « modifié sur place »).
//! Rien n’est jamais fusionné en silence : une mise à jour remplace le dossier entier, sur accord. L’espace
//! appartient à l’utilisateur : Alfred n’y commite rien, sauf le fichier verrouillé à la publication d’un module.
//! Une opération sur plusieurs modules (une mise à jour avec ses dépendances) réussit en entier ou ne change rien.

mod adapters;
pub(crate) mod module_lock;
pub(crate) mod update_policy;
mod auto_update;
mod catalog;
mod dependencies;
mod install;
mod leaks;
mod local_changes;
mod locking;
mod manifests;
mod placement;
mod previous;
mod publish;
mod publish_checks;
mod sources;
mod updates;
mod versions;

pub mod api;
pub mod provide;

use std::sync::Arc;

use serde_json::Value;

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

use catalog::modules;
use install::{detach, install, pin, uninstall};
use locking::{hold, FreeClones, CLONES, HELD, OPERATIONS};
use previous::rollback;
use publish::{publish, suggest_version};
use sources::{add, list, refresh, remove};
use updates::{update_all, update_one, update_plan, PlannedUpdate, Wanted};

pub use auto_update::auto_update_in_background;
pub use local_changes::migrate_space;
pub(crate) use local_changes::changed_files_since;
pub(crate) use install::{allow_edits, set_pinned};
pub(crate) use publish::publications;
pub use sources::refuse_as_workspace;
pub(crate) use sources::{addresses, marketplace_name};
pub(crate) use updates::updates;

const COMMANDS: [&str; 18] = [
    "marketplace.rollback",
    "marketplace.list",
    "marketplace.add",
    "marketplace.remove",
    "marketplace.refresh",
    "marketplace.modules",
    "marketplace.install",
    "marketplace.updates",
    "marketplace.update",
    "marketplace.updateAll",
    "marketplace.updatePlan",
    "marketplace.pin",
    "marketplace.detach",
    "marketplace.allowEdits",
    "marketplace.uninstall",
    "marketplace.publish",
    "marketplace.suggestVersion",
    "marketplace.publications",
];

/// Ce qu’une commande fait des clones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Réglages seulement.
    None,
    /// Lit l’état connu : n’attend jamais le réseau.
    Read,
    /// Rafraîchit des clones, puis lit : une à la fois, sans retenir les lectures.
    Refresh,
    /// Change des modules ou un clone : une à la fois, seule.
    Change,
}

fn reach(command: &str, args: &Value) -> Reach {
    let refresh = args.get("refresh").and_then(Value::as_bool).unwrap_or(false);
    match command {
        "marketplace.list" | "marketplace.publications" => Reach::None,
        "marketplace.modules" => Reach::Read,
        "marketplace.updates" | "marketplace.suggestVersion" if !refresh => Reach::Read,
        "marketplace.updates" | "marketplace.suggestVersion" | "marketplace.refresh" | "marketplace.add"
        | "marketplace.updatePlan" => Reach::Refresh,
        _ => Reach::Change,
    }
}

/// Traite les commandes de ce module ; `None` quand la commande ne le concerne pas.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let outcome = serve(state, command, args).await;
    // Le droit de créer dépend de ces dépôts : il suit leur liste et leur rafraîchissement.
    state.port::<dyn crate::studio::api::Creation>().marketplaces_changed(state, command, args);
    Some(outcome)
}

async fn serve(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    let (state, command, args) = (state.clone(), command.to_string(), args.clone());
    let reach = reach(&command, &args);
    // Une lecture n’attend pas derrière un rafraîchissement réseau en cours.
    let _guard = if matches!(reach, Reach::Refresh | Reach::Change) { Some(OPERATIONS.lock().await) } else { None };
    // Git et le disque sont bloquants : tout le traitement quitte le fil asynchrone.
    let outcome = tokio::task::spawn_blocking(move || match reach {
        Reach::None | Reach::Refresh => run(&state, &command, &args),
        Reach::Read => {
            let _shared = CLONES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
            run(&state, &command, &args)
        }
        Reach::Change => {
            let guard = hold();
            HELD.with(|held| *held.borrow_mut() = Some(guard));
            let _release = FreeClones;
            run(&state, &command, &args)
        }
    })
    .await;
    outcome.unwrap_or_else(|_| Err(AppError::new("L’opération sur les sources a été interrompue.")))
}

fn run(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "marketplace.list" => list(state).map(|mut value| {
            crate::kernel::i18n::translate_fields(&mut value, &["error"]);
            value
        }),
        "marketplace.add" => add(state, &arg::<String>(args, "url")?, opt_arg(args, "name")?),
        "marketplace.remove" => remove(state, &arg::<String>(args, "id")?),
        "marketplace.refresh" => refresh(state, opt_arg::<String>(args, "id")?.as_deref()),
        "marketplace.modules" => modules(state, &arg::<String>(args, "id")?),
        "marketplace.publications" => publications(state),
        "marketplace.install" => install(
            state,
            &arg::<String>(args, "marketplace")?,
            &arg::<String>(args, "module")?,
            opt_arg::<String>(args, "version")?.as_deref(),
        ),
        "marketplace.updates" => {
            if opt_arg::<bool>(args, "refresh")?.unwrap_or(false) {
                // Un marketplace injoignable garde son erreur dans la liste ; les autres sont vérifiés quand même.
                refresh(state, None)?;
            }
            // Raisons d’attente et blocages sont écrits en français : ils se montrent dans la langue de l’utilisateur.
            updates(state).map(|mut value| {
                crate::kernel::i18n::translate_fields(&mut value, &["blocked", "approval", "label", "error"]);
                value
            })
        }
        "marketplace.update" => {
            let space = state.space()?;
            let wanted = Wanted {
                replace: opt_arg::<bool>(args, "replaceChanges")?.unwrap_or(false),
                version: opt_arg::<String>(args, "version")?,
                fetch: opt_arg::<bool>(args, "refresh")?.unwrap_or(true),
            };
            let updated = update_one(state, &space, &arg::<String>(args, "module")?, &wanted)?;
            state.emit("space:changed", Value::Null);
            Ok(updated)
        }
        "marketplace.updateAll" => update_all(state, opt_arg::<Vec<PlannedUpdate>>(args, "modules")?),
        "marketplace.updatePlan" => update_plan(state).map(|mut value| {
            crate::kernel::i18n::translate_fields(&mut value, &["blocked", "approval", "label", "error", "message"]);
            value
        }),
        "marketplace.pin" => pin(state, &arg::<String>(args, "module")?, arg(args, "pinned")?),
        "marketplace.detach" => detach(state, &arg::<String>(args, "module")?),
        "marketplace.allowEdits" => allow_edits(state, &arg::<String>(args, "module")?),
        "marketplace.rollback" => rollback(state, &arg::<String>(args, "module")?),
        "marketplace.uninstall" => uninstall(state, &arg::<String>(args, "module")?, arg(args, "deleteData")?),
        "marketplace.publish" => publish(
            state,
            &arg::<String>(args, "module")?,
            &arg::<String>(args, "marketplace")?,
            &arg::<String>(args, "version")?,
            opt_arg::<String>(args, "notes")?.as_deref().unwrap_or(""),
        ),
        "marketplace.suggestVersion" => suggest_version(
            state,
            &arg::<String>(args, "module")?,
            &arg::<String>(args, "marketplace")?,
            opt_arg::<bool>(args, "refresh")?.unwrap_or(false),
        ),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

#[cfg(test)]
mod tests;
