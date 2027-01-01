use super::super::tests::KEYS;
use super::super::choices::{decide_global, resolve_global, Scope};
use super::super::service::{use_service, ServiceConfig};
use super::super::{module_steps, resolve, resolve_for_module, resolve_for_module_blocking};
use super::*;
use crate::ai::api::Provider;
use crate::accounts::clients::testing::{invoke, test_state, unique};

type Guard = tokio::sync::MutexGuard<'static, ()>;

/// Un trousseau sans clé de fonctionnalité, réservé à l’essai.
fn clean(guard: Guard) -> Guard {
    forget_keys();
    guard
}

fn forget_keys() {
    for scope in std::iter::once(Scope::Default).chain(Capability::ALL.into_iter().map(Scope::Global)) {
        crate::accounts::vault::delete_secret(&scope.secret()).unwrap();
    }
}

fn put(state: &AppState, scope: &Scope, value: Value) {
    crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), &scope.setting(), &value).unwrap();
}

fn raw(state: &AppState, key: &str) -> Value {
    crate::kernel::app_db::get_setting(&state.app_db.lock().unwrap(), key).unwrap().unwrap_or(Value::Null)
}

fn secret(entry: &str, key: &str) {
    crate::accounts::vault::write_secret(entry, &json!({ "key": key })).unwrap();
}

fn api(host: &str) -> String {
    format!("https://{host}/v1")
}

fn alfred_service(capabilities: &[&str]) -> ServiceConfig {
    ServiceConfig {
        base_url: "https://ia.entreprise.example".into(),
        auth: "none".into(),
        models: capabilities.iter().map(|id| (id.to_string(), format!("modele-{id}"))).collect(),
        ..Default::default()
    }
}

/// Où tourne chaque fonctionnalité, et ce qu’un module sans choix en reçoit.
fn places(state: &AppState) -> Vec<(Capability, Provider, Option<Provider>)> {
    clear_cache(state);
    Capability::ALL
        .into_iter()
        .map(|capability| {
            let general = decide_global(state, capability).unwrap().0;
            (capability, resolve_global(state, capability).unwrap(), general)
        })
        .collect()
}

/// Chaque réglage par défaut × chaque réglage d’une fonctionnalité × avec et sans service × chaque état des clés : le
/// travail se fait au même endroit, avec le même modèle et la même clé. Rien d’ici ne part en ligne.
#[test]
fn every_place_stays_the_same_and_nothing_goes_online() {
    let _keys = clean(KEYS.blocking_lock());
    let mut tried = 0;
    for default in ["", "auto", "local", "remote", "managed"] {
        for mode in ["", "auto", "local", "remote", "managed"] {
            for (complete, offered, keys) in [(true, true, "commune"), (true, false, "distinctes"), (true, false, "sans hôte"), (true, false, "aucune"), (false, true, "commune"), (false, false, "aucune")] {
                let (state, _dir) = test_state();
                forget_keys();
                use_service(&state, offered.then(|| alfred_service(&["ocr", "llm"])));
                let host = format!("{}.example", unique("api"));
                if !default.is_empty() {
                    put(&state, &Scope::Default, json!({ "mode": default, "remote": { "baseUrl": api(&host), "model": "", "format": "openai" } }));
                }
                for capability in Capability::ALL {
                    if mode.is_empty() {
                        continue;
                    }
                    let model = if complete { "modele" } else { "" };
                    put(&state, &Scope::Global(capability), json!({ "mode": mode, "remote": { "baseUrl": api(&host), "model": model, "format": "openai" }, "defaultModel": model }));
                }
                match keys {
                    "commune" => {
                        secret("ai-provider-default", "sk-commune");
                        secret(&host_secret(&api(&host)), "sk-commune");
                    }
                    "distinctes" => {
                        secret("ai-provider-default", "sk-defaut");
                        secret(&host_secret(&api(&host)), "sk-hote");
                    }
                    "sans hôte" => secret("ai-provider-default", "sk-defaut"),
                    _ => {}
                }
                let before = places(&state);
                assert!(run(&state).unwrap());
                let after = places(&state);
                assert_eq!(before, after, "défaut {default}, choix {mode}, complet {complete}, service {offered}, clés {keys}");
                // Deuxième démarrage : rien ne change.
                let written = raw(&state, "ai.provider.ocr");
                assert!(!run(&state).unwrap());
                assert_eq!(raw(&state, "ai.provider.ocr"), written);
                assert_eq!(places(&state), before);
                // Un service arrivé après la reprise ne prend rien de ce qui se fait ici.
                if !offered && mode != "managed" {
                    use_service(&state, Some(alfred_service(&Capability::ALL.map(Capability::id))));
                    let later = places(&state);
                    if default != "managed" {
                        assert_eq!(later, before, "défaut {default}, choix {mode} : le service ajouté a pris un travail");
                    }
                    assert!(before.iter().zip(&later).all(|(old, new)| old.1 != Provider::Local || new.1 == Provider::Local));
                }
                use_service(&state, None);
                tried += 1;
            }
        }
    }
    assert_eq!(tried, 150);
}

