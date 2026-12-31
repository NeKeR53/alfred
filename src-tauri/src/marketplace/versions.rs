//! Comparer deux versions et tenir le journal des versions d’un module.

use super::adapters::module_files;
use std::path::Path;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::space as types;
use crate::kernel::app_db;


pub(super) fn parse_version(text: &str) -> Option<[u64; 3]> {
    types::parse_version(text)
}

pub(super) fn format_version(version: [u64; 3]) -> String {
    format!("{}.{}.{}", version[0], version[1], version[2])
}

/// Une version illisible d’un côté ne se compare pas : toute différence est alors signalée plutôt que tue.
pub(super) fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => candidate.trim() != current.trim(),
    }
}

/// Entrées du journal des versions d’un module, la plus récente d’abord : `(version, notes)`.
pub(super) fn changelog_entries(text: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            let version = title.split_whitespace().next().unwrap_or_default().trim_start_matches('v').to_string();
            entries.push((version, String::new()));
        } else if let Some((_, body)) = entries.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    entries.into_iter().map(|(version, body)| (version, body.trim().to_string())).collect()
}

pub(super) fn with_new_entry(previous: &str, version: &str, notes: &str) -> String {
    let date = app_db::now().chars().take(10).collect::<String>();
    let notes = notes.trim();
    let mut text = format!("## {version} — {date}\n\n");
    if !notes.is_empty() {
        text.push_str(notes);
        text.push_str("\n\n");
    }
    text.push_str(previous.trim_start());
    text
}

/// Notes des versions parues après `current` ; sans version de référence, celles de la dernière version.
pub(super) fn notes_since(module_dir: &Path, current: Option<&str>) -> String {
    // Notes affichées seulement : un historique absent n’en donne aucune, un historique illisible est noté au journal.
    let text = module_files::changelog(module_dir).unwrap_or_else(|error| {
        log::warn!("historique des versions illisible ({}) : {error}", module_dir.display());
        None
    });
    let entries = changelog_entries(&text.unwrap_or_default());
    let relevant: Vec<&(String, String)> = match current {
        Some(current) => entries.iter().filter(|(version, _)| is_newer(version, current)).collect(),
        None => entries.iter().take(1).collect(),
    };
    match relevant.as_slice() {
        [] => String::new(),
        [(_, notes)] => notes.clone(),
        several => several
            .iter()
            .map(|(version, notes)| format!("Version {version}\n{notes}").trim().to_string())
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// La version vue par l’utilisateur n’est plus celle du marketplace : il doit relire avant d’accepter.
pub(super) fn check_seen(name: &str, seen: Option<&str>, available: &str) -> AppResult<()> {
    match seen.map(str::trim).filter(|seen| !seen.is_empty()) {
        Some(seen) if seen.trim_start_matches('v') != available.trim_start_matches('v') => Err(AppError::new(format!(
            "La source propose maintenant « {name} » en v{available} (et non plus la v{seen}). Rien n’a changé : relire ce qu’elle apporte, puis réessayer."
        ))),
        _ => Ok(()),
    }
}

pub(super) fn same_major(left: &str, right: &str) -> bool {
    matches!((parse_version(left), parse_version(right)), (Some(left), Some(right)) if left[0] == right[0])
}

/// `candidate` passe à une version majeure plus haute que `current` (2.0.0 après 1.4.2 ; 0.5.0 après 0.4.2, comme `^`).
pub(super) fn is_major_step(candidate: &str, current: &str) -> bool {
    let compatibility = |version: [u64; 3]| if version[0] == 0 { (0, version[1]) } else { (version[0], 0) };
    matches!((parse_version(candidate), parse_version(current)), (Some(candidate), Some(current)) if compatibility(candidate) > compatibility(current))
}

/// Journal des versions sans les entrées que `keep` écarte ; le texte avant la première entrée est gardé tel quel.
pub(super) fn changelog_without(text: &str, keep: impl Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut kept = true;
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            kept = keep(title.split_whitespace().next().unwrap_or_default().trim_start_matches('v'));
        }
        if kept {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Journal des versions publié avec `version` : celui du marketplace (à la première publication, celui du module),
/// sans les entrées de `version` ou au-delà que le module tenait en attente (elles ont rempli les notes), et la
/// nouvelle entrée en tête.
pub(super) fn release_changelog(marketplace_history: Option<String>, local_history: &str, version: &str, notes: &str) -> String {
    let history = marketplace_history.unwrap_or_else(|| local_history.to_string());
    let history = changelog_without(&history, |entry| is_newer(version, entry));
    with_new_entry(&history, version, notes)
}
