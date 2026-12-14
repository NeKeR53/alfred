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
    /// Avertissements (`check`, sans bloquer) : script `kernel` qui ne se lance pas seul hors d’Alfred.
    pub warnings: Vec<String>,
    /// Fonctions décrites par le skill mais refusées → la raison (la même phrase que dans `problems`).
    pub refused: BTreeMap<String, String>,
    /// Le skill a un `alfred.skill.json` lisible.
    pub described: bool,
}

impl SkillLink {
    /// Une fonction du skill refusée : signalée par `check`, et gardée avec sa raison pour la vue Création.
    fn refuse(&mut self, id: &str, reason: String) {
        self.problems.push(reason.clone());
        self.refused.insert(id.to_string(), reason);
    }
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
/// Un skill de `skills/` passe avant un skill APM du même nom (`.alfred/apm/.agents/skills/`).
pub fn skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    crate::skills::space_skill_dir(root, name).or_else(|| crate::skills_apm::skill_dir(root, name))
}

/// Chemin relatif sûr dans le dossier du skill : ni absolu, ni `..`.
fn inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    let safe = !relative.is_empty() && path.components().all(|component| matches!(component, Component::Normal(_)));
    safe.then(|| dir.join(path))
}

/// SKILL.md recopiés tels quels dans les consignes d’une conversation de page jusqu’à cette taille en tout ; au-delà,
/// l’agent lit lui-même ceux qui restent, en premier.
const SKILL_IN_INSTRUCTIONS: usize = 40_000;

/// Consignes d’une conversation lancée depuis une page d’un module qui a des skills (`"skill"`, `"skills"` dans
/// `module.json`) : leurs SKILL.md, les fonctions offertes avec leurs entrées, et la règle de s’y tenir. Le guide
/// général de l’espace (AGENTS.md, `alfred guide`, `check`, `verify`) sert à construire, pas à répondre : il n’y est
/// pas, et le harnais ne le charge pas (`StartOptions::without_space_guide`). `None` pour un module sans skill
/// présent : la conversation garde alors ses consignes habituelles.
pub fn page_guide(space: &Space, module: &str, functions: &[String]) -> Option<String> {
    let manifest = space.module(module).ok()?;
    let skills = agent_skills(&space.root, &manifest);
    if skills.is_empty() {
        return None;
    }
    let mut budget = SKILL_IN_INSTRUCTIONS;
    let blocks: Vec<String> = skills
        .iter()
        .map(|(name, dir)| {
            let file = dir.join("SKILL.md");
            match fs::read_to_string(&file) {
                Ok(text) if text.len() <= budget => {
                    budget -= text.len();
                    format!(
                        "Skill « {name} » : son SKILL.md ({}) est recopié ici, ne le relis pas. Ses chemins relatifs partent de {}.\n<skill name=\"{name}\">\n{}\n</skill>",
                        file.display(),
                        dir.display(),
                        text.trim()
                    )
                }
                _ => format!(
                    "Skill « {name} » : avant de t’en servir, lis son SKILL.md en entier : {}. Ses chemins relatifs partent de {}.",
                    file.display(),
                    dir.display()
                ),
            }
        })
        .collect();
    let names: Vec<String> = skills.iter().map(|(name, _)| format!("« {name} »")).collect();
    let lines: Vec<String> = functions.iter().map(|reference| function_line(space, reference)).collect();
    let tools = match functions.first() {
        None => "Aucune fonction d’Alfred n’est offerte ici.".to_string(),
        Some(first) => format!(
            "Fonctions d’Alfred offertes, et elles seules (toute autre est refusée) :\n{}\nAppelle-en une, dans tous les terminaux (sh, PowerShell, cmd) : `alfred call {first} --champ \"valeur\"` (une option par champ). `alfred run` en enchaîne plusieurs. Ne lance pas les scripts d’un skill toi-même : Alfred joint les comptes du module, demande l’accord avant une écriture et note l’appel au journal.",
            lines.join("\n")
        ),
    };
    Some(format!(
        "Skills de ce module, et eux seuls : {}. Aucun autre skill n’est à ta disposition.\n\n{}\n\n{tools}\n\nRègle : réponds avec ces skills et ces fonctions. Ne cherche aucun guide général (ni AGENTS.md, ni CLAUDE.md, ni `alfred guide`), ne lance ni `alfred check` ni `alfred verify`, n’explore pas l’espace de travail. Seule exception : l’utilisateur te demande de modifier le module lui-même.",
        names.join(", "),
        blocks.join("\n\n")
    ))
}

