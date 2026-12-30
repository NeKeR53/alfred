//! Commandes d’Alfred proposées aux agents par la CLI `alfred` (`agent_cli.rs`). C’est par elles qu’un agent agit sur
//! la structure de l’application : placer une page, déclarer une fonction, vérifier que tout compile, interroger la
//! base. Le contenu des pages, lui, s’écrit comme des fichiers ; les fonctions se lisent en Code Mode
//! (`code_mode.rs`). Chaque commande a un schéma d’arguments, d’où la CLI tire son aide et sa lecture des options.
//! Il n’y a plus de serveur MCP : ces définitions n’entrent jamais dans le contexte d’une conversation neuve.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::app_db::{self, AgentScope};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::{self, Subject};
use crate::space::{PlaceTarget, Snapshot};
use crate::state::AppState;
use crate::{functions, space_db};

type Shared = Arc<AppState>;

mod agents;
mod automations;
mod check;
mod connectors;
mod conversation;
mod data;
mod memory;
mod modules;
mod pages;
mod pill;
#[cfg(test)]
mod tests;

pub use agents::{handle, OfferedFunction};
pub(crate) use agents::{grant_agent, with_fixed_input, without_fixed_fields, GrantRequest};
pub(crate) use pages::find_page;
#[cfg(test)]
pub use pages::DESIGN_PREFERENCES;

/// Un appel d’outil, tel que sa famille le reçoit.
#[derive(Clone, Copy)]
struct Call<'a> {
    state: &'a Shared,
    space: &'a crate::space::Space,
    conversation: &'a str,
    name: &'a str,
    args: &'a Value,
}

/// L’exécution d’un outil, prête mais pas lancée.
type Run<'a> = Pin<Box<dyn Future<Output = AppResult<Value>> + Send + 'a>>;

/// Une famille d’outils : l’exécution de l’appel s’il est des siens. Ajouter un outil ne touche que son fichier.
type Family = for<'a> fn(Call<'a>) -> Option<Run<'a>>;

const FAMILIES: [Family; 9] = [pages::call, connectors::call, automations::call, modules::call, check::call, data::call, conversation::call, memory::call, pill::call];

/// Périmètre de la conversation : `None` pour une conversation ouverte par l’utilisateur, sinon le module de la page
/// ou des fonctions qui l’ont lancée. Il est gardé dans la base d’Alfred, hors de portée de l’agent.
pub(crate) fn scope_of(state: &AppState, conversation: &str) -> Option<AgentScope> {
    state.app_db.lock().ok().and_then(|db| app_db::agent_scope(&db, conversation).ok().flatten())
}

/// Passage d’une automatisation, revue comprise (A-29) : l’agent y a tous les outils de son fil (AP-101).
pub(crate) fn plain_passage(scope: &AgentScope) -> bool {
    scope.module.starts_with("automatisation:")
}

/// La conversation est-elle un passage d’automatisation ? Il a les outils de son agent (AP-93).
pub(crate) fn plain_passage_of(state: &AppState, conversation: &str) -> bool {
    scope_of(state, conversation).is_some_and(|scope| plain_passage(&scope))
}

/// Périmètre qui borne les outils : une page ou un module. `None` pour un agent, passage d’automatisation compris.
pub(crate) fn tool_scope(state: &AppState, conversation: &str) -> Option<AgentScope> {
    scope_of(state, conversation).filter(|scope| !plain_passage(scope))
}

/// Une conversation lancée par un module ne touche qu’à ce module, et aux fonctions d’autres modules que
/// l’utilisateur a accordées au demandeur.
pub(crate) fn reaches(scope: Option<&AgentScope>, reference: &str) -> bool {
    scope.is_none_or(|scope| {
        (!scope.only && reference.split_once('/').is_some_and(|(module, _)| module == scope.module))
            || scope.functions.iter().any(|allowed| allowed == reference)
    })
}

/// Outil de construction ou de lecture permis à une conversation de ce périmètre : une page agent n’a que son plan et
/// ses fonctions.
fn scoped_tool(scope: &AgentScope, name: &str) -> bool {
    if scope.only { name == "plan" || name == "view" } else { SCOPED_TOOLS.contains(&name) }
}

