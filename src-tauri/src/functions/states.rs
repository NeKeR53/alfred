//! États partagés : la seule source de vérité des données d’un service dans Alfred. Les pages s’abonnent à un état
//! (`useAlfredState`) ; l’interface suit l’état, et un changement met à jour toutes les interfaces au même moment.
//!
//! - **Entités normalisées.** Un objet (ticket, mail, job CI) est rangé une seule fois, sous sa clé d’entité
//!   (`jira/ticket` + son identifiant), dans la portée de son compte. Le module qui détient le client déclare ses types
//!   d’entité (`entities` : nom, champ identifiant, forme, version) : c’est un contrat entre modules.
//! - **États nommés.** `jira/mes-tickets`, `jenkins/ci` + sous-clé `<job>` (`states` du manifeste). Un état de liste
//!   (`entity`) garde seulement les identifiants ; la lecture rend la liste avec ses objets. Un autre état garde sa
//!   valeur telle quelle.
//! - **Alimentation.** Une fonction de lecture déclare l’état (`state`) ou l’entité (`entity`) qu’elle alimente : sa
//!   sortie met à jour le magasin, sans rien de plus à faire pour le module ([`feed`]). Une page, une fonction ou un
//!   script du module peut aussi publier (`frame.states.publish`).
//! - **Notification.** Chaque changement réel (valeur différente) émet `states:changed` avec les clés touchées : chaque
//!   coquille relit les abonnements qui en dépendent. Le bus d’événements reçoit `module/etat.<id>` et
//!   `module/entite.<id>` pour les fonctions abonnées (`events.subscribes`).
//! - **Portée.** Espace, mode « données d’exemple », compte (instance du client) : deux comptes ne partagent rien.
//!   Un module lit les états de son module et de ses dépendances (`requires`) seulement ; seul le module déclarant
//!   publie.
//! - **Paramètres.** Un état se décline par paramètres (`params` : `jira/tickets-du-filtre` avec `{ jql }`) : chaque
//!   jeu de valeurs normalisé (clés triées) est un état à part, partagé par tous les abonnés qui le demandent.
//! - **Fournisseur.** Le module déclarant tient l’état à jour par sa politique de rafraîchissement (`refresh`),
//!   dans le cœur : voir `state_refresh.rs`.
//! - **Gardé sur le disque.** Le magasin vit en mémoire et se recopie dans `<espace>/.alfred/etats.sqlite`
//!   (`states_disk.rs`) : au lancement, chaque abonné reçoit tout de suite la dernière valeur connue, avec l’heure de
//!   son dernier changement (`updatedAt`) et de sa dernière lecture réussie (`checkedAt`). Jamais une réponse scellée
//!   (référence de secret), ni un état `persist: false`. Une valeur d’une autre version du contrat (`version` de
//!   l’état ou de l’entité), d’un module retiré ou d’un compte supprimé est oubliée. Sans lecture, un état ne change
//!   pas.

use serde_json::{json, Map, Value};

use crate::accounts::api::Subject;
use crate::functions::refresh_registry::status_of;
use crate::functions::state_age::provider_max_age;
use crate::functions::state_feeding::feed;
use crate::functions::state_store::{listed, valid_entry, Changes};
use crate::functions::state_targets::{
    entity_key, entity_version, id_text, request_sub, state_key, state_version, subject_scope, target, visible, Target,
};
use crate::functions::state_writing::{announce, upsert_all, write_state};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

pub use crate::functions::state_store::{close_space, forget_client, forget_module, open_space};
#[cfg(test)]
pub(crate) use crate::functions::state_targets::params_key;