/// Ligne d’une fonction offerte : sa référence, sa description et la forme de son entrée.
fn function_line(space: &Space, reference: &str) -> String {
    let (owner, name) = reference.split_once('/').unwrap_or_default();
    let function = space.module(owner).ok().and_then(|manifest| manifest.functions.into_iter().find(|function| function.id == name));
    match function {
        None => format!("- `{reference}`"),
        Some(function) => format!("- `{reference}` : {} Entrée : {}.", function.description.trim(), input_shape(&function.input)),
    }
}

/// Forme d’une entrée lue dans son schéma JSON : `{ ville: string, jours?: integer }`.
fn input_shape(schema: &Value) -> String {
    let Some(properties) = schema.get("properties").and_then(Value::as_object).filter(|properties| !properties.is_empty()) else {
        return "aucune".to_string();
    };
    let required: Vec<&str> =
        schema.get("required").and_then(Value::as_array).map(|names| names.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let fields: Vec<String> = properties
        .iter()
        .map(|(name, property)| {
            let optional = if required.contains(&name.as_str()) { "" } else { "?" };
            format!("{name}{optional}: {}", value_type(property))
        })
        .collect();
    format!("{{ {} }}", fields.join(", "))
}

fn value_type(property: &Value) -> String {
    if let Some(values) = property.get("enum").and_then(Value::as_array) {
        return values.iter().map(Value::to_string).collect::<Vec<_>>().join(" | ");
    }
    match property.get("type") {
        Some(Value::String(kind)) if kind == "array" => {
            format!("{}[]", property.get("items").map(value_type).unwrap_or_else(|| "any".into()))
        }
        Some(Value::String(kind)) => kind.clone(),
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | "),
        _ => "any".into(),
    }
}

/// Ajoute au manifeste, en mémoire, les fonctions, besoins et paquets Python du skill qu’il désigne, et signale les
/// skills de `skills` absents ou mal nommés.
pub fn merge(root: &Path, manifest: &mut ModuleManifest) {
    merge_skill(root, manifest);
    let mut problems = Vec::new();
    for name in &manifest.skills {
        if !valid_id(name) {
            problems.push(format!("`skills` : « {name} » n’est pas un nom de skill valide."));
        } else if skill_dir(root, name).is_none() {
            problems.push(format!(
                "`skills` : le skill « {name} » est introuvable dans l’espace de travail (skills/{name}/SKILL.md). Importer le skill, ou le retirer de `skills`."
            ));
        }
    }
    if !problems.is_empty() {
        manifest.skill_link.get_or_insert_with(SkillLink::default).problems.extend(problems);
    }
}

/// Skills que l’agent d’une page du module peut suivre : `skill`, puis ceux de `skills`, présents dans l’espace, sans
/// doublon. Aucun pour un module sans skill.
pub fn agent_skills(root: &Path, manifest: &ModuleManifest) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let main = manifest.skill.iter().filter_map(|name| {
        let dir = manifest.skill_link.as_ref().map(|link| link.dir.clone()).filter(|dir| !dir.as_os_str().is_empty());
        dir.map(|dir| (name.clone(), dir))
    });
    let others = manifest.skills.iter().filter(|name| valid_id(name)).filter_map(|name| skill_dir(root, name).map(|dir| (name.clone(), dir)));
    for (name, dir) in main.chain(others) {
        if !found.iter().any(|(known, _)| *known == name) {
            found.push((name, dir));
        }
    }
    found
}

