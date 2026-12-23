//! Références de la saisie, reprises de OneApp (`composer_references.rs`) : `@` cherche un fichier du dossier de
//! travail de la conversation, `command` et `skill` listent les commandes et les skills que le harnais de la
//! conversation sait lire (l’interface les réunit pour `/`, n’affiche que les skills pour `$`). Dans la conversation d’un
//! agent à fiche, ce sont les skills que son harnais reçoit (`agent_skill_fence::given_skills`), et rien d’autre.
//! La recherche est bornée (profondeur, nombre d’entrées visitées, nombre de résultats) et ne sort jamais du dossier.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use crate::error::{arg, AppError, AppResult};
use crate::state::AppState;

const MAX_VISITED: usize = 20_000;
const MAX_FILES: usize = 50;
const MAX_DEPTH: usize = 12;
const MAX_CATALOG: usize = 2_000;
const IGNORED: [&str; 7] = [
    ".git",
    "node_modules",
    "target",
    "dist",
    ".next",
    ".alfred",
    ".DS_Store",
];

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ReferenceKind {
    File,
    Skill,
    Command,
}

#[derive(Debug, Serialize)]
pub struct Reference {
    pub name: String,
    pub path: String,
    pub kind: ReferenceKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

pub async fn handle(
    state: &Arc<AppState>,
    command: &str,
    args: &Value,
) -> Option<AppResult<Value>> {
    if command != "composer.references" {
        return None;
    }
    Some(
        async {
            let cwd: String = arg(args, "cwd")?;
            let provider: String = arg(args, "provider")?;
            let kind: String = arg(args, "kind")?;
            let query: String = arg(args, "query")?;
            // Conversation d’une page : `$` et `/` ne proposent que les skills de son module, comme l’agent les voit
            // (`agents::session`, `given_skills_only`) ; ni les commandes ni les skills du harnais.
            // Conversation d’Alfred sur un module (`module`, fixé par Ctrl+N) : de même, avant même sa première session.
            let conversation: Option<String> = crate::error::opt_arg(args, "conversation")?;
            let module: Option<String> = crate::error::opt_arg::<String>(args, "module")?.filter(|module| crate::space::valid_id(module));
            // Le périmètre d’un passage d’automatisation n’est pas celui d’un module, comme dans `session::apply_scope`.
            let scoped = conversation
                .as_deref()
                .and_then(|conversation| crate::agent_tools::scope_of(state, conversation))
                .filter(|scope| !crate::agents::unattended::is_run_scope(scope))
                .map(|scope| scope.module)
                .or(module);
            if let (Some(module), false) = (scoped, kind == "file") {
                return Ok(serde_json::to_value(page_skills(state, &module))?);
            }
            // Agent choisi dans la saisie, avant même le premier message ; sinon celui que la conversation a déjà.
            let agent = crate::error::opt_arg::<String>(args, "agent")?
                .or_else(|| conversation.as_deref().map(|conversation| crate::agent_roster::agent_of(state, conversation)));
            if let (Some(agent), false) = (agent, kind == "file") {
                let state = state.clone();
                let given = tokio::task::spawn_blocking(move || crate::agent_skill_fence::given_skills(&state, &agent))
                    .await
                    .map_err(|_| AppError::new("La recherche de références a été interrompue."))??;
                if let Some(skills) = given {
                    return Ok(serde_json::to_value(skills.into_iter().map(skill_reference).collect::<Vec<_>>())?);
                }
            }
            if !["claude", "codex", "opencode"].contains(&provider.as_str())
                || !["file", "command", "skill"].contains(&kind.as_str())
                || query.len() > 500
                || query.chars().any(char::is_control)
                || cwd.len() > 32_000
            {
                return Err(AppError::new("Recherche de références invalide."));
            }
            let found = tokio::task::spawn_blocking(move || {
                let cwd = PathBuf::from(&cwd);
                if !cwd.is_absolute() || !cwd.is_dir() {
                    return Err(AppError::new(
                        "Le dossier de travail de la conversation est inaccessible.",
                    ));
                }
                if kind == "file" {
                    search_files(&cwd, &query)
                } else {
                    Ok(catalog(&cwd, &provider, &kind, &home_dir()))
                }
            })
            .await
            .map_err(|_| AppError::new("La recherche de références a été interrompue."))??;
            Ok(serde_json::to_value(found)?)
        }
        .await,
    )
}

/// Skills de l’agent d’une page du module : `skill`, puis ceux de `skills` (`skill_modules::agent_skills`).
fn page_skills(state: &AppState, module: &str) -> Vec<Reference> {
    let Ok(space) = state.space() else { return Vec::new() };
    let Ok(manifest) = space.module(module) else { return Vec::new() };
    crate::skill_modules::agent_skills(&space.root, &manifest)
        .into_iter()
        .map(|(name, dir)| {
            let file = dir.join("SKILL.md");
            Reference { description: description_of(&file), name, path: file.to_string_lossy().into_owned(), kind: ReferenceKind::Skill }
        })
        .collect()
}

fn skill_reference(skill: crate::skills::Skill) -> Reference {
    Reference { name: skill.name, path: skill.path, kind: ReferenceKind::Skill, description: skill.description }
}

fn home_dir() -> Option<PathBuf> {
    crate::dispatch::home_dir()
}

/// Fichiers et dossiers dont le chemin relatif contient la recherche, ou en reprend les lettres dans l’ordre (à
/// partir de trois lettres : « sft » trouve « src/fichier.ts »). Les liens symboliques ne sont pas suivis.
pub fn search_files(root: &Path, query: &str) -> AppResult<Vec<Reference>> {
    let root = root
        .canonicalize()
        .map_err(|_| AppError::new("Le dossier de travail est inaccessible."))?;
    let query = query.replace('\\', "/").to_lowercase();
    let mut pending = vec![(root.clone(), 0)];
    let mut result = Vec::new();
    let mut visited = 0;
    'walk: while let Some((directory, depth)) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) if directory == root => {
                return Err(AppError::new("Impossible de lire le dossier de travail."))
            }
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_VISITED || result.len() >= MAX_FILES {
                break 'walk;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if IGNORED.contains(&name.as_str()) {
                continue;
            }
            let path = entry.path();
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let normalized = relative.to_lowercase();
            let mut letters = query.chars().peekable();
            for character in normalized.chars() {
                if letters.peek() == Some(&character) {
                    letters.next();
                }
            }
            if normalized.contains(&query)
                || (query.chars().count() >= 3 && letters.peek().is_none())
            {
                result.push(Reference {
                    name: format!("{relative}{}", if kind.is_dir() { "/" } else { "" }),
                    path: path.to_string_lossy().into_owned(),
                    kind: ReferenceKind::File,
                    description: None,
                });
            }
            if kind.is_dir() && depth < MAX_DEPTH {
                pending.push((path, depth + 1));
            }
        }
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

