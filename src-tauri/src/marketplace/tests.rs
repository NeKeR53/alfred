#[cfg(unix)]
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use super::adapters::module_files::CHANGELOG;
use super::auto_update::auto_update;
use super::catalog::{accesses, describe};
use super::manifests::catalog_ids;
use super::local_changes::locally_modified;
use super::leaks::scan_line;
use super::module_lock;
#[cfg(unix)]
use super::module_lock::Lock;
#[cfg(unix)]
use super::placement::{replace_modules, Placement};
use super::publish::{publish_into_clone, Release};
use super::sources::{clone_dir, load, sync_clone};
use super::versions::{changelog_entries, is_major_step, is_newer, parse_version, with_new_entry};
use super::{handle, refuse_as_workspace};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::app_db;
#[cfg(unix)]
use crate::kernel::space::Origin;
use crate::kernel::space::{Space, MODULE_FILE};
use crate::space::api::ModuleManifest;
use crate::kernel::state::AppState;
use crate::platform::git;
#[cfg(unix)]
use crate::platform::git_network;
use crate::platform::git_network::{align, clone_into, commit_clone, fetch_and_align, remote_branch};
#[cfg(unix)]
use std::process::{Command, Stdio};
use crate::space::{ClientNeed, FunctionDecl, PlaceTarget};

const PAGE: &str = "import { Page, PageSection } from \"socle-ui\";\nexport default function Vue() {\n  return <Page><PageSection title=\"Bonjour\" /></Page>;\n}\n";

/// Un fichier encore tenu (violation de partage sous Windows) est réessayé ; une autre erreur ne l’est pas.
#[test]
fn a_briefly_locked_folder_is_retried() {
    let sharing_violation = |error: &std::io::Error| error.raw_os_error() == Some(32);
    let mut calls = 0;
    let result = crate::kernel::adapters::atomic::retrying(sharing_violation, || {
        calls += 1;
        if calls < 3 {
            Err(std::io::Error::from_raw_os_error(32))
        } else {
            Ok(calls)
        }
    });
    assert_eq!(result.unwrap(), 3);
    let mut calls = 0;
    let result: std::io::Result<()> = crate::kernel::adapters::atomic::retrying(sharing_violation, || {
        calls += 1;
        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
    });
    assert!(result.is_err());
    assert_eq!(calls, 1);
}

/// Skill « bonjour » dans un espace, et un module sans page qui s’appuie sur lui.
fn skill_module(space: &Space, version: &str) {
    let dir = space.root.join(crate::skills::SKILLS_DIR).join("bonjour");
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::write(dir.join("SKILL.md"), "---\nname: bonjour\ndescription: Salue.\n---\n# Bonjour\n").unwrap();
    fs::write(dir.join("scripts/saluer.py"), format!("print('{version}')\n")).unwrap();
    fs::write(
        dir.join(crate::skills::skill_modules::SKILL_MANIFEST),
        "{\"functions\":[{\"id\":\"saluer\",\"runtime\":\"python\",\"effect\":\"read\"}]}",
    )
    .unwrap();
    if !space.module_dir("bonjour").exists() {
        crate::skills::skill_modules::create_module(space, "bonjour").unwrap();
    }
    git::commit_all(&space.root, "Skill bonjour").unwrap();
}

fn skill_file(space: &Space) -> String {
    fs::read_to_string(space.root.join("skills/bonjour/scripts/saluer.py")).unwrap_or_default()
}

/// État du skill « bonjour » dans la configuration du module « bonjour » : `ready`, `missing`, ou `None`.
fn skill_state(state: &Arc<AppState>) -> (Option<String>, bool) {
    let setup = crate::accounts::setup::status(state, Some("bonjour")).unwrap();
    let module = &setup["modules"][0];
    let step = module["skillSteps"].as_array().unwrap().iter().find(|step| step["skill"] == "bonjour").cloned();
    (step.and_then(|step| step["state"].as_str().map(str::to_string)), module["ready"] == json!(true))
}

/// Un skill est une dépendance du module, jamais une partie. La publication ne l’emporte pas et retire une
/// ancienne copie (`.skill/`) ; l’installation et la mise à jour n’écrivent rien dans `skills/`. Sans le skill, le
/// module n’est pas prêt et ses fonctions manquent ; un skill déjà là n’est jamais touché.
#[tokio::test]
async fn a_published_module_depends_on_its_skill_without_carrying_it() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (author, author_space) = desk(root.path(), "auteur");
    skill_module(&author_space, "v1");
    call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let publish = |version: &'static str| {
        let author = author.clone();
        async move {
            call(&author, "marketplace.publish", json!({ "module": "bonjour", "marketplace": "equipe", "version": version, "notes": "" })).await
        }
    };
    publish("1.0.0").await.unwrap();
    let clone = clone_dir(&author, "equipe");
    assert!(clone.join("bonjour/module.json").is_file());
    assert!(!clone.join("bonjour/.skill").exists(), "le skill ne part pas avec le module");
    let skill_before = module_lock::dir_fingerprint(&author_space.root.join("skills/bonjour"));

    // Poste B, sans ce skill : rien n’est posé dans skills/, le module n’est pas prêt et n’a pas de fonctions.
    let (reader, reader_space) = desk(root.path(), "lecteur");
    call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
    call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "bonjour" })).await.unwrap();
    assert!(!reader_space.root.join("skills/bonjour").exists());
    assert!(reader_space.module("bonjour").unwrap().functions.is_empty());
    assert_eq!(skill_state(&reader), (Some("missing".into()), false));
    // Le catalogue dit le skill dont dépend le module.
    let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
    assert!(catalog.to_string().contains("\"skill\":\"bonjour\""), "{catalog}");
    // L’utilisateur installe le skill lui-même : le module devient utilisable.
    skill_module(&reader_space, "à moi");
    assert_eq!(reader_space.module("bonjour").unwrap().functions[0].id, "saluer");
    assert_eq!(skill_state(&reader).0.as_deref(), Some("ready"));

    // Une ancienne version publiée avec sa copie : la publication suivante la retire.
    fs::create_dir_all(clone.join("bonjour/.skill/bonjour")).unwrap();
    fs::write(clone.join("bonjour/.skill/bonjour/SKILL.md"), "---\nname: bonjour\n---\n").unwrap();
    git::commit_all(&clone, "Ancienne copie").unwrap();
    git::run(&clone, &["push"]).unwrap();
    publish("1.1.0").await.unwrap();
    assert!(!clone_dir(&author, "equipe").join("bonjour/.skill").exists());

    // La mise à jour ne touche pas au skill de B.
    call(&reader, "marketplace.update", json!({ "module": "bonjour" })).await.unwrap();
    assert_eq!(skill_file(&reader_space), "print('à moi')\n");
    // Ni la publication à celui de l’auteur.
    assert_eq!(module_lock::dir_fingerprint(&author_space.root.join("skills/bonjour")), skill_before);

    // Sans skill dans l’espace de l’auteur, le module part quand même : c’est une dépendance.
    fs::remove_dir_all(author_space.root.join("skills/bonjour")).unwrap();
    publish("1.2.0").await.unwrap();
}

