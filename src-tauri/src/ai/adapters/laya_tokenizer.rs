//! Le découpeur de texte en jetons de Laya (`tokenizer.json`).

use std::path::Path;

pub(in crate::ai) struct Tokenizer(tokenizers::Tokenizer);

impl Tokenizer {
    /// Sans remplissage ni coupe : la séquence se construit à la main.
    pub(in crate::ai) fn load(path: &Path) -> Result<Self, String> {
        let mut tokenizer = tokenizers::Tokenizer::from_file(path).map_err(|error| error.to_string())?;
        tokenizer.with_padding(None);
        tokenizer.with_truncation(None).map_err(|error| error.to_string())?;
        Ok(Self(tokenizer))
    }

    pub(in crate::ai) fn id(&self, token: &str) -> Option<u32> {
        self.0.token_to_id(token)
    }

    pub(in crate::ai) fn encode(&self, text: &str) -> Result<Vec<u32>, String> {
        Ok(self.0.encode(text, false).map_err(|error| error.to_string())?.get_ids().to_vec())
    }
}