/// Dossiers où chaque harnais lit ses commandes et ses skills : le dossier de travail et ses parents, puis le
/// dossier personnel. Le premier trouvé l’emporte, comme pour le harnais.
fn catalog_roots(cwd: &Path, provider: &str, kind: &str, home: &Option<PathBuf>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    match (provider, kind) {
        ("claude", _) => {
            let folder = if kind == "skill" {
                "skills"
            } else {
                "commands"
            };
            roots.extend(
                cwd.ancestors()
                    .map(|ancestor| ancestor.join(".claude").join(folder)),
            );
            roots.extend(home.iter().map(|home| home.join(".claude").join(folder)));
        }
        ("codex", _) => {
            let codex = std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(".codex")));
            if kind == "skill" {
                roots.extend(cwd.ancestors().flat_map(|ancestor| {
                    [
                        ancestor.join(".agents").join("skills"),
                        ancestor.join(".codex").join("skills"),
                    ]
                }));
                roots.extend(codex.iter().map(|codex| codex.join("skills")));
                roots.extend(home.iter().map(|home| home.join(".agents").join("skills")));
            } else {
                roots.extend(codex.iter().map(|codex| codex.join("prompts")));
            }
        }
        _ => {
            if kind == "skill" {
                for ancestor in cwd.ancestors() {
                    for folder in [".opencode", ".agents", ".claude"] {
                        roots.push(ancestor.join(folder).join("skills"));
                    }
                }
            } else {
                roots.extend(
                    cwd.ancestors()
                        .map(|ancestor| ancestor.join(".opencode").join("commands")),
                );
            }
            let config = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(".config")));
            roots.extend(config.iter().map(|config| {
                config.join("opencode").join(if kind == "skill" {
                    "skills"
                } else {
                    "commands"
                })
            }));
            if kind == "skill" {
                roots.extend(
                    home.iter().flat_map(|home| {
                        [home.join(".agents").join("skills"), home.join(".claude").join("skills")]
                    }),
                );
            }
        }
    }
    roots
}

