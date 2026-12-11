//! Module au-dessus d’un skill. Un skill reste un skill : son dossier (`<espace>/skills/<nom>/`) ne change pas, et
//! l’agent le lit toujours par son `SKILL.md`. Un module peut s’appuyer sur un seul skill (`"skill": "<nom>"` dans
//! `module.json`) : il lui apporte ce qu’Alfred garde pour la sécurité, et rien d’autre. Les comptes et le coffre
//! (les besoins du skill deviennent des clients du module), les accords (consentements), le journal, et les tests.
//! Des pages peuvent ensuite se construire sur ce module.
//!
//! Le skill décrit ce qu’il expose dans un fichier facultatif, `alfred.skill.json`, à côté de son `SKILL.md` :
//! - `functions` : la forme des fonctions de `module.json` (id, description, input, output, effect, tests…), avec
//!   `runtime` bash, pwsh ou python, et `file` (chemin dans le dossier du skill ; par défaut `scripts/<id>.<ext>`) ;
//! - `python` : `requirements` et `version`, comme dans `module.json` ;
//! - `needs` : `[{ id, label, help, optional }]`, les services dont le skill a besoin.
//!
//! À la lecture du module (`Space::module`), ces fonctions et ces besoins s’ajoutent en mémoire au manifeste, sans
//! jamais être écrits dans `module.json` (`stripped`). Les fonctions s’appellent alors `<module>/<fonction>` et passent
//! par l’exécuteur des scripts (`functions::call_script`) : même journal, mêmes accords, même environnement Python, le
//! dossier du skill comme dossier courant. Un script ne reçoit aucun secret : il joint ses services par le pont du
//! SDK (`import alfred`), avec les comptes du module. Un skill absent ou un `alfred.skill.json` illisible est signalé
//! par `check` (`problems`), jamais par une panne.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::skills::SKILLS_DIR;
use crate::space::{valid_id, ClientNeed, FunctionDecl, ModuleManifest, PythonDecl, SetupDecl, Space};

/// Fichier facultatif d’un skill qui décrit ce qu’il expose à un module.
pub const SKILL_MANIFEST: &str = "alfred.skill.json";

/// Ce que le skill apporte au module, gardé en mémoire avec le manifeste (jamais écrit).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkillLink {
    /// Dossier du skill : dossier courant de ses fonctions.
    pub dir: PathBuf,
    /// Fonction ajoutée → fichier de son script.
    pub files: BTreeMap<String, PathBuf>,
    /// Besoins ajoutés comme clients du module.
    pub clients: Vec<String>,
    /// L’environnement Python vient du skill.
    pub python: bool,
    /// Problèmes à signaler (`check`) : skill absent, fichier illisible, fonction refusée.
    pub problems: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SkillManifest {
    functions: Vec<SkillFunction>,
    python: PythonDecl,
    needs: Vec<SkillNeed>,
    #[serde(flatten)]
    unknown: serde_json::Map<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
struct SkillFunction {
    #[serde(flatten)]
    decl: FunctionDecl,
    #[serde(default)]
    file: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SkillNeed {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

impl SkillNeed {
    fn client(&self) -> ClientNeed {
        ClientNeed {
            id: self.id.clone(),
            label: if self.label.is_empty() { self.id.clone() } else { self.label.clone() },
            help: self.help.clone(),
            optional: self.optional,
            ..ClientNeed::default()
        }
    }
}

/// Dossier d’un skill de l’espace, s’il existe (un `SKILL.md`, vrai fichier).
pub fn skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = root.join(SKILLS_DIR).join(name);
    let file = dir.join("SKILL.md");
    (valid_id(name) && fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file())).then_some(dir)
}

/// Chemin relatif sûr dans le dossier du skill : ni absolu, ni `..`.
fn inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    let safe = !relative.is_empty() && path.components().all(|component| matches!(component, Component::Normal(_)));
    safe.then(|| dir.join(path))
}

