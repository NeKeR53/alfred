//! L’index plein texte Tantivy : racinisation française, accents ignorés.

use std::collections::BTreeSet;
use std::path::Path;

use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{Field, Schema, TextFieldIndexing, TextOptions, Value as _, STORED, STRING};
use tantivy::tokenizer::{AsciiFoldingFilter, Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, TextAnalyzer, TokenStream as _};
use tantivy::{doc, Index, IndexWriter, TantivyDocument, Term};

use crate::kernel::adapters::best_effort;

const TOKENIZER: &str = "fr_memoire";

/// Attente du verrou de l’index : un programme lancé pendant une écriture hérite du fichier verrouillé et le garde un
/// court instant après elle.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Debug)]
pub enum Failure {
    Index(String),
    Disk(std::io::Error),
}

fn failed(error: impl std::fmt::Display) -> Failure {
    Failure::Index(error.to_string())
}

pub struct FullText {
    index: Index,
    path: Field,
    title: Field,
    body: Field,
}

pub struct Document<'a> {
    pub path: &'a str,
    pub title: String,
    pub body: &'a str,
}

fn schema() -> Schema {
    let mut builder = Schema::builder();
    let text = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default().set_tokenizer(TOKENIZER).set_index_option(tantivy::schema::IndexRecordOption::WithFreqsAndPositions),
    );
    builder.add_text_field("path", STRING | STORED);
    builder.add_text_field("title", text.clone());
    builder.add_text_field("body", text);
    builder.build()
}

fn analyzer() -> TextAnalyzer {
    TextAnalyzer::builder(SimpleTokenizer::default())
        .filter(RemoveLongFilter::limit(40))
        .filter(LowerCaser)
        .filter(Stemmer::new(Language::French))
        .filter(AsciiFoldingFilter)
        .build()
}

/// Les mots d’un texte comme l’index les voit (racine, sans accent).
pub struct Roots(TextAnalyzer);

impl Roots {
    pub fn new() -> Self {
        Self(analyzer())
    }

    pub fn of(&mut self, text: &str) -> BTreeSet<String> {
        let mut roots = BTreeSet::new();
        self.0.token_stream(text).process(&mut |token| {
            roots.insert(token.text.clone());
        });
        roots
    }
}

impl FullText {
    /// Ouvre l’index de `dir` ; `true` : il vient d’être créé (tout est à indexer).
    pub fn open(dir: &Path) -> Result<(Self, bool), Failure> {
        let opened = if dir.join("meta.json").is_file() { Index::open_in_dir(dir).ok().filter(|index| index.schema() == schema()) } else { None };
        let (index, fresh) = match opened {
            Some(index) => (index, false),
            None => {
                best_effort::missing_ok(std::fs::remove_dir_all(dir)).map_err(Failure::Disk)?;
                std::fs::create_dir_all(dir).map_err(Failure::Disk)?;
                (Index::create_in_dir(dir, schema()).map_err(failed)?, true)
            }
        };
        index.tokenizers().register(TOKENIZER, analyzer());
        let schema = index.schema();
        let field = |name: &str| schema.get_field(name).map_err(failed);
        Ok((Self { path: field("path")?, title: field("title")?, body: field("body")?, index }, fresh))
    }

    fn writer(&self) -> Result<IndexWriter<TantivyDocument>, Failure> {
        let started = std::time::Instant::now();
        loop {
            match self.index.writer(30_000_000) {
                Err(tantivy::TantivyError::LockFailure(tantivy::directory::error::LockError::LockBusy, _)) if started.elapsed() < LOCK_WAIT => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                writer => return writer.map_err(failed),
            }
        }
    }

    /// Retire les chemins de `gone`, puis ajoute `added`, en une écriture.
    pub fn rewrite<'a>(&self, gone: impl Iterator<Item = &'a str>, added: &[Document]) -> Result<(), Failure> {
        let mut writer = self.writer()?;
        for path in gone {
            writer.delete_term(Term::from_field_text(self.path, path));
        }
        for document in added {
            writer.add_document(doc!(self.path => document.path, self.title => document.title.as_str(), self.body => document.body)).map_err(failed)?;
        }
        writer.commit().map_err(failed)?;
        Ok(())
    }

    /// Les chemins trouvés, le meilleur d’abord, avec leur score BM25.
    pub fn search(&self, query: &str, title_boost: f32, limit: usize) -> Result<Vec<(String, f32)>, Failure> {
        let reader = self.index.reader().map_err(failed)?;
        let searcher = reader.searcher();
        let mut parser = QueryParser::for_index(&self.index, vec![self.title, self.body]);
        parser.set_field_boost(self.title, title_boost);
        let (query, _) = parser.parse_query_lenient(query);
        let top = searcher.search(&query, &TopDocs::with_limit(limit).order_by_score()).map_err(failed)?;
        let mut found = Vec::new();
        for (score, address) in top {
            let document: TantivyDocument = searcher.doc(address).map_err(failed)?;
            if let Some(path) = document.get_first(self.path).and_then(|value| value.as_str()) {
                found.push((path.to_string(), score));
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le verrou de l’index est gardé un instant de plus par un programme lancé au même moment : l’index l’attend.
    #[test]
    fn a_lock_held_for_a_moment_does_not_fail_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let (full_text, _) = FullText::open(dir.path()).unwrap();
        let held: IndexWriter<TantivyDocument> = full_text.index.writer(30_000_000).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            drop(held);
        });
        assert!(full_text.writer().is_ok());
        release.join().unwrap();
    }
}
