//! Les fichiers de skills et de commandes des harnais : leurs dossiers, et l’en-tête d’un fichier Markdown.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Dossiers où chaque harnais lit ses commandes et ses skills : le dossier de travail et ses parents, puis le
/// dossier personnel. Le premier trouvé l’emporte, comme pour le harnais.
pub(crate) fn catalog_roots(cwd: &Path, provider: &str, kind: &str, home: &Option<PathBuf>) -> Vec<PathBuf> {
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
    crate::agents::api::PROVIDERS
        .into_iter()
        .flat_map(|provider| catalog_roots(cwd, provider, "skill", home))
        .filter(|root| seen.insert(root.clone()))
        .collect()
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