/// Ajoute au manifeste, en mémoire, les fonctions, besoins et paquets Python du skill qu’il désigne.
pub fn merge(root: &Path, manifest: &mut ModuleManifest) {
    let Some(name) = manifest.skill.clone() else { return };
    let mut link = SkillLink::default();
    let Some(dir) = skill_dir(root, &name) else {
        link.problems.push(format!(
            "Le skill « {name} » est introuvable dans l’espace de travail (skills/{name}/SKILL.md) : ses fonctions ne sont pas disponibles. Importer le skill, ou retirer `skill` du module."
        ));
        manifest.skill_link = Some(link);
        return;
    };
    link.dir = dir.clone();
    let path = dir.join(SKILL_MANIFEST);
    let declared = match fs::read_to_string(&path) {
        Err(_) => SkillManifest::default(),
        Ok(text) => match serde_json::from_str::<SkillManifest>(&text) {
            Ok(declared) => declared,
            Err(error) => {
                link.problems.push(format!("{SKILL_MANIFEST} du skill « {name} » illisible : {error}"));
                SkillManifest::default()
            }
        },
    };
    for field in declared.unknown.keys() {
        link.problems.push(format!(
            "{SKILL_MANIFEST} du skill « {name} » : champ inconnu « {field} » (attendus : functions, python, needs)."
        ));
    }
    for SkillFunction { mut decl, file } in declared.functions {
        let id = decl.id.clone();
        if !valid_id(&id) {
            link.problems.push(format!("Skill « {name} » : identifiant de fonction invalide « {id} »."));
            continue;
        }
        if !decl.runtime.is_script() {
            link.problems.push(format!(
                "Skill « {name} », fonction « {id} » : `runtime` bash, pwsh ou python attendu (une fonction de skill est un script)."
            ));
            continue;
        }
        if manifest.functions.iter().any(|existing| existing.id == id) {
            link.problems.push(format!(
                "Skill « {name} », fonction « {id} » : le module déclare déjà une fonction de ce nom, c’est la sienne qui compte."
            ));
            continue;
        }
        let relative = file.unwrap_or_else(|| format!("scripts/{id}.{}", decl.runtime.extension()));
        let Some(script) = inside(&dir, &relative) else {
            link.problems.push(format!(
                "Skill « {name} », fonction « {id} » : `file` doit rester dans le dossier du skill (« {relative} »)."
            ));
            continue;
        };
        // Le noyau Python garde un état entre deux appels dans le dossier du module : pas pour un skill.
        decl.kernel = false;
        link.files.insert(id, script);
        manifest.functions.push(decl);
    }
    for need in declared.needs {
        if !valid_id(&need.id) {
            link.problems.push(format!("Skill « {name} » : identifiant de besoin invalide « {} ».", need.id));
        } else if !manifest.clients.iter().any(|client| client.id == need.id) {
            link.clients.push(need.id.clone());
            manifest.clients.push(need.client());
        }
    }
    if !declared.python.is_empty() {
        if manifest.python.is_empty() {
            manifest.python = declared.python;
            link.python = true;
        } else {
            link.problems.push(format!(
                "Skill « {name} » : le module déclare son propre `python`, celui du skill est ignoré."
            ));
        }
    }
    manifest.skill_link = Some(link);
}

/// Le manifeste tel qu’il s’écrit dans `module.json` : sans ce que le skill y a ajouté en mémoire.
pub fn stripped(manifest: &ModuleManifest) -> std::borrow::Cow<'_, ModuleManifest> {
    let Some(link) = &manifest.skill_link else { return std::borrow::Cow::Borrowed(manifest) };
    let mut written = manifest.clone();
    written.functions.retain(|function| !link.files.contains_key(&function.id));
    written.clients.retain(|client| !link.clients.contains(&client.id));
    if link.python {
        written.python = PythonDecl::default();
    }
    written.skill_link = None;
    std::borrow::Cow::Owned(written)
}

/// Fichier d’une fonction apportée par un skill.
pub fn function_file(manifest: &ModuleManifest, function: &str) -> Option<PathBuf> {
    manifest.skill_link.as_ref()?.files.get(function).cloned()
}

/// Dossier courant d’une fonction : celui du skill pour une fonction du skill, sinon celui du module.
pub fn function_dir(space: &Space, manifest: &ModuleManifest, function: &str) -> PathBuf {
    match &manifest.skill_link {
        Some(link) if link.files.contains_key(function) => link.dir.clone(),
        _ => space.module_dir(&manifest.id),
    }
}

/// Problèmes du lien avec le skill, pour `check`.
pub fn problems(manifest: &ModuleManifest) -> Vec<String> {
    manifest.skill_link.as_ref().map(|link| link.problems.clone()).unwrap_or_default()
}

/// Modules de l’espace qui s’appuient sur ce skill.
pub fn modules_of(space: &Space, skill: &str) -> Vec<String> {
    space
        .module_ids()
        .into_iter()
        .filter(|id| module_skill(space, id).as_deref() == Some(skill))
        .collect()
}