/// Scripts des skills d’une page que son agent lance sans demande, comme ceux d’un skill classique : tous ceux de
/// leurs dossiers, sauf les fichiers des fonctions du module, qui passent par Alfred (comptes, accords, journal).
pub fn agent_skill_scripts(root: &Path, manifest: &ModuleManifest) -> Vec<String> {
    let functions: Vec<&PathBuf> = manifest.skill_link.iter().flat_map(|link| link.files.values()).collect();
    agent_skills(root, manifest)
        .iter()
        .flat_map(|(_, dir)| crate::skills::scripts_of(dir))
        .filter(|script| !functions.contains(&script))
        .map(|script| script.to_string_lossy().to_string())
        .collect()
}

fn merge_skill(root: &Path, manifest: &mut ModuleManifest) {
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
            Ok(declared) => {
                link.described = true;
                declared
            }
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
            link.refuse(&id, format!("Skill « {name} » : identifiant de fonction invalide « {id} »."));
            continue;
        }
        if !decl.runtime.is_script() {
            link.refuse(&id, format!(
                "Skill « {name} », fonction « {id} » : `runtime` bash, pwsh ou python attendu (une fonction de skill est un script)."
            ));
            continue;
        }
        if manifest.functions.iter().any(|existing| existing.id == id) {
            link.refuse(&id, format!(
                "Skill « {name} », fonction « {id} » : le module déclare déjà une fonction de ce nom, c’est la sienne qui compte."
            ));
            continue;
        }
        let relative = file.unwrap_or_else(|| format!("scripts/{id}.{}", decl.runtime.extension()));
        let Some(script) = inside(&dir, &relative) else {
            link.refuse(&id, format!(
                "Skill « {name} », fonction « {id} » : `file` doit rester dans le dossier du skill (« {relative} »)."
            ));
            continue;
        };
        if decl.kernel && decl.runtime != crate::space::Runtime::Python {
            link.problems.push(format!(
                "Skill « {name} », fonction « {id} » : `kernel` ne vaut que pour `runtime` python ; la fonction passe par un processus neuf."
            ));
            decl.kernel = false;
        }
        if decl.kernel && script.is_file() && !runs_alone(&script) {
            link.warnings.push(format!(
                "Skill « {name} », fonction « {id} » : {relative} passe par le noyau (`def main(input)`) mais n’a pas de bloc `if __name__ == \"__main__\":` qui lit le JSON de stdin et écrit `main(...)` sur stdout. Hors d’Alfred, le skill ne peut pas lancer ce script seul."
            ));
        }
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

/// Le script d’une fonction `kernel` garde un bloc `if __name__ == "__main__":`, pour se lancer seul hors d’Alfred.
fn runs_alone(script: &Path) -> bool {
    let Ok(text) = fs::read_to_string(script) else { return true };
    text.lines().any(|line| {
        let line: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        line.starts_with("if__name__==\"__main__\"") || line.starts_with("if__name__=='__main__'")
    })
}