/// Clé du résultat d’un outil qui porte une image : la CLI l’écrit en PNG.
const IMAGE_KEY: &str = crate::agent_cli::IMAGE_KEY;

/// Outils qu’une conversation lancée par un module peut utiliser : rien qui change la structure de l’espace ni qui
/// lise au-delà du module.
const SCOPED_TOOLS: [&str; 7] = ["check", "db_schema", "db_query", "wait_for_event", "cancel_wait", "plan", "view"];

fn write_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(Default::default)
}

/// Exécute un outil pour la conversation : ceux qui réécrivent un manifeste passent un par un, et un échec est noté
/// au journal. C’est le chemin commun de la CLI `alfred` (`agent_cli.rs`).
pub(crate) async fn run_tool(state: &Shared, conversation: &str, name: &str, arguments: &Value) -> AppResult<Value> {
    let started = std::time::Instant::now();
    // Créer demande le droit d’écrire dans un marketplace ; demandé avant le verrou, car il peut attendre le réseau.
    let allowed = crate::creator_access::require_for_tool(state, name, arguments).await;
    // Un agent appelle souvent plusieurs outils à la fois : ceux qui réécrivent un manifeste passent un par un, sinon
    // deux lectures-écritures du même fichier se croisent et l’une perd l’autre.
    let writes = connectors::WRITES.contains(&name) || modules::WRITES.contains(&name);
    let _serialized = if writes { Some(write_lock().lock().await) } else { None };
    let mut outcome = match allowed {
        Ok(()) => call_tool(state, conversation, name, arguments).await,
        Err(refused) => Err(refused),
    };
    if let (Ok(report), "check") = (&mut outcome, name) {
        check::compact_check(report);
    }
    if let Err(error) = &outcome {
        let duration = started.elapsed().as_millis() as u64;
        functions::journal(state, "agent", name, false, Some(duration), &error.message, error.detail.as_ref());
    }
    outcome
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
    })
}

pub(crate) fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    let mut list = pages::tools();
    list.extend(connectors::tools());
    list.push(automations::creation());
    list.push(conversation::image());
    list.extend(automations::tools());
    list.extend(modules::tools());
    list.extend(check::tools());
    list.extend(data::tools());
    list.extend(conversation::tools());
    list.extend(memory::tools());
    list.push(conversation::plan());
    let scope = tool_scope(state, conversation);
    if let Some(scope) = &scope {
        list.retain(|tool| tool["name"].as_str().is_some_and(|name| scoped_tool(scope, name)));
    }
    // Toute conversation répartit son travail entre d’autres agents, délégué compris ; une page, si son module l’a
    // lancée coordinatrice.
    if crate::agents::delegation::may_delegate(state, conversation) {
        list.extend(crate::agents::delegation::tools());
    }
    // Hors d’une page, tout agent a la même liste : fil, passage d’automatisation, revue ou tâche déléguée. Alfred n’y
    // retire et n’y refuse rien (AP-101) : le mode du harnais décide.
    if scope.is_none() {
        list.extend(agents::tools(state, conversation));
        list.extend(pill::tools());
    }
    list
}

/// Résultat d’une commande déléguée à un autre domaine ; `None` voudrait dire qu’il ne la connaît plus.
fn delegated(result: Option<AppResult<Value>>) -> AppResult<Value> {
    result.unwrap_or_else(|| Err(AppError::new("Commande indisponible dans cette version d’Alfred.")))
}

/// Fonction proposée comme outil : celles que l’utilisateur offre aux agents et, pour une conversation lancée par un
/// module, seulement celles de ce module ou celles que la page a demandées et que l’utilisateur a accordées.
pub(crate) async fn call_tool(state: &Shared, conversation: &str, name: &str, args: &Value) -> AppResult<Value> {
    // Un agent sur un modèle public n’atteint aucun module secret (`ai_secret`) : ni par ses arguments, ni dans ce
    // qu’un outil rend de toute l’espace (journal, journaux des pages).
    if name == "db_query" {
        if let Some(module) = args.get("module").and_then(Value::as_str) {
            crate::ai_secret::guard_module(state, conversation, module)?;
        }
    }
    let hidden = crate::ai_secret::hidden_modules(state, conversation);
    if let Some(module) = secret_target(&hidden, args) {
        return Err(crate::ai_secret::refused(&module, "cet agent tourne sur un modèle public, il n’a pas accès à ses données."));
    }
    let result = call_tool_in_space(state, conversation, name, args).await?;
    Ok(if hidden.is_empty() { result } else { without_hidden(&hidden, result) })
}

