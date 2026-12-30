//! Lire et produire un document ou une image.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn documents::api::…>()` (`docs/domaines.md`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

pub use crate::kernel::document_blocks::Block;

/// Un fichier à lire.
pub struct Source<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub sha256: &'a str,
    pub bytes: &'a [u8],
}

/// Un lecteur d’images, rendu par [`Reading::local_ocr`]. Ce n’est pas un contrat à enregistrer : d’où `pub(crate)`.
pub(crate) trait Ocr {
    /// Texte et lignes d’une image.
    fn image(&self, bytes: &[u8]) -> AppResult<Value>;
    /// Texte des pages données d’un PDF (numérotées à partir de 0) ; `None` : toutes. Rend (page, texte).
    fn pdf(&self, bytes: &[u8], pages: Option<&[usize]>) -> AppResult<Vec<(usize, String)>>;
}

pub fn missing_model() -> AppError {
    AppError::new(
        "La lecture du texte des images (OCR) n’est pas encore installée : l’utilisateur télécharge son modèle dans Réglages › Modèles › Voir, entendre, chercher.",
    )
}

/// D’où viennent les pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Converter {
    LibreOffice,
    /// PowerPoint par COM, sans fenêtre (Windows).
    App,
}

/// Réglages d’un rendu : les tests coupent les convertisseurs et rendent petit.
pub struct Options<'a> {
    pub converters: &'a [Converter],
    pub max_side: f32,
    pub cache: PathBuf,
}

impl Default for Options<'static> {
    fn default() -> Self {
        Self { converters: &[Converter::LibreOffice, Converter::App], max_side: SHOW_MAX_SIDE, cache: std::env::temp_dir().join("alfred-pages") }
    }
}

/// Plus grand côté d’une page montrée, en pixels.
const SHOW_MAX_SIDE: f32 = 1_600.0;

/// Lire le texte d’un fichier.
pub trait Reading: Send + Sync {
    /// Lecture complète pour un agent : texte, OCR et description réglés pour Alfred. `ocr_only` : l’OCR seul. Bloquant.
    fn read(&self, state: &AppState, file: &Source<'_>, ocr_only: bool) -> AppResult<Value>;
    /// Texte d’un fichier, sans description d’image. Sans `ocr`, les pages scannées sont dites non lues.
    fn extract(&self, file: &Source<'_>, ocr: Option<&dyn Ocr>) -> AppResult<Value>;
    /// Le lecteur local, s’il est installé.
    fn local_ocr<'a>(&self, state: &'a AppState) -> Option<Box<dyn Ocr + 'a>>;
    /// `read` avec l’OCR et la description réglés pour un module. Bloquant.
    fn read_for_module(&self, state: &AppState, module: &str, file: &Source<'_>, ocr_only: bool) -> AppResult<Value>;
    /// La description d’une image d’un module. Bloquant.
    fn describe_for_module(&self, state: &AppState, module: &str, file: &Source<'_>) -> AppResult<Value>;
    /// Une question sur une image d’un module. Bloquant.
    fn ask_for_module(&self, state: &AppState, module: &str, image: &[u8], question: &str) -> AppResult<Value>;
    /// Le moteur de vision d’un module : `{ ready, where, model }`. Bloquant.
    fn vision_for_module(&self, state: &AppState, module: &str) -> AppResult<Value>;
}

/// Produire un document.
pub trait Writing: Send + Sync {
    fn pdf(&self, title: Option<&str>, blocks: &[Block]) -> Vec<u8>;
    fn docx(&self, title: Option<&str>, blocks: &[Block]) -> AppResult<Vec<u8>>;
    /// Le document d’une commande `frame.documents.*` : nom de fichier, type et contenu.
    fn from_command(&self, command: &str, args: &Value) -> AppResult<(String, &'static str, Vec<u8>)>;
}

/// Montrer un PDF ou une présentation.
pub trait Showing: Send + Sync {
    /// Les pages à partir de `from` (0 pour la première), en images ou, à défaut, en texte.
    fn pages(&self, path: &Path, from: usize, options: &Options<'_>) -> AppResult<Value>;
    /// Le PDF d’une présentation ; `None` : ce poste ne sait pas la convertir.
    fn as_pdf(&self, path: &Path, options: &Options<'_>) -> AppResult<Option<PathBuf>>;
}

/// Les modèles locaux de lecture d’image (OCR et vision).
pub trait Models: Send + Sync {
    fn ocr_status(&self, state: &AppState) -> Value;
    /// Lance le téléchargement et rend l’état.
    fn download_ocr(&self, state: &Arc<AppState>) -> AppResult<Value>;
    /// Le moteur de vision local est là et son modèle est prêt.
    fn vision_ready(&self, state: &AppState) -> bool;
    /// Les commandes `vision.*` de l’interface.
    fn vision_command<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>>;
}
