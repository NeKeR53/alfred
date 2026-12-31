//! Ce que plusieurs lecteurs de bases SQLite écrivent pareil.

pub use super::adapters::base::to_json;

/// Un nom de table ou de colonne, entre guillemets.
pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Un texte, entre apostrophes.
pub fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}
