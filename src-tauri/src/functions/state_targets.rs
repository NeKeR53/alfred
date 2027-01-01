//! Ce que désigne un abonné : la portée (espace, mode exemple, compte), les clés du magasin, et l’état ou l’entité
//! qu’il demande.

use serde_json::{json, Value};

use crate::accounts::api::Subject;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::space::api::{EntityDecl, ModuleManifest, StateDecl};

/// Portée d’une donnée : espace, mode exemple, compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub space: String,
    pub examples: bool,
    pub instance: String,
    /// Client du compte (vide sans compte) : n’entre pas dans les clés.
    pub client: String,
}

pub(crate) fn state_key(scope: &Scope, owner: &str, id: &str, sub: &str) -> String {
    format!("etat\u{1f}{}\u{1f}{}\u{1f}{owner}/{id}\u{1f}{}\u{1f}{sub}", scope.space, scope.examples, scope.instance)
}

pub(super) fn entity_key(scope: &Scope, owner: &str, entity: &str, id: &str) -> String {
    format!("entite\u{1f}{}\u{1f}{}\u{1f}{owner}/{entity}\u{1f}{}\u{1f}{id}", scope.space, scope.examples, scope.instance)
}

/// Paramètres normalisés d’un état : les seuls paramètres déclarés, non nuls, en JSON aux clés triées (`""` pour un
/// état sans paramètres). Deux abonnés avec les mêmes valeurs ont la même sous-clé, quel que soit l’ordre.
pub(crate) fn params_key(declared: &StateDecl, source: &Value) -> String {
    crate::functions::api::params_key(&declared.param_names(), source)
}

/// Paramètres d’une sous-clé, pour les rendre aux abonnés et à la fonction de rafraîchissement.
pub(crate) fn params_of(sub: &str) -> Value {
    serde_json::from_str::<Value>(sub).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// Sous-clé demandée par un abonné : `params`, ou `key` pour un état à un seul paramètre.
pub(super) fn request_sub(declared: &StateDecl, args: &Value) -> String {
    match args.get("params").filter(|params| params.is_object()) {
        Some(params) => params_key(declared, params),
        None => match (args.get("key").and_then(id_text), declared.param_names().as_slice()) {
            (Some(key), [only]) => params_key(declared, &json!({ *only: key })),
            _ => params_key(declared, &json!({})),
        },
    }
}

/// Texte d’un identifiant ou d’une sous-clé : une chaîne, ou un nombre.
pub(super) fn id_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Besoin dont le compte entre dans la portée : celui déclaré, sinon le seul besoin du module.
pub(super) fn need_of(manifest: &ModuleManifest, declared: Option<&str>) -> Option<String> {
    match declared {
        Some(need) => Some(need.to_string()),
        None if manifest.clients.len() == 1 => Some(manifest.clients[0].id.clone()),
        None => None,
    }
}

/// Client et instance réelle du compte : celle demandée, sinon celle par défaut du client relié au besoin.
pub(super) fn resolve_instance(state: &AppState, space: &Space, owner: &str, need: Option<&str>, wanted: Option<String>) -> (String, String) {
    let Some(need) = need else { return (String::new(), String::new()) };
    state
        .port::<dyn crate::accounts::api::Services>()
        .account_of(space, owner, need, wanted.as_deref())
        .unwrap_or_else(|| (String::new(), wanted.unwrap_or_default()))
}

/// Version du contrat d’un état : la sienne, et celle de son entité pour une liste.
pub(crate) fn state_version(manifest: &ModuleManifest, declared: &StateDecl) -> String {
    let entity = declared
        .entity
        .as_ref()
        .and_then(|id| manifest.entities.iter().find(|entity| &entity.id == id))
        .map(|entity| format!("/e{}", entity.version))
        .unwrap_or_default();
    format!("s{}{entity}", declared.version)
}

pub(crate) fn entity_version(entity: &EntityDecl) -> String {
    format!("e{}", entity.version)
}

/// Ce que désigne un nom : un état ou un type d’entité du module.
pub(crate) enum Target<'a> {
    State(&'a StateDecl),
    Entity(&'a EntityDecl),
}

pub(crate) fn target<'a>(manifest: &'a ModuleManifest, id: &str) -> Option<Target<'a>> {
    if let Some(state) = manifest.states.iter().find(|state| state.id == id) {
        return Some(Target::State(state));
    }
    manifest.entities.iter().find(|entity| entity.id == id).map(Target::Entity)
}

