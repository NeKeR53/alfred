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
    /// Fonctions qu’Alfred a déduites des scripts du skill, sans description écrite : elles reçoivent `args` comme
    /// arguments de la ligne de commande et `stdin` comme entrée standard, comme on lance le script à la main.
    pub inferred: std::collections::BTreeSet<String>,
    /// Outils en ligne de commande ajoutés au module (`cli` de `alfred.skill.json`).
    pub cli: Vec<String>,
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
    cli: BTreeMap<String, crate::module_cli::CliDecl>,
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
                    "Skill « {name} » : avant de t’en servir, lis son SKILL.md en entier, une seule fois dans la conversation : {}. Ses chemins relatifs partent de {}.",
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
    // Outils en ligne de commande du module (`cli`) : l’agent les lance lui-même, bornés à `allow`.
    let cli: Vec<String> = manifest
        .cli
        .iter()
        .map(|(name, decl)| {
            let program = decl.program(name);
            if decl.allow.is_empty() {
                format!("`{program} …`")
            } else {
                decl.allow.iter().map(|first| format!("`{program} {first} …`")).collect::<Vec<_>>().join(", ")
            }
        })
        .collect();
    let tools = if cli.is_empty() {
        tools
    } else {
        format!("{tools}\n\nOutils en ligne de commande du module, que tu lances toi-même sans demande, sans enchaînement ni redirection : {}.", cli.join(", "))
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
    // Les scripts déduits restent lançables à la main, comme le SKILL.md le montre : ils n’ont rien d’Alfred.
    let functions: Vec<&PathBuf> = manifest
        .skill_link
        .iter()
        .flat_map(|link| link.files.iter().filter(|(id, _)| !link.inferred.contains(*id)).map(|(_, file)| file))
        .collect();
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
            "{SKILL_MANIFEST} du skill « {name} » : champ inconnu « {field} » (attendus : functions, python, needs, cli)."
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
    infer_functions(&name, &dir, manifest, &mut link);
    for need in declared.needs {
        if !valid_id(&need.id) {
            link.problems.push(format!("Skill « {name} » : identifiant de besoin invalide « {} ».", need.id));
        } else if !manifest.clients.iter().any(|client| client.id == need.id) {
            link.clients.push(need.id.clone());
            manifest.clients.push(need.client());
        }
    }
    // Après les besoins : `cli.<outil>.account` en nomme un.
    for (tool, decl) in declared.cli {
        if !manifest.cli.contains_key(&tool) {
            link.problems.extend(crate::module_cli::declaration_problems(&format!("Skill « {name} »"), &tool, &decl, &manifest.clients));
            link.cli.push(tool.clone());
            manifest.cli.insert(tool, decl);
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
    written.cli.retain(|tool, _| !link.cli.contains(tool));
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

/// Une fonction déduite d’un script du skill : appelée avec ses arguments de ligne de commande.
pub fn takes_args(manifest: &ModuleManifest, function: &str) -> bool {
    manifest.skill_link.as_ref().is_some_and(|link| link.inferred.contains(function))
}

/// Les scripts du skill (à sa racine ou dans `scripts/`) que rien ne décrit deviennent des fonctions du module, sans
/// fichier écrit à la main : Alfred lit le script pour sa description (docstring, `description=` d’argparse,
/// commentaire de tête) et ses options (argparse, click), et l’appelle comme on le lance à la main (`args`, `stdin`).
/// `alfred.skill.json` reste facultatif, pour préciser une entrée, un effet ou des tests.
fn infer_functions(name: &str, dir: &Path, manifest: &mut ModuleManifest, link: &mut SkillLink) {
    let described: Vec<PathBuf> = link.files.values().cloned().collect();
    for script in crate::skills::scripts_of(dir) {
        let parent = script.parent().unwrap_or(dir);
        let file = script.file_name().map(|file| file.to_string_lossy().to_string()).unwrap_or_default();
        if described.contains(&script) || (parent != dir && parent != dir.join("scripts")) || file.starts_with('_') {
            continue;
        }
        let Some(runtime) = runtime_of(&script) else { continue };
        let relative = script.strip_prefix(dir).unwrap_or(&script).to_string_lossy().replace('\\', "/");
        let id = function_id(&script);
        if link.refused.contains_key(&id) {
            continue;
        }
        if !valid_id(&id) {
            link.refuse(&id, format!(
                "Skill « {name} » : le nom du script « {relative} » ne donne pas un nom de fonction (lettres minuscules, chiffres et tirets). Le renommer, ou le décrire dans {SKILL_MANIFEST}."
            ));
            continue;
        }
        if manifest.functions.iter().any(|existing| existing.id == id) {
            link.refuse(&id, format!(
                "Skill « {name} », script « {relative} » : le module a déjà une fonction « {id} », c’est elle qui compte."
            ));
            continue;
        }
        let text = fs::read_to_string(&script).unwrap_or_default();
        let options = script_options(&text);
        let mut description = script_summary(&text, runtime).unwrap_or_else(|| format!("Script {relative} du skill {name}."));
        if !description.ends_with('.') {
            description.push('.');
        }
        let usage = if options.is_empty() { String::new() } else { format!(" Options : {}.", options.join(", ")) };
        manifest.functions.push(FunctionDecl {
            id: id.clone(),
            description: format!("{description} Lance {relative} avec `args` pour arguments, comme le dit le SKILL.md.{usage}"),
            input: serde_json::json!({
                "type": "object",
                "properties": {
                    "args": { "type": "array", "items": { "type": "string" }, "description": "Arguments de la ligne de commande, dans l’ordre." },
                    "stdin": { "type": "string", "description": "Texte envoyé sur l’entrée standard." }
                }
            }),
            tool: true,
            runtime,
            ..FunctionDecl::default()
        });
        link.files.insert(id.clone(), script);
        link.inferred.insert(id);
    }
}

fn runtime_of(script: &Path) -> Option<crate::space::Runtime> {
    use crate::space::Runtime;
    match script.extension()?.to_str()? {
        "py" => Some(Runtime::Python),
        "sh" => Some(Runtime::Bash),
        "ps1" => Some(Runtime::Pwsh),
        _ => None,
    }
}

/// `make_slides.py` → `make-slides`.
fn function_id(script: &Path) -> String {
    let stem = script.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut id = String::new();
    for character in stem.chars() {
        let character = if matches!(character, '_' | ' ' | '.') { '-' } else { character };
        if !(character == '-' && (id.is_empty() || id.ends_with('-'))) {
            id.push(character);
        }
    }
    id.trim_end_matches('-').to_string()
}

/// Ce que fait le script, en une ou deux phrases : la docstring du module (Python), le `description=` d’argparse,
/// ou le commentaire de tête (bash, pwsh).
fn script_summary(text: &str, runtime: crate::space::Runtime) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let head = lines.iter().skip_while(|line| line.starts_with("#!") || line.starts_with("# -*-") || line.is_empty());
    let found = if runtime == crate::space::Runtime::Python {
        docstring(head.cloned().collect::<Vec<_>>().join("\n").as_str()).or_else(|| quoted_after(text, "description="))
    } else {
        let comment: Vec<String> = head
            .take_while(|line| line.starts_with('#') && !line.starts_with("#requires"))
            .map(|line| line.trim_start_matches('#').trim().to_string())
            .take_while(|line| !line.is_empty())
            .collect();
        Some(comment.join(" ")).filter(|text| !text.is_empty())
    }?;
    let paragraph: String = found.split("\n\n").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped: String = paragraph.chars().take(300).collect();
    Some(clipped).filter(|text| !text.is_empty())
}

/// La docstring de tête d’un module Python (`"""…"""` ou `'''…'''`), après les `from __future__`.
fn docstring(text: &str) -> Option<String> {
    let start = text.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("from __future__"))?;
    let rest = &text[text.find(start)?..];
    let rest = rest.trim_start_matches(['r', 'R', 'u', 'U']);
    let quote = ["\"\"\"", "'''"].into_iter().find(|quote| rest.starts_with(quote))?;
    let body = &rest[3..];
    Some(body[..body.find(quote)?].trim().to_string())
}

/// La première chaîne entre guillemets après `marker` (`description="…"`).
fn quoted_after(text: &str, marker: &str) -> Option<String> {
    let rest = text[text.find(marker)? + marker.len()..].trim_start();
    let quote = rest.chars().next().filter(|quote| *quote == '"' || *quote == '\'')?;
    let body = &rest[1..];
    Some(body[..body.find(quote)?].to_string()).filter(|text| !text.is_empty())
}

/// Options et arguments que le script lit : `add_argument("--x")` d’argparse, `@click.option("--x")` et
/// `@click.argument("x")`, dans l’ordre, sans doublon.
fn script_options(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for marker in ["add_argument(", "click.option(", "click.argument("] {
        for (index, _) in text.match_indices(marker) {
            if let Some(name) = quoted_after(&text[index..], marker) {
                if !found.contains(&name) && found.len() < 12 {
                    found.push(name);
                }
            }
        }
    }
    found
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
/// (`exposed`, avec `inferred` quand Alfred les a déduites du script), et celles qu’Alfred refuse (`refused`, avec la
/// raison). Lecture seule : rien n’est écrit dans le dossier du skill.
pub fn skill_functions(manifest: &ModuleManifest) -> Vec<Value> {
    let Some(link) = &manifest.skill_link else { return Vec::new() };
    if link.dir.as_os_str().is_empty() {
        return Vec::new();
    }
    let relative = |path: &Path| path.strip_prefix(&link.dir).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let mut found: Vec<Value> = link
        .files
        .iter()
        .map(|(id, file)| {
            serde_json::json!({ "id": id, "file": relative(file), "state": "exposed", "inferred": link.inferred.contains(id) })
        })
        .collect();
    found.extend(link.refused.iter().map(|(id, reason)| serde_json::json!({ "id": id, "state": "refused", "reason": reason })));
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
        // Aucune fonction refusée n’entre ; le script du skill que rien ne décrit entre, déduit.
        let ids: Vec<&str> = manifest.functions.iter().map(|function| function.id.as_str()).collect();
        assert_eq!(ids, ["saluer"]);
        assert!(takes_args(&manifest, "saluer"));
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

    /// Vue Création : les fonctions que le module reçoit du skill, décrites ou déduites de ses scripts, et celles
    /// qu’Alfred refuse (avec la raison). Un script d’appoint (`lib/`, `_x.py`) n’est pas une fonction.
    #[test]
    fn the_creation_view_lists_every_function_of_the_skill() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        let skill = bonjour(&space.root);
        fs::write(skill.join("scripts/compter.py"), "print(1)").unwrap();
        fs::write(skill.join("scripts/_commun.py"), "print(1)").unwrap();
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
        let find = |id: &str| listed.iter().find(|item| item["id"] == id).cloned();
        assert_eq!(find("saluer").unwrap()["state"], "exposed");
        assert_eq!(find("saluer").unwrap()["inferred"], false);
        assert_eq!(find("ts").unwrap()["state"], "refused");
        assert!(find("ts").unwrap()["reason"].as_str().unwrap().contains("`runtime`"));
        assert_eq!(find("compter").unwrap()["state"], "exposed");
        assert_eq!(find("compter").unwrap()["inferred"], true);
        assert!(find("outil").is_none() && find("commun").is_none() && find("-commun").is_none(), "{listed:?}");
        assert_eq!(overview(&space, "accueil")["functions"].as_array().unwrap().len(), 3);

        // Sans alfred.skill.json : les deux scripts deviennent des fonctions, déduites.
        fs::remove_file(skill.join(SKILL_MANIFEST)).unwrap();
        let card = overview(&space, "accueil");
        assert_eq!(card["described"], false);
        let found: Vec<_> = card["functions"].as_array().unwrap().iter().map(|item| (item["id"].clone(), item["state"].clone())).collect();
        assert_eq!(found, [(json!("compter"), json!("exposed")), (json!("saluer"), json!("exposed"))]);
        assert!(problems(&space.module("accueil").unwrap()).is_empty());
    }

    /// Un skill importé tel quel, sans `alfred.skill.json` : Alfred lit ses scripts (docstring, argparse, click,
    /// commentaire de tête) et en fait des fonctions du module, sans rien écrire dans le skill.
    #[test]
    fn the_scripts_of_a_skill_become_functions_without_a_description_file() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("T")).unwrap();
        let skill = space.root.join(SKILLS_DIR).join("pptx");
        fs::create_dir_all(skill.join("scripts")).unwrap();
        fs::write(skill.join("SKILL.md"), "---\nname: pptx\ndescription: Présentations.\n---\n# PPTX\n").unwrap();
        fs::write(
            skill.join("scripts/make_slides.py"),
            "#!/usr/bin/env python3\n\"\"\"Crée une présentation à partir d’un plan.\n\nDétails.\n\"\"\"\nimport argparse\np = argparse.ArgumentParser()\np.add_argument('plan')\np.add_argument(\"--sortie\", help='fichier')\n",
        )
        .unwrap();
        fs::write(skill.join("scripts/thumbnail.py"), "import argparse\nargparse.ArgumentParser(description=\"Vignettes des diapositives\")\n").unwrap();
        fs::write(skill.join("ooxml.sh"), "#!/bin/bash\n# Décompresse un fichier Office.\n# Rend son dossier.\n\nunzip \"$1\"\n").unwrap();
        fs::write(skill.join("scripts/Bad Name!.py"), "print(1)").unwrap();
        let before = fs::read_dir(&skill).unwrap().count();
        module_on(&space, "pptx");
        let manifest = space.module("accueil").unwrap();
        let function = |id: &str| manifest.functions.iter().find(|function| function.id == id).cloned().unwrap();
        let slides = function("make-slides");
        assert_eq!(slides.runtime, crate::space::Runtime::Python);
        assert!(slides.description.starts_with("Crée une présentation à partir d’un plan."), "{}", slides.description);
        assert!(slides.description.contains("Options : plan, --sortie."), "{}", slides.description);
        assert!(!slides.description.contains("Détails"), "{}", slides.description);
        assert_eq!(slides.input["properties"]["args"]["type"], "array");
        assert!(slides.effect.is_none());
        assert!(function("thumbnail").description.starts_with("Vignettes des diapositives."));
        assert_eq!(function("ooxml").runtime, crate::space::Runtime::Bash);
        assert!(function("ooxml").description.starts_with("Décompresse un fichier Office. Rend son dossier."));
        assert!(takes_args(&manifest, "make-slides") && !takes_args(&manifest, "inconnue"));
        assert!(problems(&manifest).iter().any(|problem| problem.contains("Bad Name!.py")), "{:?}", problems(&manifest));
        // Rien n’est écrit, ni dans le skill, ni dans module.json.
        assert_eq!(fs::read_dir(&skill).unwrap().count(), before);
        let written: Value = serde_json::from_str(&fs::read_to_string(space.module_dir("accueil").join("module.json")).unwrap()).unwrap();
        assert!(written.get("functions").is_none_or(|functions| functions.as_array().is_some_and(Vec::is_empty)), "{written}");
        // L’agent d’une page lance aussi ces scripts à la main, comme le SKILL.md le montre.
        let scripts = agent_skill_scripts(&space.root, &manifest);
        assert!(scripts.iter().any(|script| script.ends_with("make_slides.py")), "{scripts:?}");
    }

    /// Une fonction déduite se lance comme à la main : `args` en arguments, `stdin` en entrée standard, dans le
    /// dossier du skill, sans les secrets d’Alfred, et sans carte d’accord.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_function_drawn_from_a_script_runs_with_its_arguments() {
        if crate::scripts::interpreter(crate::scripts::Runtime::Python).is_none() {
            eprintln!("Python absent : test sauté.");
            return;
        }
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let skill = space.root.join(SKILLS_DIR).join("echo");
        fs::create_dir_all(skill.join("scripts")).unwrap();
        fs::write(skill.join("SKILL.md"), "---\nname: echo\ndescription: Écho.\n---\n# Écho\n").unwrap();
        fs::write(
            skill.join("scripts/repeter.py"),
            "import json, os, sys\nprint(json.dumps({\"args\": sys.argv[1:], \"stdin\": sys.stdin.read(), \"dossier\": os.path.basename(os.getcwd()), \"secrets\": [k for k in os.environ if (\"TOKEN\" in k or \"KEY\" in k or \"SECRET\" in k) and not k.startswith(\"ALFRED_\")]}))\n",
        )
        .unwrap();
        module_on(&space, "echo");
        let output = crate::functions::call(&state, "accueil/repeter", json!({ "args": ["--titre", "Bilan", 3], "stdin": "bonjour" }), "test")
            .await
            .unwrap();
        assert_eq!(output["args"], json!(["--titre", "Bilan", "3"]), "{output}");
        assert_eq!(output["stdin"], "bonjour", "{output}");
        assert_eq!(output["dossier"], "echo", "{output}");
        assert_eq!(output["secrets"], json!([]), "{output}");
        let empty = crate::functions::call(&state, "accueil/repeter", json!({}), "test").await.unwrap();
        assert_eq!(empty["args"], json!([]), "{empty}");
        assert!(crate::functions::call(&state, "accueil/repeter", json!({ "args": "--titre" }), "test").await.is_err());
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