/// Un module qui ne peut pas être déplacé (sous Windows : un fichier encore ouvert) reste entier : la mise à jour
/// échoue sans rien retirer, au lieu de laisser un dossier sans `module.json`, absent du menu et impossible à
/// réimporter. Ici, le dossier `modules` en lecture seule tient lieu de fichier verrouillé.
#[cfg(unix)]
#[test]
fn a_module_that_cannot_move_is_left_whole() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let (state, space) = desk(root.path(), "poste");
    let installed = space.module_dir("jenkins");
    fs::create_dir_all(installed.join("pages")).unwrap();
    fs::write(installed.join(MODULE_FILE), "{\"name\":\"Jenkins\",\"version\":\"2.0.3\"}\n").unwrap();
    fs::write(installed.join("pages").join("echecs.tsx"), PAGE).unwrap();
    let source = root.path().join("catalogue").join("jenkins");
    fs::create_dir_all(source.join("pages")).unwrap();
    fs::write(source.join(MODULE_FILE), "{\"name\":\"Jenkins\",\"version\":\"2.2.1\"}\n").unwrap();
    fs::write(source.join("pages").join("echecs.tsx"), PAGE).unwrap();
    let placements = [Placement { id: "jenkins".into(), source: source.clone() }];
    let record = |lock: &mut Lock, fingerprints: &BTreeMap<String, String>| {
        lock.modules.entry("jenkins".into()).or_default().origin =
            Some(Origin { version: "2.2.1".into(), fingerprint: fingerprints["jenkins"].clone(), ..Origin::default() });
    };

    let modules = space.modules_dir();
    fs::set_permissions(&modules, fs::Permissions::from_mode(0o555)).unwrap();
    let refused = replace_modules(&state, &space, &placements, &[], record, &mut |_| {});
    fs::set_permissions(&modules, fs::Permissions::from_mode(0o755)).unwrap();
    let error = refused.unwrap_err();
    assert!(error.message.contains("en cours d’utilisation"), "{}", error.message);
    assert!(fs::read_to_string(installed.join(MODULE_FILE)).unwrap().contains("2.0.3"));
    assert!(installed.join("pages").join("echecs.tsx").is_file());
    let leftovers = fs::read_dir(space.local_dir().join("tmp")).map(|entries| entries.count()).unwrap_or(0);
    assert_eq!(leftovers, 0, "rien ne doit rester de la tentative");
    assert!(!space.root.join(module_lock::LOCK_FILE).exists(), "le fichier verrouillé n’est pas écrit");

    // Une fois le module libre, le remplacement passe et ne laisse pas l’ancienne version de côté.
    replace_modules(&state, &space, &placements, &[], record, &mut |_| {}).unwrap();
    assert_eq!(fs::read_to_string(installed.join(MODULE_FILE)).unwrap(), fs::read_to_string(source.join(MODULE_FILE)).unwrap());
    assert_eq!(fs::read_dir(space.local_dir().join("tmp")).unwrap().count(), 0);
    let origin = space.module("jenkins").unwrap().origin.unwrap();
    assert_eq!((origin.version.as_str(), origin.fingerprint.clone()), ("2.2.1", module_lock::dir_fingerprint(&installed)));
}

/// Une mise à jour avec sa dépendance réussit en entier ou ne change rien : quand la pose du second module
/// échoue (sa copie passée en lecture seule entre les deux : un dossier en lecture seule ne se déplace pas), le
/// premier revient à son ancienne version, le second n’a pas bougé, et `alfred.lock.json` n’est pas écrit.
#[cfg(unix)]
#[test]
fn an_update_that_fails_on_its_second_module_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let (state, space) = desk(root.path(), "poste");
    let catalog = root.path().join("catalogue");
    for (id, version) in [("crm", "1.0.0"), ("devis", "1.0.0")] {
        let dir = space.module_dir(id);
        fs::create_dir_all(dir.join("pages")).unwrap();
        fs::write(dir.join(MODULE_FILE), format!("{{\"name\":\"{id}\",\"version\":\"{version}\"}}\n")).unwrap();
        fs::write(dir.join("pages").join("liste.tsx"), PAGE).unwrap();
        let source = catalog.join(id);
        fs::create_dir_all(source.join("pages")).unwrap();
        fs::write(source.join(MODULE_FILE), format!("{{\"name\":\"{id}\",\"version\":\"1.1.0\"}}\n")).unwrap();
        fs::write(source.join("pages").join("liste.tsx"), format!("{PAGE}// v1.1.0\n")).unwrap();
    }
    module_lock::update(&space.root, |lock| {
        for id in ["crm", "devis"] {
            lock.modules.entry(id.into()).or_default().origin = Some(Origin { version: "1.0.0".into(), ..Origin::default() });
        }
    })
    .unwrap();
    let lock_before = fs::read_to_string(space.root.join(module_lock::LOCK_FILE)).unwrap();
    let placements = [
        Placement { id: "crm".into(), source: catalog.join("crm") },
        Placement { id: "devis".into(), source: catalog.join("devis") },
    ];
    let tmp = space.local_dir().join("tmp");
    let failed = replace_modules(
        &state,
        &space,
        &placements,
        &[],
        |lock, _| {
            for id in ["crm", "devis"] {
                lock.modules.entry(id.into()).or_default().origin = Some(Origin { version: "1.1.0".into(), ..Origin::default() });
            }
        },
        &mut |index| {
            if index == 1 {
                let copy = fs::read_dir(&tmp)
                    .unwrap()
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|path| path.file_name().unwrap().to_string_lossy().starts_with("devis-") && !path.to_string_lossy().contains("ancien"))
                    .unwrap();
                fs::set_permissions(copy, fs::Permissions::from_mode(0o555)).unwrap();
            }
        },
    );
    assert!(failed.unwrap_err().message.contains("Rien n’a changé"));
    for id in ["crm", "devis"] {
        assert!(fs::read_to_string(space.module_dir(id).join(MODULE_FILE)).unwrap().contains("1.0.0"), "{id} remis");
        assert_eq!(fs::read_to_string(space.module_dir(id).join("pages").join("liste.tsx")).unwrap(), PAGE);
    }
    assert_eq!(fs::read_to_string(space.root.join(module_lock::LOCK_FILE)).unwrap(), lock_before);
    assert_eq!(fs::read_dir(space.local_dir().join("tmp")).unwrap().count(), 0, "ni copie ni ancien dossier laissés");
}

/// Un poste : ses données d’Alfred et son espace ouvert.
fn desk(root: &Path, name: &str) -> (Arc<AppState>, Space) {
    let state = AppState::new(&root.join(format!("{name}-donnees"))).unwrap();
    let space = Space::open_or_create(&root.join(format!("{name}-espace")), Some(name)).unwrap();
    state.set_space(Some(space.clone()));
    (state, space)
}

fn bare_remote(root: &Path) -> String {
    let path = root.join("marketplace.git");
    fs::create_dir_all(&path).unwrap();
    git::run(&path, &["init", "--bare", "-q", "-b", "main"]).unwrap();
    path.to_string_lossy().to_string()
}

async fn call(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
    handle(state, command, &args).await.expect("commande du module marketplace")
}

/// Module local « suivi » avec une page et une fonction, comme l’agent l’aurait écrit.
fn author_module(space: &Space) {
    let page = space
        .place_page("Tableau", None, "", &PlaceTarget::Menu { label: "Suivi".into(), icon: None, color: None, hidden_by_default: false }, None)
        .unwrap();
    fs::write(&page.file, PAGE).unwrap();
    let mut manifest = space.module("suivi").unwrap();
    manifest.description = "Suivi des dossiers".into();
    manifest.functions.push(FunctionDecl { id: "compter".into(), description: "Compte les dossiers".into(), ..FunctionDecl::default() });
    space.write_module(&manifest).unwrap();
    fs::create_dir_all(space.module_dir("suivi").join("functions")).unwrap();
    fs::write(space.function_file("suivi", "compter"), "export default async function compter() {\n  return 3;\n}\n").unwrap();
    git::commit_all(&space.root, "Module de suivi").unwrap();
}

