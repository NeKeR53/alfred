//! La question d’un agent, telle que la pastille la porte : ses éléments, ses réponses, ses limites.

use crate::meetings::api::{Guess, Moment};
use super::shown_file;
use super::plan;
use serde::{Deserialize, Serialize};
use super::shown_file::{ShownFile};
use super::answer::{Answer, Browse};

pub const MAX_DETAIL: usize = 70;

pub const MAX_ITEMS: usize = 4;

/// Une suite à lire, sans bouton (photos, diapositives, AP-92) : elle se montre en présentation.
pub const MAX_SHOWS: usize = 50;

pub const MAX_ACTIONS: usize = 3;

pub(super) const MAX_CHOICE_DESCRIPTION: usize = 30;

pub(super) const MAX_SHOW_LABEL: usize = 80;

pub(super) const MAX_CAPTION: usize = 80;

pub(super) const MAX_FIELDS: usize = 8;

pub(super) const MAX_FIELD_VALUE: usize = 2_000;

pub(super) const MAX_BODY: usize = 200_000;

/// Ce qui se raconte devant un contenu : bien plus que deux phrases, sans noyer la voix.
pub(super) const MAX_SAY: usize = 4_000;

pub(super) const MAX_MARKS: usize = 12;

pub(super) const MAX_SOURCES: usize = 6;

pub(super) const MAX_SOURCE: usize = 80;

pub(super) const MAX_DONE: usize = 60;

pub(super) const MAX_ID: usize = 40;

pub(super) const MAX_VALUE: usize = 40;

pub(super) const MAX_SLOT: usize = 12;

pub(super) const MAX_DAYS: usize = 5;

pub(super) const MAX_STEPS: usize = 3;

/// Action « Montre-moi » ajoutée par Alfred quand un élément porte un contenu : elle compte parmi les 3 boutons.
pub const SHOW_ACTION: &str = "__show";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub label: String,
    pub value: String,
}

/// Passage du corps repris d’une source : surligné (`Mark` de socle-ui).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkSpan {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Action principale du contenu montré (« Envoyer ») : elle part vers l’extérieur, après l’accord (AP-5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowAction {
    pub label: String,
    /// Irréversible : rien ne la rattrape ; elle attend un accord explicite et n’a pas d’« Annuler ».
    #[serde(default)]
    pub irreversible: bool,
    /// Ce que dit la pastille une fois l’accord donné (« Envoyé à Paul »).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
}

/// Contenu « à montrer » d’un élément : un courriel préparé, un texte, un ticket (AP-4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Show {
    pub label: String,
    /// Petite ligne sous le titre : ce que les champs ne disent pas (AP-90, AP-124).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Vide seulement avec une image ou un fichier.
    pub body: String,
    /// Ce qu’Alfred raconte devant lui (AP-129, `tale.rs`) : un texte, ou un par page d’un document montré seul.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub say: Vec<String>,
    /// La voix de la bibliothèque demandée pour ces mots (AP-169). Elle suit le contenu, comme eux : annoncé, réuni avec
    /// d’autres, gardé dans la base, rouvert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<TaleVoice>,
    /// Dossier du fichier montré : ses images s’y cherchent (AP-124).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Image à juger, par son chemin complet : une maquette, une capture (AP-57).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Fichier montré tel quel : un PDF, un document Office, un son, une vidéo, ou sa fiche (`viewer.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<ShownFile>,
    /// Instant de départ d’un son ou d’une vidéo, en secondes (AP-179), et fin facultative de l’extrait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u32>,
    /// Titre de la maquette que montre l’image : l’accord vaut alors pour elle (`mockup_gate.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockup: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<MarkSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<ShowAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub primary: bool,
}

/// L’objet d’une demande (AP-104) : il dépasse de la bulle, et son genre est le geste joué au oui. Six genres, les mêmes
/// pour tous (`CompanionSheet` de socle-ui) ; « Valider » sert à tout le reste.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Sheet {
    /// Envoyer : la lettre s’envole.
    Send { caption: String, body: String },
    /// Changer : la nouvelle valeur part vers le document.
    Change {
        caption: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        after: String,
    },
    /// Poser : l’étiquette tombe dans sa case. `at` et `busy` : rangs des cases, à partir de 0.
    Place {
        caption: String,
        days: Vec<String>,
        at: usize,
        slot: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        busy: Vec<usize>,
    },
    /// Ranger : les feuilles entrent dans le dossier.
    File { title: String },
    /// Lancer : les étapes s’allument.
    Launch { caption: String, steps: Vec<String> },
    /// Valider : la case se coche.
    Confirm { caption: String, title: String },
}