/// Champ `skill` d’un `module.json`, lu sans le reste (ni verrou, ni skill).
fn module_skill(space: &Space, id: &str) -> Option<String> {
    let text = fs::read_to_string(space.module_dir(id).join("module.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value.get("skill")?.as_str().map(str::to_string)
}

/// Lien de chaque skill vers les modules qui s’appuient sur lui, pour la liste des skills.
pub fn modules_by_skill(space: &Space) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in space.module_ids() {
        if let Some(skill) = module_skill(space, &id) {
            map.entry(skill).or_default().push(id);
        }
    }
    map
}

/// « Créer un module pour ce skill » : écrit `modules/<id>/module.json` (nom, description, skill, besoins comme
/// clients, texte d’accueil), sans page. Refusé si un module s’appuie déjà sur ce skill. Rend l’identifiant.
pub fn create_module(space: &Space, skill: &str) -> AppResult<String> {
    let dir = skill_dir(&space.root, skill)
        .ok_or_else(|| AppError::new(format!("Le skill « {skill} » n’est pas dans l’espace de travail.")))?;
    if let Some(existing) = modules_of(space, skill).into_iter().next() {
        return Err(AppError::new(format!("Le module « {existing} » s’appuie déjà sur le skill « {skill} ».")));
    }
    let head = fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default();
    let description = crate::composer::header_description(&head).unwrap_or_default();
    let declared: SkillManifest = fs::read_to_string(dir.join(SKILL_MANIFEST))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let id = space.unique_module_id(&crate::space::slug(skill));
    let functions: Vec<String> = declared.functions.iter().map(|function| function.decl.id.clone()).collect();
    let mut welcome = format!(
        "Ce module donne au skill « {skill} » ce qu’Alfred garde pour la sécurité : les comptes et le coffre, les accords, le journal et les tests."
    );
    if !functions.is_empty() {
        welcome.push_str(&format!(" Fonctions : {}.", functions.join(", ")));
    }
    if !declared.needs.is_empty() {
        welcome.push_str(" Ajoutez les comptes demandés : le script ne voit jamais les secrets.");
    }
    let manifest = ModuleManifest {
        id: id.clone(),
        name: skill.to_string(),
        version: "0.1.0".to_string(),
        description,
        skill: Some(skill.to_string()),
        clients: declared.needs.iter().filter(|need| valid_id(&need.id)).map(SkillNeed::client).collect(),
        setup: Some(SetupDecl { welcome }),
        ..ModuleManifest::default()
    };
    space.write_module(&manifest)?;
    // Un module sans page n’a pas de dossier `pages/` à garder.
    let pages = space.module_dir(&id).join("pages");
    if fs::read_dir(&pages).is_ok_and(|mut entries| entries.next().is_none()) {
        let _ = fs::remove_dir(&pages);
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::clients::testing::{invoke, test_state};

    /// Skill « bonjour » : un SKILL.md, un script Python et son `alfred.skill.json`.
    fn bonjour(root: &Path) -> PathBuf {
        let dir = root.join(SKILLS_DIR).join("bonjour");
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("SKILL.md"), "---\nname: bonjour\ndescription: Salue quelqu’un par son nom.\n---\n# Bonjour\n").unwrap();
        fs::write(
            dir.join("scripts/saluer.py"),
            "import json, os, sys\nentree = json.load(sys.stdin)\nprint(json.dumps({\"message\": \"Bonjour \" + entree[\"nom\"], \"dossier\": os.path.basename(os.getcwd()), \"secrets\": [k for k in os.environ if (\"TOKEN\" in k or \"KEY\" in k or \"SECRET\" in k) and not k.startswith(\"ALFRED_\")]}))\n",
        )
        .unwrap();
        fs::write(
            dir.join(SKILL_MANIFEST),
            json!({
                "functions": [{
                    "id": "saluer",
                    "description": "Rend « Bonjour <nom> ».",
                    "runtime": "python",
                    "effect": "read",
                    "input": { "type": "object", "properties": { "nom": { "type": "string" } }, "required": ["nom"] },
                    "output": { "type": "object" },
                    "tests": [{ "name": "Alexandre", "input": { "nom": "Alexandre" } }]
                }],
                "needs": [{ "id": "annuaire", "label": "Annuaire", "help": "Compte de l’annuaire.", "optional": true }]
            })
            .to_string(),
        )
        .unwrap();
        dir
    }

    fn module_on(space: &Space, skill: &str) {
        space
            .write_module(&ModuleManifest {
                id: "accueil".into(),
                name: "Accueil".into(),
                version: "0.1.0".into(),
                skill: Some(skill.into()),
                ..ModuleManifest::default()
            })
            .unwrap();
    }

    #[test]
    fn the_skill_functions_and_needs_join_the_module_without_being_written() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        let skill = bonjour(&space.root);
        module_on(&space, "bonjour");
        let manifest = space.module("accueil").unwrap();
        assert_eq!(manifest.functions.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["saluer"]);
        assert_eq!(manifest.clients[0].id, "annuaire");
        assert!(manifest.clients[0].optional);
        assert_eq!(space.function_path("accueil", &manifest.functions[0]), skill.join("scripts/saluer.py"));
        assert_eq!(function_dir(&space, &manifest, "saluer"), skill);
        assert!(problems(&manifest).is_empty(), "{:?}", problems(&manifest));
        // Réécrit (une autre modification du module) : rien du skill n’entre dans module.json.
        space.write_module(&manifest).unwrap();
        let written: Value = serde_json::from_str(&fs::read_to_string(space.module_dir("accueil").join("module.json")).unwrap()).unwrap();
        assert_eq!(written["skill"], "bonjour");
        assert!(written.get("functions").is_none() && written.get("clients").is_none(), "{written}");
    }

    #[test]
    fn a_missing_skill_or_a_bad_file_is_reported_without_failing() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        module_on(&space, "absent");
        let manifest = space.module("accueil").unwrap();
        assert!(manifest.functions.is_empty());
        assert!(problems(&manifest)[0].contains("introuvable"), "{:?}", problems(&manifest));
        assert!(space.snapshot().unwrap().problems.iter().any(|problem| problem.message.contains("introuvable")));

        let skill = bonjour(&space.root);
        fs::write(
            skill.join(SKILL_MANIFEST),
            json!({
                "functions": [
                    { "id": "ts", "runtime": "ts" },
                    { "id": "fuite", "runtime": "bash", "file": "../../secret.sh" }
                ],
                "needz": []
            })
            .to_string(),
        )
        .unwrap();
        module_on(&space, "bonjour");
        let manifest = space.module("accueil").unwrap();
        assert!(manifest.functions.is_empty());
        let found = problems(&manifest).join("\n");
        assert!(found.contains("needz") && found.contains("bash, pwsh ou python") && found.contains("dossier du skill"), "{found}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_module_runs_its_skill_function_in_the_skill_folder() {
        if crate::scripts::interpreter(crate::scripts::Runtime::Python).is_none() {
            eprintln!("Python absent : test sauté.");
            return;
        }
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        bonjour(&space.root);
        // « Créer un module pour ce skill » : le module, sans page, avec les besoins du skill.
        let created = invoke(&state, "skills.createModule", json!({ "name": "bonjour" })).await.unwrap();
        let id = created["module"].as_str().unwrap().to_string();
        assert_eq!(id, "bonjour");
        let manifest = space.module(&id).unwrap();
        assert_eq!(manifest.skill.as_deref(), Some("bonjour"));
        assert!(manifest.pages.is_empty());
        assert!(manifest.setup.as_ref().unwrap().welcome.contains("saluer"));
        assert_eq!(manifest.description, "Salue quelqu’un par son nom.");
        assert!(!space.module_dir(&id).join("pages").exists());
        // Une seconde fois : refusé, le module existe déjà.
        assert!(invoke(&state, "skills.createModule", json!({ "name": "bonjour" })).await.is_err());

        let output = crate::functions::call(&state, "bonjour/saluer", json!({ "nom": "Alexandre" }), "test").await.unwrap();
        assert_eq!(output["message"], "Bonjour Alexandre", "{output}");
        assert_eq!(output["dossier"], "bonjour", "{output}");
        assert_eq!(output["secrets"], json!([]), "{output}");
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("function"), 5).unwrap()
        };
        assert_eq!(journal[0]["subject"], "bonjour/saluer", "{journal:?}");

        // La liste des skills nomme le module ; retirer le skill est refusé tant que le module s’appuie sur lui.
        let list = invoke(&state, "skills.list", json!({})).await.unwrap();
        assert_eq!(list["space"][0]["modules"], json!(["bonjour"]), "{list}");
        let refused = invoke(&state, "skills.remove", json!({ "name": "bonjour" })).await.unwrap_err();
        assert!(refused.message.contains("retirez d’abord le module"), "{}", refused.message);
    }
}
