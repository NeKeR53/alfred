//! La fiche d’un agent, dite au harnais dans sa propre configuration (AP-102) : les skills cochés sont chargés, les autres
//! retirés. Le harnais applique et répond lui-même ; Alfred ne refuse rien.
//!
//! | | Donne un skill | Retire les autres |
//! |---|---|---|
//! | Claude Code | `--plugin-dir <skill>` | `skillOverrides`, `disableBundledSkills`, `enabledPlugins` |
//! | Codex | `skills/extraRoots/set` | `skills.config`, `skills.bundled`, `features.plugins` |
//! | OpenCode | `skills` de sa configuration | règle `skill` |
//!
//! Vérifié avec Claude Code 2.1.355, Codex 0.179 et OpenCode 2.6.6.
//!
//! Commandes de l’utilisateur (`commands/`) : Claude Code les donne au modèle avec les skills ; `skillOverrides` les
//! retire aussi. Codex n’en a plus, et OpenCode ne les montre jamais au modèle. `/` et `$` de la saisie proposent donc les
//! seuls skills de la fiche (`agent_skill_fence::given_skills`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// Nom d’un skill pour Claude Code et Codex : celui de son en-tête, sinon celui de son dossier.
fn names_of(dir: &Path) -> BTreeSet<String> {
    let head = std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default();
    crate::agents::composer::header_name(&head).into_iter().chain(folder_name(dir)).collect()
}

fn folder_name(dir: &Path) -> Option<String> {
    dir.file_name().map(|name| name.to_string_lossy().into_owned())
}

/// Dossiers de skills sous `root`, sur `depth` niveaux.
fn skills_under(root: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for dir in entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()) {
        if dir.join("SKILL.md").is_file() {
            found.push(dir);
        } else if depth > 1 {
            skills_under(&dir, depth - 1, found);
        }
    }
}

/// Skills que les harnais trouvent seuls pour `cwd` : projet, compte, et ceux que Claude Code synchronise.
fn found_by_harness(cwd: &Path, home: &Option<PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in crate::agents::composer::skill_roots(cwd, home) {
        skills_under(&root, 3, &mut found);
    }
    found
}

/// Plugins de Claude Code à éteindre : ceux que les réglages allument, et ceux du compte (`<nom>@synced`). Jamais
/// `syncClaudeAiSkills` : ce réglage peut déplacer les skills de l’utilisateur.
fn claude_plugins(cwd: &Path, home: &Option<PathBuf>) -> BTreeSet<String> {
    let mut plugins = BTreeSet::new();
    let settings = home.iter().map(PathBuf::as_path).chain(cwd.ancestors());
    for file in settings.flat_map(|dir| ["settings.json", "settings.local.json"].map(|name| dir.join(".claude").join(name))) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
        plugins.extend(value["enabledPlugins"].as_object().into_iter().flatten().map(|(name, _)| name.clone()));
    }
    let Some(synced) = home.as_ref().map(|home| home.join(".claude/plugins/synced")) else { return plugins };
    for account in std::fs::read_dir(synced).into_iter().flatten().flatten() {
        for plugin in std::fs::read_dir(account.path()).into_iter().flatten().flatten() {
            let manifest = std::fs::read_to_string(plugin.path().join(".claude-plugin/plugin.json")).unwrap_or_default();
            let name = serde_json::from_str::<Value>(&manifest).ok().and_then(|value| value["name"].as_str().map(str::to_owned));
            plugins.extend(name.map(|name| format!("{name}@synced")));
        }
    }
    plugins
}

/// Commandes de l’utilisateur que Claude Code trouve sous `root`, par leur nom : `revue`, ou `projet:revue` dans un
/// sous-dossier.
fn commands_under(root: &Path, prefix: &str, depth: usize, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            if let (Some(folder), true) = (folder_name(&path), depth > 1) {
                commands_under(&path, &format!("{prefix}{folder}:"), depth - 1, found);
            }
        } else if path.extension().is_some_and(|extension| extension == "md") {
            found.extend(path.file_stem().map(|stem| format!("{prefix}{}", stem.to_string_lossy())));
        }
    }
}

/// Réglages de Claude Code qui ne laissent que les skills donnés par `--plugin-dir`. Un skill donné ainsi porte le nom de son
/// plugin : couper son homonyme du poste ne le touche pas.
pub fn claude_settings(cwd: &Path, home: &Option<PathBuf>) -> Value {
    let mut off = Map::new();
    for name in found_by_harness(cwd, home).iter().flat_map(|dir| names_of(dir)) {
        // Un skill synchronisé répond aussi sous le nom de son espace réservé.
        off.insert(format!("anthropic-skills:{name}"), json!("off"));
        off.insert(name, json!("off"));
    }
    let mut commands = vec!["doctor".to_string(), "plugin-authoring".to_string()];
    for root in crate::agents::composer::claude_command_roots(cwd, home) {
        commands_under(&root, "", 6, &mut commands);
    }
    off.extend(commands.into_iter().map(|name| (name, json!("off"))));
    let plugins: Map<String, Value> = claude_plugins(cwd, home).into_iter().map(|name| (name, json!(false))).collect();
    json!({ "disableBundledSkills": true, "skillOverrides": off, "enabledPlugins": plugins })
}