/// Option d’une carte d’accord d’Alfred doublée dans la pastille (AP-5) : son identifiant et sa nature (`allow`,
/// `allowAlways`, `deny`), dont l’interface tire le libellé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalOption {
    pub id: String,
    pub kind: String,
}

/// Carte d’accord posée par Alfred dans une conversation, doublée dans la pastille.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub detail: String,
    pub options: Vec<ApprovalOption>,
}

/// La voix qui raconte un contenu : son identifiant, et son nom quand elle n’est pas la voix principale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaleVoice {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Une question en attente dans la pastille.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub conversation: String,
    /// Nom de l’agent qui demande, montré dans la carte.
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    pub question: String,
    /// De quoi elle parle (AP-143) et la demande, en une phrase (AP-145) : écrits par l’agent, ou repris de sa demande.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// Où « Ouvrir » montre ses contenus (AP-145).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<Room>,
    /// La note dont l’envoi a échoué, et pourquoi : la carte la garde (AP-145).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Le tour qui la pose (AP-182) : répondue, ce qu’il finit d’en dire n’est pas à garder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    #[serde(default)]
    pub items: Vec<Item>,
    /// Les contenus se lisent ensemble, côte à côte ; sinon l’un après l’autre (AP-90).
    #[serde(default)]
    pub together: bool,
    #[serde(default)]
    pub choices: Vec<Choice>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<Sheet>,
    /// Ce que dit la pastille quand le geste se joue (« Devis à 12 400 € »).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
    /// Posée par l’étape « Demander à l’utilisateur » de cette automatisation (A-30) : la réponse revient au passage
    /// qui l’attend, pas à un agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
    /// Le passage d’automatisation qui l’a posée : arrêté ou supprimé, elle n’a plus d’objet (AP-158).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage: Option<String>,
    /// Ce qu’Alfred lance lui-même à l’accord (AP-111, `prepared.rs`). Jamais envoyé à la fenêtre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<plan::Plan>,
    /// Posée par Alfred lui-même, sur une voix de la réunion (AP-114, `voices.rs`). Ni gardée, ni envoyée à la fenêtre.
    #[serde(skip)]
    pub own: Option<Own>,
    /// Écrite à la fin d’une réponse, sans `ask_user` (AP-150, `written.rs`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_reply: bool,
    /// Cette réponse entière, quand elle dit plus que la question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<String>,
    pub asked_at: i64,
}

/// Où « Ouvrir » montre les contenus d’une carte : la carte grandit, ou la grande vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Room {
    Card,
    Full,
}

/// Un texte qui se lit encore dans la carte agrandie.
pub(super) const CARD_TEXT: usize = 600;

pub(super) const CARD_LINES: usize = 12;

/// La place qu’il faut à ces contenus : une ou deux images ou un texte court tiennent dans la carte ; plus de deux
/// contenus, une page web, un document ou un texte long demandent la grande vue.
pub fn room(items: &[Item]) -> Room {
    let shows: Vec<&Show> = items.iter().filter_map(|item| item.show.as_ref()).collect();
    let small = |show: &&Show| {
        let image = show.image.is_some() || show.file.as_ref().is_some_and(|file| file.kind == Some(shown_file::Kind::Image));
        let text = show.body.chars().count() <= CARD_TEXT && show.body.lines().count() <= CARD_LINES && !show.body.trim_start().starts_with('<');
        text && (image || show.file.is_none())
    };
    if shows.len() <= 2 && shows.iter().all(small) {
        Room::Card
    } else {
        Room::Full
    }
}

impl Question {
    /// Son récit se dira avec cette voix (AP-169).
    pub fn told_by(&mut self, voice: &crate::voice::api::Wanted) {
        let told = voice.id.clone().map(|id| TaleVoice { id, name: voice.name.clone() });
        for show in self.items.iter_mut().filter_map(|item| item.show.as_mut()) {
            show.voice.clone_from(&told);
        }
    }

    /// Elle se raconte (`show.say`).
    pub fn is_told(&self) -> bool {
        self.items.iter().filter_map(|item| item.show.as_ref()).any(|show| show.say.iter().any(|say| !say.is_empty()))
    }

    /// L’agent de cette conversation l’a posée ; pas Alfred lui-même (`voices.rs`), dont le tour de l’agent ne sait rien.
    pub fn is_from(&self, conversation: &str) -> bool {
        self.own.is_none() && self.conversation == conversation
    }

    /// L’élément `id`, et son rang (à partir de 1).
    pub fn item(&self, id: &str) -> Option<(usize, &Item)> {
        self.items.iter().enumerate().find(|(_, item)| item.id == id).map(|(index, item)| (index + 1, item))
    }