/// « En ligne par défaut » devient « en ligne » ; la clé reste commune : la changer une fois la change partout, et
/// aucune n’est redemandée.
#[tokio::test]
async fn the_default_api_becomes_each_choice_with_one_shared_key() {
    let _keys = clean(KEYS.lock().await);
    let (state, _dir) = test_state();
    let host = format!("{}.example", unique("commune"));
    let base = api(&host);
    invoke(&state, "ai.setProvider", json!({ "capability": "default", "mode": "remote", "key": "sk-un", "remote": { "baseUrl": base, "model": "", "voice": "alloy" } })).await.unwrap();
    for id in ["embeddings", "vision"] {
        invoke(&state, "ai.setProvider", json!({ "capability": id, "mode": "default", "defaultModel": format!("modele-{id}") })).await.unwrap();
    }
    let worker = state.clone();
    assert!(tokio::task::spawn_blocking(move || run(&worker)).await.unwrap().unwrap());

    let key = |provider: Provider| provider.remote().and_then(|remote| remote.api_key.clone());
    let Provider::Remote(remote) = resolve(&state, Capability::Vision).await.unwrap() else { panic!("en ligne attendu") };
    assert_eq!((remote.base_url.as_str(), remote.model.as_str(), remote.voice.as_str(), remote.api_key.as_deref()), (base.as_str(), "modele-vision", "alloy", Some("sk-un")));
    let shown = invoke(&state, "ai.providers", Value::Null).await.unwrap();
    let vision = shown["providers"].as_array().unwrap().iter().find(|entry| entry["capability"] == "vision").unwrap().clone();
    assert_eq!((&vision["mode"], &vision["hasKey"], &vision["sharedKey"], &vision["complete"]), (&json!("remote"), &json!(true), &json!(true), &json!(true)), "{vision}");
    assert_eq!((&shown["default"]["mode"], &shown["default"]["effective"], &shown["default"]["hasKey"]), (&json!("local"), &json!("local"), &json!(true)));
    assert!(!shown.to_string().contains("sk-un"));

    // Une clé changée sur une fonctionnalité sert à l’autre.
    invoke(&state, "ai.setProvider", json!({ "capability": "vision", "mode": "remote", "key": "sk-deux", "remote": { "baseUrl": base, "model": "modele-vision" } })).await.unwrap();
    assert_eq!(key(resolve(&state, Capability::Embeddings).await.unwrap()).as_deref(), Some("sk-deux"));
    assert_eq!(key_of(&state, &Scope::Default).unwrap().as_deref(), Some("sk-deux"));
    // Ici, puis de nouveau en ligne : l’adresse et la clé sont encore là.
    invoke(&state, "ai.setProvider", json!({ "capability": "vision", "mode": "local" })).await.unwrap();
    assert_eq!(resolve(&state, Capability::Vision).await.unwrap(), Provider::Local);
    let back = invoke(&state, "ai.setProvider", json!({ "capability": "vision", "mode": "remote", "remote": { "baseUrl": base, "model": "modele-vision" } })).await.unwrap();
    assert_eq!(back["hasKey"], true);
    // Effacée : elle l’est pour toutes, comme avant.
    invoke(&state, "ai.setProvider", json!({ "capability": "vision", "mode": "remote", "key": "", "remote": { "baseUrl": base, "model": "modele-vision" } })).await.unwrap();
    assert_eq!(key(resolve(&state, Capability::Embeddings).await.unwrap()), None);
}

