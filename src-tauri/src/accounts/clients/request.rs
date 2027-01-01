//! Ce qu’une fonction demande à un compte : la requête lue de ses arguments.

use axum::http::Method;
use serde_json::{Map, Value};

use super::{FilePart, MAX_TRANSFER, MultipartValue, Payload};
use crate::accounts::api::ModuleFiles;
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

pub(super) fn module_file(data: &dyn ModuleFiles, space: &Space, module: &str, id: &str, filename: Option<String>, mime: Option<String>) -> AppResult<FilePart> {
    let info = data.file(space, module, id)?;
    if info.size > MAX_TRANSFER {
        return Err(AppError::new("Fichier trop gros pour être envoyé : 2 Go au plus."));
    }
    Ok(FilePart {
        path: data.file_path(space, module, id)?,
        name: filename.filter(|name| !name.trim().is_empty()).unwrap_or(info.name),
        mime: mime.filter(|mime| !mime.trim().is_empty()).unwrap_or(info.mime),
        size: info.size,
    })
}

pub(super) fn scalar_text(value: &Value, what: &str) -> AppResult<String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(_) | Value::Bool(_) => Ok(value.to_string()),
        _ => Err(AppError::new(format!("{what} : texte, nombre ou booléen attendu."))),
    }
}

/// Corps décrit par les arguments : `body`, `form`, `multipart` ou `file`, un seul à la fois.
pub(crate) fn payload_of(state: &AppState, space: &Space, module: &str, args: &Value) -> AppResult<Payload> {
    let given: Vec<&str> = ["body", "form", "multipart", "file"]
        .into_iter()
        .filter(|name| args.get(*name).is_some_and(|value| !value.is_null()))
        .collect();
    if given.len() > 1 {
        return Err(AppError::new(format!(
            "Un seul corps par requête : `{}` sont donnés ensemble.",
            given.join("` et `")
        )));
    }
    let data = state.port::<dyn ModuleFiles>();
    Ok(match given.first().copied() {
        None => Payload::None,
        Some("body") => match &args["body"] {
            Value::String(text) => Payload::Bytes(text.clone().into_bytes(), None),
            value => Payload::Bytes(serde_json::to_vec(value)?, Some("application/json")),
        },
        Some("form") => {
            let fields = object(args, "form")?.into_iter().flatten();
            let pairs = fields
                .filter(|(_, value)| !value.is_null())
                .map(|(name, value)| Ok((name.clone(), scalar_text(value, &crate::kernel::i18n::fr(format!("Champ « {name} » du formulaire")))?)))
                .collect::<AppResult<Vec<_>>>()?;
            Payload::Form(pairs)
        }
        Some("file") => Payload::File(module_file(data.as_ref(), space, module, &arg::<String>(args, "file")?, None, None)?),
        _ => {
            let Some(parts) = args["multipart"].as_array() else {
                return Err(AppError::new("`multipart` : une liste de parties `{ name, value }` ou `{ name, file }` est attendue."));
            };
            let mut values = Vec::new();
            let mut total = 0u64;
            for part in parts {
                let name = part.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).ok_or_else(|| {
                    AppError::new("Chaque partie de `multipart` a un `name`.")
                })?;
                let value = match (part.get("file").and_then(Value::as_str), part.get("value")) {
                    (Some(id), _) => {
                        let filename = part.get("filename").and_then(Value::as_str).map(str::to_string);
                        let mime = part.get("mime").and_then(Value::as_str).map(str::to_string);
                        let file = module_file(data.as_ref(), space, module, id, filename, mime)?;
                        total += file.size;
                        MultipartValue::File(file)
                    }
                    (None, Some(value)) if !value.is_null() => {
                        MultipartValue::Text(scalar_text(value, &format!("Partie « {name} »"))?)
                    }
                    _ => {
                        return Err(AppError::new(format!(
                            "La partie « {name} » de `multipart` porte `value` (texte) ou `file` (identifiant d’un fichier du module)."
                        )))
                    }
                };
                values.push((name.to_string(), value));
            }
            if total > MAX_TRANSFER {
                return Err(AppError::new("Envoi trop gros : 2 Go au plus pour tous les fichiers."));
            }
            Payload::Multipart(values)
        }
    })
}

pub(super) fn method_of(name: Option<&str>) -> AppResult<Method> {
    match name.unwrap_or("GET").to_ascii_uppercase().as_str() {
        "GET" => Ok(Method::GET),
        "POST" => Ok(Method::POST),
        "PUT" => Ok(Method::PUT),
        "PATCH" => Ok(Method::PATCH),
        "DELETE" => Ok(Method::DELETE),
        "HEAD" => Ok(Method::HEAD),
        other => Err(AppError::new(format!("Méthode HTTP non prise en charge : {other}."))),
    }
}

pub(super) fn object<'a>(args: &'a Value, name: &str) -> AppResult<Option<&'a Map<String, Value>>> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(fields)) => Ok(Some(fields)),
        Some(_) => Err(AppError::new(format!("Argument « {name} » invalide : un objet est attendu."))),
    }
}
