//! État de chaque module de l’espace, calculé une seule fois ici pour la page Modules.
//!
//! L’interface lisait trois sources (parcours de configuration, services, vue de l’espace) et en déduisait elle-même
//! « à configurer » ; avant la première lecture du parcours, une autre règle s’appliquait et l’étiquette changeait
//! seule. `modules.overview` rend, par module, tout ce que la liste affiche : origine, configuration, mise à jour,
//! publications, partage en équipe, et un seul état (le plus important), sans accès réseau.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::space::ModuleSummary;
use crate::kernel::state::AppState;

/// Traite les commandes de ce module ; `None` quand la commande ne le concerne pas.
pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    if command != "modules.overview" {
        return None;
    }
    let state = state.clone();
    // Le parcours de configuration lit le trousseau ; les marketplaces lisent leurs clones : hors du fil asynchrone.
    Some(crate::kernel::blocking::blocking(move || overview(&state)).await)
}

/// `{ modules: [...] }`, dans l’ordre de l’espace ; vide sans espace ouvert.
pub fn overview(state: &Arc<AppState>) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(json!({ "modules": [] })) };
    // Les modules seuls : la vue complète de l’espace (pages résolues, empreinte du code) coûtait 85 % du temps.
    let (summaries, manifests) = space.module_summaries()?;
    let setups = crate::accounts::setup::status(state, None)?;
    let updates = crate::marketplace::updates(state)?;
    let publications = crate::marketplace::publications(state)?;
    let find = |list: &Value, key: &str, id: &str| -> Option<Value> {
        list.as_array()?.iter().find(|item| item[key].as_str() == Some(id)).cloned()
    };
    let modules: Vec<Value> = summaries
        .iter()
        .zip(&manifests)
        .map(|(module, manifest)| {
            let setup = find(&setups["modules"], "module", &module.id);
            let update = find(&updates, "module", &module.id);
            let published: Vec<Value> = publications
                .as_array()
                .into_iter()
                .flatten()
                .filter(|publication| publication["module"].as_str() == Some(&module.id))
                .map(|publication| {
                    json!({
                        "marketplaceName": publication["marketplaceName"].as_str().or(publication["source"].as_str()),
                        "version": publication["version"],
                        "modified": publication["modified"],
                    })
                })
                .collect();
            let share = share_of(state, &space, module);
            let mut row = entry(module, setup.as_ref(), update.as_ref(), published, share);
            row["skill"] = crate::skills::skill_modules::overview_of(manifest);
            // Les autres skills que l’agent de ses pages peut suivre (`skills` de module.json), pour la vue Création.
            row["skills"] = json!(manifest.skills);
            row
        })
        .collect();
    Ok(json!({ "modules": modules }))
}

/// Partage en équipe d’un module qui déclare des tables à partager, ou `null`.
fn share_of(state: &AppState, space: &crate::space::Space, module: &ModuleSummary) -> Value {
    if module.sync.is_empty() {
        return Value::Null;
    }
    let link = crate::functions::team_sync::link(state, space, &module.id).ok().flatten();
    let problems = space.module(&module.id).map(|manifest| crate::functions::team_sync::problems(space, &manifest)).unwrap_or_default();
    json!({
        "linked": link.is_some(),
        "url": link.as_ref().map(|link| link.url.clone()),
        "lastSync": link.as_ref().and_then(|link| link.last_sync.clone()),
        "lastError": link.as_ref().and_then(|link| link.last_error.clone()),
        "problems": problems,
    })
}

