//! Les mots d’une requête vers un compte : sa forme, son corps et ses tailles permises.

use std::path::PathBuf;

use axum::http::Method;
use serde_json::{Map, Value};

use crate::kernel::error::{AppError, AppResult};

/// Requête d’une fonction vers un compte, lue de ses arguments. Le transport (`transport.rs`) s’en sert aussi pour
/// les téléchargements, les flux et les WebSocket.
pub(crate) struct Call {
    pub method: Method,
    pub path: String,
    pub query: Option<Map<String, Value>>,
    pub headers: Option<Map<String, Value>>,
    pub payload: Payload,
    pub response_type: ResponseType,
    /// Clé de la poignée de main d’un WebSocket (`Sec-WebSocket-Key`) : la requête demande alors le passage au
    /// protocole WebSocket, en HTTP/1.1.
    pub handshake: Option<String>,
    /// Module de la fonction et accord explicite (`sealed: true`) pour que les références de secret du corps soient
    /// remplacées par leurs valeurs (voir `secret_refs`). Par défaut : aucune référence acceptée.
    pub sealed: crate::accounts::secret_refs::SealedUse,
}

/// Forme sous laquelle la réponse est rendue à la fonction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ResponseType {
    /// JSON décodé si la réponse en est, sinon le texte.
    Auto,
    /// Le texte, même si c’est du JSON.
    Text,
    /// Le contenu brut en base64, pour un petit binaire (`MAX_BASE64` au plus).
    Base64,
}

impl ResponseType {
    pub(super) fn parse(name: Option<&str>) -> AppResult<Self> {
        match name.unwrap_or("auto") {
            "auto" | "json" => Ok(Self::Auto),
            "text" => Ok(Self::Text),
            "base64" => Ok(Self::Base64),
            other => Err(AppError::new(format!(
                "`responseType` « {other} » inconnu : « auto », « text » ou « base64 » (pour un gros fichier, `download`)."
            ))),
        }
    }
}

/// Plus gros contenu rendu en base64 (`responseType: "base64"`) : au-delà, `download` le range dans les fichiers.
pub(crate) const MAX_BASE64: usize = 5 * 1024 * 1024;

/// Plus gros fichier envoyé (`file`, partie d’un `multipart`) ou téléchargé (`download`).
pub(crate) const MAX_TRANSFER: u64 = 2 * 1024 * 1024 * 1024;

/// Corps d’une requête. Un fichier est désigné par l’identifiant d’un fichier du module : la fonction ne nomme jamais
/// un chemin du disque, et un module n’envoie que ses propres fichiers.
pub(crate) enum Payload {
    None,
    /// JSON (`body` objet) ou texte (`body` chaîne), avec le type posé à défaut d’en-tête.
    Bytes(Vec<u8>, Option<&'static str>),
    /// `form` : formulaire `application/x-www-form-urlencoded`.
    Form(Vec<(String, String)>),
    /// `file` : un fichier du module, envoyé tel quel (dépôt d’un artefact par `PUT`).
    File(FilePart),
    /// `multipart` : formulaire `multipart/form-data` (pièces jointes).
    Multipart(Vec<(String, MultipartValue)>),
}

pub(crate) struct FilePart {
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

pub(crate) enum MultipartValue {
    Text(String),
    File(FilePart),
}