    /// Les éléments qui ont un contenu : une fenêtre chacun.
    pub(super) fn contents(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.show.is_some())
    }

    /// Rien que des contenus à lire : ils s’ouvrent au centre, sans passer par une carte.
    pub fn only_shows(&self) -> bool {
        self.actions.is_empty() && !self.items.is_empty() && self.items.iter().all(|item| item.show.is_some())
    }

    /// Le contenu mis devant à l’ouverture : le premier. Un mail et sa réponse à envoyer, lus ensemble : la réponse, le mail
    /// reste à côté. `None` : aucun contenu, des lignes à choisir par exemple. C’est alors le texte de la question qui se lit.
    pub fn front(&self) -> Option<String> {
        let acts = |item: &&Item| item.show.as_ref().is_some_and(|show| show.action.is_some());
        let mut ready = self.items.iter().filter(acts);
        let only = ready.next().filter(|_| self.together && ready.next().is_none());
        only.or_else(|| self.items.iter().find(|item| item.show.is_some())).map(|item| item.id.clone())
    }

    /// Le seul contenu, s’il propose une action : la bulle le montre comme son objet, et ses réponses portent l’action.
    pub fn proposal(&self) -> Option<(&Item, &ShowAction)> {
        let [item] = self.items.as_slice() else { return None };
        let show = item.show.as_ref().filter(|show| path_of(show).is_none())?;
        show.action.as_ref().filter(|_| self.actions.is_empty()).map(|action| (item, action))
    }

    /// Un oui : le geste se joue. Une réponse sans objet n’en a pas.
    pub fn agrees(&self, answer: &Answer) -> bool {
        match answer {
            Answer::Approve(_) => true,
            Answer::Action { id, .. } => match &self.approval {
                Some(approval) => approval.options.iter().any(|option| option.id == *id && option.kind.starts_with("allow")),
                None => self.sheet.is_some() && self.actions.iter().any(|action| action.id == *id && action.primary),
            },
            _ => false,
        }
    }

    /// L’agent attend une réponse. Sinon il montre seulement : la fenêtre fermée, il n’y a plus rien à demander.
    pub fn awaits(&self) -> bool {
        !self.is_announced()
            && (!self.only_shows()
                || self.question.trim_end().ends_with(['?', '？'])
                || self.contents().any(|item| item.show.as_ref().is_some_and(|show| show.action.is_some())))
    }

    /// Le contenu dont « envoie » ou « modifie » parle : celui de devant ; côte à côte, le seul qui a une action.
    /// `None` : plusieurs en ont une, Alfred ne devine pas lequel.
    pub fn meant<'a>(&'a self, front: &'a str) -> Option<&'a str> {
        if !self.together {
            return Some(front);
        }
        let mut acting = self.contents().filter(|item| item.show.as_ref().is_some_and(|show| show.action.is_some()));
        match (acting.next(), acting.next()) {
            (None, _) => Some(front),
            (Some(only), None) => Some(&only.id),
            _ => None,
        }
    }

    /// Le contenu à mettre devant.
    pub fn browse(&self, front: &str, to: &Browse) -> Option<&str> {
        let contents: Vec<&Item> = self.contents().collect();
        // Devant le texte de la question (AP-162), aucun contenu : « suivant » va au premier.
        let at = contents.iter().position(|item| item.id == front);
        let count = contents.len();
        // Pas de boucle : au bout, on y reste (AP-92).
        let index = match to {
            _ if count == 0 => return None,
            Browse::Next => at.map_or(0, |at| (at + 1).min(count - 1)),
            Browse::Previous => at.map_or(0, |at| at.saturating_sub(1)),
            Browse::First => 0,
            Browse::Last => count - 1,
            Browse::Item(id) => contents.iter().position(|item| item.id == *id)?,
            Browse::Page(_) => return None,
        };
        Some(&contents[index].id)
    }
}

/// Le chemin du fichier que montre ce contenu : un document, une image.
pub fn path_of(show: &Show) -> Option<&str> {
    show.file.as_ref().map(|file| file.path.as_str()).or(show.image.as_deref())
}

/// Ce que demande Alfred.
#[derive(Debug, Clone, PartialEq)]
pub enum Own {
    /// De qui est la voix de ce moment ?
    Name { meeting: String, number: i64, at: Moment, guess: Option<Guess>, known: Vec<String> },
    /// Garder la voix de cette personne ?
    Keep { meeting: String, at: Moment, name: String },
}

impl Own {
    pub fn meeting(&self) -> &str {
        match self {
            Own::Name { meeting, .. } | Own::Keep { meeting, .. } => meeting,
        }
    }
}
