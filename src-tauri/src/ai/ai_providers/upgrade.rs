//! Reprise des places de l’IA, une seule fois, au premier démarrage qui la connaît.
//!
//! Avant, une fonctionnalité suivait le réglage par défaut. Désormais chacune a sa place écrite, et ce qui arrive
//! ensuite (service, module) ne prend rien tout seul. La reprise écrit la place **réelle** du moment, dans les mêmes
//! clés : ici reste ici, en ligne garde l’adresse, le modèle, la voix et la clé. Une fonctionnalité que personne n’a
//! réglée reste sans choix, sur cet ordinateur (`here`) : écrire « local » changerait les modules, qui ont alors leur
//! propre suite (modèle installé, puis service du module).
//!
//! Ordre d’écriture, pour survivre à une coupure : les clés au trousseau d’abord (les refaire ne change rien), puis tous
//! les réglages en une transaction. Coupée avant, la reprise recommence au prochain démarrage avec les réglages d’avant.
//! Une version plus ancienne relit les mêmes clés : `here` y vaut « jamais réglé ».

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{json, Value};

use super::cache::clear_cache;
use super::choices::{default_remote, host_key, host_secret, key_of, read_stored, usable, user_remote, Scope, Stored, StoredRemote};
use super::modules::{online_entry, publisher, read_online, recommended_remote, Online, ONLINE_SETTING};
use super::service::{managed, service, SERVICE_SECRET};
use crate::accounts::api::Secrets;
use crate::ai::adapters::module_manifests;
use crate::ai::api::Capability;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::space::api::plugs::{held, ModuleAdditions};

/// Trace de la reprise : `{ "version": 1, "at": …, "before": { clé: ancienne valeur } }`.
const DONE_SETTING: &str = "ai.upgrade";
const RECENT_SPACES: &str = "spaces.recent";
const LAST_SPACE: &str = "space.last";
/// Attente d’un espace (disque réseau) : au-delà, ses modules sont repris à sa prochaine ouverture.
const SPACE_LIMIT: Duration = Duration::from_secs(5);
/// L’utilisateur change un réglage pendant la reprise : elle se refait sur ses nouvelles valeurs.
const ATTEMPTS: usize = 5;

/// Ce que la reprise écrit : réglages (clé, valeur) et entrées du trousseau.
#[derive(Default)]
struct Plan {
    settings: Vec<(String, Stored)>,
    secrets: Vec<(String, Value)>,
}

/// Reprend les réglages. `false` : déjà fait. À appeler hors d’un fil asynchrone (trousseau, disque).
pub(super) fn run(state: &AppState) -> AppResult<bool> {
    for _ in 0..ATTEMPTS {
        let Some(before) = snapshot(&*state.app_db()?)? else { return Ok(false) };
        let plan = plan(state)?;
        let online = known_modules(state, &before);
        let secrets = state.port::<dyn Secrets>();
        for (entry, value) in &plan.secrets {
            secrets.write(entry, value)?;
        }
        if commit(state, &before, &plan, &online)? {
            clear_cache(state);
            state.emit("ai:providers", Value::Null);
            return Ok(true);
        }
    }
    Err(AppError::new("Les réglages de l’IA changent pendant leur reprise."))
}

/// Les réglages dont la reprise dépend, tels qu’ils sont rangés. `None` : la reprise est déjà faite.
fn snapshot(db: &crate::kernel::Base) -> AppResult<Option<BTreeMap<String, Value>>> {
    if crate::kernel::app_db::get_setting(db, DONE_SETTING)?.is_some() {
        return Ok(None);
    }
    let scopes = std::iter::once(Scope::Default).chain(Capability::ALL.into_iter().map(Scope::Global));
    let keys = scopes.map(|scope| scope.setting()).chain([RECENT_SPACES.to_string(), LAST_SPACE.to_string()]);
    let mut values = BTreeMap::new();
    for key in keys {
        let value = crate::kernel::app_db::get_setting(db, &key)?.unwrap_or(Value::Null);
        values.insert(key, value);
    }
    Ok(Some(values))
}