fn entry(module: &ModuleSummary, setup: Option<&Value>, update: Option<&Value>, published: Vec<Value>, share: Value) -> Value {
    let origin = match &module.origin {
        Some(origin) if !origin.detached => json!({
            "kind": "marketplace",
            "name": update.and_then(|update| update["marketplaceName"].as_str()).unwrap_or(&origin.marketplace),
            "pinned": origin.pinned,
            "edited": origin.edited,
        }),
        Some(origin) => json!({ "kind": "detached", "name": origin.marketplace, "pinned": false, "edited": false }),
        None => json!({ "kind": "local", "name": null, "pinned": false, "edited": false }),
    };
    let steps: Vec<&Value> = setup
        .and_then(|setup| setup["steps"].as_array())
        .into_iter()
        .flatten()
        .filter(|step| step["optional"] != json!(true))
        .collect();
    let left = steps.iter().filter(|step| step["state"] != json!("ready")).count();
    let ready = setup.is_none_or(|setup| setup["ready"] == json!(true));
    let update_state = update.map(|update| {
        json!({
            "available": update["available"],
            "blocked": update["blocked"],
            "pinned": update["pinned"],
            "sourceMissing": update["sourceMissing"],
            "withdrawn": update["withdrawn"],
            "locallyModified": update["locallyModified"],
            "edited": update["edited"],
        })
    });
    let status = status(module, ready, update);
    json!({
        "module": module.id,
        "name": if module.name.is_empty() { &module.id } else { &module.name },
        "version": module.version,
        "description": module.description,
        "readOnly": module.read_only,
        "hidden": module.hidden,
        "origin": origin,
        "setup": { "ready": ready, "left": left, "total": steps.len() },
        "update": update_state,
        "publications": published,
        "share": share,
        "status": status,
    })
}