/// L’écran actuel continue de marcher après la reprise : le réglage par défaut se rechoisit, et les fonctionnalités
/// sans choix le suivent.
#[tokio::test]
async fn the_current_settings_still_drive_the_default() {
    let _keys = clean(KEYS.lock().await);
    let (state, _dir) = test_state();
    let worker = state.clone();
    assert!(tokio::task::spawn_blocking(move || run(&worker)).await.unwrap().unwrap());
    assert_eq!(raw(&state, "ai.provider.default")["mode"], "here");
    assert_eq!(resolve(&state, Capability::Ocr).await.unwrap(), Provider::Local);
    let base = api(&format!("{}.example", unique("defaut")));
    invoke(&state, "ai.setProvider", json!({ "capability": "ocr", "mode": "default", "defaultModel": "lecteur" })).await.unwrap();
    invoke(&state, "ai.setProvider", json!({ "capability": "default", "mode": "remote", "key": "sk-x", "remote": { "baseUrl": base, "model": "" } })).await.unwrap();
    assert!(matches!(resolve(&state, Capability::Ocr).await.unwrap(), Provider::Remote(remote) if remote.api_key.as_deref() == Some("sk-x")));
}

/// Coupée après l’écriture des clés et avant celle des réglages : les réglages d’avant servent, et la reprise repart.
#[test]
fn an_interrupted_upgrade_loses_nothing_and_starts_again() {
    let _keys = clean(KEYS.blocking_lock());
    let (state, _dir) = test_state();
    let (host, old) = (format!("{}.example", unique("coupee")), format!("{}.example", unique("ancienne")));
    put(&state, &Scope::Default, json!({ "mode": "remote", "remote": { "baseUrl": api(&host) } }));
    put(&state, &Scope::Global(Capability::Vision), json!({ "mode": "auto", "defaultModel": "yeux", "remote": { "baseUrl": api(&old), "model": "vieux" } }));
    secret("ai-provider-default", "sk-defaut");
    secret("ai-provider-vision", "sk-vieille");
    secret(&host_secret(&api(&host)), "sk-autre");
    let before = places(&state);

    let snapshot_before = snapshot(&state.app_db.lock().unwrap()).unwrap().unwrap();
    for (entry, value) in plan(&state).unwrap().secrets {
        crate::accounts::vault::write_secret(&entry, &value).unwrap();
    }
    assert_eq!(snapshot(&state.app_db.lock().unwrap()).unwrap().unwrap(), snapshot_before);
    assert_eq!(places(&state), before);

    assert!(run(&state).unwrap());
    assert_eq!(places(&state), before);
    // La clé de l’ancienne adresse n’est pas perdue.
    assert_eq!(host_key(&state, &api(&old)).unwrap().as_deref(), Some("sk-vieille"));
    assert_eq!(raw(&state, DONE_SETTING)["before"]["ai.provider.vision"]["remote"]["model"], "vieux");
}

/// Un réglage changé pendant la reprise n’est pas écrasé.
#[test]
fn a_choice_made_during_the_upgrade_wins() {
    let _keys = clean(KEYS.blocking_lock());
    let (state, _dir) = test_state();
    put(&state, &Scope::Default, json!({ "mode": "local" }));
    let before = snapshot(&state.app_db.lock().unwrap()).unwrap().unwrap();
    let stale = plan(&state).unwrap();
    put(&state, &Scope::Global(Capability::Ocr), json!({ "mode": "managed" }));
    assert!(!commit(&state, &before, &stale, &Online::default()).unwrap());
    assert_eq!(raw(&state, DONE_SETTING), Value::Null);
    assert!(run(&state).unwrap());
    assert_eq!(raw(&state, "ai.provider.ocr")["mode"], "managed");
    assert_eq!(raw(&state, "ai.provider.vision")["mode"], "local");
}

fn advising(id: &str, host: &str) -> crate::space::ModuleManifest {
    let recommended = crate::space::AiRecommended { mode: "remote".into(), base_url: api(host), model: "conseil".into(), auth: "none".into(), key: None };
    let need = crate::space::AiNeed { capability: "llm".into(), recommended: Some(recommended), ..Default::default() };
    crate::space::ModuleManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), ai: vec![need], ..Default::default() }
}