/// La place réelle de chaque fonctionnalité, écrite comme un choix.
fn plan(state: &AppState) -> AppResult<Plan> {
    // `managed` prend un trousseau fermé pour un service sans clé : la reprise le lit d’abord, et s’arrête là.
    if service(state).is_some_and(|config| config.needs_key()) {
        state.port::<dyn Secrets>().read(SERVICE_SECRET)?;
    }
    let mut plan = Plan::default();
    let default = read_stored(state, &Scope::Default)?;
    for capability in Capability::ALL {
        let scope = Scope::Global(capability);
        let stored = read_stored(state, &scope)?;
        let next = match stored.mode() {
            // Une API incomplète : le travail se fait déjà ici. L’adresse reste, pour la compléter. Sous un défaut « ici »
            // imposé, elle ne bouge pas : le suivre imposerait « ici » aux modules, qui perdraient leur service.
            "remote" if default.mode() != "local" && user_remote(state, &scope, &stored)?.and_then(usable).is_none() => Some(Stored { mode: "auto".into(), ..stored.clone() }),
            "auto" => follow(state, &default, capability, &stored, &mut plan.secrets)?,
            _ => None,
        };
        if let Some(next) = next {
            plan.settings.push((scope.setting(), next));
        }
    }
    if !matches!(default.mode(), "local" | "here") {
        plan.settings.push((Scope::Default.setting(), Stored { mode: "here".into(), ..default }));
    }
    Ok(plan)
}

/// La fonctionnalité suivait le réglage par défaut : ce qu’il lui donne devient son choix. `None` : elle n’avait rien
/// d’utilisable, elle reste sans choix.
fn follow(state: &AppState, default: &Stored, capability: Capability, stored: &Stored, secrets: &mut Vec<(String, Value)>) -> AppResult<Option<Stored>> {
    let keep = |mode: &str| Stored { mode: mode.into(), ..stored.clone() };
    match default.mode() {
        "local" => Ok(Some(keep("local"))),
        "here" => Ok(None),
        "remote" => {
            let Some(remote) = default_remote(state, default, &stored.default_model)? else { return Ok(None) };
            let shared_key = carry_key(state, &Scope::Global(capability), stored, &remote.base_url, secrets)?;
            let next = StoredRemote { base_url: remote.base_url, model: remote.model, format: "openai".into(), voice: remote.voice, shared_key };
            Ok(Some(Stored { remote: Some(next), ..keep("remote") }))
        }
        _ => Ok(managed(state, capability)?.is_some().then(|| keep("managed"))),
    }
}

/// Garde à la fonctionnalité la clé du réglage par défaut. `true` : la clé commune de l’hôte est la même, elle sert ;
/// `false` : l’hôte en a une autre, la fonctionnalité garde la sienne.
fn carry_key(state: &AppState, scope: &Scope, stored: &Stored, base_url: &str, secrets: &mut Vec<(String, Value)>) -> AppResult<bool> {
    let Some(key) = key_of(state, &Scope::Default)? else { return Ok(true) };
    match host_key(state, base_url)? {
        Some(host) if host != key => {}
        Some(_) => return Ok(true),
        None => {
            secrets.push((host_secret(base_url), json!({ "key": key })));
            return Ok(true);
        }
    }
    // Une clé d’avant, gardée pour revenir à une autre adresse, reste rangée pour l’hôte de cette adresse.
    if let (Some(old), Some(remote)) = (key_of(state, scope)?, stored.remote.as_ref().filter(|remote| !remote.base_url.is_empty())) {
        let entry = host_secret(&remote.base_url);
        if old != key && host_key(state, &remote.base_url)?.is_none() && !secrets.iter().any(|(known, _)| *known == entry) {
            secrets.push((entry, json!({ "key": old })));
        }
    }
    secrets.push((scope.secret(), json!({ "key": key })));
    Ok(false)
}