fn remote_log(remote: &str) -> Vec<String> {
    git::run(Path::new(remote), &["log", "--format=%s", "main"])
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn last_message(space: &Space) -> String {
    git::run(&space.root, &["log", "-1", "--format=%s"]).unwrap()
}

fn published_commit(result: &Value) -> &str {
    result["commit"].as_str().unwrap()
}

fn commit_count(space: &Space) -> String {
    git::run(&space.root, &["rev-list", "--all", "--count"]).unwrap_or_default()
}

/// Fichiers du dernier commit de l’espace.
fn last_files(space: &Space) -> String {
    git::run(&space.root, &["show", "--name-only", "--format=", "HEAD"]).unwrap()
}

#[tokio::test]
async fn shares_a_module_from_publication_to_detachment() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());

    // Poste A : publie son module local.
    let (author, author_space) = desk(root.path(), "auteur");
    author_module(&author_space);
    let added = call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    assert_eq!(added["id"], "equipe");
    assert!(call(&author, "marketplace.add", json!({ "url": format!("{remote}/") })).await.is_err(), "doublon refusé");

    let suggested =
        call(&author, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
    assert_eq!(suggested["version"], "0.1.0", "première publication : la version locale");
    let published = call(
        &author,
        "marketplace.publish",
        json!({ "module": "suivi", "marketplace": "equipe", "version": "1.0.0", "notes": "Première version." }),
    )
    .await
    .unwrap();
    assert_eq!(published["version"], "1.0.0");
    assert_eq!(remote_log(&remote), ["Publication du module Suivi v1.0.0"]);
    assert_eq!(author_space.module("suivi").unwrap().version, "1.0.0");
    // Un seul commit dans l’espace de l’auteur, limité au fichier verrouillé.
    assert_eq!(last_message(&author_space), "Publication du module Suivi v1.0.0 sur Équipe");
    assert_eq!(last_files(&author_space), module_lock::LOCK_FILE);
    let lock = module_lock::read(&author_space.root).unwrap();
    let publication = &lock.modules["suivi"].published[0];
    assert_eq!((publication.version.as_str(), publication.commit.as_str()), ("1.0.0", published_commit(&published)));
    assert_eq!(publication.fingerprint, module_lock::dir_fingerprint(&author_space.module_dir("suivi")));
    assert!(!fs::read_to_string(author_space.module_dir("suivi").join(MODULE_FILE)).unwrap().contains("published"));
    assert!(git::run(&author_space.root, &["status", "--porcelain", "--", module_lock::LOCK_FILE]).unwrap().is_empty());
    let again = call(
        &author,
        "marketplace.publish",
        json!({ "module": "suivi", "marketplace": "equipe", "version": "1.0.0", "notes": "" }),
    )
    .await
    .unwrap_err();
    assert!(again.message.contains("strictement supérieur"), "{}", again.message);
    let next =
        call(&author, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
    assert_eq!(next["version"], "1.0.1");

    // Poste B : branche le marketplace, lit le catalogue, installe.
    let (reader, reader_space) = desk(root.path(), "lecteur");
    let mut events = reader.events.subscribe();
    call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
    let listed = call(&reader, "marketplace.list", json!({})).await.unwrap();
    assert_eq!(listed[0]["id"], "marketplace");
    assert!(listed[0].get("error").is_none());
    let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
    let offered = &catalog[0];
    assert_eq!((offered["id"].as_str(), offered["version"].as_str()), (Some("suivi"), Some("1.0.0")));
    assert_eq!(offered["installed"], Value::Null);
    assert_eq!(offered["pages"][0]["title"], "Tableau");
    assert_eq!(offered["functions"][0]["id"], "compter");
    assert_eq!(offered["notes"], "Première version.");
    let shared_manifest = fs::read_to_string(clone_dir(&reader, "marketplace").join("suivi").join(MODULE_FILE)).unwrap();
    assert!(!shared_manifest.contains("origin"), "l’origine ne se publie pas");

    let commits = commit_count(&reader_space);
    call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "suivi", "version": "1.0.0" }))
        .await
        .unwrap();
    let installed = reader_space.module("suivi").unwrap();
    let origin = installed.origin.clone().unwrap();
    assert_eq!(commit_count(&reader_space), commits, "aucun commit dans l’espace");
    assert!(!fs::read_to_string(reader_space.module_dir("suivi").join(MODULE_FILE)).unwrap().contains("origin"));
    // Le module installé est identique au dossier du marketplace.
    let shared = clone_dir(&reader, "marketplace").join("suivi");
    assert_eq!(module_lock::dir_fingerprint(&reader_space.module_dir("suivi")), module_lock::dir_fingerprint(&shared));
    assert_eq!(origin.fingerprint, module_lock::dir_fingerprint(&shared));
    assert!(installed.read_only(), "un module installé est en lecture seule");
    assert_eq!((origin.marketplace.as_str(), origin.version.as_str()), (remote.as_str(), "1.0.0"));
    assert_eq!(origin.commit, published["commit"].as_str().unwrap());
    assert!(reader_space.page_file("suivi", "tableau").is_file());
    assert!(std::iter::from_fn(|| events.try_recv().ok()).any(|event| event.name == "space:changed"));
    assert!(reader_space.delete_page("suivi/tableau").is_err(), "pas de modification sur place");
    assert!(call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "suivi" })).await.is_err());
    let refused = call(
        &reader,
        "marketplace.publish",
        json!({ "module": "suivi", "marketplace": "marketplace", "version": "2.0.0", "notes": "" }),
    )
    .await
    .unwrap_err();
    assert!(refused.message.contains("Modifier sur place"), "{}", refused.message);
    let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
    assert_eq!(catalog[0]["installed"], "1.0.0");

    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(status.as_array().unwrap().len(), 1);
    assert_eq!(status[0]["available"], Value::Null);
    assert_eq!(status[0]["locallyModified"], false);

    // Poste A : v1.1.0 avec une page, un besoin de client et un outil pour les agents en plus.
    let details = author_space
        .place_page("Détails", None, "", &PlaceTarget::Tab { section: "suivi/principal".into() }, None)
        .unwrap();
    fs::write(&details.file, PAGE).unwrap();
    let mut manifest = author_space.module("suivi").unwrap();
    manifest.clients.push(ClientNeed { id: "crm".into(), label: "CRM de l’équipe".into(), ..ClientNeed::default() });
    manifest.functions[0].tool = true;
    author_space.write_module(&manifest).unwrap();
    call(
        &author,
        "marketplace.publish",
        json!({ "module": "suivi", "marketplace": "equipe", "version": "1.1.0", "notes": "Ajout de la page Détails et du CRM." }),
    )
    .await
    .unwrap();

    // Poste B : la mise à jour est signalée, avec ce qu’elle change et ce qu’elle demande de plus.
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(status[0]["available"], Value::Null, "rien n’est vu avant le rafraîchissement");
    let status = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
    let pending = &status[0];
    assert_eq!((pending["current"].as_str(), pending["available"].as_str()), (Some("1.0.0"), Some("1.1.0")));
    assert_eq!(pending["changes"]["pagesAdded"], json!(["Détails"]));
    assert_eq!(pending["changes"]["pagesRemoved"], json!([]));
    let new_accesses: Vec<(&str, &str)> = pending["changes"]["newAccesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|access| (access["kind"].as_str().unwrap(), access["id"].as_str().unwrap()))
        .collect();
    assert_eq!(new_accesses, [("client", "crm"), ("tool", "compter")]);
    assert_eq!(pending["notes"], "Ajout de la page Détails et du CRM.");
    assert_eq!(pending["locallyModified"], false);

    // Une retouche locale d’un module installé est signalée avant d’être écrasée.
    fs::write(reader_space.page_file("suivi", "tableau"), "export default function Vue() { return null; }\n").unwrap();
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(status[0]["locallyModified"], true);

    // Figé : signalé, mais laissé de côté par « Tout mettre à jour ».
    call(&reader, "marketplace.pin", json!({ "module": "suivi", "pinned": true })).await.unwrap();
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!((status[0]["pinned"].as_bool(), status[0]["available"].as_str()), (Some(true), Some("1.1.0")));
    let all = call(&reader, "marketplace.updateAll", json!({})).await.unwrap();
    assert_eq!(all["updated"], json!([]));
    assert_eq!(reader_space.module("suivi").unwrap().origin.unwrap().version, "1.0.0");

    // Retouché sur place : la mise à jour ne remplace ses changements que si l’utilisateur l’a choisi.
    let kept = call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.unwrap_err();
    assert!(kept.message.contains("modifié sur place"), "{}", kept.message);
    assert_ne!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), PAGE);

    // Une version vue qui n’est plus la dernière refuse la mise à jour, sans rien changer.
    let outdated = call(&reader, "marketplace.update", json!({ "module": "suivi", "replaceChanges": true, "version": "1.0.5" }))
        .await
        .unwrap_err();
    assert!(outdated.message.contains("v1.1.0"), "{}", outdated.message);

    // Appliquée sur accord : contenu remplacé, origine à jour, choix de figer conservé, sans commit.
    let commits = commit_count(&reader_space);
    let updated = call(&reader, "marketplace.update", json!({ "module": "suivi", "replaceChanges": true, "version": "1.1.0" }))
        .await
        .unwrap();
    assert_eq!((updated["from"].as_str(), updated["to"].as_str()), (Some("1.0.0"), Some("1.1.0")));
    let installed = reader_space.module("suivi").unwrap();
    let origin = installed.origin.clone().unwrap();
    assert_eq!((installed.version.as_str(), origin.version.as_str()), ("1.1.0", "1.1.0"));
    assert!(origin.pinned && installed.read_only());
    assert_eq!(installed.clients[0].id, "crm");
    assert!(reader_space.page_file("suivi", "details").is_file());
    assert_eq!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), PAGE, "retouche locale écrasée");
    assert_eq!(commit_count(&reader_space), commits, "aucun commit dans l’espace");
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(status[0]["available"], Value::Null);
    assert_eq!(status[0]["locallyModified"], false);
    assert!(call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.is_err(), "déjà à jour");
    call(&reader, "marketplace.pin", json!({ "module": "suivi", "pinned": false })).await.unwrap();
    assert_eq!(call(&reader, "marketplace.updates", json!({})).await.unwrap()[0]["locallyModified"], false);

    // Marketplace débranché : le module reste, signalé sans source.
    call(&reader, "marketplace.remove", json!({ "id": "marketplace" })).await.unwrap();
    assert!(!clone_dir(&reader, "marketplace").exists());
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(status[0]["sourceMissing"], true);
    call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();

    // Détaché : modifiable, origine gardée, plus aucune mise à jour.
    call(&reader, "marketplace.detach", json!({ "module": "suivi" })).await.unwrap();
    let detached = reader_space.module("suivi").unwrap();
    assert!(!detached.read_only());
    assert_eq!(detached.origin.as_ref().map(|origin| (origin.detached, origin.marketplace.as_str())), Some((true, remote.as_str())));
    assert_eq!(call(&reader, "marketplace.updates", json!({})).await.unwrap(), json!([]));
    assert!(call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.is_err());
    let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
    assert_eq!((catalog[0]["installed"].clone(), catalog[0]["conflict"].clone()), (Value::Null, json!(true)));

    // Désinstallation : le dossier part, et ses données avec lui, sans dépendre d’un abonné aux événements.
    let db = crate::space::space_db::open(&reader_space).unwrap();
    db.execute_batch("CREATE TABLE suivi_essai (id TEXT); CREATE TABLE autre_essai (id TEXT);").unwrap();
    let mut events = reader.events.subscribe();
    call(&reader, "marketplace.uninstall", json!({ "module": "suivi", "deleteData": true })).await.unwrap();
    assert!(!reader_space.module_dir("suivi").exists());
    let left: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE name LIKE '%_essai'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(left, ["autre_essai"]);
    let event = std::iter::from_fn(|| events.try_recv().ok()).find(|event| event.name == "module:uninstalled").unwrap();
    assert_eq!(event.payload, json!({ "module": "suivi", "deleteData": true }));
    assert!(!module_lock::read(&reader_space.root).unwrap().modules.contains_key("suivi"));
    assert_eq!(commit_count(&reader_space), commits, "ni figer, ni détacher, ni retirer ne commitent");
}

