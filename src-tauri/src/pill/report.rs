//! Le compte rendu que la pastille montre, et son numéro.


use std::sync::atomic::{AtomicU64, Ordering};
use serde::Serialize;
use super::activities::Worker;
use super::{now_ms, subject, triage};

/// Le numéro d’une nouvelle, et son heure. Deux nouvelles qui disent la même chose sont égales : seul leur texte compte.
#[derive(Debug, Clone, Serialize)]
pub struct Stamp {
    pub id: String,
    pub at: i64,
    /// Départage deux nouvelles du même instant.
    #[serde(skip)]
    pub(super) rank: u64,
}

impl Stamp {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let rank = NEXT.fetch_add(1, Ordering::Relaxed);
        Self { id: format!("news:{rank}"), at: now_ms(), rank }
    }
}

impl PartialEq for Stamp {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Compte rendu montré par la pastille.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Son numéro et son heure.
    #[serde(flatten)]
    pub(super) stamp: Stamp,
    /// Ce que « Ouvrir » ouvre : une conversation, ou le fil d’un agent (`agent:<id>`, [`targets::AGENT_TARGET`]).
    pub conversation: String,
    pub text: String,
    /// Ce qui la relie à sa demande (AP-143).
    #[serde(flatten)]
    pub reminder: Option<subject::Reminder>,
    /// La nouvelle en quelques mots, dite par un travail de fond (AP-51).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// L’agent qui l’a trouvée ; absent : Alfred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<Worker>,
    /// Le travail n’a pas pu se faire (AP-63) : la carte montre une erreur, `text` en est la cause.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// Il finit par une question : il reste jusqu’au geste de l’utilisateur, il ne part jamais seul.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// Le contenu annoncé : « Ouvrir » le montre en grand, à la place de la conversation (AP-113, `contents.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// La phrase que l’agent a marquée pour la voix : la barre dit la même (AP-145).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// L’utilisateur a demandé à le voir : sa carte attend qu’il la ferme (AP-145).
    #[serde(skip)]
    pub asked_to_see: bool,
    /// Il répond à ce que l’utilisateur a demandé : il n’attend ni la fin d’un appel, ni celle d’un plein écran.
    #[serde(skip)]
    pub wanted: bool,
    /// La suite d’une question répondue (AP-182) : réussie, elle s’annonce et ne se garde pas.
    #[serde(skip)]
    pub settled: bool,
    /// Il a déjà paru : il revient, sans passer devant une question.
    #[serde(skip)]
    pub said: bool,
    /// Les nouvelles qu’il réunit (« 3 nouvelles », `news.rs`).
    #[serde(skip)]
    pub members: Vec<Report>,
    /// Le tour qu’elle raconte (AP-161, `once.rs`).
    #[serde(skip)]
    pub turn: Option<String>,
    /// La suite d’une réunion à choisir (AP-147) : sa carte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suite: Option<Box<crate::meetings::api::View>>,
}

impl Report {
    /// Un texte à dire pour cette conversation.
    pub fn of(conversation: &str, text: &str) -> Self {
        Self { stamp: Stamp::new(), conversation: conversation.into(), text: text.into(), reminder: None, title: None, agent: None, failed: false, asks: false, content: None, say: None, asked_to_see: false, wanted: false, said: false, members: Vec::new(), turn: None, suite: None, settled: false }
    }
}

impl Report {
    pub(super) fn kind(&self) -> triage::Kind {
        match self {
            Report { failed: true, .. } => triage::Kind::Broken,
            Report { asks: true, .. } => triage::Kind::Question,
            Report { suite: Some(_), .. } => triage::Kind::Question,
            Report { asked_to_see: true, .. } => triage::Kind::Asked,
            _ => triage::Kind::News,
        }
    }

    /// Sa carte attend-elle dans la pile ?
    pub(super) fn keeps(&self) -> bool {
        triage::keeps(self.kind())
    }
}
