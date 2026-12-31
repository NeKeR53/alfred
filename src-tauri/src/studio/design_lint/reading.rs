//! Une page à lire : ses paragraphes et ses composants de lecture.

use std::collections::BTreeMap;

use oxc::ast::ast::{JSXElement, JSXElementName};
use oxc::ast_visit::{walk, Visit};
use oxc::ast::ast::Program;

use super::catalog::SOCLE_ENTRIES;
use super::elements::{attribute, imported, literal};

/// Ce qui fait d’une page un texte à lire ou une conversation : la colonne de 760 px lui convient (D-214, D-404).
pub(super) const READING: [&str; 7] =
    ["Markdown", "MarkdownEditor", "HtmlContent", "DocumentViewer", "ChatTranscript", "ChatComposer", "ChatPage"];
/// Paragraphes (`<Text as="p">` de `@alfred/kit`) à partir desquels une page est un texte à lire.
pub(super) const READING_PARAGRAPHS: usize = 3;

/// Paragraphes et composants de lecture rendus par le fichier.
pub(super) struct Reading<'l> {
    pub(super) socle: &'l BTreeMap<String, String>,
    pub(super) kit: &'l BTreeMap<String, String>,
    pub(super) paragraphs: usize,
    pub(super) reading: bool,
}

impl<'a> Visit<'a> for Reading<'_> {
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        if let JSXElementName::IdentifierReference(reference) = &element.opening_element.name {
            let local = reference.name.as_str();
            if self.socle.get(local).is_some_and(|name| READING.contains(&name.as_str())) {
                self.reading = true;
            }
            let paragraph = literal(attribute(&element.opening_element, "as").and_then(|value| value.value.as_ref()));
            if self.kit.get(local).is_some_and(|name| name == "Text") && paragraph.as_deref() == Some("p") {
                self.paragraphs += 1;
            }
        }
        walk::walk_jsx_element(self, element);
    }
}

/// La page est un texte à lire ou une conversation (`Markdown`, `HtmlContent`, `ChatPage`… ou trois paragraphes) :
/// la colonne étroite lui convient, et sa hauteur ne se juge pas comme celle d’une page de travail.
pub fn is_reading(program: &Program) -> bool {
    let mut socle = BTreeMap::new();
    for entry in SOCLE_ENTRIES {
        socle.extend(imported(program, entry));
    }
    let kit = imported(program, "@alfred/kit");
    let mut reading = Reading { socle: &socle, kit: &kit, paragraphs: 0, reading: false };
    reading.visit_program(program);
    reading.reading || reading.paragraphs >= READING_PARAGRAPHS
}