/// Un module importé se modifie sur place après accord : il reste lié à son marketplace, la mise à jour demande
/// le sort de ses changements, et sa republication sur le marketplace d’origine le remet en phase.
#[tokio::test]
async fn edits_an_imported_module_after_consent() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (author, author_space) = desk(root.path(), "auteur");
    author_module(&author_space);
    call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let publish = |state: Arc<AppState>, marketplace: &'static str, version: &'static str| async move {
        call(&state, "marketplace.publish", json!({ "module": "suivi", "marketplace": marketplace, "version": version, "notes": "" }))
            .await
    };
    publish(author.clone(), "equipe", "1.0.0").await.unwrap();

    let (reader, reader_space) = desk(root.path(), "lecteur");
    call(&reader, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    call(&reader, "marketplace.install", json!({ "marketplace": "equipe", "module": "suivi" })).await.unwrap();
    assert!(reader_space.module("suivi").unwrap().read_only());
    assert!(reader_space.delete_page("suivi/tableau").is_err(), "lecture seule avant l’accord");

    // Accord : modifiable, toujours lié, marqué modifié sur place.
    call(&reader, "marketplace.allowEdits", json!({ "module": "suivi" })).await.unwrap();
    let edited = reader_space.module("suivi").unwrap();
    let origin = edited.origin.clone().unwrap();
    assert!(!edited.read_only() && edited.imported());
    assert!(origin.edited && !origin.detached && origin.version == "1.0.0");
    let changed = "export default function Vue() { return null; }\n";
    fs::write(reader_space.page_file("suivi", "tableau"), changed).unwrap();
    git::commit_all(&reader_space.root, "Retouche").unwrap();
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!((status[0]["edited"].clone(), status[0]["locallyModified"].clone()), (json!(true), json!(true)));

    // Nouvelle version : ni la mise à jour simple ni « Tout mettre à jour » ne remplacent ses changements.
    publish(author.clone(), "equipe", "1.1.0").await.unwrap();
    call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
    let refused = call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.unwrap_err();
    assert!(refused.message.contains("remplacer ses changements"), "{}", refused.message);
    let plan = call(&reader, "marketplace.updatePlan", json!({})).await.unwrap();
    assert_eq!(plan["update"], json!([]));
    assert_eq!(plan["kept"][0]["module"], "suivi");
    assert_eq!(plan["kept"][0]["files"], json!(["pages/tableau.tsx"]), "les fichiers changés sont nommés");
    let all = call(&reader, "marketplace.updateAll", json!({})).await.unwrap();
    assert_eq!(all["updated"], json!([]));
    assert_eq!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), changed, "version gardée");

    // « Remplacer mes changements » : la v1.1.0 arrive, le module redevient en lecture seule.
    call(&reader, "marketplace.update", json!({ "module": "suivi", "replaceChanges": true })).await.unwrap();
    let updated = reader_space.module("suivi").unwrap();
    assert!(updated.read_only() && !updated.origin.as_ref().unwrap().edited);
    assert_eq!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), PAGE);

    // Modifié de nouveau, puis republié en version supérieure sur son marketplace : de nouveau en phase.
    call(&reader, "marketplace.allowEdits", json!({ "module": "suivi" })).await.unwrap();
    fs::write(reader_space.page_file("suivi", "tableau"), PAGE.replace("Bonjour", "Salut")).unwrap();
    let too_low = publish(reader.clone(), "equipe", "1.1.0").await.unwrap_err();
    assert!(too_low.message.contains("strictement supérieur"), "{}", too_low.message);
    let suggested =
        call(&reader, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
    assert_eq!(suggested["version"], "1.1.1");
    let info =
        call(&reader, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
    assert_eq!(info["changedFiles"], json!(["pages/tableau.tsx"]));
    publish(reader.clone(), "equipe", "1.1.1").await.unwrap();
    let republished = reader_space.module("suivi").unwrap();
    let origin = republished.origin.clone().unwrap();
    assert!(republished.read_only() && !origin.edited);
    assert_eq!((origin.version.as_str(), republished.version.as_str()), ("1.1.1", "1.1.1"));
    assert!(republished.published.is_empty(), "un module importé suit son origine, pas une publication à lui");
    let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!((status[0]["available"].clone(), status[0]["locallyModified"].clone()), (Value::Null, json!(false)));
    let shared = fs::read_to_string(clone_dir(&author, "equipe").join("suivi").join(MODULE_FILE)).unwrap_or_default();
    assert!(!shared.contains("edited"), "l’origine ne se publie pas");
}

#[tokio::test]
async fn refuses_to_publish_what_does_not_compile_or_would_leak() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (state, space) = desk(root.path(), "auteur");
    author_module(&space);
    call(&state, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let publish = |version: &str| {
        call(&state, "marketplace.publish", json!({ "module": "suivi", "marketplace": "equipe", "version": version, "notes": "" }))
    };
    let problems = |error: &AppError| -> Vec<(String, Option<u64>, String)> {
        error.detail.as_ref().unwrap()["problems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|problem| {
                (
                    problem["file"].as_str().unwrap().to_string(),
                    problem["line"].as_u64(),
                    problem["message"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };

    // Une page qui ne compile pas.
    fs::write(space.page_file("suivi", "tableau"), "export default function Vue() {\n  return <div>;\n}\n").unwrap();
    let error = publish("1.0.0").await.unwrap_err();
    let found = problems(&error);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "pages/tableau.tsx");
    assert!(found[0].1.is_some_and(|line| line >= 2) && found[0].2.starts_with("Ne compile pas"), "{found:?}");

    // Un chemin du poste et des secrets, chacun à sa ligne ; la valeur fautive n’est jamais répétée.
    let leaking = [
        "export default async function compter() {",
        "  const source = \"/Users/camille/Documents/clients.csv\";",
        "  const headers = { Authorization: \"Bearer abcdefghijklmnopqrstuvwxyz012345\" };",
        "  const apiToken = \"a1b2c3d4e5f6g7h8\";",
        "  return fetch(\"https://api.exemple.fr/Users/12\", { headers });",
        "}",
    ]
    .join("\n");
    fs::write(space.page_file("suivi", "tableau"), PAGE).unwrap();
    fs::write(space.function_file("suivi", "compter"), leaking).unwrap();
    let error = publish("1.0.0").await.unwrap_err();
    let found = problems(&error);
    let lines: Vec<Option<u64>> = found.iter().map(|problem| problem.1).collect();
    assert_eq!(lines, [Some(2), Some(3), Some(4)], "{found:?}");
    assert!(found.iter().all(|problem| problem.0 == "functions/compter.ts"));
    assert!(found[0].2.contains("Chemin absolu"));
    assert!(!error.detail.as_ref().unwrap().to_string().contains("a1b2c3d4"));

    // Le chemin de l’espace lui-même, et une fonction déclarée sans fichier.
    fs::write(space.function_file("suivi", "compter"), format!("export const dossier = \"{}\";\n", space.root.display())).unwrap();
    let mut manifest = space.module("suivi").unwrap();
    manifest.functions.push(FunctionDecl { id: "absente".into(), ..FunctionDecl::default() });
    space.write_module(&manifest).unwrap();
    let found = problems(&publish("1.0.0").await.unwrap_err());
    assert!(found.iter().any(|problem| problem.0 == "functions/absente.ts" && problem.1.is_none()), "{found:?}");
    assert!(found.iter().any(|problem| problem.0 == "functions/compter.ts" && problem.1 == Some(1)), "{found:?}");

    assert!(publish("version-deux").await.unwrap_err().message.contains("Numéro de version invalide"));
    assert!(remote_log(&remote).is_empty(), "rien n’est parti");
    assert_eq!(space.module("suivi").unwrap().version, "0.1.0", "la version locale ne bouge pas");
}

#[tokio::test]
async fn replays_the_publication_when_the_remote_moved_and_leaves_no_trace_on_failure() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (state, space) = desk(root.path(), "auteur");
    author_module(&space);
    call(&state, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let clone = clone_dir(&state, "equipe");
    let source = space.module_dir("suivi");
    let manifest = fs::read_to_string(source.join(MODULE_FILE)).unwrap();
    let release = |version: [u64; 3]| Release { source: &source, id: "suivi", name: "Suivi", version, manifest: &manifest, notes: "Notes" };

    // Un collègue pousse entre notre rafraîchissement et notre envoi.
    let colleague = root.path().join("collegue");
    git::run(root.path(), &["clone", "-q", &remote, "collegue"]).unwrap();
    let mut pushes = 0;
    let mut colleague_pushes = || {
        pushes += 1;
        if pushes == 1 {
            fs::create_dir_all(colleague.join("autre")).unwrap();
            fs::write(colleague.join("autre").join(MODULE_FILE), "{\"name\":\"Autre\",\"version\":\"1.0.0\"}").unwrap();
            git::commit_all(&colleague, "Publication du module Autre v1.0.0").unwrap();
            git::run(&colleague, &["push", "-q", "origin", "HEAD:refs/heads/main"]).unwrap();
        }
    };
    let (commit, _) = publish_into_clone(&clone, &release([1, 0, 0]), &mut colleague_pushes).unwrap();
    assert_eq!(pushes, 2, "la publication a été rejouée une fois");
    assert_eq!(remote_log(&remote), ["Publication du module Suivi v1.0.0", "Publication du module Autre v1.0.0"]);
    assert_eq!(git::run(Path::new(&remote), &["rev-parse", "main"]).unwrap(), commit);
    assert_eq!(catalog_ids(&clone), ["autre", "suivi"]);

    // Distant devenu inaccessible : l’envoi échoue et le clone revient à l’état du distant connu.
    fs::rename(&remote, root.path().join("ailleurs.git")).unwrap();
    let error = call(
        &state,
        "marketplace.publish",
        json!({ "module": "suivi", "marketplace": "equipe", "version": "1.1.0", "notes": "" }),
    )
    .await
    .unwrap_err();
    assert!(error.message.contains("introuvable"), "{}", error.message);
    assert!(publish_into_clone(&clone, &release([1, 1, 0]), &mut || {}).is_err());
    align(&clone).unwrap();
    assert_eq!(git::run(&clone, &["rev-parse", "HEAD"]).unwrap(), commit);
    assert!(!git::has_changes(&clone).unwrap());
    let history = fs::read_to_string(clone.join("suivi").join(CHANGELOG)).unwrap();
    assert_eq!(changelog_entries(&history).len(), 1, "la version qui n’est pas partie n’a laissé aucune note");
    let listed = call(&state, "marketplace.refresh", json!({})).await.unwrap();
    assert!(listed[0]["error"].as_str().is_some_and(|message| message.contains("introuvable")));
    assert!(call(&state, "marketplace.refresh", json!({ "id": "equipe" })).await.is_err());
}

#[tokio::test]
async fn explains_an_unreachable_repository_and_keeps_nothing_of_it() {
    let root = tempfile::tempdir().unwrap();
    let (state, _space) = desk(root.path(), "poste");
    let missing = root.path().join("absent.git").to_string_lossy().to_string();
    let error = call(&state, "marketplace.add", json!({ "url": missing })).await.unwrap_err();
    assert!(error.message.starts_with("Dépôt introuvable"), "{}", error.message);
    assert!(error.detail.is_some(), "la sortie de git reste consultable");
    let with_token = call(&state, "marketplace.add", json!({ "url": "https://camille:motdepasse@exemple.fr/modules.git" }));
    assert!(with_token.await.unwrap_err().message.contains("mot de passe"));
    assert_eq!(call(&state, "marketplace.list", json!({})).await.unwrap(), json!([]));
    let leftovers = fs::read_dir(state.data_dir.join("marketplaces")).map(|entries| entries.count()).unwrap_or(0);
    assert_eq!(leftovers, 0, "aucun clone partiel");
    assert!(handle(&state, "space.snapshot", &json!({})).await.is_none(), "les autres commandes ne sont pas les siennes");
}

/// Un marketplace servi en HTTPS sous un certificat d’autorité privée (celle d’une entreprise) : git le refuse
/// avec ses propres certificats, Alfred dit pourquoi, puis le clone passe dès que l’autorité est parmi les
/// racines du système. Un `http.sslCAInfo` réglé par l’utilisateur est respecté, même s’il échoue. Demande
/// openssl et python3.
#[cfg(unix)]
#[test]
fn a_marketplace_behind_a_private_authority_goes_through_the_system_roots() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let run = |program: &str, args: &[&str]| {
        Command::new(program).args(args).current_dir(d).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    fs::write(d.join("ext.cnf"), "subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid,issuer\n").unwrap();
    let made = run("openssl", &["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-days", "2", "-subj", "/CN=Autorite privee de test", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign"])
        && run("openssl", &["req", "-newkey", "rsa:2048", "-nodes", "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=127.0.0.1"])
        && run("openssl", &["x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-out", "server.pem", "-days", "2", "-extfile", "ext.cnf"])
        && run("openssl", &["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);
    if !made {
        eprintln!("openssl indisponible : test sauté");
        return;
    }
    // Le dépôt, servi en HTTP « simple » (fichiers statiques) : pas besoin de git http-backend.
    let source = d.join("source");
    fs::create_dir_all(&source).unwrap();
    git::init(&source).unwrap();
    fs::write(source.join("README.md"), "Marketplace\n").unwrap();
    commit_clone(&source, "Premier commit").unwrap();
    assert!(run("git", &["clone", "--quiet", "--bare", "source", "depot.git"]) && run("git", &["-C", "depot.git", "update-server-info"]));
    let server_script = r#"
import http.server, ssl, functools
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=".")
handler.log_message = lambda self, *a: None
httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain("server.pem", "server.key")
httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
print(httpd.server_address[1], flush=True)
httpd.serve_forever()
"#;
    let Ok(mut server) = Command::new("python3").args(["-c", server_script]).current_dir(d).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        eprintln!("python3 indisponible : test sauté");
        return;
    };
    let mut port = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(server.stdout.take().unwrap()), &mut port).unwrap();
    let url = format!("https://127.0.0.1:{}/depot.git", port.trim());

    // Racines du système sans l’autorité : refus, dit en français, après l’essai des racines exportées.
    let refused = clone_into(&url, &d.join("refuse")).unwrap_err();
    assert!(refused.message.starts_with("Le certificat de 127.0.0.1 n’est pas reconnu (clonage)"), "{}", refused.message);
    assert!(!d.join("refuse").exists());

    // L’entreprise a installé son autorité sur le poste : les racines exportées suffisent.
    git_network::TEST_ROOTS.lock().unwrap().push(fs::read(d.join("ca.der")).unwrap());
    let clone = d.join("clone");
    let cloned = clone_into(&url, &clone);
    let fetched = cloned.as_ref().ok().map(|_| fetch_and_align(&clone));
    // Un réglage de l’utilisateur l’emporte, même faux : Alfred n’essaie pas ses racines par-dessus.
    let wrong = d.join("autre.pem");
    assert!(run("openssl", &["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "autre.key", "-out", "autre.pem", "-days", "2", "-subj", "/CN=Autre autorite"]));
    git::run(&clone, &["config", "http.sslCAInfo", &wrong.to_string_lossy()]).ok();
    let respected = fetch_and_align(&clone);
    git_network::TEST_ROOTS.lock().unwrap().clear();
    git_network::remember(0, false);
    let _ = server.kill();
    cloned.unwrap();
    fetched.unwrap().unwrap();
    assert!(clone.join("README.md").exists());
    let error = respected.unwrap_err();
    assert_eq!(error.detail.unwrap()["certificates"], "réglage git de l’utilisateur");
}

/// Ce qu’un git tué laisse dans un clone ne bloque plus le rafraîchissement : un verrou ancien est retiré, un
/// clone illisible (verrou récent, `HEAD` cassée) est refait à neuf. Un serveur injoignable ne fait rien refaire
/// et dit pourquoi, après un second essai.
#[test]
fn a_clone_left_broken_by_an_interrupted_git_is_repaired() {
    let root = tempfile::tempdir().unwrap();
    let d = root.path();
    let source = d.join("source");
    fs::create_dir_all(&source).unwrap();
    git::init(&source).unwrap();
    let publish = |text: &str| {
        fs::write(source.join("README.md"), text).unwrap();
        commit_clone(&source, text).unwrap();
        git::run(&source, &["push", "-q", "--force", "../remote.git", "HEAD:refs/heads/main"]).unwrap();
    };
    git::run(d, &["init", "-q", "--bare", "-b", "main", "remote.git"]).unwrap();
    publish("un");
    let url = d.join("remote.git").to_string_lossy().to_string();
    let clone = d.join("marketplaces").join("equipe");
    sync_clone(&clone, &url).unwrap();
    let readme = || fs::read_to_string(clone.join("README.md")).unwrap();

    // Verrou orphelin sur la réf suivie, vieux de dix minutes : retiré, puis le fetch passe.
    publish("deux");
    let lock = clone.join(".git").join("refs").join("remotes").join("origin").join("main.lock");
    fs::write(&lock, "").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    fs::File::options().write(true).open(&lock).unwrap().set_modified(old).unwrap();
    fetch_and_align(&clone).unwrap();
    assert_eq!(readme(), "deux");
    assert!(!lock.exists());

    // Verrou tout frais (git peut-être encore en cours) : jamais retiré, mais le clone d’un marketplace est
    // refait à côté puis remplace l’ancien.
    publish("trois");
    fs::write(&lock, "").unwrap();
    assert!(fetch_and_align(&clone).is_err(), "un verrou récent n’est pas retiré");
    sync_clone(&clone, &url).unwrap();
    assert_eq!(readme(), "trois");
    assert!(!lock.exists());

    // HEAD du clone cassée : refait à neuf.
    publish("quatre");
    fs::write(clone.join(".git").join("HEAD"), "n’importe quoi").unwrap();
    sync_clone(&clone, &url).unwrap();
    assert_eq!(readme(), "quatre");
    let leftovers: Vec<_> = fs::read_dir(clone.parent().unwrap()).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert_eq!(leftovers, ["equipe"], "aucun clone intermédiaire laissé");

    // Serveur injoignable : rien n’est refait, et la cause est dite.
    git::run(&clone, &["remote", "set-url", "origin", "https://127.0.0.1:9/remote.git"]).unwrap();
    let error = sync_clone(&clone, &url).unwrap_err();
    assert!(error.message.starts_with("127.0.0.1 est injoignable (rafraîchissement)."), "{}", error.message);
    assert_eq!(readme(), "quatre", "le clone est gardé");
}

/// Le vrai marketplace public, par le réseau : `cargo test -- --ignored alfred_place`.
#[test]
#[ignore = "réseau"]
fn alfred_place_is_cloned_and_refreshed() {
    let dir = tempfile::tempdir().unwrap();
    let clone = dir.path().join("alfred.place");
    clone_into("https://github.com/NeKeR53/alfred.place", &clone).unwrap();
    fetch_and_align(&clone).unwrap();
    assert!(remote_branch(&clone).is_some());
}

#[test]
fn spots_local_paths_and_secrets_without_crying_wolf() {
    let flagged = [
        "const dossier = \"/Users/camille/Projets\";",
        "open(\"C:\\\\Users\\\\Camille\\\\export.csv\")",
        "chemin: C:\\Users\\camille\\notes.txt",
        "-----BEGIN RSA PRIVATE KEY-----",
        "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
        "\"clientSecret\": \"9f8e7d6c5b4a3210\"",
        "password = 'correct-horse-battery'",
        "const cle = \"ghp_0123456789abcdefghijABCDEFGHIJ\";",
    ];
    for line in flagged {
        assert_eq!(scan_line(line, &[]).len(), 1, "{line}");
    }
    let innocent = [
        "fetch(\"https://api.exemple.fr/Users/12\")",
        "const route = `${base}/Users/${id}`;",
        "tokenUrl: \"https://auth.exemple.fr/oauth/token\",",
        "headers.Authorization = `Bearer ${token}`;",
        "\"token\": { \"type\": \"string\", \"description\": \"Jeton du service\" }",
        "password: \"Mot de passe du compte\",",
        "if (token === \"aucun-jeton-defini\") return;",
        "<input type=\"password\" autoComplete=\"current-password\" />",
        "className=\"task-list-item-with-a-long-name\"",
    ];
    for line in innocent {
        assert_eq!(scan_line(line, &[]), Vec::<&str>::new(), "{line}");
    }
    assert_eq!(scan_line("racine = \"/srv/espaces/demo\"", &["/srv/espaces/demo".to_string()]).len(), 1);

    assert_eq!(parse_version("v1.2"), Some([1, 2, 0]));
    assert_eq!(parse_version("1.2.3-beta"), None);
    assert!(is_newer("1.10.0", "1.9.9") && !is_newer("1.0.0", "1.0.0"));
    let log = with_new_entry(&with_new_entry("", "1.0.0", "Début."), "1.1.0", "Suite.");
    let entries = changelog_entries(&log);
    assert_eq!(entries, [("1.1.0".to_string(), "Suite.".to_string()), ("1.0.0".to_string(), "Début.".to_string())]);
}

/// Un module `x-ajouts` lit les tables de `x` : c’est un accès, affiché avant l’installation comme les autres.
#[test]
fn reading_another_module_s_data_is_an_access_shown_before_install() {
    let extension = ModuleManifest { id: "banque-ajouts".into(), ..ModuleManifest::default() };
    let listed = accesses(&extension);
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].kind, listed[0].id.as_str()), ("tables", "banque"));
    assert_eq!(describe(&extension)["extends"], json!("banque"));
    assert!(accesses(&ModuleManifest { id: "banque".into(), ..ModuleManifest::default() }).is_empty());
}

/// Un module qui en utilise un autre l’installe avec lui (masqué), le met à jour avec lui, et le protège.
#[tokio::test]
async fn installs_updates_and_protects_the_modules_a_module_requires() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (author, author_space) = desk(root.path(), "auteur");
    for label in ["CRM", "Devis"] {
        let page = author_space
            .place_page("Liste", None, "", &PlaceTarget::Menu { label: label.into(), icon: None, color: None, hidden_by_default: false }, None)
            .unwrap();
        fs::write(&page.file, PAGE).unwrap();
    }
    let require = |min: &str| {
        let mut devis = author_space.module("devis").unwrap();
        devis.requires = vec![crate::space::Requirement { module: "crm".into(), min_version: Some(min.into()) }];
        author_space.write_module(&devis).unwrap();
        git::commit_all(&author_space.root, "Dépendance").unwrap();
    };
    require("1.0.0");
    call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let publish = |module: &str, version: &str| {
        let author = author.clone();
        let args = json!({ "module": module, "marketplace": "equipe", "version": version, "notes": "" });
        async move { call(&author, "marketplace.publish", args).await }
    };

    // La dépendance doit être publiée d’abord.
    let blocked = publish("devis", "1.0.0").await.unwrap_err();
    assert!(blocked.message.contains("dépendance"), "{}", blocked.message);
    publish("crm", "1.0.0").await.unwrap();
    publish("devis", "1.0.0").await.unwrap();

    // Le catalogue annonce la dépendance et ce que l’installation en fera.
    let (reader, reader_space) = desk(root.path(), "lecteur");
    call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
    let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
    let devis = catalog.as_array().unwrap().iter().find(|entry| entry["id"] == "devis").unwrap();
    assert_eq!(devis["dependencies"], json!([{ "module": "crm", "name": "CRM", "action": "install", "version": "1.0.0" }]));
    assert_eq!(devis["requires"][0]["module"], "crm");
    assert!(accesses(&author_space.module("devis").unwrap()).iter().any(|access| access.kind == "module"));

    // Installer « devis » installe « crm », masqué du menu, dans le même enregistrement.
    let installed =
        call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "devis" })).await.unwrap();
    assert_eq!(installed["dependencies"][0]["module"], "crm");
    let lock = module_lock::read(&reader_space.root).unwrap();
    assert_eq!((lock.modules["crm"].origin.as_ref().unwrap().version.as_str(), lock.modules["devis"].origin.as_ref().unwrap().version.as_str()), ("1.0.0", "1.0.0"));
    let snapshot = reader_space.snapshot().unwrap();
    assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
    let crm = snapshot.modules.iter().find(|module| module.id == "crm").unwrap();
    assert!(crm.hidden && crm.read_only);
    assert!(snapshot.sections.iter().find(|section| section.module == "crm").unwrap().hidden);
    assert!(!snapshot.sections.iter().find(|section| section.module == "devis").unwrap().hidden);

    // « crm » ne se désinstalle pas tant que « devis » s’en sert.
    let refused = call(&reader, "marketplace.uninstall", json!({ "module": "crm", "deleteData": false })).await.unwrap_err();
    assert!(refused.message.contains("« Devis »"), "{}", refused.message);

    // Une nouvelle version de « devis » qui demande un « crm » plus récent le met à jour avec elle.
    publish("crm", "1.1.0").await.unwrap();
    require("1.1.0");
    publish("devis", "1.1.0").await.unwrap();
    let updates = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
    let entry = updates.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
    assert_eq!(entry["dependencies"][0]["action"], "update");
    // Le plan de « Tout mettre à jour » ne montre que « devis » : « crm » vient avec lui.
    let plan = call(&reader, "marketplace.updatePlan", json!({})).await.unwrap();
    assert_eq!(plan["update"].as_array().unwrap().len(), 1, "{plan}");
    assert_eq!(plan["update"][0]["module"], "devis");
    let all = call(&reader, "marketplace.updateAll", json!({ "modules": [{ "module": "devis", "version": "1.1.0" }] }))
        .await
        .unwrap();
    assert_eq!(all["updated"][0]["dependencies"][0]["module"], "crm", "{all}");
    assert_eq!(reader_space.module("crm").unwrap().version, "1.1.0");
    assert_eq!(reader_space.module("crm").unwrap().origin.unwrap().version, "1.1.0");
    assert!(reader_space.snapshot().unwrap().modules.iter().find(|module| module.id == "crm").unwrap().hidden);

    // Une fois « devis » parti, « crm » se désinstalle et son réglage d’affichage disparaît avec lui.
    call(&reader, "marketplace.uninstall", json!({ "module": "devis", "deleteData": false })).await.unwrap();
    call(&reader, "marketplace.uninstall", json!({ "module": "crm", "deleteData": false })).await.unwrap();
    assert!(reader_space.manifest().unwrap().layout.overrides.is_empty());
}
#[tokio::test(flavor = "multi_thread")]
async fn the_update_policy_decides_what_applies_by_itself() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (author, author_space) = desk(root.path(), "auteur");
    let page = author_space
        .place_page("Liste", None, "", &PlaceTarget::Menu { label: "CRM".into(), icon: None, color: None, hidden_by_default: false }, None)
        .unwrap();
    fs::write(&page.file, PAGE).unwrap();
    git::commit_all(&author_space.root, "CRM").unwrap();
    call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let publish = |version: &str| {
        let author = author.clone();
        let args = json!({ "module": "crm", "marketplace": "equipe", "version": version, "notes": "" });
        async move { call(&author, "marketplace.publish", args).await.unwrap() }
    };
    publish("1.0.0").await;
    let (reader, space) = desk(root.path(), "lecteur");
    call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
    call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "crm" })).await.unwrap();
    let auto = |state: &Arc<AppState>| {
        let state = state.clone();
        async move { tokio::task::spawn_blocking(move || auto_update(&state)).await.unwrap().unwrap() }
    };
    let version = || space.module("crm").unwrap().origin.unwrap().version;
    let edit_page = |text: &str| {
        fs::write(&page.file, PAGE.replace("</", &format!("{text}</"))).unwrap();
        git::commit_all(&author_space.root, text).unwrap();
    };

    // Manuelle par défaut : la nouvelle version est signalée, rien ne s’applique seul.
    edit_page("v1.1");
    publish("1.1.0").await;
    let manual = auto(&reader).await;
    assert!(manual["applied"].as_array().unwrap().is_empty(), "{manual}");
    assert_eq!(version(), "1.0.0");

    // Le marketplace passe en Automatique : sans fonction changée, la mise à jour passe seule, au journal, et sa
    // version d’avant est gardée.
    crate::entry::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "marketplace", "kind": "modules", "id": "marketplace", "policy": "auto" })).await.unwrap();
    let applied = auto(&reader).await;
    assert_eq!(applied["applied"][0]["to"], "1.1.0", "{applied}");
    assert_eq!(version(), "1.1.0");
    let journal = {
        let db = reader.app_db.lock().unwrap();
        app_db::read_journal(&db, &space.root.to_string_lossy(), Some("module"), 10).unwrap()
    };
    assert!(format!("{journal:?}").contains("v1.0.0 → v1.1.0"), "{journal:?}");

    // Une fonction ajoutée : même en Automatique, la mise à jour attend l’accord.
    let mut manifest = author_space.module("crm").unwrap();
    manifest.functions.push(FunctionDecl { id: "compter".into(), description: "Compte".into(), ..FunctionDecl::default() });
    author_space.write_module(&manifest).unwrap();
    fs::create_dir_all(author_space.module_dir("crm").join("functions")).unwrap();
    fs::write(author_space.function_file("crm", "compter"), "export default async function compter() {\n  return 3;\n}\n").unwrap();
    git::commit_all(&author_space.root, "Fonction").unwrap();
    publish("1.2.0").await;
    let waiting = auto(&reader).await;
    assert!(waiting["applied"].as_array().unwrap().is_empty(), "{waiting}");
    assert_eq!(waiting["waiting"][0]["module"], "crm");
    assert!(waiting["waiting"][0]["approval"].to_string().contains("compter"), "{waiting}");
    assert_eq!(version(), "1.1.0");
    let updates = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(updates[0]["policy"], "auto");
    assert_eq!(updates[0]["rollback"], true);

    // Retour à la version d’avant : 1.0.0 revient ; le module passe en Manuelle pour ne pas repartir seul.
    call(&reader, "marketplace.rollback", json!({ "module": "crm" })).await.unwrap();
    assert_eq!(version(), "1.0.0");
    assert!(!locally_modified(&space, "crm", &space.module("crm").unwrap().origin.unwrap()));
    let policies = crate::entry::dispatch::dispatch(reader.clone(), "updatePolicy.get", json!({})).await.unwrap();
    assert_eq!(policies["modules"]["crm"], "manual", "{policies}");

    // Bloquée : le module est figé, rien ne s’applique, même avec un marketplace en Automatique.
    crate::entry::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "module", "id": "crm", "policy": "blocked" })).await.unwrap();
    assert!(space.module("crm").unwrap().origin.unwrap().pinned);
    let blocked = auto(&reader).await;
    assert!(blocked["applied"].as_array().unwrap().is_empty() && blocked["waiting"].as_array().unwrap().is_empty(), "{blocked}");
    assert_eq!(version(), "1.0.0");

    // Une nouvelle version majeure (version de module.json) : même en Automatique, elle attend l’accord.
    crate::entry::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "module", "id": "crm", "policy": "auto" })).await.unwrap();
    edit_page("v2");
    publish("2.0.0").await;
    let major = auto(&reader).await;
    assert!(major["applied"].as_array().unwrap().is_empty(), "{major}");
    assert_eq!(major["waiting"][0]["approval"][0], "nouvelle version majeure 2.0.0", "{major}");
    let listed = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!((listed[0]["available"].as_str(), listed[0]["major"].as_bool()), (Some("2.0.0"), Some(true)));
    assert!(is_major_step("0.5.0", "0.4.2") && !is_major_step("1.9.0", "1.0.0"), "comme une plage ^");

    // Un marketplace injoignable : la vérification ne casse rien, le module installé reste listé.
    crate::entry::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "module", "id": "crm", "policy": null })).await.unwrap();
    fs::rename(&remote, root.path().join("parti.git")).unwrap();
    let unreachable = auto(&reader).await;
    assert!(unreachable["applied"].as_array().unwrap().is_empty(), "{unreachable}");
    let listed = call(&reader, "marketplace.updates", json!({})).await.unwrap();
    assert_eq!(listed[0]["module"], "crm");
    assert!(load(&reader).unwrap()[0].error.is_some());
}