/// Le seul état montré dans la liste : le plus important (règle de rythme n° 5). Le détail est dans la fiche.
fn status(module: &ModuleSummary, ready: bool, update: Option<&Value>) -> Value {
    let flag = |key: &str| update.is_some_and(|update| update[key] == json!(true));
    if flag("withdrawn") {
        return json!({ "label": crate::kernel::i18n::tr("Retiré de sa source"), "tone": "danger" });
    }
    if flag("sourceMissing") {
        return json!({ "label": crate::kernel::i18n::tr("Sans source"), "tone": "danger" });
    }
    if module.hidden {
        return json!({ "label": crate::kernel::i18n::tr("Désactivé"), "tone": "neutral" });
    }
    if !ready {
        return json!({ "label": crate::kernel::i18n::tr("À configurer"), "tone": "warning" });
    }
    if let Some(update) = update {
        if let Some(version) = update["available"].as_str() {
            if update["blocked"].is_null() && update["pinned"] != json!(true) {
                // Une nouvelle version majeure attend toujours l’accord, même en Automatique.
                if update["major"] == json!(true) {
                    return json!({ "label": crate::kernel::i18n::tr(&format!("Majeure {version}")), "tone": "warning" });
                }
                return json!({ "label": crate::kernel::i18n::tr(&format!("Mise à jour {version}")), "tone": "info" });
            }
        }
    }
    json!({ "label": crate::kernel::i18n::tr("Actif"), "tone": "success" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::clients::testing::{invoke, test_state};
    use crate::space::{ClientNeed, ModuleManifest, SyncDecl};

    fn module_of(value: &Value, id: &str) -> Value {
        value["modules"].as_array().unwrap().iter().find(|module| module["module"] == json!(id)).unwrap().clone()
    }

    #[tokio::test]
    async fn overview_gives_one_status_per_module_computed_by_the_core() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        space
            .write_module(&ModuleManifest {
                id: "annuaire".into(),
                name: "Annuaire".into(),
                version: "1.0.0".into(),
                clients: vec![ClientNeed { id: "crm".into(), label: "CRM".into(), ..ClientNeed::default() }],
                ..ModuleManifest::default()
            })
            .unwrap();
        space
            .write_module(&ModuleManifest {
                id: "carnet".into(),
                name: "Carnet".into(),
                version: "0.2.0".into(),
                sync: SyncDecl { tables: vec!["carnet_notes".into()] },
                ..ModuleManifest::default()
            })
            .unwrap();
        space.write_module(&ModuleManifest { id: "agenda".into(), version: "0.1.0".into(), ..ModuleManifest::default() }).unwrap();
        space.set_visibility("module:agenda", true).unwrap();

        let overview = invoke(&state, "modules.overview", json!({})).await.unwrap();
        assert_eq!(overview["modules"].as_array().unwrap().len(), 3);

        let annuaire = module_of(&overview, "annuaire");
        assert_eq!(annuaire["status"], json!({ "label": "À configurer", "tone": "warning" }));
        assert_eq!(annuaire["setup"], json!({ "ready": false, "left": 1, "total": 1 }));
        assert_eq!(annuaire["origin"]["kind"], json!("local"));
        assert_eq!(annuaire["share"], Value::Null);

        let carnet = module_of(&overview, "carnet");
        assert_eq!(carnet["status"], json!({ "label": "Actif", "tone": "success" }));
        assert_eq!(carnet["share"]["linked"], json!(false));

        let agenda = module_of(&overview, "agenda");
        assert_eq!(agenda["name"], json!("agenda"), "sans nom, l’identifiant");
        assert_eq!(agenda["hidden"], json!(true));
        assert_eq!(agenda["status"], json!({ "label": "Désactivé", "tone": "neutral" }));
    }

    #[test]
    fn the_most_serious_state_wins() {
        let module = ModuleSummary {
            id: "m".into(),
            name: "M".into(),
            version: "1.0.0".into(),
            description: String::new(),
            read_only: true,
            origin: None,
            published: Vec::new(),
            hidden: true,
            requires: Vec::new(),
            required_by: Vec::new(),
            pages: 0,
            functions: 0,
            clients: Vec::new(),
            skills: Vec::new(),
            webhooks: Vec::new(),
            schedules: Vec::new(),
            setup: None,
            sync: Vec::new(),
            agent: None,
            memory: None,
            code: String::new(),
        };
        let withdrawn = json!({ "withdrawn": true, "available": "2.0.0", "blocked": null });
        assert_eq!(status(&module, false, Some(&withdrawn))["label"], json!("Retiré de sa source"));
        let available = json!({ "available": "2.0.0", "blocked": null, "pinned": false });
        assert_eq!(status(&module, false, Some(&available))["label"], json!("Désactivé"));
        let shown = ModuleSummary { hidden: false, ..module.clone() };
        assert_eq!(status(&shown, false, Some(&available))["label"], json!("À configurer"));
        assert_eq!(status(&shown, true, Some(&available))["label"], json!("Mise à jour 2.0.0"));
        let major = json!({ "available": "2.0.0", "blocked": null, "pinned": false, "major": true });
        assert_eq!(status(&shown, true, Some(&major))["label"], json!("Majeure 2.0.0"));
        let pinned = json!({ "available": "2.0.0", "blocked": null, "pinned": true });
        assert_eq!(status(&shown, true, Some(&pinned))["label"], json!("Actif"), "figé : signalé dans la fiche");
    }

    /// Mesure à la main sur une copie d’un vrai espace : `ALFRED_BENCH_SPACE=<dossier> cargo test --lib
    /// overview_timings -- --ignored --nocapture`. Donne le temps de chaque partie de `modules.overview`.
    #[test]
    #[ignore]
    fn overview_timings() {
        let Ok(source) = std::env::var("ALFRED_BENCH_SPACE") else { return };
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("espace");
        std::process::Command::new("cp").args(["-cR", &source, &copy.to_string_lossy()]).status().unwrap();
        let state = AppState::new(&dir.path().join("alfred")).unwrap();
        state.set_space(Some(crate::space::Space::open_or_create(&copy, None).unwrap()));
        let space = state.try_space().unwrap();
        let time = |label: &str, run: &dyn Fn()| {
            let start = std::time::Instant::now();
            run();
            eprintln!("{label} : {} ms", start.elapsed().as_millis());
        };
        for round in 0..3 {
            eprintln!("— passage {round}");
            time("snapshot", &|| drop(space.snapshot().unwrap()));
            time("setup::status", &|| drop(crate::accounts::setup::status(&state, None).unwrap()));
            time("marketplace::updates", &|| drop(crate::marketplace::updates(&state).unwrap()));
            time("marketplace::publications", &|| drop(crate::marketplace::publications(&state).unwrap()));
            time("skill_modules::overview (tous)", &|| {
                for id in space.module_ids() {
                    drop(crate::skills::skill_modules::overview(&space, &id));
                }
            });
            time("modules.overview", &|| drop(overview(&state).unwrap()));
        }
    }
}
