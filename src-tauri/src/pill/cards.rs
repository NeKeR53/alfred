//! Les cartes de ce qui attend, et la pile qu’elles font.

use super::shown_file;
use serde::Serialize;


use super::opened::Seen;
use super::question::Question;
use super::{Report};

/// Une carte de la pile.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "card")]
pub enum Card {
    /// Une question d’un agent, ou une carte d’accord.
    Question { question: Box<Question> },
    /// Une réponse, un compte rendu, une nouvelle ou une panne. `lines` : ce que porte son contenu (« Mail de Paul »),
    /// avec son image s’il en est une.
    News {
        #[serde(flatten)]
        report: Box<Report>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        lines: Vec<Line>,
        /// « À retrouver » (AP-167) : elle n’attend rien.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        seen: bool,
        /// Son contenu a déjà été montré.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        opened: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<shown_file::ShownFile>,
}

impl Card {
    pub(super) fn id(&self) -> &str {
        match self {
            Card::Question { question } => &question.id,
            Card::News { report, .. } => &report.stamp.id,
        }
    }

    /// Son heure, et son rang dans le même instant.
    pub(super) fn at(&self) -> (i64, u64) {
        match self {
            Card::Question { question } => (question.asked_at, 0),
            Card::News { report, .. } => (report.stamp.at, report.stamp.rank),
        }
    }
}

/// Ce qui est ouvert.
#[derive(Debug, Default)]
pub struct Stack {
    pub open: bool,
    pub(super) front: Option<String>,
    pub(super) list: bool,
    /// Ouverte au clavier, ou un champ y est ouvert : ses touches agissent. Un simple clic ne prend pas le clavier.
    pub(super) keys: bool,
    /// L’agent dont la carte prend la place de la pile.
    pub(super) agent: Option<String>,
    /// Ouverte pour cet agent seulement : sa carte refermée, elle se replie.
    pub(super) alone: bool,
    /// Sortie d’elle-même pour une question (AP-150), et non d’un geste.
    pub(super) popped: bool,
    /// Les cartes, dans l’ordre du dernier regard : la suivante de celle qui part se lit ici.
    pub(super) known: Vec<String>,
    /// Celles d’entre elles qui étaient « à retrouver ».
    pub(super) known_later: Vec<String>,
    /// La carte dont l’utilisateur parle : celle de devant, ou celle d’un agent.
    pub(super) talks_of: (Option<String>, Option<String>),
    /// Ce qui vient d’être copié d’une carte, un instant : sa coche.
    pub(super) copied: Option<String>,
    pub(super) copies: u64,
    /// « Tout fermer », tant qu’il s’annule.
    pub(super) closing: Option<Closing>,
    /// Nouvelles lues ici : leurs lignes dans la cloche le deviennent (`contents::save_later`).
    pub(super) gone: Vec<String>,
    /// Réunions dont la carte « suite » vient d’être fermée : leurs propositions sont écartées (AP-147).
    pub(super) dismissed: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Closing {
    /// Questions que « Tout fermer » vient de ranger.
    pub(super) shelved: Vec<String>,
    pub(super) news: Vec<Report>,
    pub(super) later: Vec<Seen>,
    pub(super) until: i64,
}

/// [`Stack`], pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StackView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<String>,
    pub list: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Elle a le clavier.
    pub keys: bool,
    /// Ce qui vient d’être copié (« carte », ou « carte\nfichier »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copied: Option<String>,
}
