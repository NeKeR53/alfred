//! Un fichier texte à montrer (AP-124) : `show` accepte le chemin d’un `.md`, depuis la CLI comme depuis un script. Un
//! fichier garde ses guillemets et ses retours à la ligne, que PowerShell et cmd abîment dans un argument.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::error::{AppError, AppResult};

/// Ce texte est-il le chemin d’un fichier Markdown ?
pub fn is_markdown(text: &str) -> bool {
    let path = text.trim().to_lowercase();
    !path.contains('\n') && [".md", ".markdown"].iter().any(|end| path.ends_with(end))
}

/// Le texte d’un fichier. PowerShell 5 écrit les siens en UTF-16.
pub fn text_of(path: &Path) -> AppResult<String> {
    let bytes = std::fs::read(path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?;
    let text = match bytes.strip_prefix(&[0xff, 0xfe]) {
        Some(wide) => String::from_utf16_lossy(&wide.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>()),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    };
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

/// Le contenu d’un fichier Markdown : son premier titre le nomme, et ses images se cherchent à partir de son dossier.
pub fn document(path: &Path, text: &str) -> Value {
    let heading = text.lines().find_map(|line| line.strip_prefix("# ")).map(str::trim).filter(|title| !title.is_empty());
    let name = path.file_stem().map(|name| name.to_string_lossy().into_owned());
    json!({ "label": heading.map(str::to_string).or(name), "body": text, "base": path.parent().map(|folder| folder.to_string_lossy()) })
}

/// Remplace dans `show` et `items[].show` le chemin d’un fichier par son contenu. Un nom qui n’est pas un fichier reste un
/// texte : rien n’est refusé.
pub fn opened(args: &Value, cwd: Option<&Path>) -> Value {
    let mut args = args.clone();
    match args.get_mut("show") {
        Some(Value::Array(shows)) => shows.iter_mut().for_each(|show| open(show, cwd)),
        Some(show) => open(show, cwd),
        None => {}
    }
    for item in args.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(show) = item.get_mut("show") {
            open(show, cwd);
        }
    }
    args
}

fn open(show: &mut Value, cwd: Option<&Path>) {
    let Some(raw) = show.as_str().or_else(|| show.get("body").and_then(Value::as_str)).map(str::trim) else { return };
    let named = raw.strip_prefix('@').unwrap_or(raw);
    if named.contains('\n') || !(is_markdown(named) || named.len() < raw.len()) {
        return;
    }
    let path = cwd.map(|cwd| cwd.join(named)).unwrap_or_else(|| PathBuf::from(named));
    if !path.is_file() {
        return;
    }
    let Ok(text) = text_of(&path) else { return };
    let mut found = document(&path, &text);
    // Ce que l’agent a dit passe avant : son titre, ses champs.
    if let (Some(found), Some(given)) = (found.as_object_mut(), show.as_object()) {
        found.extend(given.iter().filter(|(key, _)| *key != "body").map(|(key, value)| (key.clone(), value.clone())));
    }
    *show = found;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_file_is_shown_by_its_path() {
        let folder = tempfile::tempdir().unwrap();
        let text = "Intro\n\n# Bilan « d’été »\n\n| a | b |\n|---|---|\n| 1 | \"2\" |\n";
        std::fs::write(folder.path().join("bilan été.md"), text).unwrap();
        let base = folder.path().to_string_lossy().into_owned();
        let whole = folder.path().join("bilan été.md").to_string_lossy().into_owned();
        let document = json!({ "label": "Bilan « d’été »", "body": text, "base": base });
        for show in ["bilan été.md", "@bilan été.md", whole.as_str()] {
            assert_eq!(opened(&json!({ "show": show }), Some(folder.path()))["show"], document, "{show}");
        }
        assert_eq!(opened(&json!({ "show": ["bilan été.md", "du texte"] }), Some(folder.path()))["show"], json!([document, "du texte"]));
        let item = json!({ "items": [{ "title": "Un", "show": { "label": "Mon titre", "body": whole, "caption": "Hier" } }] });
        let shown = opened(&item, None)["items"][0]["show"].clone();
        assert_eq!((shown["label"].as_str(), shown["body"].as_str(), shown["caption"].as_str()), (Some("Mon titre"), Some(text), Some("Hier")));
        // Ni un fichier, ni un seul mot : du texte, tel quel.
        for show in ["absent.md", "Lis\nbilan été.md", "@paul", "Bonjour"] {
            assert_eq!(opened(&json!({ "show": show }), Some(folder.path()))["show"], json!(show), "{show}");
        }
    }
}
