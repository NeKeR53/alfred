//! Le compte rendu : sa forme, le document exporté et la transcription en texte.

use std::path::Path;
use serde_json::{json, Value};
use crate::documents::api::{Block, Writing};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

use super::adapters::files;
use super::api::clock;
use super::library::get;

/// Le compte rendu doit avoir cette forme (celle du schéma demandé au modèle par la page).
pub(super) fn check_summary(summary: &Value) -> AppResult<()> {
    let ok = summary["summary"].is_string()
        && summary["decisions"].as_array().is_some_and(|items| items.iter().all(Value::is_string))
        && summary["actions"].as_array().is_some_and(|items| items.iter().all(|a| a["task"].is_string()));
    if ok {
        Ok(())
    } else {
        Err(AppError::new("Compte rendu mal formé : il faut `summary`, `decisions` (textes) et `actions` (`owner`, `task`, `due`)."))
    }
}

/// Les blocs du document exporté : en-tête, compte rendu, puis la transcription par locuteur.
pub fn export_blocks(meeting: &Value) -> Vec<Block> {
    let mut blocks = Vec::new();
    let speakers: std::collections::HashMap<i64, String> = meeting["speakers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s["speaker"].as_i64()?, s["name"].as_str()?.to_string())))
        .collect();
    let date = meeting["createdAt"].as_str().unwrap_or_default().get(..10).unwrap_or_default().to_string();
    let mut header = format!("Le {date}, durée {}", clock(meeting["durationMs"].as_i64().unwrap_or(0)));
    if !speakers.is_empty() {
        let mut names: Vec<&String> = speakers.values().collect();
        names.sort();
        header.push_str(&format!(". Participants : {}", names.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")));
    }
    blocks.push(Block::Paragraph { text: format!("{header}.") });
    let summary = &meeting["summary"];
    if summary.is_object() {
        blocks.push(Block::Heading { text: "Résumé".into(), level: 2 });
        blocks.push(Block::Paragraph { text: summary["summary"].as_str().unwrap_or_default().to_string() });
        let decisions: Vec<String> = summary["decisions"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
        if !decisions.is_empty() {
            blocks.push(Block::Heading { text: "Décisions".into(), level: 2 });
            blocks.push(Block::List { items: decisions, ordered: false });
        }
        let actions: Vec<Vec<Value>> = summary["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| vec![json!(a["owner"].as_str().unwrap_or("")), json!(a["task"].as_str().unwrap_or("")), json!(a["due"].as_str().unwrap_or(""))])
            .collect();
        if !actions.is_empty() {
            blocks.push(Block::Heading { text: "Actions".into(), level: 2 });
            blocks.push(Block::Table { columns: vec!["Qui".into(), "Quoi".into(), "Échéance".into()], rows: actions, widths: vec![1.0, 3.0, 1.0] });
        }
    }
    blocks.push(Block::Heading { text: "Transcription".into(), level: 2 });
    for segment in meeting["segments"].as_array().into_iter().flatten() {
        let who = segment["speaker"].as_i64().and_then(|s| speakers.get(&s)).map(|name| format!(" {name} :")).unwrap_or_default();
        blocks.push(Block::Paragraph { text: format!("[{}]{who} {}", clock(segment["startMs"].as_i64().unwrap_or(0)), segment["text"].as_str().unwrap_or_default()) });
    }
    blocks
}

/// Le document d’une réunion : nom de fichier, type et contenu.
pub(super) fn export_bytes(state: &AppState, id: &str, format: &str) -> AppResult<(String, &'static str, Vec<u8>)> {
    let meeting = get(state, id)?;
    let title = meeting["title"].as_str().unwrap_or("Réunion").to_string();
    let blocks = export_blocks(&meeting);
    let (mime, bytes) = match format {
        "docx" => ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", state.port::<dyn Writing>().docx(Some(&title), &blocks)?),
        "pdf" => ("application/pdf", state.port::<dyn Writing>().pdf(Some(&title), &blocks)),
        "md" => ("text/markdown", markdown(&title, &blocks).into_bytes()),
        other => return Err(AppError::new(format!("Format d’export inconnu : {other} (docx, pdf ou md)."))),
    };
    let safe: String = title.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
    Ok((format!("{}.{format}", safe.trim()), mime, bytes))
}

pub(super) fn export(state: &AppState, id: &str, format: &str, path: &Path) -> AppResult<Value> {
    let (_, _, bytes) = export_bytes(state, id, format)?;
    files::write_export(path, &bytes).map_err(|error| AppError::new(format!("Export impossible : {error}.")))?;
    Ok(json!({ "path": path, "bytes": bytes.len() }))
}

pub(super) fn markdown(title: &str, blocks: &[Block]) -> String {
    let mut out = format!("# {title}\n\n");
    for block in blocks {
        match block {
            Block::Heading { text, level } => out.push_str(&format!("{} {text}\n\n", "#".repeat(usize::from(*level) + 1))),
            Block::Paragraph { text } => out.push_str(&format!("{text}\n\n")),
            Block::List { items, .. } => {
                items.iter().for_each(|item| out.push_str(&format!("- {item}\n")));
                out.push('\n');
            }
            Block::Table { columns, rows, .. } => {
                out.push_str(&format!("| {} |\n|{}|\n", columns.join(" | "), " --- |".repeat(columns.len())));
                for row in rows {
                    out.push_str(&format!("| {} |\n", row.iter().map(|v| v.as_str().unwrap_or_default().replace('|', "/")).collect::<Vec<_>>().join(" | ")));
                }
                out.push('\n');
            }
            Block::PageBreak => {}
        }
    }
    out
}

/// La transcription en texte, pour le compte rendu (locuteurs nommés, instants).
pub(super) fn transcript_text(meeting: &Value) -> String {
    let speakers: std::collections::HashMap<i64, String> = meeting["speakers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s["speaker"].as_i64()?, s["name"].as_str()?.to_string())))
        .collect();
    meeting["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|segment| {
            let who = segment["speaker"].as_i64().and_then(|s| speakers.get(&s)).cloned().unwrap_or_else(|| "?".into());
            format!("[{}] {who} : {}", clock(segment["startMs"].as_i64().unwrap_or(0)), segment["text"].as_str().unwrap_or_default())
        })
        .collect::<Vec<_>>()
        .join("\n")
}