/// Module secret que visent les arguments d’un outil (`module`, ou « module/… » dans `page`, `reference`,
/// `function`, `event`, `state`).
pub(crate) fn secret_target(hidden: &std::collections::BTreeSet<String>, args: &Value) -> Option<String> {
    if hidden.is_empty() {
        return None;
    }
    ["module", "page", "reference", "function", "event", "state", "name"].into_iter().find_map(|field| {
        let text = args.get(field)?.as_str()?;
        let module = if field == "module" { text } else { text.split_once('/')?.0 };
        hidden.contains(module).then(|| module.to_string())
    })
}

/// Retire d’un résultat en liste (`entries`, ou un tableau) les lignes d’un module secret.
pub(crate) fn without_hidden(hidden: &std::collections::BTreeSet<String>, mut result: Value) -> Value {
    let secret = |entry: &Value| {
        ["module", "page", "subject", "reference"].into_iter().any(|field| {
            entry.get(field).and_then(Value::as_str).is_some_and(|text| hidden.contains(text.split('/').next().unwrap_or(text)))
        })
    };
    if let Some(list) = result.as_array_mut() {
        list.retain(|entry| !secret(entry));
    }
    if let Some(list) = result.get_mut("entries").and_then(Value::as_array_mut) {
        list.retain(|entry| !secret(entry));
    }
    result
}

async fn call_tool_in_space(state: &Shared, conversation: &str, name: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    if let Some(result) = crate::agents::delegation::call_waiting(state, conversation, name, args).await {
        return result;
    }
    let scope = tool_scope(state, conversation);
    if scope.is_none() {
        if let Some(result) = agents::call(state, conversation, name, args).await {
            return result;
        }
    }
    if let Some(scope) = &scope {
        let out_of_scope = || {
            AppError::new(format!(
                "Cette conversation a été lancée par le module « {} » : elle n’agit que sur ce module.",
                scope.module
            ))
        };
        if !scoped_tool(scope, name) {
            return Err(out_of_scope());
        }
        let module_arg = || opt_arg::<String>(args, "module").ok().flatten();
        match name {
            "check" | "db_schema" | "db_query" => {
                // Le module visé est celui de la conversation, quel que soit celui que l’agent indique.
                if module_arg().is_some_and(|module| module != scope.module) {
                    return Err(out_of_scope());
                }
            }
            "wait_for_event" | "cancel_wait" | "plan" | "view" => {}
            _ => return Err(out_of_scope()),
        }
    }
    // A-29 : la revue d’une automatisation corrige celle-ci tout de suite ; toute autre se crée comme ailleurs.
    if let Some(result) = automations::reviewed_correction(state, conversation, name, args) {
        return result;
    }
    // « Accord à chaque action » : la CLI passe sans les cartes du harnais ; Alfred demande pour ses commandes sensibles.
    if scope.is_none() && crate::consents::STRICT_COMMANDS.contains(&name) && crate::consents::strict(state, conversation) {
        crate::consents::ask_command(state, conversation, name, args).await?;
    }
    let args = &match &scope {
        Some(scope) if matches!(name, "check" | "db_schema" | "db_query") => {
            let mut scoped = args.clone();
            if let Some(object) = scoped.as_object_mut() {
                object.insert("module".to_string(), Value::String(scope.module.clone()));
            }
            scoped
        }
        _ => args.clone(),
    };
    let call = Call { state, space: &space, conversation, name, args };
    // Lié avant de rendre : l’exécution emprunte `space` et `args`.
    let outcome = match FAMILIES.iter().find_map(|family| family(call)) {
        Some(run) => run.await,
        None => Err(AppError::new(format!("Commande inconnue : {name}. `alfred guide` liste les intentions et leurs commandes."))),
    };
    outcome
}