/// Une dépendance suit les versions mineures et correctifs de son marketplace, jamais une nouvelle majeure tant
/// qu’un module de l’espace de travail demande l’ancienne ; le module publié reste celui de son auteur.
#[tokio::test]
async fn dependencies_follow_minor_versions_but_never_cross_a_major_one() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (author, author_space) = desk(root.path(), "auteur");
    for label in ["CRM", "Devis"] {
        let page = author_space
            .place_page("Liste", None, "", &PlaceTarget::Menu { label: label.into(), icon: None, color: None, hidden_by_default: false }, None)
            .unwrap();
        fs::write(&page.file, PAGE).unwrap();
    }
    let mut devis = author_space.module("devis").unwrap();
    devis.requires = vec![crate::space::Requirement { module: "crm".into(), min_version: None }];
    author_space.write_module(&devis).unwrap();
    git::commit_all(&author_space.root, "Dépendance").unwrap();
    call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    let publish = |module: &str, version: &str| {
        let author = author.clone();
        let args = json!({ "module": module, "marketplace": "equipe", "version": version, "notes": "" });
        async move { call(&author, "marketplace.publish", args).await }
    };
    publish("crm", "1.0.0").await.unwrap();
    publish("devis", "1.0.0").await.unwrap();

    // La publication fixe la version de la dépendance testée ici, et l’espace de l’auteur s’en souvient.
    let devis = author_space.module("devis").unwrap();
    assert_eq!(devis.requires[0].min_version.as_deref(), Some("1.0.0"));
    assert_eq!(devis.published.len(), 1);
    assert_eq!((devis.published[0].marketplace.as_str(), devis.published[0].version.as_str()), (remote.as_str(), "1.0.0"));
    let shared = fs::read_to_string(clone_dir(&author, "equipe").join("devis").join(MODULE_FILE)).unwrap();
    assert!(!shared.contains("published"), "les publications ne se publient pas");
    assert!(shared.contains("\"minVersion\": \"1.0.0\""), "{shared}");
    let catalog = call(&author, "marketplace.modules", json!({ "id": "equipe" })).await.unwrap();
    let own = catalog.as_array().unwrap().iter().find(|entry| entry["id"] == "devis").unwrap();
    assert_eq!(own["conflict"], false, "son propre module n’est pas un conflit");
    assert_eq!(own["own"]["version"], "1.0.0");
    let publications = call(&author, "marketplace.publications", json!({})).await.unwrap();
    let entry = publications.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
    assert_eq!((entry["marketplace"].as_str(), entry["modified"].as_bool()), (Some("equipe"), Some(false)));
    fs::write(author_space.page_file("devis", "liste"), format!("{PAGE}// retouche\n")).unwrap();
    git::commit_all(&author_space.root, "Retouche").unwrap();
    let publications = call(&author, "marketplace.publications", json!({})).await.unwrap();
    let entry = publications.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
    assert_eq!(entry["modified"], true, "modifié depuis sa publication");
    // La proposition de version nomme ce qui a changé.
    let info = call(&author, "marketplace.suggestVersion", json!({ "module": "devis", "marketplace": "equipe" })).await.unwrap();
    assert_eq!((&info["changedFiles"], info["version"].as_str()), (&json!(["pages/liste.tsx"]), Some("1.0.1")));

    let (reader, reader_space) = desk(root.path(), "lecteur");
    call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
    call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "devis" })).await.unwrap();

    // Un correctif de la dépendance arrive avec la mise à jour du module qui l’utilise.
    publish("crm", "1.0.1").await.unwrap();
    publish("devis", "1.0.1").await.unwrap();
    let updates = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
    let devis_update = updates.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
    assert_eq!(devis_update["dependencies"], json!([{ "module": "crm", "name": "CRM", "action": "update", "version": "1.0.1" }]));
    call(&reader, "marketplace.update", json!({ "module": "devis" })).await.unwrap();
    assert_eq!(reader_space.module("crm").unwrap().version, "1.0.1");

    // Une nouvelle majeure de la dépendance reste signalée, mais bloquée : « devis » demande la v1.
    publish("crm", "2.0.0").await.unwrap();
    let updates = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
    let crm_update = updates.as_array().unwrap().iter().find(|entry| entry["module"] == "crm").unwrap();
    assert_eq!(crm_update["available"], "2.0.0");
    assert!(crm_update["blocked"].as_str().unwrap().contains("« Devis » demande"), "{crm_update}");
    let refused = call(&reader, "marketplace.update", json!({ "module": "crm" })).await.unwrap_err();
    assert!(refused.message.contains("nouvelle version majeure"), "{}", refused.message);
    let all = call(&reader, "marketplace.updateAll", json!({})).await.unwrap();
    assert_eq!((all["updated"].as_array().unwrap().len(), all["failed"].as_array().unwrap().len()), (0, 0));
    let plan = call(&reader, "marketplace.updatePlan", json!({})).await.unwrap();
    assert_eq!(plan["blocked"][0]["module"], "crm", "{plan}");
    assert_eq!(reader_space.module("crm").unwrap().version, "1.0.1");

    // Le marketplace ne tient que la dernière version de chaque module : un « devis » pour la v1 ne s’y publie
    // plus, et le dit.
    let blocked = publish("devis", "1.0.2").await.unwrap_err();
    assert!(blocked.message.contains("dépendance"), "{}", blocked.message);
}