fn with_publisher(id: &str, host: &str) -> crate::space::ModuleManifest {
    let default = crate::space::AiDefault { base_url: api(host), model: "editeur".into(), auth: "none".into(), key: None };
    let need = crate::space::AiNeed { capability: "llm".into(), default: Some(default), ..Default::default() };
    crate::space::ModuleManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), ai: vec![need], ..Default::default() }
}

/// Les modules installés ne changent pas. Un module nouveau attend le clic, puis part en ligne.
#[tokio::test]
async fn a_new_module_waits_for_the_click_and_installed_ones_do_not_change() {
    let _keys = clean(KEYS.lock().await);
    let (state, _dir) = test_state();
    let space = state.space().unwrap();
    let (known, repli, new) = (unique("connu"), unique("repli"), unique("nouveau"));
    space.write_module(&advising(&known, "conseil.example")).unwrap();
    space.write_module(&with_publisher(&repli, "editeur.example")).unwrap();
    let worker = state.clone();
    assert!(tokio::task::spawn_blocking(move || run(&worker)).await.unwrap().unwrap());

    assert!(matches!(resolve_for_module(&state, Capability::Llm, &known).await.unwrap(), Provider::Remote(_)));
    assert!(matches!(resolve_for_module(&state, Capability::Llm, &repli).await.unwrap(), Provider::Remote(_)));

    space.write_module(&advising(&new, "conseil.example")).unwrap();
    assert_eq!(resolve_for_module(&state, Capability::Llm, &new).await.unwrap_err().detail.unwrap()["code"], "ai-setup");
    let step = module_steps(&state, &space.module(&new).unwrap())[0].clone();
    assert_eq!(step["recommended"]["waiting"], true, "{step}");
    invoke(&state, "ai.setModuleProvider", json!({ "module": new, "capability": "llm", "mode": "auto" })).await.unwrap();
    assert!(matches!(resolve_for_module(&state, Capability::Llm, &new).await.unwrap(), Provider::Remote(remote) if remote.host() == "conseil.example"));
    assert_eq!(module_steps(&state, &space.module(&new).unwrap())[0]["recommended"]["waiting"], false);

    // Une mise à jour qui vise un autre service attend un nouveau clic ; un service par défaut nouveau aussi, jusqu’au
    // choix « service du module ».
    space.write_module(&advising(&known, "autre.example")).unwrap();
    assert!(resolve_for_module(&state, Capability::Llm, &known).await.is_err());
    let late = unique("tardif");
    space.write_module(&with_publisher(&late, "editeur.example")).unwrap();
    assert!(resolve_for_module(&state, Capability::Llm, &late).await.is_err());
    invoke(&state, "ai.setModuleProvider", json!({ "module": late, "capability": "llm", "mode": "publisher" })).await.unwrap();
    assert!(matches!(resolve_for_module(&state, Capability::Llm, &late).await.unwrap(), Provider::Remote(_)));
}

/// Un espace récent injoignable pendant la reprise : ses modules reprennent leur service quand il s’ouvre.
#[test]
fn an_unreachable_space_keeps_its_services_when_it_opens() {
    let _keys = clean(KEYS.blocking_lock());
    let (state, dir) = test_state();
    let root = dir.path().join("reseau");
    let path = root.to_string_lossy().into_owned();
    crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), RECENT_SPACES, &json!([{ "path": path, "name": "Réseau", "openedAt": 1 }])).unwrap();
    assert!(run(&state).unwrap());
    assert_eq!(raw(&state, ONLINE_SETTING)["unreadSpaces"], json!([path]));

    let space = crate::space::Space::open_or_create(&root, Some("Réseau")).unwrap();
    let module = unique("distant");
    space.write_module(&advising(&module, "conseil.example")).unwrap();
    state.set_space(Some(space));
    assert!(resolve_for_module_blocking(&state, &module, Capability::Llm).is_err());
    adopt_space(&state, &root).unwrap();
    assert!(matches!(resolve_for_module_blocking(&state, &module, Capability::Llm).unwrap(), Provider::Remote(_)));
    // Une seule fois : un module ajouté ensuite attend son clic.
    let next = unique("suivant");
    state.space().unwrap().write_module(&advising(&next, "conseil.example")).unwrap();
    adopt_space(&state, &root).unwrap();
    assert!(resolve_for_module_blocking(&state, &next, Capability::Llm).is_err());
}
