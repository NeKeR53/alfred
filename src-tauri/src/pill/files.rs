//! Un fichier texte à montrer (AP-124) : `show` accepte le chemin d’un `.md`, depuis la CLI comme depuis un script. Un
//! fichier garde ses guillemets et ses retours à la ligne, que PowerShell et cmd abîment dans un argument.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::adapters::shown_files;
use super::shown_file::{name_of, shown_as, Kind};

use crate::kernel::error::{AppError, AppResult};

/// Ce texte est-il le chemin d’un fichier Markdown ?
pub fn is_markdown(text: &str) -> bool {
    let path = text.trim().to_lowercase();
    !path.contains('\n') && [".md", ".markdown"].iter().any(|end| path.ends_with(end))
}

/// Le texte d’un fichier. PowerShell 5 écrit les siens en UTF-16.
pub fn text_of(path: &Path) -> AppResult<String> {
    let bytes = shown_files::bytes(path).map_err(|error| AppError::new(format!("Lecture de {} impossible : {error}", path.display())))?;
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
    let at = |named: &str| cwd.map(|cwd| cwd.join(named)).unwrap_or_else(|| PathBuf::from(named));
    let given = show.get("file").and_then(Value::as_str).map(str::trim).filter(|path| !path.is_empty() && !path.contains('\n')).map(str::to_string);
    if let Some(named) = given {
        let path = at(&named);
        if is_markdown(&named) {
            read(show, &path, "file");
        } else if shown_files::present(&path) {
            show["file"] = json!(path.to_string_lossy());
        }
        return;
    }
    let Some(raw) = show.as_str().or_else(|| show.get("body").and_then(Value::as_str)).map(str::trim).map(str::to_string) else { return };
    let named = raw.strip_prefix('@').unwrap_or(&raw);
    let has_at_sign = named.len() < raw.len();
    let path = at(named);
    if named.is_empty() || named.contains('\n') || !shown_files::is_file(&path) {
        return;
    }
    if show.is_string() && is_whole(named, has_at_sign) {
        let key = if super::shown_file::is_image(named) { "image" } else { "file" };
        *show = json!({ key: path.to_string_lossy() });
    } else if is_markdown(named) || has_at_sign {
        read(show, &path, "body");
    }
}

/// Ce fichier se montre-t-il tel quel, au lieu de donner son texte ? `@mail.txt`, `@mail.html`, `@contenus.json` : leur
/// texte est le contenu. Sans `@`, tout fichier qui a une extension, sauf un Markdown.
pub fn is_whole(named: &str, has_at_sign: bool) -> bool {
    match shown_as(named) {
        Some(Kind::Markdown) => false,
        Some(Kind::Text | Kind::Code | Kind::Html) => !has_at_sign,
        Some(_) => true,
        None => !has_at_sign && Path::new(name_of(named)).extension().is_some(),
    }
}

/// Le texte du fichier devient le contenu. Ce que l’agent a dit passe avant : son titre, ses champs.
fn read(show: &mut Value, path: &Path, from: &str) {
    let Ok(text) = text_of(path) else { return };
    let mut found = document(path, &text);
    if let (Some(found), Some(given)) = (found.as_object_mut(), show.as_object()) {
        found.extend(given.iter().filter(|(key, _)| *key != from && *key != "body").map(|(key, value)| (key.clone(), value.clone())));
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

    /// Un document se montre par son chemin, comme une image ; `@` donne le texte d’un fichier de texte (AP-124).
    #[test]
    fn any_file_is_shown_by_its_path() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
        for name in ["Revue.pptx", "plan.dwg", "photo.png", "notes.txt", "mail.html"] {
            std::fs::write(folder.path().join(name), "Bonjour").unwrap();
        }
        let shown = |show: Value| opened(&json!({ "show": show }), Some(folder.path()))["show"].clone();
        for name in ["Revue.pptx", "plan.dwg", "notes.txt", "mail.html"] {
            assert_eq!(shown(json!(name)), json!({ "file": at(name) }), "{name}");
        }
        assert_eq!(shown(json!("@Revue.pptx")), json!({ "file": at("Revue.pptx") }));
        assert_eq!(shown(json!("photo.png")), json!({ "image": at("photo.png") }));
        for name in ["@notes.txt", "@mail.html"] {
            assert_eq!(shown(json!(name))["body"], "Bonjour", "{name}");
        }
        assert_eq!(shown(json!({ "label": "Revue", "file": "Revue.pptx" })), json!({ "label": "Revue", "file": at("Revue.pptx") }));
        for absent in [json!("absent.docx"), json!("Voir notes.txt demain"), json!({ "file": "absent.pdf" })] {
            assert_eq!(shown(absent.clone()), absent);
        }
    }
}