/// Nom d’un état ou d’une entité, vu du module qui le demande : « module/id », ou « id » dans son module. Le
/// module ne voit que les siens et ceux de ses dépendances (`requires`).
pub(crate) fn visible(space: &Space, subject: &Subject, name: &str) -> AppResult<(ModuleManifest, String)> {
    let (owner, id) = match name.split_once('/') {
        Some((owner, id)) => (owner.to_string(), id.to_string()),
        None => (subject.module.clone(), name.to_string()),
    };
    if owner != subject.module && !space.module(&subject.module).is_ok_and(|manifest| manifest.requires_module(&owner)) {
        return Err(AppError::new(format!(
            "« {owner}/{id} » est un état du module « {owner} » : déclare `requires: [{{ \"module\": \"{owner}\" }}]` pour t’y abonner."
        )));
    }
    let manifest = space.module(&owner)?;
    if target(&manifest, &id).is_none() {
        return Err(AppError::new(format!(
            "Le module « {owner} » ne déclare ni état ni entité « {id} » (`states`, `entities` de son module.json)."
        )));
    }
    Ok((manifest, id))
}

/// Compte visé par un demandeur : celui qu’il nomme, sinon celui choisi pour le besoin (par la page, ou pour
/// `dépendance/besoin`), sinon celui de sa page, sinon celui par défaut.
pub(crate) fn subject_scope(state: &AppState, space: &Space, subject: &Subject, manifest: &ModuleManifest, client: Option<&str>, args: &Value) -> AppResult<Scope> {
    let need = need_of(manifest, client);
    let wanted = opt_arg::<String>(args, "instance")?.or_else(|| {
        let need = need.as_deref()?;
        let named = if manifest.id == subject.module { need.to_string() } else { format!("{}/{need}", manifest.id) };
        subject.accounts.get(&named).cloned().or_else(|| subject.instance.clone())
    });
    let (client, instance) = resolve_instance(state, space, &manifest.id, need.as_deref(), wanted);
    Ok(Scope {
        space: space.root.to_string_lossy().to_string(),
        examples: subject.examples || state.port::<dyn crate::functions::api::Examples>().examples_on(state, &manifest.id),
        instance,
        client,
    })
}

/// Un état visé par un abonné : son module, sa déclaration, sa portée, sa sous-clé et sa clé dans le magasin.
#[derive(Debug, Clone)]
pub(crate) struct StateTarget {
    pub manifest: ModuleManifest,
    /// L’état ; pour une entité suivie seule, un état sans politique au nom de l’entité.
    pub declared: StateDecl,
    pub scope: Scope,
    /// Paramètres normalisés ; pour une entité, son identifiant.
    pub sub: String,
    pub key: String,
    /// Entité suivie seule (`useAlfredState("jira/ticket", { key })`) : lue par la fonction qui la déclare avec
    /// `param`, au premier abonnement et sur « Actualiser ».
    pub entity: Option<EntityDecl>,
}

impl StateTarget {
    pub fn name(&self) -> String {
        format!("{}/{}", self.manifest.id, self.declared.id)
    }
}

/// L’état que demande un abonné (`name`, `params` ou `key`, `instance`), avec son accord vérifié (module ou
/// dépendance). Une entité n’est pas un état à rafraîchir : refus.
pub(crate) fn state_target(state: &AppState, space: &Space, subject: &Subject, args: &Value) -> AppResult<StateTarget> {
    let name: String = arg(args, "name")?;
    let (manifest, id) = visible(space, subject, &name)?;
    match target(&manifest, &id) {
        Some(Target::State(declared)) => {
            let declared = declared.clone();
            let scope = subject_scope(state, space, subject, &manifest, declared.client.as_deref(), args)?;
            let sub = request_sub(&declared, args);
            let key = state_key(&scope, &manifest.id, &declared.id, &sub);
            Ok(StateTarget { manifest, declared, scope, sub, key, entity: None })
        }
        Some(Target::Entity(entity)) => {
            let entity = entity.clone();
            let Some(sub) = args.get("key").and_then(id_text) else {
                return Err(AppError::new(format!("« {name} » est une entité : donne son identifiant dans `key`.")));
            };
            let scope = subject_scope(state, space, subject, &manifest, entity.client.as_deref(), args)?;
            let key = entity_key(&scope, &manifest.id, &entity.id, &sub);
            let declared = StateDecl { id: entity.id.clone(), description: entity.description.clone(), ..Default::default() };
            Ok(StateTarget { manifest, declared, scope, sub, key, entity: Some(entity) })
        }
        None => Err(AppError::new("État inconnu.")),
    }
}