/// Réglages de `codex app-server` qui ne laissent que `given` : les autres se coupent par leur nom, et un skill donné se
/// rallume par son chemin, car la dernière entrée l’emporte. Un homonyme du poste se coupe par son chemin.
pub fn codex_config(given: &[String], cwd: &Path, home: &Option<PathBuf>) -> Vec<String> {
    // Une chaîne JSON est une chaîne TOML.
    let entry = |key: &str, value: &str, enabled: bool| format!("{{{key}={},enabled={enabled}}}", json!(value));
    let file = |dir: &Path| crate::agents::real(dir).join("SKILL.md").to_string_lossy().into_owned();
    let names: BTreeSet<String> = found_by_harness(cwd, home).iter().flat_map(|dir| names_of(dir)).collect();
    let mut entries: Vec<String> = names.iter().map(|name| entry("name", name, false)).collect();
    // Codex suit les liens d’un dossier, ou non : les deux chemins.
    let paths: BTreeSet<String> = given.iter().map(Path::new).flat_map(|dir| [dir.join("SKILL.md").to_string_lossy().into_owned(), file(dir)]).collect();
    entries.extend(paths.iter().map(|path| entry("path", path, true)));
    vec!["skills.bundled.enabled=false".into(), "features.plugins=false".into(), format!("skills.config=[{}]", entries.join(","))]
}

/// Règles de session d’OpenCode : aucun skill, puis ceux de la fiche, par leur identifiant (le nom du dossier).
pub fn opencode_rules(given: &[String]) -> Vec<Value> {
    let rule = |resource: &str, effect: &str| json!({ "action": "skill", "resource": resource, "effect": effect });
    let allowed = given.iter().filter_map(|dir| folder_name(Path::new(dir))).map(|id| rule(&id, "allow"));
    std::iter::once(rule("*", "deny")).chain(allowed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(root: &Path, folder: &str, name: &str) -> String {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: Essai\n---\n")).unwrap();
        dir.to_string_lossy().into_owned()
    }

    #[test]
    fn a_card_becomes_the_configuration_of_each_harness() {
        let dir = tempfile::tempdir().unwrap();
        let (home, cwd) = (dir.path().join("home"), dir.path().join("espace"));
        std::fs::create_dir_all(&cwd).unwrap();
        let personal = home.join(".claude/skills");
        let meteo = skill(&cwd.join("skills"), "meteo", "meteo");
        skill(&personal, "secret", "Le Secret");
        skill(&personal, "meteo", "meteo");
        skill(&personal.join("synced/compte"), "pdf", "pdf");
        std::fs::write(home.join(".claude/settings.json"), r#"{ "enabledPlugins": { "outil@place": true } }"#).unwrap();
        let synced = home.join(".claude/plugins/synced/compte/bureau~g2/.claude-plugin");
        std::fs::create_dir_all(&synced).unwrap();
        std::fs::write(synced.join("plugin.json"), r#"{ "name": "bureau" }"#).unwrap();
        for command in [home.join(".claude/commands/perso.md"), cwd.join(".claude/commands/equipe/revue.md")] {
            std::fs::create_dir_all(command.parent().unwrap()).unwrap();
            std::fs::write(command, "Corps").unwrap();
        }
        let home = Some(home);

        let claude = claude_settings(&cwd, &home);
        for name in ["secret", "Le Secret", "pdf", "anthropic-skills:pdf", "doctor", "perso", "equipe:revue"] {
            assert_eq!(claude["skillOverrides"][name], "off", "{name} : {claude}");
        }
        assert_eq!(claude["enabledPlugins"], json!({ "outil@place": false, "bureau@synced": false }));
        assert!(claude.get("syncClaudeAiSkills").is_none(), "ce réglage déplace les skills de l’utilisateur");

        let codex = codex_config(&[meteo.clone()], &cwd, &home).join(" ");
        let last = codex.rfind("enabled=true").unwrap();
        assert!(codex.contains("{name=\"Le Secret\",enabled=false}") && codex.rfind("enabled=false").unwrap() < last, "{codex}");

        assert_eq!(opencode_rules(&[meteo]), vec![
            json!({ "action": "skill", "resource": "*", "effect": "deny" }),
            json!({ "action": "skill", "resource": "meteo", "effect": "allow" }),
        ]);
    }
}