/// Dossiers de skills que lit au moins un harnais (Claude Code, Codex ou OpenCode), pour un dossier de travail : ceux
/// de `catalog_roots` réunis, sans doublon, dans l’ordre du premier harnais qui les lit.
pub(crate) fn skill_roots(cwd: &Path, home: &Option<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    ["claude", "codex", "opencode"]
        .into_iter()
        .flat_map(|provider| catalog_roots(cwd, provider, "skill", home))
        .filter(|root| seen.insert(root.clone()))
        .collect()
}

/// Dossiers où Claude Code lit ses commandes, pour un dossier de travail.
pub(crate) fn claude_command_roots(cwd: &Path, home: &Option<PathBuf>) -> Vec<PathBuf> {
    catalog_roots(cwd, "claude", "command", home)
}

/// `description:` de l’en-tête YAML d’un fichier Markdown, pour la liste des suggestions.
fn description_of(path: &Path) -> Option<String> {
    header_description(&fs::read_to_string(path).ok()?)
}

/// `name:` de l’en-tête YAML d’un fichier Markdown, sur une ligne (guillemets retirés).
pub(crate) fn header_name(text: &str) -> Option<String> {
    let header = text.strip_prefix("---")?.split("\n---").next()?;
    header.lines().find_map(|line| {
        let value = line.strip_prefix("name:")?.trim().trim_matches(|c| c == '"' || c == '\'');
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Valeur de `description:` sur une ligne (guillemets retirés) ou en bloc YAML (`>`, `>-`, `|`…) : les lignes
/// indentées qui suivent sont réunies en une seule.
pub(crate) fn header_description(text: &str) -> Option<String> {
    let header = text.strip_prefix("---")?.split("\n---").next()?;
    let mut lines = header.lines();
    while let Some(line) = lines.next() {
        let Some(value) = line.trim_start().strip_prefix("description:") else { continue };
        let value = value.trim();
        let text = if value.starts_with(['>', '|']) {
            lines
                .by_ref()
                .take_while(|next| next.starts_with([' ', '\t']) || next.trim().is_empty())
                .map(str::trim)
                .filter(|next| !next.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            value.trim_matches(|c| c == '"' || c == '\'').to_string()
        };
        return (!text.is_empty()).then(|| text.chars().take(200).collect());
    }
    None
}

fn catalog(cwd: &Path, provider: &str, kind: &str, home: &Option<PathBuf>) -> Vec<Reference> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for root in catalog_roots(cwd, provider, kind, home) {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten().take(MAX_CATALOG) {
            let path = if kind == "skill" {
                entry.path().join("SKILL.md")
            } else {
                entry.path()
            };
            if !path.is_file() || path.extension().is_none_or(|extension| extension != "md") {
                continue;
            }
            let name = if kind == "skill" {
                entry.file_name().to_string_lossy().into_owned()
            } else {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            if !seen.insert(name.clone()) {
                continue;
            }
            result.push(Reference {
                description: description_of(&path),
                name,
                path: path.to_string_lossy().into_owned(),
                kind: if kind == "skill" {
                    ReferenceKind::Skill
                } else {
                    ReferenceKind::Command
                },
            });
            if result.len() >= MAX_CATALOG {
                return result;
            }
        }
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Conversation d’une page : `$` et `/` ne donnent que les skills de son module, pas ceux du harnais ni de
    /// l’espace. Une autre conversation garde le catalogue du harnais.
    #[tokio::test]
    async fn a_page_conversation_lists_only_the_skills_of_its_module() {
        let (state, dir) = crate::clients::testing::test_state();
        let space = state.space().unwrap();
        for (name, text) in [("pptx", "Présentations"), ("autre", "Autre")] {
            let skill = space.root.join("skills").join(name);
            fs::create_dir_all(&skill).unwrap();
            fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: {text}\n---\n")).unwrap();
        }
        fs::create_dir_all(space.root.join(".claude/skills/local")).unwrap();
        fs::write(space.root.join(".claude/skills/local/SKILL.md"), "---\nname: local\n---\n").unwrap();
        crate::skill_modules::create_module(&space, "pptx").unwrap();
        let scope = crate::app_db::AgentScope { module: "pptx".into(), ..Default::default() };
        crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "page-1", &scope).unwrap();
        let cwd = space.root.to_string_lossy().to_string();
        let names = |found: Value| found.as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        for kind in ["skill", "command"] {
            for provider in ["claude", "codex", "opencode"] {
                let args = serde_json::json!({ "cwd": cwd, "provider": provider, "kind": kind, "query": "", "conversation": "page-1" });
                let found = handle(&state, "composer.references", &args).await.unwrap().unwrap();
                assert_eq!(names(found.clone()), ["pptx"], "{provider} {kind}");
                assert_eq!(found[0]["description"], "Présentations");
            }
        }
        // Conversation d’Alfred sur le module, avant sa première session (pas encore de périmètre) : de même.
        let bound = serde_json::json!({ "cwd": cwd, "provider": "codex", "kind": "command", "query": "", "conversation": "neuve", "module": "pptx" });
        assert_eq!(names(handle(&state, "composer.references", &bound).await.unwrap().unwrap()), ["pptx"]);
        let free = serde_json::json!({ "cwd": cwd, "provider": "claude", "kind": "skill", "query": "", "conversation": "libre" });
        assert!(names(handle(&state, "composer.references", &free).await.unwrap().unwrap()).contains(&"local".to_string()));
        drop(dir);
    }

    /// Agent à fiche : `/` et `$` donnent les skills que le harnais reçoit (`SkillFence::given`), et rien d’autre, dans
    /// les trois harnais, avant et après le rattachement de la conversation. La fiche se relit à chaque demande.
    #[tokio::test]
    async fn an_agent_conversation_lists_exactly_the_skills_its_harness_receives() {
        let (state, dir) = crate::clients::testing::test_state();
        let space = state.space().unwrap();
        for name in ["un", "deux", "trois", "quatre"] {
            let skill = space.root.join("skills").join(name);
            fs::create_dir_all(&skill).unwrap();
            fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: Skill {name}\n---\n")).unwrap();
        }
        fs::create_dir_all(space.root.join(".claude/skills/local")).unwrap();
        fs::write(space.root.join(".claude/skills/local/SKILL.md"), "---\nname: local\n---\n").unwrap();
        for folder in [".claude/commands", ".opencode/commands"] {
            fs::create_dir_all(space.root.join(folder)).unwrap();
            fs::write(space.root.join(folder).join("publier.md"), "Corps").unwrap();
        }
        let save = |skills: &[&str]| {
            let existing = crate::agent_roster::find(&state, "veille").unwrap().is_some();
            let card = json!({ "id": "veille", "name": "Veille", "mission": "Suit la presse.", "skills": skills, "existing": existing });
            crate::agent_roster::save_by_user(&state, &card).unwrap();
        };
        let cwd = space.root.to_string_lossy().to_string();
        let ask = async |provider: &str, kind: &str, extra: Value| {
            let mut args = json!({ "cwd": cwd, "provider": provider, "kind": kind, "query": "" });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            handle(&state, "composer.references", &args).await.unwrap()
        };
        let folders = |found: &Value| {
            let mut dirs: Vec<PathBuf> =
                found.as_array().unwrap().iter().map(|item| Path::new(item["path"].as_str().unwrap()).parent().unwrap().to_path_buf()).collect();
            dirs.sort();
            dirs
        };
        let given = || {
            let mut dirs = crate::agent_skill_fence::skill_fence_of(&state, "veille").unwrap().given;
            dirs.sort();
            dirs
        };

        save(&["un", "deux", "trois"]);
        assert_eq!(given().len(), 3);
        crate::agent_roster::bind(&state, "ouverte", "veille").unwrap();
        // Un passage d’automatisation : l’agent y garde sa fiche.
        let run = crate::app_db::AgentScope { module: "automatisation:matin".into(), ..Default::default() };
        crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "passage", &run).unwrap();
        for provider in ["claude", "codex", "opencode"] {
            for kind in ["skill", "command"] {
                for who in [
                    json!({ "agent": "veille" }),
                    json!({ "agent": "veille", "conversation": "neuve" }),
                    json!({ "agent": "veille", "conversation": "passage" }),
                    json!({ "conversation": "ouverte" }),
                ] {
                    let found = ask(provider, kind, who.clone()).await.unwrap();
                    assert_eq!(folders(&found), given(), "{provider} {kind} {who}");
                    assert!(found.as_array().unwrap().iter().all(|item| item["kind"] == "skill" && item["description"].is_string()), "{found}");
                }
            }
        }

        // Fiche modifiée, puis sans aucun skill.
        save(&["quatre"]);
        assert_eq!(ask("opencode", "command", json!({ "agent": "veille" })).await.unwrap()[0]["name"], "quatre");
        save(&[]);
        assert_eq!(ask("opencode", "skill", json!({ "agent": "veille" })).await.unwrap(), json!([]));

        // Alfred et Builder gardent le catalogue du harnais ; `@` cherche toujours les fichiers.
        for agent in ["alfred", "builder"] {
            assert!(ask("claude", "skill", json!({ "agent": agent })).await.unwrap().to_string().contains("local"), "{agent}");
            assert!(ask("claude", "command", json!({ "agent": agent })).await.unwrap().to_string().contains("publier"), "{agent}");
        }
        let args = json!({ "cwd": cwd, "provider": "claude", "kind": "file", "query": "publier", "agent": "veille" });
        assert_eq!(handle(&state, "composer.references", &args).await.unwrap().unwrap()[0]["kind"], "file");

        // Une fiche retirée, ou un dossier de skills illisible : une erreur, jamais une liste vide.
        assert!(ask("claude", "skill", json!({ "agent": "absent" })).await.is_err());
        save(&["un"]);
        fs::rename(space.root.join("skills"), space.root.join("skills-avant")).unwrap();
        fs::write(space.root.join("skills"), "").unwrap();
        assert!(ask("claude", "skill", json!({ "agent": "veille" })).await.is_err());
        drop(dir);
    }

    #[test]
    fn a_folded_yaml_description_is_read_as_one_line() {
        let folded = "---\nname: anti\ndescription: >-\n  Bans the tells\n  of a vibecoded site.\nallowed-tools:\n  - Bash\n---\nCorps";
        assert_eq!(header_description(folded).as_deref(), Some("Bans the tells of a vibecoded site."));
        assert_eq!(header_description("---\ndescription: 'Relit'\n---\n").as_deref(), Some("Relit"));
        assert_eq!(header_description("---\nname: x\n---\n"), None);
    }
    use serde_json::json;

    #[test]
    fn files_are_searched_inside_the_folder_without_build_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(root.join("src/fichier.ts"), "").unwrap();
        fs::write(root.join("node_modules/pkg/ignore.ts"), "").unwrap();
        let found = search_files(root, ".ts").unwrap();
        assert_eq!(
            found
                .iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>(),
            ["src/fichier.ts"]
        );
        assert_eq!(
            search_files(root, "sft").unwrap().len(),
            1,
            "les lettres dans l’ordre suffisent"
        );
        assert!(search_files(root, "absent").unwrap().is_empty());
        assert_eq!(search_files(root, "src").unwrap()[0].name, "src/");
    }

    /// Le parcours complet de la saisie : `command` et `skill` rendent les commandes et les skills du harnais de la conversation,
    /// `@` les fichiers du dossier de travail ; une demande malformée est refusée.
    #[tokio::test]
    async fn the_composer_lists_the_harness_commands_skills_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let project = dir.path().join("projet");
        fs::create_dir_all(project.join(".claude/commands")).unwrap();
        fs::create_dir_all(project.join(".claude/skills/relire-page")).unwrap();
        fs::create_dir_all(project.join(".opencode/commands")).unwrap();
        fs::write(
            project.join(".claude/commands/publier.md"),
            "---\ndescription: Publie le module\n---\nCorps",
        )
        .unwrap();
        fs::write(
            project.join(".claude/skills/relire-page/SKILL.md"),
            "---\nname: relire-page\ndescription: \"Relit une page\"\n---\n",
        )
        .unwrap();
        fs::write(project.join(".opencode/commands/deployer.md"), "Corps").unwrap();
        fs::write(project.join("notes.md"), "").unwrap();
        let cwd = project.to_string_lossy().to_string();

        let commands = crate::dispatch::dispatch(
            state.clone(),
            "composer.references",
            json!({ "cwd": cwd, "provider": "claude", "kind": "command", "query": "" }),
        )
        .await
        .unwrap();
        let skills = crate::dispatch::dispatch(
            state.clone(),
            "composer.references",
            json!({ "cwd": cwd, "provider": "claude", "kind": "skill", "query": "" }),
        )
        .await
        .unwrap();
        let names: Vec<(String, String)> = commands
            .as_array()
            .unwrap()
            .iter()
            .chain(skills.as_array().unwrap().iter())
            .map(|item| {
                (
                    item["kind"].as_str().unwrap().to_string(),
                    item["name"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert!(
            names.contains(&("command".into(), "publier".into())),
            "{names:?}"
        );
        assert!(
            names.contains(&("skill".into(), "relire-page".into())),
            "{names:?}"
        );
        assert!(
            !names.iter().any(|(_, name)| name == "deployer"),
            "les commandes d’OpenCode ne sont pas celles de Claude"
        );
        assert!(
            commands.as_array().unwrap().iter().all(|item| item["kind"] == "command"),
            "`command` ne rend que les commandes : les skills ont leur propre catalogue"
        );
        assert!(skills.as_array().unwrap().iter().all(|item| item["kind"] == "skill"));
        let skill = skills
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["name"] == "relire-page")
            .unwrap();
        assert_eq!(skill["description"], "Relit une page");

        let opencode = crate::dispatch::dispatch(
            state.clone(),
            "composer.references",
            json!({ "cwd": cwd, "provider": "opencode", "kind": "command", "query": "" }),
        )
        .await
        .unwrap();
        assert!(opencode.to_string().contains("deployer"));

        let files = crate::dispatch::dispatch(
            state.clone(),
            "composer.references",
            json!({ "cwd": cwd, "provider": "codex", "kind": "file", "query": "notes" }),
        )
        .await
        .unwrap();
        assert_eq!(files[0]["name"], "notes.md");

        let refused = crate::dispatch::dispatch(
            state.clone(),
            "composer.references",
            json!({ "cwd": "relatif", "provider": "claude", "kind": "file", "query": "" }),
        )
        .await;
        assert!(refused.is_err());
    }
}
