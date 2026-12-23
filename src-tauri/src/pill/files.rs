//! Un fichier à montrer (AP-124) : `show` accepte son chemin, depuis la CLI comme depuis un script. Un `.md` se lit : il
//! garde ses guillemets et ses retours à la ligne, que PowerShell et cmd abîment dans un argument. Un autre fichier (PDF,
//! tableur, vidéo) garde son format : sa carte l’ouvre, le copie ou le montre dans son dossier (AP-129).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::questions::{self, ShownFile};
use super::viewer;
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
    let given = |key: &str| show.get(key).and_then(Value::as_str);
    let Some(raw) = show.as_str().or_else(|| given("file")).or_else(|| given("body")).map(str::trim) else { return };
    let named = raw.strip_prefix('@').unwrap_or(raw);
    let as_text = is_markdown(named) || (named.len() < raw.len() && !is_whole(named));
    // Une image a déjà son champ (`questions::spread`). Un mot seul n’est pas un chemin.
    let as_file = !as_text && !questions::is_image(named) && Path::new(named).extension().is_some();
    if named.contains('\n') || !(as_text || as_file) {
        return;
    }
    let path = cwd.map(|cwd| cwd.join(named)).unwrap_or_else(|| PathBuf::from(named));
    let Ok(about) = std::fs::metadata(&path) else { return };
    if !about.is_file() {
        return;
    }
    let mut found = if as_text {
        let Ok(text) = text_of(&path) else { return };
        document(&path, &text)
    } else {
        whole(&path, about.len())
    };
    // Ce que l’agent a dit passe avant : son titre, ses champs, et son texte à côté d’un fichier.
    if let (Some(found), Some(given)) = (found.as_object_mut(), show.as_object()) {
        let own = |key: &str, value: &Value| key != "file" && (key != "body" || value.as_str().map(str::trim) != Some(raw));
        found.extend(given.iter().filter(|(key, value)| own(key, value)).map(|(key, value)| (key.clone(), value.clone())));
    }
    *show = found;
}

/// `@devis.pdf` : ce format n’est pas un texte, même avec `@`.
pub fn is_whole(name: &str) -> bool {
    const WHOLE: &[&str] = &[
        "pdf", "doc", "docx", "odt", "rtf", "xls", "xlsx", "xlsm", "ods", "ppt", "pptx", "odp", "pages", "numbers", "key", "zip", "7z", "epub", "mp4", "mov", "m4v", "webm", "mkv", "avi", "mp3", "m4a",
        "wav", "ogg", "flac",
    ];
    let name = name.trim();
    !name.contains('\n') && Path::new(name).extension().is_some_and(|extension| WHOLE.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// Un fichier montré tel quel. `body` : ce qu’en dit la grande vue quand elle ne sait pas le montrer.
fn whole(path: &Path, size: u64) -> Value {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let shown = path.to_string_lossy().into_owned();
    let here = viewer::shown_as(&shown).is_some();
    json!({ "label": name, "body": format!("`{shown}`"), "file": ShownFile { path: shown.clone(), name: name.clone(), size, here } })
}

/// Met ce texte, ou ces fichiers, dans le presse-papiers.
pub fn copy(text: Option<&str>, paths: &[String]) -> AppResult<()> {
    let failed = |error: arboard::Error| AppError::new(format!("Copie impossible : {error}"));
    let mut clipboard = arboard::Clipboard::new().map_err(failed)?;
    match text {
        Some(text) => clipboard.set_text(text).map_err(failed),
        None => {
            // Un fichier parti depuis : le dire, au lieu de coller du vide.
            if let Some(gone) = paths.iter().find(|path| !Path::new(path).exists()) {
                return Err(AppError::new(format!("Fichier introuvable : {gone}")));
            }
            clipboard.set().file_list(paths).map_err(failed)
        }
    }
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
        // Un autre format garde le sien : sa carte l’ouvre et le copie.
        std::fs::write(folder.path().join("Devis Durand.pdf"), "%PDF-1.7").unwrap();
        let pdf = folder.path().join("Devis Durand.pdf").to_string_lossy().into_owned();
        for show in [json!("Devis Durand.pdf"), json!("@Devis Durand.pdf"), json!({ "file": "Devis Durand.pdf" }), json!({ "body": pdf })] {
            let shown = opened(&json!({ "show": show }), Some(folder.path()))["show"].clone();
            assert_eq!((shown["label"].as_str(), shown["file"]["path"].as_str(), shown["file"]["size"].as_u64()), (Some("Devis Durand.pdf"), Some(pdf.as_str()), Some(8)));
        }
        let said = opened(&json!({ "show": { "file": "Devis Durand.pdf", "label": "Devis", "body": "Valable un mois." } }), Some(folder.path()))["show"].clone();
        assert_eq!((said["label"].as_str(), said["body"].as_str()), (Some("Devis"), Some("Valable un mois.")));
        // Ni un fichier, ni un seul mot : du texte, tel quel.
        for show in ["absent.md", "Lis\nbilan été.md", "@paul", "Bonjour"] {
            assert_eq!(opened(&json!({ "show": show }), Some(folder.path()))["show"], json!(show), "{show}");
        }
    }
}