/// Valeur courante d’un état (liste rendue avec ses objets) ou d’une entité, avec les clés dont elle dépend.
fn read(state: &AppState, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "name")?;
    let sub = opt_arg::<Value>(args, "key")?.as_ref().and_then(id_text).unwrap_or_default();
    let space = state.space()?;
    let (manifest, id) = visible(&space, &subject, &name)?;
    let owner = manifest.id.clone();
    match target(&manifest, &id) {
        Some(Target::State(declared)) => {
            let scope = subject_scope(state, &space, &subject, &manifest, declared.client.as_deref(), args)?;
            let key = state_key(&scope, &owner, &id, &request_sub(declared, args));
            let refresh = status_of(&key);
            let Some((stored, at, checked)) = valid_entry(&key, &state_version(&manifest, declared)) else {
                return Ok(json!({ "value": null, "empty": true, "deps": [key], "refresh": refresh, "instance": scope.instance }));
            };
            let mut deps = vec![key];
            let value = match (&declared.entity, &stored) {
                (Some(entity_id), Value::Array(ids)) => {
                    let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id);
                    let entity_scope = entity
                        .map(|entity| subject_scope(state, &space, &subject, &manifest, entity.client.as_deref(), args))
                        .transpose()?
                        .unwrap_or_else(|| scope.clone());
                    let keys: Vec<String> =
                        ids.iter().filter_map(id_text).map(|id| entity_key(&entity_scope, &owner, entity_id, &id)).collect();
                    let objects = listed(&keys, &entity.map(entity_version).unwrap_or_default());
                    deps.extend(keys);
                    Value::Array(objects)
                }
                _ => stored,
            };
            Ok(json!({ "value": value, "empty": false, "updatedAt": at, "checkedAt": checked, "deps": deps, "refresh": refresh, "instance": scope.instance }))
        }
        Some(Target::Entity(entity)) => {
            if sub.is_empty() {
                return Err(AppError::new(format!("« {owner}/{id} » est une entité : donne son identifiant dans `key`.")));
            }
            let scope = subject_scope(state, &space, &subject, &manifest, entity.client.as_deref(), args)?;
            let key = entity_key(&scope, &owner, &id, &sub);
            let refresh = status_of(&key);
            let found = valid_entry(&key, &entity_version(entity));
            Ok(json!({
                "value": found.as_ref().map(|(value, _, _)| value.clone()),
                "empty": found.is_none(),
                "updatedAt": found.as_ref().map(|(_, at, _)| *at),
                "checkedAt": found.as_ref().and_then(|(_, _, checked)| *checked),
                "deps": [key],
                "refresh": refresh,
                "instance": scope.instance,
            }))
        }
        None => Err(AppError::new("État inconnu.")),
    }
}

/// Publication par le module déclarant (page, fonction, script) : une valeur d’état, ou un ou des objets.
fn publish(state: &std::sync::Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "name")?;
    let value = args.get("value").cloned().unwrap_or(Value::Null);
    let space = state.space()?;
    let (manifest, id) = visible(&space, &subject, &name)?;
    if manifest.id != subject.module {
        return Err(AppError::new(format!(
            "Seul le module « {} » publie ses états : les autres s’y abonnent.",
            manifest.id
        )));
    }
    let mut changes = Changes::default();
    match target(&manifest, &id) {
        Some(Target::State(declared)) => {
            let scope = subject_scope(state, &space, &subject, &manifest, declared.client.as_deref(), args)?;
            write_state(&mut changes, &manifest, &scope, declared, &request_sub(declared, args), &value)?;
        }
        Some(Target::Entity(entity)) => {
            let scope = subject_scope(state, &space, &subject, &manifest, entity.client.as_deref(), args)?;
            upsert_all(&mut changes, &scope, &manifest.id, entity, &value);
        }
        None => {}
    }
    let changed = changes.keys.len();
    announce(state, &space, changes);
    Ok(json!({ "changed": changed }))
}

/// États et entités de l’espace, pour l’agent (`space_overview`) : de quoi s’abonner sans lire les manifestes. Pour
/// chaque état : son fournisseur, sa description, ses paramètres décrits avec un exemple, sa politique, et l’appel à
/// écrire dans une page.
pub fn agent_overview(space: &Space) -> Value {
    let mut states = Vec::new();
    let mut entities = Vec::new();
    for module in space.module_ids() {
        let Ok(manifest) = space.module(&module) else { continue };
        for declared in &manifest.states {
            let name = format!("{module}/{}", declared.id);
            // L’appel montre les paramètres qui ont un exemple ; un paramètre facultatif sans exemple n’y figure pas.
            // Aucun exemple : chaque paramètre apparaît avec « … », à remplir d’après sa description.
            let exemplified: Map<String, Value> = declared
                .params
                .iter()
                .filter_map(|param| match param {
                    crate::space::api::StateParam::Described(described) => {
                        described.example.clone().map(|value| (param.id().to_string(), value))
                    }
                    crate::space::api::StateParam::Name(_) => None,
                })
                .collect();
            let example: Map<String, Value> = if exemplified.is_empty() {
                declared.params.iter().map(|param| (param.id().to_string(), json!("…"))).collect()
            } else {
                exemplified
            };
            let call = if example.is_empty() {
                format!("useAlfredState(\"{name}\")")
            } else {
                format!("useAlfredState(\"{name}\", {{ params: {} }})", Value::Object(example))
            };
            states.push(json!({
                "state": name,
                "provider": module,
                "description": declared.description,
                "params": declared.params.iter().map(|param| json!({ "id": param.id(), "description": param.description() })).collect::<Vec<_>>(),
                "entity": declared.entity.as_ref().map(|entity| format!("{module}/{entity}")),
                "refresh": declared.refresh,
                "maxAge": provider_max_age(declared).as_secs(),
                "subscribe": call,
            }));
        }
        for entity in &manifest.entities {
            entities.push(json!({
                "entity": format!("{module}/{}", entity.id),
                "description": entity.description,
                "key": entity.key_field(),
                "version": entity.version,
                "subscribe": format!("useAlfredState(\"{module}/{}\", {{ key }})", entity.id),
            }));
        }
    }
    json!({ "states": states, "entities": entities })
}

