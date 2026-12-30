//! Les commandes `documents.*` et `vision.*` d’un module : ses fichiers, lus et écrits par le domaine `documents`.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::api::Subject;
use crate::documents::api::{Reading, Source, Writing};
use crate::kernel::error::{arg, AppError, AppResult};
use crate::functions::module_files::{self, FileInfo};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

fn source<'a>(info: &'a FileInfo, bytes: &'a [u8]) -> Source<'a> {
    Source { name: &info.name, mime: &info.mime, sha256: &info.sha256, bytes }
}

/// Écrit le document demandé parmi les fichiers du module.
fn produce(state: &AppState, space: &Space, module: &str, command: &str, args: &Value) -> AppResult<Value> {
    let (name, mime, bytes) = state.port::<dyn Writing>().from_command(command, args)?;
    Ok(json!(module_files::save(space, module, &name, Some(mime), &bytes)?))
}

fn document(state: &AppState, command: &str, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let space = state.space()?;
    match command {
        "frame.documents.pdf" | "frame.documents.csv" | "frame.documents.xlsx" | "frame.documents.docx" | "frame.documents.pptx" => {
            produce(state, &space, &subject.module, command, args)
        }
        "frame.documents.extractText" | "frame.documents.ocr" => {
            let (info, bytes) = module_files::read(&space, &subject.module, &arg::<String>(args, "id")?)?;
            let ocr_only = command == "frame.documents.ocr";
            state.port::<dyn Reading>().read_for_module(state, &subject.module, &source(&info, &bytes), ocr_only)
        }
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

fn module_image(state: &AppState, args: &Value) -> AppResult<(String, FileInfo, Vec<u8>)> {
    let subject: Subject = arg(args, "subject")?;
    let space = state.space()?;
    let (info, bytes) = module_files::read(&space, &subject.module, &arg::<String>(args, "id")?)?;
    if !info.mime.starts_with("image/") {
        return Err(AppError::new(format!("La compréhension des images lit une image, pas un fichier « {} ».", info.mime)));
    }
    Ok((subject.module, info, bytes))
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let documents = command.starts_with("frame.documents.");
    let status = command == "frame.vision.status";
    if !documents && !status && !matches!(command, "frame.vision.describe" | "frame.vision.ask") {
        return None;
    }
    // Le module d’une question d’état est lu avant de partir : son refus est rendu tout de suite.
    let asking: Option<Subject> = match status.then(|| arg(args, "subject")).transpose() {
        Ok(subject) => subject,
        Err(error) => return Some(Err(error)),
    };
    let state = state.clone();
    let command = command.to_string();
    let args = args.clone();
    // Un gros PDF, une image : ni l’un ni l’autre ne retient les autres commandes.
    let result = tokio::task::spawn_blocking(move || -> AppResult<Value> {
        if documents {
            return document(&state, &command, &args);
        }
        let reading = state.port::<dyn Reading>();
        if let Some(subject) = asking {
            return reading.vision_for_module(&state, &subject.module);
        }
        let (module, info, bytes) = module_image(&state, &args)?;
        if command == "frame.vision.describe" {
            reading.describe_for_module(&state, &module, &source(&info, &bytes))
        } else {
            reading.ask_for_module(&state, &module, &bytes, &arg::<String>(&args, "question")?)
        }
    })
    .await
    .unwrap_or_else(|_| Err(AppError::new(if documents { "Le document n’a pas pu être traité." } else { "L’image n’a pas pu être traitée." })));
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_become_files_of_the_module() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let state = AppState::new(&dir.path().join("donnees")).unwrap();
        let reading = state.port::<dyn Reading>();
        let args = json!({ "name": "Liste", "columns": ["a"], "rows": [[1]] });
        let saved: FileInfo = serde_json::from_value(produce(&state, &space, "notes", "frame.documents.csv", &args).unwrap()).unwrap();
        assert_eq!((saved.name.as_str(), saved.mime.as_str()), ("Liste.csv", "text/csv"));
        let pdf = produce(&state, &space, "notes", "frame.documents.pdf", &json!({ "name": "r.pdf", "blocks": [{ "type": "paragraph", "text": "Bonjour" }] })).unwrap();
        let (info, bytes) = module_files::read(&space, "notes", pdf["id"].as_str().unwrap()).unwrap();
        assert_eq!(info.name, "r.pdf");
        assert!(reading.extract(&source(&info, &bytes), None).unwrap()["text"].as_str().unwrap().contains("Bonjour"));
        // Sans modèle d’OCR, une image ne se lit pas, et l’erreur dit où l’installer.
        let image = module_files::save(&space, "notes", "x.png", None, b"png").unwrap();
        assert!(reading.extract(&source(&image, b"png"), None).unwrap_err().message.contains("Réglages"));
        let word = produce(&state, &space, "notes", "frame.documents.docx", &json!({ "name": "Note", "blocks": [{ "type": "paragraph", "text": "Été" }] })).unwrap();
        let (info, bytes) = module_files::read(&space, "notes", word["id"].as_str().unwrap()).unwrap();
        assert_eq!(info.name, "Note.docx");
        assert_eq!(reading.extract(&source(&info, &bytes), None).unwrap()["text"], "Été");
        let slides = produce(&state, &space, "notes", "frame.documents.pptx", &json!({ "name": "Revue", "slides": [{ "title": "Un" }, { "title": "Deux" }] })).unwrap();
        let (info, bytes) = module_files::read(&space, "notes", slides["id"].as_str().unwrap()).unwrap();
        assert_eq!(info.name, "Revue.pptx");
        let read = reading.extract(&source(&info, &bytes), None).unwrap();
        assert_eq!((read["text"].as_str().unwrap(), read["pages"].as_u64()), ("Un\n\u{c}Deux", Some(2)));
        let book = produce(&state, &space, "notes", "frame.documents.xlsx", &json!({ "name": "Comptes", "sheets": [{ "name": "Mars", "columns": ["Poste", "Montant"], "rows": [["Loyer", 900]] }] })).unwrap();
        let (info, bytes) = module_files::read(&space, "notes", book["id"].as_str().unwrap()).unwrap();
        let read = reading.extract(&source(&info, &bytes), None).unwrap();
        assert_eq!((read["text"].as_str().unwrap(), &read["sheets"]), ("# Mars\nPoste\tMontant\nLoyer\t900", &json!(["Mars"])));
    }
}
