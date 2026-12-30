//! Les blocs d’un document produit : le PDF (`documents.rs`) et les formats Office (`office.rs`) les écrivent.

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Block {
    Heading {
        text: String,
        #[serde(default = "one")]
        level: u8,
    },
    Paragraph {
        text: String,
    },
    List {
        items: Vec<String>,
        #[serde(default)]
        ordered: bool,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
        /// Largeurs relatives des colonnes ; à défaut, égales.
        #[serde(default)]
        widths: Vec<f32>,
    },
    PageBreak,
}

fn one() -> u8 {
    1
}