#[cfg(all(test, unix))]
pub(crate) fn publish_for_tests(state: &std::sync::Arc<AppState>, args: &Value) -> Value {
    publish(state, args).unwrap()
}

#[cfg(all(test, unix))]
pub(crate) fn read_for_tests(state: &AppState, args: &Value) -> Value {
    read(state, args).unwrap()
}

pub async fn handle(state: &std::sync::Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if let Some(result) = crate::functions::state_refresh::handle(state, command, args) {
        return Some(result);
    }
    match command {
        // États déclarés par les modules, pour choisir celui qui déclenche une automatisation.
        "states.catalog" => Some((|| {
            let space = state.space()?;
            let mut found = Vec::new();
            for module in space.module_ids() {
                let Ok(manifest) = space.module(&module) else { continue };
                for declared in &manifest.states {
                    found.push(json!({
                        "name": format!("{module}/{}", declared.id),
                        "module": manifest.name,
                        "description": declared.description,
                        "params": declared.params,
                        "refresh": declared.refresh,
                        "maxAge": provider_max_age(declared).as_secs(),
                    }));
                }
            }
            Ok(json!({ "states": found }))
        })()),
        "frame.states.get" => Some(read(state, args)),
        "frame.states.publish" => Some(publish(state, args)),
        // La coquille a exécuté une fonction TypeScript : sa sortie alimente l’état qu’elle déclare.
        "states.feed" => Some((|| {
            let function: String = arg(args, "function")?;
            let space = state.space()?;
            let input = args.get("input").cloned().unwrap_or_else(|| json!({}));
            let examples = args.get("examples").and_then(Value::as_bool).unwrap_or(false);
            let output = args.get("output").cloned().unwrap_or(Value::Null);
            feed(state, &space, &function, &input, args.get("accounts").and_then(Value::as_object), examples, &output)?;
            Ok(Value::Null)
        })()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::state_store::{current_value, drop_memory_for_tests, store, CHANGED};
    use crate::functions::state_targets::Scope;
    use crate::space::api::ModuleManifest;
    use crate::space::{EntityDecl, FunctionDecl, StateDecl};

    fn jira(space: &Space) {
        let mut manifest = ModuleManifest { id: "jira".into(), name: "Jira".into(), ..Default::default() };
        manifest.entities.push(EntityDecl { id: "ticket".into(), key: Some("cle".into()), version: 1, ..Default::default() });
        manifest.states.push(StateDecl { id: "mes-tickets".into(), entity: Some("ticket".into()), ..Default::default() });
        manifest.states.push(StateDecl { id: "suivis".into(), entity: Some("ticket".into()), items: Some("issues".into()), ..Default::default() });
        manifest.states.push(StateDecl { id: "ci".into(), params: vec!["job".into()], ..Default::default() });
        for (id, state, entity, param) in [
            ("mes-tickets", Some("mes-tickets"), None, None),
            ("suivis", Some("suivis"), None, None),
            ("ticket", None, Some("ticket"), Some("cle")),
            ("ci", Some("ci"), None, None),
        ] {
            manifest.functions.push(FunctionDecl {
                id: id.into(),
                effect: Some(crate::space::Effect::Read),
                state: state.map(str::to_string),
                entity: entity.map(str::to_string),
                param: param.map(str::to_string),
                ..Default::default()
            });
        }
        space.write_module(&manifest).unwrap();
        space.write_module(&ModuleManifest { id: "sprint".into(), name: "Sprint".into(), requires: vec![crate::space::Requirement { module: "jira".into(), ..Default::default() }], ..Default::default() }).unwrap();
        space.write_module(&ModuleManifest { id: "suivi".into(), name: "Suivi".into(), requires: vec![crate::space::Requirement { module: "jira".into(), ..Default::default() }], ..Default::default() }).unwrap();
        space.write_module(&ModuleManifest { id: "autre".into(), name: "Autre".into(), ..Default::default() }).unwrap();
    }

    fn page(module: &str) -> Subject {
        Subject { kind: "page".into(), module: module.into(), reference: format!("{module}/accueil"), ..Default::default() }
    }

    fn get(state: &AppState, subject: &Subject, name: &str, key: Option<&str>) -> AppResult<Value> {
        read(state, &json!({ "subject": subject, "name": name, "key": key }))
    }

    #[test]
    fn a_consumer_finds_each_state_its_described_params_and_the_call_to_write() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let mut manifest = ModuleManifest { id: "jira".into(), name: "Jira".into(), ..Default::default() };
        manifest.entities.push(EntityDecl { id: "ticket".into(), key: Some("cle".into()), version: 1, ..Default::default() });
        manifest.states.push(StateDecl {
            id: "tickets-du-filtre".into(),
            description: "Les tickets d’un filtre JQL.".into(),
            entity: Some("ticket".into()),
            params: vec![
                crate::space::StateParam::Described(crate::space::ParamDecl {
                    id: "jql".into(),
                    description: "Filtre JQL des tickets".into(),
                    example: Some(json!("assignee = currentUser()")),
                }),
                // Facultatif, sans exemple : décrit, mais absent de l’appel proposé.
                crate::space::StateParam::Described(crate::space::ParamDecl {
                    id: "page".into(),
                    description: "Page de résultats".into(),
                    example: None,
                }),
            ],
            ..Default::default()
        });
        manifest.states.push(StateDecl { id: "ci".into(), params: vec!["job".into()], ..Default::default() });
        space.write_module(&manifest).unwrap();

        let view = agent_overview(&space);
        let filter = &view["states"][0];
        assert_eq!(filter["state"], json!("jira/tickets-du-filtre"));
        assert_eq!(filter["provider"], json!("jira"));
        assert_eq!(
            filter["params"],
            json!([{ "id": "jql", "description": "Filtre JQL des tickets" }, { "id": "page", "description": "Page de résultats" }])
        );
        assert_eq!(filter["entity"], json!("jira/ticket"));
        assert_eq!(
            filter["subscribe"],
            json!(r#"useAlfredState("jira/tickets-du-filtre", { params: {"jql":"assignee = currentUser()"} })"#)
        );
        assert_eq!(view["entities"][0]["subscribe"], json!(r#"useAlfredState("jira/ticket", { key })"#));

        // Un paramètre sans description est refusé par `check`.
        let problems = crate::functions::function_results::state_problems(&space, "jira");
        assert!(problems.iter().any(|problem| problem["problem"].as_str().unwrap().contains("Décris le paramètre « job »")), "{problems:?}");
        assert!(!problems.iter().any(|problem| problem["problem"].as_str().unwrap().contains("« jql »")));
    }

    #[tokio::test]
    async fn one_ticket_lives_once_and_every_list_shows_its_latest_version() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space.clone()));
        jira(&space);
        let mut events = state.events.subscribe();

        // Vide tant que personne n’a lu.
        let empty = get(&state, &page("sprint"), "jira/mes-tickets", None).unwrap();
        assert_eq!(empty["empty"], json!(true));

        // Deux listes de deux formes, montrées par deux modules (sprint, suivi), partagent le ticket ALF-1.
        let tickets = json!([{ "cle": "ALF-1", "titre": "Export", "etat": "ouvert" }, { "cle": "ALF-2", "titre": "Menu" }]);
        feed(&state, &space, "jira/mes-tickets", &json!({}), None, false, &tickets).unwrap();
        feed(&state, &space, "jira/suivis", &json!({}), None, false, &json!({ "issues": [{ "cle": "ALF-1" }] })).unwrap();
        let changed = events.recv().await.unwrap();
        assert_eq!(changed.name, CHANGED);
        let mine = get(&state, &page("sprint"), "jira/mes-tickets", None).unwrap();
        assert_eq!(mine["value"][0]["titre"], json!("Export"));
        let followed = get(&state, &page("suivi"), "jira/suivis", None).unwrap();
        assert_eq!(followed["value"], json!([{ "cle": "ALF-1", "titre": "Export", "etat": "ouvert" }]), "fusion : la liste courte n’efface rien");

        // Relire ce seul ticket met à jour les deux listes ; la clé de l’entité est dans leurs dépendances.
        while events.try_recv().is_ok() {}
        feed(&state, &space, "jira/ticket", &json!({ "cle": "ALF-1" }), None, false, &json!({ "cle": "ALF-1", "etat": "fermé" })).unwrap();
        let changed = events.recv().await.unwrap();
        let keys: Vec<String> = serde_json::from_value(changed.payload["keys"].clone()).unwrap();
        assert_eq!(keys.len(), 1, "seul l’objet change");
        for list in [&mine, &followed] {
            assert!(list["deps"].as_array().unwrap().contains(&json!(keys[0])));
        }
        assert_eq!(get(&state, &page("sprint"), "jira/mes-tickets", None).unwrap()["value"][0]["etat"], json!("fermé"));
        assert_eq!(get(&state, &page("suivi"), "jira/suivis", None).unwrap()["value"][0]["etat"], json!("fermé"));
        assert_eq!(get(&state, &page("sprint"), "jira/ticket", Some("ALF-1")).unwrap()["value"]["titre"], json!("Export"));

        // La même valeur ne notifie personne.
        feed(&state, &space, "jira/ticket", &json!({}), None, false, &json!({ "cle": "ALF-1", "etat": "fermé" })).unwrap();
        assert!(events.try_recv().is_err());

        // Sous-clé, mode exemple, isolement entre modules, publication réservée au module déclarant.
        feed(&state, &space, "jira/ci", &json!({ "job": "alfred" }), None, false, &json!({ "etat": "vert" })).unwrap();
        assert_eq!(get(&state, &page("jira"), "ci", Some("alfred")).unwrap()["value"], json!({ "etat": "vert" }));
        assert_eq!(get(&state, &page("jira"), "ci", Some("autre")).unwrap()["empty"], json!(true));
        let sample = Subject { examples: true, ..page("sprint") };
        assert_eq!(get(&state, &sample, "jira/mes-tickets", None).unwrap()["empty"], json!(true));
        assert!(get(&state, &page("autre"), "jira/mes-tickets", None).unwrap_err().message.contains("requires"));
        let refused = publish(&state, &json!({ "subject": page("sprint"), "name": "jira/ci", "key": "alfred", "value": 1 }));
        assert!(refused.unwrap_err().message.contains("Seul le module"));
        publish(&state, &json!({ "subject": page("jira"), "name": "ci", "key": "alfred", "value": { "etat": "rouge" } })).unwrap();
        assert_eq!(get(&state, &page("sprint"), "jira/ci", Some("alfred")).unwrap()["value"]["etat"], json!("rouge"));
    }

    /// Un compte supprimé oublie ses valeurs (mémoire et disque) ; un autre compte du même client garde les siennes.
    #[tokio::test]
    async fn a_deleted_account_forgets_its_values() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        jira(&space);
        state.set_space(Some(space.clone()));
        let manifest = space.module("jira").unwrap();
        let declared = manifest.states.iter().find(|state| state.id == "mes-tickets").unwrap().clone();
        let root = space.root.to_string_lossy().to_string();
        let scope = |instance: &str| Scope { space: root.clone(), examples: false, instance: instance.into(), client: "jira-cloud".into() };
        let mut changes = Changes::default();
        write_state(&mut changes, &manifest, &scope("acme"), &declared, "", &json!([{ "cle": "A-1" }])).unwrap();
        write_state(&mut changes, &manifest, &scope("perso"), &declared, "", &json!([{ "cle": "P-1" }])).unwrap();
        announce(&state, &space, changes);
        let key = |instance: &str| state_key(&scope(instance), "jira", "mes-tickets", "");
        assert!(store().entries.contains_key(&key("acme")));

        forget_client(&state, &space, "jira-cloud", Some("acme"));
        assert!(!store().entries.contains_key(&key("acme")), "le compte supprimé est oublié");
        assert!(store().entries.contains_key(&key("perso")), "l’autre compte garde ses valeurs");
        state.set_space(None);
        drop_memory_for_tests(&root);
        state.set_space(Some(space.clone()));
        assert!(!store().entries.contains_key(&key("acme")), "oublié sur le disque aussi");
        assert_eq!(current_value(&manifest, &scope("perso"), &declared, ""), json!([{ "cle": "P-1" }]));
        forget_client(&state, &space, "jira-cloud", None);
        assert!(!store().entries.contains_key(&key("perso")), "client supprimé : tous ses comptes");
    }
}