/// Un espace de travail ne s’ouvre pas sur un marketplace, et un marketplace ne se branche pas sur un espace.
#[tokio::test]
async fn a_workspace_and_a_marketplace_stay_apart() {
    let root = tempfile::tempdir().unwrap();
    let remote = bare_remote(root.path());
    let (author, author_space) = desk(root.path(), "auteur");
    author_module(&author_space);
    call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
    call(&author, "marketplace.publish", json!({ "module": "suivi", "marketplace": "equipe", "version": "1.0.0" }))
        .await
        .unwrap();

    let clone = clone_dir(&author, "equipe");
    assert!(refuse_as_workspace(&author, &clone).is_err(), "le clone d’Alfred");
    let checkout = root.path().join("copie");
    git::run(root.path(), &["clone", "-q", &remote, &checkout.to_string_lossy()]).unwrap();
    let refused = refuse_as_workspace(&author, &checkout).unwrap_err();
    assert!(refused.message.contains("pas un espace de travail"), "{}", refused.message);
    assert!(refuse_as_workspace(&author, Path::new(&remote)).unwrap_err().message.contains("dépôt git nu"));
    assert!(refuse_as_workspace(&author, &author_space.root).is_ok());
    assert!(refuse_as_workspace(&author, &root.path().join("nouveau")).is_ok());

    let space_url = author_space.root.to_string_lossy().to_string();
    let refused = call(&author, "marketplace.add", json!({ "url": space_url })).await.unwrap_err();
    assert!(refused.message.contains("espace de travail"), "{}", refused.message);
    assert_eq!(call(&author, "marketplace.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
}