/// Avertissements du lien avec le skill, pour `check` : ils ne bloquent rien.
pub fn warnings(manifest: &ModuleManifest) -> Vec<String> {
    manifest.skill_link.as_ref().map(|link| link.warnings.clone()).unwrap_or_default()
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

// Distribution par un marketplace. Tout passe par ces quatre fonctions (`bundle`, `pose`, `copy_skill`,
// `bundle_warning`), pour qu’un gestionnaire de paquets (APM) puisse les remplacer sans toucher au reste.

/// Dossier, dans un module publié (et donc installé), de la copie de son skill : `.skill/<nom>/`.
pub const BUNDLE_DIR: &str = ".skill";

/// Champ `skill` du `module.json` d’un dossier de module.
fn skill_in(module_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(module_dir.join("module.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value.get("skill")?.as_str().filter(|name| valid_id(name)).map(str::to_string)
}

/// Copie du skill livrée avec un module : son nom et son dossier, s’il y en a une.
fn bundled(module_dir: &Path) -> Option<(String, PathBuf)> {
    let name = skill_in(module_dir)?;
    let dir = module_dir.join(BUNDLE_DIR).join(&name);
    dir.join("SKILL.md").is_file().then_some((name, dir))
}

/// Le skill qu’un module a livré à l’import (sa copie `.skill/<nom>/`), s’il est celui de l’espace. Un skill de ce
/// nom gardé tel quel (déjà là, ou changé depuis) n’est pas livré par le module (`bundle_warning`).
pub fn delivered(space: &Space, module: &str) -> Option<String> {
    let (name, _) = bundled(&space.module_dir(module))?;
    bundle_warning(space, module).is_none().then_some(name)
}

/// Copie un skill, sans liens symboliques ni fichiers système.
pub fn copy_skill(from: &Path, to: &Path) -> AppResult<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if crate::module_lock::SKIPPED.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_skill(&entry.path(), &to.join(&name))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Publication : le dossier publié du module (`published`, dans le clone du marketplace) reçoit `.skill/<nom>/`, la
/// copie du skill de l’espace sur lequel il s’appuie. Une copie plus ancienne est retirée d’abord ; un module sans
/// skill n’en garde aucune. Refusé si le skill manque dans l’espace.
pub fn bundle(space_root: &Path, published: &Path) -> AppResult<()> {
    let old = published.join(BUNDLE_DIR);
    if old.exists() {
        fs::remove_dir_all(&old)?;
    }
    let Some(name) = skill_in(published) else { return Ok(()) };
    let dir = skill_dir(space_root, &name).ok_or_else(|| {
        // Un skill du poste n’est pas dans l’espace : il s’importe d’abord, et c’est cette copie qui part.
        let on_desk = crate::composer::skill_roots(space_root, &crate::dispatch::home_dir())
            .iter()
            .any(|root| root.join(&name).join("SKILL.md").is_file());
        AppError::new(if on_desk {
            format!(
                "Le skill « {name} » est sur le poste, pas dans l’espace de travail : importez-le dans l’espace (Plugins → Skills), puis publiez. Le module part avec la copie de l’espace."
            )
        } else {
            format!("Le skill « {name} » est introuvable dans l’espace de travail : le module ne peut pas partir sans lui.")
        })
    })?;
    copy_skill(&dir, &old.join(&name))?;
    fs::write(old.join(SOURCE_FILE), serde_json::to_string_pretty(&skill_source(space_root, &name, &dir))?)?;
    Ok(())
}

/// Fichier, dans `.skill/`, qui dit d’où vient la copie publiée du skill : à côté de `<nom>/`, pour ne pas partir
/// dans `skills/<nom>/` à l’installation.
pub const SOURCE_FILE: &str = "source.json";

/// D’où vient le skill qui part avec le module : un skill APM (son paquet, son tag, sa version, son commit) ou un
/// skill de l’espace (le dernier commit de l’espace qui l’a changé, s’il est commité). L’empreinte du contenu dit
/// la version exacte dans les deux cas.
fn skill_source(space_root: &Path, name: &str, dir: &Path) -> Value {
    let mut source = serde_json::json!({ "skill": name, "fingerprint": crate::module_lock::dir_fingerprint(dir) });
    if crate::skills::space_skill_dir(space_root, name).is_none() {
        let project = space_root.join(crate::space::LOCAL_DIR).join("apm");
        let package = crate::skills_apm::packages(&project)
            .unwrap_or_default()
            .into_iter()
            .find(|package| package.skills.iter().any(|skill| skill == name));
        source["origin"] = "apm".into();
        if let Some(package) = package {
            source["package"] = package.key.into();
            source["commit"] = package.commit.into();
            source["version"] = serde_json::json!(package.version);
            source["tag"] = serde_json::json!(package.tag);
            source["marketplace"] = serde_json::json!(package.marketplace);
        }
    } else {
        source["origin"] = "space".into();
        let path = format!("{}/{name}", crate::skills::SKILLS_DIR);
        let commit = crate::git::log(space_root, 1, Some(&path)).ok().and_then(|commits| commits.into_iter().next());
        source["commit"] = serde_json::json!(commit.map(|commit| commit.id));
    }
    source
}

/// Ce que dit la copie livrée avec un module installé sur l’origine de son skill (`.skill/source.json`).
pub fn delivered_source(module_dir: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(module_dir.join(BUNDLE_DIR).join(SOURCE_FILE)).ok()?).ok()
}

/// Origine du skill livré, en une ligne pour la fiche du module.
fn source_text(source: &Value) -> Option<String> {
    let short = |commit: &str| commit.chars().take(7).collect::<String>();
    match source["origin"].as_str()? {
        "apm" => {
            let package = source["package"].as_str().unwrap_or("APM");
            let version = source["version"].as_str().map(|version| format!(" {version}")).unwrap_or_default();
            let commit = source["commit"].as_str().map(|commit| format!(", commit {}", short(commit))).unwrap_or_default();
            Some(format!("APM · {package}{version}{commit}"))
        }
        _ => Some(match source["commit"].as_str() {
            Some(commit) => format!("Skill de l’espace de l’auteur, commit {}", short(commit)),
            None => "Skill de l’espace de l’auteur, non commité".to_string(),
        }),
    }
}

/// Installation ou mise à jour : le skill livré avec `staged` (copie du module prête à prendre sa place) et où le
/// poser, `(copie livrée, skills/<nom>)`. `None` s’il n’y a rien à poser : pas de skill livré, ou un skill de ce nom
/// déjà dans l’espace et gardé tel quel. Exception : un skill resté identique à celui livré avec la version installée
/// (`previous`) suit la mise à jour.
pub fn pose(space_root: &Path, staged: &Path, previous: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let (name, source) = bundled(staged)?;
    let target = space_root.join(SKILLS_DIR).join(&name);
    if !target.exists() {
        return Some((source, target));
    }
    let fingerprint = crate::module_lock::dir_fingerprint;
    let current = fingerprint(&target);
    let untouched = previous
        .and_then(bundled)
        .is_some_and(|(previous_name, previous_dir)| previous_name == name && fingerprint(&previous_dir) == current);
    (untouched && fingerprint(&source) != current).then_some((source, target))
}

/// Avertissement pour la fiche du module : le skill de l’espace n’est pas celui livré avec le module (un skill de ce
/// nom était déjà là, ou il a changé depuis), et il a été gardé tel quel.
pub fn bundle_warning(space: &Space, module: &str) -> Option<String> {
    let (name, delivered) = bundled(&space.module_dir(module))?;
    let present = skill_dir(&space.root, &name)?;
    let fingerprint = crate::module_lock::dir_fingerprint;
    (fingerprint(&present) != fingerprint(&delivered)).then(|| {
        format!(
            "skills/{name}/ gardé tel quel : il diffère du skill livré."
        )
    })
}

/// Skill du module pour sa fiche : son nom et ce qu’il faut savoir (`check` et avertissement de livraison).
pub fn overview(space: &Space, module: &str) -> Value {
    match space.module(module) {
        Ok(manifest) => overview_of(space, &manifest),
        Err(_) => Value::Null,
    }
}

/// `overview`, avec le manifeste déjà lu.
pub fn overview_of(space: &Space, manifest: &ModuleManifest) -> Value {
    let Some(name) = manifest.skill.clone() else { return Value::Null };
    let mut problems = problems(manifest);
    problems.extend(bundle_warning(space, &manifest.id));
    // Module installé : d’où vient le skill qu’il a livré, tel que l’auteur l’a publié.
    let source = delivered_source(&space.module_dir(&manifest.id)).and_then(|source| source_text(&source));
    let functions = skill_functions(manifest);
    // Le skill a-t-il un `alfred.skill.json` lisible ? Sans lui, ses scripts ne deviennent pas des fonctions.
    let described = manifest.skill_link.as_ref().is_some_and(|link| link.described);
    serde_json::json!({ "name": name, "problems": problems, "source": source, "functions": functions, "described": described })
}

/// Toutes les fonctions que le skill du module expose, pour la vue Création : celles que le module a reçues
/// (`exposed`), celles que le skill décrit mais qu’Alfred refuse (`refused`, avec la raison), et les scripts du skill
/// (à sa racine ou dans `scripts/`) qu’aucun `alfred.skill.json` ne décrit (`undescribed`) : sans description, Alfred ne sait ni leur entrée ni leur
/// effet, ils ne deviennent pas des fonctions. Lecture seule : rien n’est écrit dans le dossier du skill.
pub fn skill_functions(manifest: &ModuleManifest) -> Vec<Value> {
    let Some(link) = &manifest.skill_link else { return Vec::new() };
    if link.dir.as_os_str().is_empty() {
        return Vec::new();
    }
    let relative = |path: &Path| path.strip_prefix(&link.dir).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let mut found: Vec<Value> = link
        .files
        .iter()
        .map(|(id, file)| serde_json::json!({ "id": id, "file": relative(file), "state": "exposed" }))
        .collect();
    found.extend(link.refused.iter().map(|(id, reason)| serde_json::json!({ "id": id, "state": "refused", "reason": reason })));
    let known: Vec<&PathBuf> = link.files.values().collect();
    for script in crate::skills::scripts_of(&link.dir) {
        // Les scripts d’appoint (`lib/`, sous-dossiers) ne sont pas des fonctions : seuls comptent ceux du skill et de
        // son dossier `scripts/`.
        let parent = script.parent().unwrap_or(&link.dir);
        if known.contains(&&script) || (parent != link.dir && parent != link.dir.join("scripts")) {
            continue;
        }
        let id = script.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        if link.refused.contains_key(&id) {
            continue;
        }
        found.push(serde_json::json!({ "id": id, "file": relative(&script), "state": "undescribed" }));
    }
    found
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
        // L’interface montre d’où vient la fonction : du skill, pas du module.json.
        let snapshot = space.snapshot().unwrap();
        let saluer = snapshot.functions.iter().find(|function| function.reference == "accueil/saluer").unwrap();
        assert_eq!(saluer.skill.as_deref(), Some("bonjour"));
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

    #[test]
    fn a_kernel_script_without_a_main_block_is_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        let skill = bonjour(&space.root);
        fs::write(skill.join("scripts/saluer.py"), "def main(entree):\n    return {'message': 'Bonjour ' + entree['nom']}\n").unwrap();
        fs::write(skill.join("scripts/compter.sh"), "echo 1").unwrap();
        fs::write(
            skill.join(SKILL_MANIFEST),
            json!({ "functions": [
                { "id": "saluer", "runtime": "python", "kernel": true },
                { "id": "compter", "runtime": "bash", "kernel": true }
            ] })
            .to_string(),
        )
        .unwrap();
        module_on(&space, "bonjour");
        let manifest = space.module("accueil").unwrap();
        let saluer = manifest.functions.iter().find(|function| function.id == "saluer").unwrap();
        assert!(saluer.kernel, "une fonction python d’un skill garde `kernel`");
        assert!(!manifest.functions.iter().find(|function| function.id == "compter").unwrap().kernel);
        assert!(problems(&manifest).join("\n").contains("`kernel` ne vaut que pour `runtime` python"), "{:?}", problems(&manifest));
        let found = warnings(&manifest);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("__main__") && found[0].contains("scripts/saluer.py"), "{found:?}");
        // Un avertissement n’est pas un problème de structure : il ne bloque pas `check`.
        assert!(!space.snapshot().unwrap().problems.iter().any(|problem| problem.message.contains("__main__")));

        fs::write(
            skill.join("scripts/saluer.py"),
            "import json, sys\n\ndef main(entree):\n    return {}\n\nif __name__ == '__main__':\n    print(json.dumps(main(json.load(sys.stdin))))\n",
        )
        .unwrap();
        assert!(warnings(&space.module("accueil").unwrap()).is_empty());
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

    /// Page d’un module bâti sur un skill : les consignes donnent le SKILL.md, les fonctions typées et la règle ; un
    /// module sans skill n’en a pas. Un SKILL.md trop long se lit par son chemin, en premier.
    #[test]
    fn a_skill_page_gets_its_skill_and_typed_functions() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        let skill = bonjour(&space.root);
        module_on(&space, "bonjour");
        let guide = page_guide(&space, "accueil", &["accueil/saluer".to_string()]).unwrap();
        assert!(guide.contains("<skill name=\"bonjour\">") && guide.contains("# Bonjour"), "{guide}");
        assert!(guide.contains("- `accueil/saluer` : Rend « Bonjour <nom> ». Entrée : { nom: string }."), "{guide}");
        assert!(guide.contains("alfred call accueil/saluer"), "{guide}");
        assert!(guide.contains("ni `alfred check` ni `alfred verify`") && guide.contains("ni AGENTS.md"), "{guide}");

        fs::write(skill.join("SKILL.md"), format!("---\nname: bonjour\n---\n{}", "x".repeat(SKILL_IN_INSTRUCTIONS))).unwrap();
        let long = page_guide(&space, "accueil", &[]).unwrap();
        assert!(!long.contains("<skill") && long.contains("lis son SKILL.md en entier"), "{long}");
        assert!(long.contains(&skill.join("SKILL.md").display().to_string()), "{long}");

        space.write_module(&ModuleManifest { id: "nu".into(), name: "Nu".into(), version: "0.1.0".into(), ..ModuleManifest::default() }).unwrap();
        assert!(page_guide(&space, "nu", &[]).is_none());
    }

    #[test]
    fn an_input_shape_reads_its_schema() {
        let schema = json!({
            "type": "object",
            "properties": {
                "ville": { "type": "string" },
                "jours": { "type": "integer" },
                "unite": { "enum": ["c", "f"] },
                "tags": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["ville"]
        });
        assert_eq!(input_shape(&schema), "{ jours?: integer, tags?: string[], unite?: \"c\" | \"f\", ville: string }");
        assert_eq!(input_shape(&json!({ "type": "object" })), "aucune");
    }

    /// `agentPages.guide` : une conversation lancée par une page reçoit le skill de son module, avec les fonctions du
    /// module et celles accordées ; sans périmètre ou sans skill, rien.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_page_conversation_gets_the_guide_of_its_module() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        bonjour(&space.root);
        module_on(&space, "bonjour");
        let guide = |conversation: &'static str| {
            let state = state.clone();
            async move { invoke(&state, "agentPages.guide", json!({ "conversation": conversation, "title": "Salutations" })).await.unwrap() }
        };
        assert_eq!(guide("libre").await["instructions"], Value::Null);
        let scope = crate::app_db::AgentScope { module: "accueil".into(), ..Default::default() };
        crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "c1", &scope).unwrap();
        let text = guide("c1").await["instructions"].as_str().unwrap().to_string();
        assert!(text.contains("page « Salutations »") && text.contains("`accueil/saluer`") && text.contains("# Bonjour"), "{text}");
    }

    /// Skills visibles par l’agent d’une page : un skill, deux skills, aucun. Un skill de `skills` absent est signalé
    /// par `check` et n’est pas donné.
    #[test]
    fn a_page_agent_sees_only_the_skills_of_its_module() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        bonjour(&space.root);
        let meteo = space.root.join(SKILLS_DIR).join("meteo");
        fs::create_dir_all(&meteo).unwrap();
        fs::write(meteo.join("SKILL.md"), "---\nname: meteo\ndescription: Prévisions\n---\n# Météo\n").unwrap();
        let other = space.root.join(SKILLS_DIR).join("autre");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("SKILL.md"), "---\nname: autre\n---\n# Autre\n").unwrap();
        let write = |id: &str, skill: Option<&str>, skills: &[&str]| {
            space
                .write_module(&ModuleManifest {
                    id: id.into(),
                    name: id.into(),
                    version: "0.1.0".into(),
                    skill: skill.map(str::to_string),
                    skills: skills.iter().map(|name| name.to_string()).collect(),
                    ..ModuleManifest::default()
                })
                .unwrap();
        };
        let visible = |id: &str| -> Vec<String> {
            agent_skills(&space.root, &space.module(id).unwrap()).into_iter().map(|(name, _)| name).collect()
        };
        write("un", Some("bonjour"), &[]);
        write("deux", Some("bonjour"), &["meteo", "bonjour", "absent"]);
        write("rien", None, &[]);
        write("lecture", None, &["meteo"]);
        assert_eq!(visible("un"), ["bonjour"]);
        assert_eq!(visible("deux"), ["bonjour", "meteo"]);
        assert!(visible("rien").is_empty());
        assert_eq!(visible("lecture"), ["meteo"]);

        let two = page_guide(&space, "deux", &[]).unwrap();
        assert!(two.contains("Skills de ce module, et eux seuls : « bonjour », « meteo »"), "{two}");
        assert!(two.contains("# Bonjour") && two.contains("# Météo") && !two.contains("# Autre"), "{two}");
        assert!(page_guide(&space, "rien", &[]).is_none());
        let problems = problems(&space.module("deux").unwrap());
        assert!(problems.iter().any(|problem| problem.contains("le skill « absent » est introuvable")), "{problems:?}");
        // `skills` s’écrit dans module.json ; ce que le skill ajoute en mémoire, jamais.
        let written: Value = serde_json::from_str(&fs::read_to_string(space.module_dir("deux").join("module.json")).unwrap()).unwrap();
        assert_eq!(written["skills"], json!(["meteo", "bonjour", "absent"]));
        assert!(written.get("functions").is_none_or(|functions| functions.as_array().is_some_and(Vec::is_empty)), "{written}");
    }

    /// Vue Création : toutes les fonctions du skill, celles que le module reçoit, celles qu’Alfred refuse (avec la
    /// raison) et les scripts que rien ne décrit. Un skill sans `alfred.skill.json` n’expose aucune fonction : ses
    /// scripts sont montrés, pas perdus.
    #[test]
    fn the_creation_view_lists_every_function_of_the_skill() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        let skill = bonjour(&space.root);
        fs::write(skill.join("scripts/compter.py"), "print(1)").unwrap();
        fs::create_dir_all(skill.join("scripts/lib")).unwrap();
        fs::write(skill.join("scripts/lib/outil.py"), "print(1)").unwrap();
        fs::write(
            skill.join(SKILL_MANIFEST),
            json!({ "functions": [
                { "id": "saluer", "runtime": "python" },
                { "id": "ts", "runtime": "ts" }
            ] })
            .to_string(),
        )
        .unwrap();
        module_on(&space, "bonjour");
        let manifest = space.module("accueil").unwrap();
        let listed = skill_functions(&manifest);
        let state = |id: &str| listed.iter().find(|item| item["id"] == id).map(|item| item["state"].clone());
        assert_eq!(state("saluer"), Some(json!("exposed")));
        assert_eq!(state("ts"), Some(json!("refused")));
        assert!(listed.iter().any(|item| item["id"] == "ts" && item["reason"].as_str().unwrap().contains("`runtime`")));
        assert_eq!(state("compter"), Some(json!("undescribed")));
        assert_eq!(state("outil"), None, "un script d’appoint n’est pas une fonction : {listed:?}");
        let card = overview(&space, "accueil");
        assert_eq!(card["described"], true);
        assert_eq!(card["functions"].as_array().unwrap().len(), 3);

        // Sans alfred.skill.json : aucune fonction exposée, les deux scripts montrés comme non décrits.
        fs::remove_file(skill.join(SKILL_MANIFEST)).unwrap();
        let card = overview(&space, "accueil");
        assert_eq!(card["described"], false);
        let states: Vec<_> = card["functions"].as_array().unwrap().iter().map(|item| item["state"].clone()).collect();
        assert_eq!(states, [json!("undescribed"), json!("undescribed")]);
    }

    /// Le dossier d’un skill n’est jamais écrit par son module : lire le module, le réécrire, sa fiche, son état de
    /// configuration, un dossier accordé ou un réglage de modèle laissent `skills/<nom>/` octet pour octet.
    #[tokio::test(flavor = "multi_thread")]
    async fn configuring_a_module_never_writes_into_its_skill() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let skill = bonjour(&space.root);
        module_on(&space, "bonjour");
        let before = crate::module_lock::dir_fingerprint(&skill);
        let manifest = space.module("accueil").unwrap();
        space.write_module(&manifest).unwrap();
        space.snapshot().unwrap();
        overview(&space, "accueil");
        invoke(&state, "modules.overview", json!({})).await.unwrap();
        invoke(&state, "modules.setup", json!({ "module": "accueil" })).await.unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let _ = invoke(&state, "folders.grant", json!({ "module": "accueil", "path": elsewhere.path().to_string_lossy() })).await;
        let _ = invoke(&state, "settings.set", json!({ "key": "modules.accueil.model", "value": "x" })).await;
        assert_eq!(crate::module_lock::dir_fingerprint(&skill), before, "le dossier du skill a changé");
    }
}