/// Écrit tout en une transaction, si rien n’a bougé depuis `before`.
fn commit(state: &AppState, before: &BTreeMap<String, Value>, plan: &Plan, online: &Online) -> AppResult<bool> {
    let db = state.app_db()?;
    let transaction = db.unchecked_transaction()?;
    if snapshot(&transaction)?.as_ref() != Some(before) {
        return Ok(false);
    }
    for (key, stored) in &plan.settings {
        crate::kernel::app_db::set_setting(&transaction, key, &serde_json::to_value(stored)?)?;
    }
    crate::kernel::app_db::set_setting(&transaction, ONLINE_SETTING, &serde_json::to_value(online)?)?;
    let changed: BTreeMap<&String, &Value> = plan.settings.iter().filter_map(|(key, _)| before.get_key_value(key)).collect();
    crate::kernel::app_db::set_setting(&transaction, DONE_SETTING, &json!({ "version": 1, "at": crate::kernel::app_db::now(), "before": changed }))?;
    transaction.commit()?;
    Ok(true)
}

/// Les services en ligne proposés par les modules déjà installés, dans les espaces connus : ils servent comme avant.
fn known_modules(state: &AppState, before: &BTreeMap<String, Value>) -> Online {
    let recent = before.get(RECENT_SPACES).and_then(Value::as_array).into_iter().flatten().filter_map(|space| space["path"].as_str());
    let mut spaces: BTreeSet<String> = recent.chain(before.get(LAST_SPACE).and_then(Value::as_str)).map(str::to_string).collect();
    spaces.extend(state.try_space().map(|space| space.root.to_string_lossy().into_owned()));

    let skills = held::<dyn ModuleAdditions>();
    // Chaque espace dans son fil : un disque réseau muet ne retient pas les autres.
    let (sender, receiver) = std::sync::mpsc::channel();
    for space in &spaces {
        let (sender, space, skills) = (sender.clone(), space.clone(), skills.clone());
        std::thread::spawn(move || {
            let entries = online_entries(skills.as_ref(), std::path::Path::new(&space));
            let _ = sender.send((space, entries));
        });
    }
    drop(sender);
    let mut online = Online { unread_spaces: spaces, ..Default::default() };
    let deadline = std::time::Instant::now() + SPACE_LIMIT;
    while let Ok((space, entries)) = receiver.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        if let Some(entries) = entries {
            online.unread_spaces.remove(&space);
            online.agreed.extend(entries);
        }
    }
    online
}

/// Les services en ligne proposés par les modules d’un espace, sans rien y écrire. `None` : dossier injoignable.
fn online_entries(skills: &dyn ModuleAdditions, root: &std::path::Path) -> Option<BTreeSet<String>> {
    let manifests = module_manifests::read(&root.join(crate::kernel::space::MODULES_DIR), crate::kernel::space::MODULE_FILE)?;
    let mut entries = BTreeSet::new();
    for (id, text) in manifests {
        let Ok(mut manifest) = serde_json::from_str::<crate::space::api::ModuleManifest>(&text) else { continue };
        manifest.id = id;
        skills.merge(root, &mut manifest);
        for need in &manifest.ai {
            let Ok(capability) = Capability::parse(&need.capability) else { continue };
            let offered = [recommended_remote(need), publisher(need)];
            entries.extend(offered.into_iter().flatten().map(|remote| online_entry(&manifest.id, capability, &remote)));
        }
    }
    Some(entries)
}

/// Un espace injoignable pendant la reprise s’ouvre : ses modules y étaient déjà, leurs services servent comme avant.
pub fn adopt_space(state: &AppState, root: &std::path::Path) -> AppResult<()> {
    let path = root.to_string_lossy().into_owned();
    if !read_online(&*state.app_db()?)?.is_some_and(|online| online.unread_spaces.contains(&path)) {
        return Ok(());
    }
    let Some(entries) = online_entries(held::<dyn ModuleAdditions>().as_ref(), root) else { return Ok(()) };
    let db = state.app_db()?;
    let Some(mut online) = read_online(&db)? else { return Ok(()) };
    online.unread_spaces.remove(&path);
    online.agreed.extend(entries);
    crate::kernel::app_db::set_setting(&db, ONLINE_SETTING, &serde_json::to_value(online)?)
}

#[cfg(test)]
mod tests;
