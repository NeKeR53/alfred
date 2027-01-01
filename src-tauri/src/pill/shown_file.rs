//! Un fichier que la pastille montre : son genre, son nom, son chemin.



use serde::{Deserialize, Serialize};

use super::questions::Show;


/// L’affichage d’un fichier dans la grande vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Pdf,
    Markdown,
    Text,
    Code,
    /// CSV, TSV.
    Table,
    Html,
    Word,
    Sheet,
    Deck,
    Audio,
    Video,
}

/// Un fichier montré tel quel : ce que la fenêtre en sait avant de l’ouvrir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownFile {
    pub path: String,
    /// Absent : la grande vue ne sait pas le montrer ; elle montre sa fiche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// Le nom d’un chemin de Mac ou de Windows.
pub fn name_of(path: &str) -> &str {
    path.trim().trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default()
}

/// Comment la grande vue montre ce fichier ; `None` : elle ne le montre pas, « Voir ici » ne se propose pas. Le nom
/// suffit : rien ne se lit sur le disque, un partage réseau absent n’attend personne.
pub fn shown_as(path: &str) -> Option<Kind> {
    // Un texte à montrer n’est pas un chemin, même s’il finit par « .png ».
    if path.trim().contains('\n') {
        return None;
    }
    let (_, extension) = name_of(path).rsplit_once('.')?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" => Kind::Image,
        "pdf" => Kind::Pdf,
        "md" | "markdown" => Kind::Markdown,
        "txt" | "log" | "text" => Kind::Text,
        "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "css" | "scss" | "rs" | "py" | "rb" | "go" | "java" | "kt"
        | "swift" | "c" | "h" | "cpp" | "hpp" | "cs" | "php" | "sql" | "sh" | "zsh" | "bash" | "ps1" | "bat" | "lua" | "r" | "diff" | "patch" => Kind::Code,
        "csv" | "tsv" => Kind::Table,
        "html" | "htm" => Kind::Html,
        "docx" | "docm" => Kind::Word,
        "xlsx" | "xlsm" | "ods" => Kind::Sheet,
        "pptx" | "pptm" => Kind::Deck,
        "mp3" | "m4a" | "aac" | "wav" | "ogg" | "oga" | "opus" | "flac" => Kind::Audio,
        "mp4" | "m4v" | "mov" | "webm" => Kind::Video,
        _ => return None,
    })
}

/// Le chemin du fichier que montre ce contenu : un document, une image.
pub fn path_of(show: &Show) -> Option<&str> {
    show.file.as_ref().map(|file| file.path.as_str()).or(show.image.as_deref())
}
