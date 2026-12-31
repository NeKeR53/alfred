//! Questions d’un agent dans la pastille (AP-3, `docs/agents-et-pastille.md`) : l’outil `ask_user`, ses limites, et
//! la lecture d’une réponse dite à la voix.
//!
//! - Une question porte des **éléments numérotés** (titre, détail, étiquette d’état, contenu « à montrer ») ou des
//!   **choix courts**, et des boutons d’action. Les limites sont celles de la carte de socle-ui (`FloatingCard`) :
//!   question 120 caractères, titre 50, détail 70, 4 éléments, 4 choix, 3 actions, 20 caractères par bouton ou choix.
//! - Un dépassement est **refusé** avec sa raison : l’agent reformule. Rien n’est jamais coupé, une phrase coupée
//!   peut changer de sens ; le détail va dans « Montre-moi » (`show`).
//! - La réponse revient à l’agent comme un message de sa conversation (`answer_text`).
//! - Les contenus se montrent au centre de l’écran, une fenêtre chacun, sans bouton (AP-90) : côte à côte (`together`)
//!   ou l’un après l’autre.

mod asked;
mod answering;
use asked::length;
pub use asked::{is_image, spread, unknown, parse};
pub use answering::{Answer, answer_text, answer_told, closed_text, done_text, label_of, Said, said, shown_context, Spoken, interpret, Browse, interpret_browse, SpokenPreview, interpret_preview};
pub(super) use answering::words;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::viewer::{self, Kind, ShownFile};
use super::{consent, gestures, prepared, voices};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::i18n;

pub use crate::automations::api::{MAX_CHOICES, MAX_CONTEXT, MAX_LABEL, MAX_QUESTION, MAX_TITLE};
pub const MAX_DETAIL: usize = 70;
pub const MAX_ITEMS: usize = 4;
/// Une suite à lire, sans bouton (photos, diapositives, AP-92) : elle se montre en présentation.
pub const MAX_SHOWS: usize = 50;
pub const MAX_ACTIONS: usize = 3;
const MAX_CHOICE_DESCRIPTION: usize = 30;
const MAX_SHOW_LABEL: usize = 80;
const MAX_CAPTION: usize = 80;
const MAX_FIELDS: usize = 8;
const MAX_FIELD_VALUE: usize = 2_000;
const MAX_BODY: usize = 200_000;
/// Ce qui se raconte devant un contenu : bien plus que deux phrases, sans noyer la voix.
const MAX_SAY: usize = 4_000;
const MAX_MARKS: usize = 12;
const MAX_SOURCES: usize = 6;
const MAX_SOURCE: usize = 80;
const MAX_DONE: usize = 60;
const MAX_ID: usize = 40;
const MAX_VALUE: usize = 40;
const MAX_SLOT: usize = 12;
const MAX_DAYS: usize = 5;
const MAX_STEPS: usize = 3;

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
    pub plan: Option<prepared::Plan>,
    /// Posée par Alfred lui-même, sur une voix de la réunion (AP-114, `voices.rs`). Ni gardée, ni envoyée à la fenêtre.
    #[serde(skip)]
    pub own: Option<voices::Own>,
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
const CARD_TEXT: usize = 600;
const CARD_LINES: usize = 12;

/// La place qu’il faut à ces contenus : une ou deux images ou un texte court tiennent dans la carte ; plus de deux
/// contenus, une page web, un document ou un texte long demandent la grande vue.
pub fn room(items: &[Item]) -> Room {
    let shows: Vec<&Show> = items.iter().filter_map(|item| item.show.as_ref()).collect();
    let small = |show: &&Show| {
        let image = show.image.is_some() || show.file.as_ref().is_some_and(|file| file.kind == Some(viewer::Kind::Image));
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
        let show = item.show.as_ref().filter(|show| viewer::path_of(show).is_none())?;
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

/// Choix et boutons qui ne tiennent pas sur une ligne : la carte les liste, avec leurs lettres (AP-155).
const ONE_LINE: usize = 40;

/// Une ligne de liste : sans retour à la ligne.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// La question telle qu’elle s’écrit dans la conversation (AP-159) : le contexte, la question, ses éléments et ses
/// réponses, avec les lettres que la carte montre. Aucun contenu entier : la pastille le montre. `name` : l’agent qui
/// demande, s’il n’est pas Alfred ; il ouvre la question, comme la voix.
pub fn written(question: &Question, name: Option<&str>) -> String {
    let mut blocks = Vec::new();
    blocks.extend(question.context.as_deref().map(flat));
    let asked = flat(&question.question);
    blocks.push(match name.filter(|name| !asked.to_lowercase().contains(&name.to_lowercase())) {
        Some(name) => format!("{name} : {asked}"),
        None => asked,
    });
    let proposal = question.proposal().map(|(_, action)| action.label.as_str());
    let buttons: Vec<&str> = question.actions.iter().map(|action| action.label.as_str()).chain(proposal).collect();
    let picked = question.items.len() > 1 && question.items.iter().any(|item| item.show.is_none());
    let listed = question.items.is_empty()
        && (question.choices.iter().any(|choice| choice.description.is_some())
            || question.choices.iter().map(|choice| length(&choice.label) + 3).sum::<usize>() > ONE_LINE);
    let lettered = |letters: bool, rank: usize, line: String| match u8::try_from(rank).ok().filter(|rank| letters && *rank < 26) {
        Some(rank) => format!("- {}. {line}", char::from(b'A' + rank)),
        None => format!("- {line}"),
    };
    let items: Vec<String> = question.items.iter().enumerate().map(|(rank, item)| {
        let mut line = flat(&item.title);
        if let Some(detail) = &item.detail {
            line.push_str(&format!(" — {}", flat(detail)));
        }
        if let Some(status) = &item.status {
            line.push_str(&format!(" ({})", flat(&status.label)));
        }
        lettered(picked, rank, line)
    }).collect();
    let choices: Vec<String> = question.choices.iter().enumerate().map(|(rank, choice)| {
        let line = match &choice.description {
            Some(description) => format!("{} — {}", flat(&choice.label), flat(description)),
            None => flat(&choice.label),
        };
        lettered(listed, rank, line)
    }).collect();
    let buttons: Vec<String> = buttons.iter().enumerate().map(|(rank, label)| lettered(picked, question.items.len() + rank, flat(label))).collect();
    for list in [items, choices, buttons] {
        if !list.is_empty() {
            blocks.push(list.join("\n"));
        }
    }
    blocks.join("\n\n")
}

/// Définition de l’outil `ask_user` pour la CLI `alfred`.
pub fn tool() -> Value {
    let run = json!({ "type": "object", "description": "Ce qu’Alfred lance lui-même dès l’accord, sans un tour de plus : `command` ou `script`.", "properties": {
                        "command": { "type": "array", "items": { "type": "string" }, "description": "Programme et arguments, sans shell, comme `api.run`. `{{body}}`, `{{bodyFile}}` (un fichier UTF-8) et `{{À}}` (le libellé d’un champ) prennent ce qui est montré." },
                        "stdin": { "type": "string" },
                        "script": { "type": "string", "description": "Script gardé : `scripts/<nom>.ts`. Il reçoit `input`, et le contenu montré dans `input.shown`." },
                        "input": { "type": "object" } } });
    let show = json!({ "type": "object", "required": ["label"], "properties": {
                    "label": { "type": "string", "description": "Titre de la fenêtre." },
                    "caption": { "type": "string", "maxLength": MAX_CAPTION, "description": "Petite ligne sous le titre, pour ce que `fields` ne dit pas : « Ta réponse à Claire, pas encore envoyée ». Ni l’expéditeur ni la date d’un mail : ils vont dans `fields`." },
                    "image": { "type": "string", "description": "Chemin complet d’une image à juger : la `capture` d’une maquette, une capture d’écran. `body` est alors facultatif." },
                    "file": { "type": "string", "description": "Chemin complet d’un fichier à montrer tel quel : PDF, Word, Excel, PowerPoint, CSV, page HTML, texte, code, son, vidéo. Tout autre format montre sa fiche (nom, taille, « Ouvrir avec l’application »). `label` et `body` sont alors facultatifs." },
                    "fields": { "type": "array", "description": "Un champ par ligne, sans le répéter dans `body` ni `caption`. Un mail : « De », « À », « Cc », « Cci », « Date », « Objet », « Pièces jointes », avec les noms et adresses complets ; Alfred en fait l’en-tête. Un ticket : « État », « Responsable », « Échéance ».", "items": { "type": "object", "properties": { "label": { "type": "string" }, "value": { "type": "string" } } } },
                    "body": { "type": "string", "description": "Le texte entier, en Markdown : titres, listes, tableaux, citations, code, liens, cases `- [ ]`, images locales `![](/chemin/plan.png)`. Le HTML brut écrit dedans ne se montre pas. Un mail passe tel quel, HTML compris : il garde son texte d’origine ; Alfred replie la signature et les messages cités, sans rien retirer." },
                    "say": { "oneOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }], "description": "Ce qu’Alfred raconte devant ce contenu : deux ou trois phrases parlées, sans Markdown, qui expliquent au lieu de relire. Pour un document montré seul, une liste : un texte par page, `\"\"` pour une page sans mots. La vue avance seule ; l’utilisateur dit « pause », « reviens », « suivant », ou pose une question." },
                    "marks": { "type": "array", "items": { "type": "object", "required": ["text"], "properties": { "text": { "type": "string" }, "source": { "type": "string" } } } },
                    "sources": { "type": "array", "items": { "type": "string" } },
                    "action": { "type": "object", "required": ["label"], "properties": {
                        "label": { "type": "string", "maxLength": MAX_LABEL }, "irreversible": { "type": "boolean" }, "done": { "type": "string" }, "run": run.clone() } } } });
    let action = json!({ "oneOf": [
        { "type": "string" },
        { "type": "object", "required": ["label"], "properties": {
            "id": { "type": "string" }, "label": { "type": "string", "maxLength": MAX_LABEL }, "primary": { "type": "boolean" }, "run": run.clone() } },
    ] });
    let mut tool = json!({
        "name": "ask_user",
        // Une ligne de l’aide courte pour la pastille : `ask_user` et les activités (AP-10).
        "group": "pastille",
        "description": format!(
            "Montre un contenu, ou pose à l’utilisateur une question courte, dans la pastille d’Alfred, près de l’heure, sans qu’il ouvre la fenêtre. Un contenu qu’il vient de demander à voir s’ouvre en grand (`opened: true`) ; sinon il est annoncé et il l’ouvre quand il veut. Une question s’affiche aussitôt devant lui : elle a toujours ses choix, ou finit par « ? ». Pas de question de politesse (« Autre chose ? », « Ça vous va ? ») : une réponse dont la dernière phrase finit par « ? » devient une question à laquelle il doit répondre. {} Le plus simple : un titre et du Markdown, rien d’autre à remplir, `alfred ask_user \"Bilan\" --show bilan.md`, avec un fichier comme `# Bilan`, `| Lot | Coût |`, `- [x] Fait`, `![Plan](plan.png)`. Le fichier évite les guillemets et les retours à la ligne abîmés par le terminal ; un script donne aussi son chemin (`show: \"/chemin/bilan.md\"`) ou le texte. `fields` sert seulement à un mail, un ticket ou un envoi. Le texte entier d’un mail dans un fichier : `--show @mail.txt`. Montrer n’attend rien : dans un script ou une automatisation, `await api.alfred.ask_user({{ question: \"<titre>\", show: {{ label, caption, body }} }})`, une liste de `show` pour plusieurs contenus ; le script continue, et une notification garde « Ouvrir ». Une question : la réponse arrive plus tard dans cette conversation, comme un message : termine ton tour juste après. En ligne de commande, les choix se répètent, sans JSON : `alfred ask_user \"Question ?\" --choices \"Oui\" --choices \"Non\"` ; avec `items`, `actions` ou `show`, écris l’objet dans un fichier et passe `--json @fichier`. Une question à la fois ; les suivantes attendent. Alfred écrit la question et ses choix dans la conversation : ne les recopie pas. Celle qui en remplace une autre le dit par `replaces`. Une question à laquelle il a répondu ailleurs (Telegram, mail, message), ou dépassée, se retire par `close_question`. Des éléments avec des choix : les choix deviennent des boutons, après les `actions`. Des éléments numérotés (`items`, {MAX_ITEMS} au plus : titre ≤ {MAX_TITLE}, détail ≤ {MAX_DETAIL}, étiquette d’état ≤ {MAX_LABEL}) ou des choix courts (`choices`, {MAX_CHOICES} au plus, ≤ {MAX_LABEL} caractères), et des boutons (`actions`, {MAX_ACTIONS} au plus, ≤ {MAX_LABEL} caractères, des verbes : « Lance le 1 », « Plus tard »). Question ≤ {MAX_QUESTION} caractères, sans répéter ton nom. Des libellés de 4 mots au plus, le détail à part (`description` d’un choix, `detail` d’un élément) : ils se lisent d’un coup d’œil, et l’utilisateur répond aussi par la lettre de la ligne. Un texte trop long est refusé : reformule, ne coupe pas. Le détail d’un élément va dans `show` : un contenu montré en grand (« Montre-moi ») avec `label` (son titre), `fields` (pour un mail : « De », « À », « Cc », « Date », « Pièces jointes »), `caption` (une précision, facultative), `body`, `marks` (passages du corps repris de la mémoire, avec leur source), `sources`, et `action` (`label` « Envoyer », `irreversible`, `done` « Envoyé à Paul »). Pour montrer un mail, un ticket ou un document, même sans rien à valider, pose une question sans `actions`, avec un élément et son `show` par contenu : il se lit au centre de l’écran, sur fond flouté, sans bouton ; l’utilisateur dit ou écrit la suite. Un contenu par élément : un mail et ta réponse en sont deux. `together` les lit ensemble : une réponse à valider est au centre, le mail d’origine sur une ligne au-dessus ; sinon côte à côte (un mail et l’agenda ; 3 au plus). Un document entier (PDF, présentation, classeur, vidéo) : son chemin suffit, `--show rapport.pdf`, sans le découper en images ; ses diapositives se parcourent une à une. Présenter, raconter, expliquer un document ou une suite : lis-le d’abord, puis donne tes mots, `--say \"<page 1>\" --say \"<page 2>\"` (ou `say`, une liste, dans `show` ou à côté) ; la vue avance seule, Alfred les dit, et l’utilisateur l’arrête ou te pose une question au milieu. Une suite (des mails, des photos, des documents de tout type) : un élément par mail, photo ou fichier, {MAX_SHOWS} au plus, sans `together` ; des textes ont leur liste à gauche, des images et des fichiers se montrent un à un, et l’utilisateur dit « suivant », « le 4 », « celui de Paul ». L’utilisateur demande un contenu de plus : redonne aussi ceux qu’il regardait. Rien à demander : une phrase sans « ? ». Une maquette ou une capture se montre en grand par `show.image`, son chemin complet ; pour une maquette (`alfred mockup`), omets `action` : Alfred met « Valider », et l’accord permet `place_page`. `object` montre la chose en jeu, qui dépasse de la question, et choisit le geste joué au oui (le bouton `primary`, ou l’`action` du contenu) : `send` (une lettre : `caption` « À Claire Fournier », `body`), `change` (`caption`, `before`, `after` : « 14 200 € », « 12 400 € »), `place` (un rendez-vous : `caption` « Février », `days` 1 à {MAX_DAYS} cases « L 15 », `at` le rang de la case, `slot` « 9 h », `busy` les cases prises), `file` (ranger un document : `title`), `launch` (`caption`, `steps` {MAX_STEPS} au plus), `confirm` pour tout le reste (`caption`, `title`) ; `done` est ce qu’Alfred dit alors. Un envoi proposé par `show.action` a sa lettre sans `object`. Tout envoi ou changement chez un service (mail, ticket, message) se propose ainsi et attend l’accord : n’agis qu’après la réponse « Accord : … ». Prépare-le : `run`, dans l’`action` du contenu, un bouton ou un choix, dit la commande ou le script gardé qui le fait (`\"run\": {{\"command\": [\"gog\", \"gmail\", \"send\", \"--to\", \"{{{{À}}}}\", \"--subject\", \"{{{{Objet}}}}\", \"--body-file\", \"{{{{bodyFile}}}}\"]}}`). Chaque destinataire, copie, objet, pièce jointe (son nom) et numéro de la commande est dans `show.fields`, et chaque champ montré est dans la commande ; sinon rien n’est préparé, et tu agis après l’accord. Un identifiant (message, fil) s’écrit tel quel dans la commande, sans le montrer. Alfred le lance dès l’accord, une seule fois, avec tes droits, et avec ce qui est montré ; ton fil en garde la trace. S’il échoue, tu reçois l’erreur et tu reprends la main.",
            super::tell::WHICH,
        ),
        "inputSchema": { "type": "object", "required": ["question"], "additionalProperties": false, "properties": {
            "question": { "type": "string", "maxLength": MAX_QUESTION },
            "show": { "oneOf": [{ "type": "string" }, { "type": "object" }, { "type": "array" }], "description": "Le contenu à montrer, sans passer par `items` : le texte entier en Markdown, le chemin d’un fichier (`.md`, image, PDF, Word, Excel, PowerPoint, CSV, HTML, son, vidéo), `@fichier`, ou `{ label, caption, fields, body, image, file }` ; une liste en montre plusieurs. `question` en est le titre." },
            "say": { "type": "array", "items": { "type": "string" }, "description": "Avec `show` : ce qu’Alfred raconte, un texte par page du document, ou un par contenu (`show.say`)." },
            "voice": { "type": "string", "description": "Nom d’une voix de la bibliothèque, pour ce récit seulement : « Ma voix »." },
            "openNow": { "type": "boolean", "description": "`true` quand l’utilisateur vient de demander d’ouvrir, de lancer ou de relancer ce contenu, avec ses mots à lui (« vas-y », « on la refait ») : il s’ouvre en grand et son récit démarre, sans clic. Sans effet pour ce qu’il n’a pas demandé : le contenu s’annonce." },
            "replaces": { "type": "string", "description": "L’identifiant d’une question que celle-ci remplace : l’ancienne part quand la nouvelle entre." },
            "context": { "type": "string", "maxLength": MAX_CONTEXT, "description": "Après ton nom dans la carte : « 2 nouveaux tickets »." },
            "items": { "type": "array", "maxItems": MAX_SHOWS, "description": format!("{MAX_ITEMS} au plus ; jusqu’à {MAX_SHOWS} si tous portent `show` et qu’il n’y a pas de boutons (une suite à parcourir)."), "items": { "type": "object", "required": ["title"], "properties": {
                "id": { "type": "string" },
                "title": { "type": "string", "maxLength": MAX_TITLE },
                "detail": { "type": "string", "maxLength": MAX_DETAIL },
                "status": { "oneOf": [{ "type": "string" }, { "type": "object", "required": ["label"], "properties": {
                    "label": { "type": "string", "maxLength": MAX_LABEL },
                    "tone": { "enum": ["neutral", "info", "success", "warning", "danger"] } } }] },
                "show": show } } },
            "together": { "type": "boolean", "description": "Contenus à lire ensemble : un mail et sa réponse, ou 3 au plus côte à côte. Sinon, une suite." },
            "choices": { "type": "array", "maxItems": MAX_CHOICES, "items": { "oneOf": [
                { "type": "string" },
                { "type": "object", "required": ["label"], "properties": {
                    "id": { "type": "string" }, "label": { "type": "string", "maxLength": MAX_LABEL }, "description": { "type": "string" }, "run": run } }] } },
            "actions": { "type": "array", "maxItems": MAX_ACTIONS, "items": action },
            "object": { "type": "object", "required": ["kind"], "properties": {
                "kind": { "enum": ["send", "change", "place", "file", "launch", "confirm"] },
                "caption": { "type": "string", "maxLength": MAX_VALUE }, "body": { "type": "string", "maxLength": MAX_QUESTION },
                "before": { "type": "string", "maxLength": MAX_LABEL }, "after": { "type": "string", "maxLength": MAX_LABEL },
                "days": { "type": "array", "maxItems": MAX_DAYS, "items": { "type": "string", "maxLength": MAX_SLOT } },
                "at": { "type": "integer" }, "slot": { "type": "string", "maxLength": MAX_SLOT }, "busy": { "type": "array", "items": { "type": "integer" } },
                "title": { "type": "string", "maxLength": MAX_TITLE }, "steps": { "type": "array", "maxItems": MAX_STEPS, "items": { "type": "string", "maxLength": MAX_VALUE } },
                "done": { "type": "string", "maxLength": MAX_DONE } } },
        } },
    });
    tool["inputSchema"]["properties"]["openAt"] = json!({ "type": "string", "description": "L’heure où l’utilisateur a demandé de lancer ce contenu : « 14:00 » (demain si elle est passée), ou « 2026-12-29T09:00 ». Alfred le garde, l’ouvre et le raconte seul à cette heure, une fois, même s’il redémarre entre-temps. Ni automatisation, ni suivi, ni attente pour cela. La réponse dit quoi lui répondre." });
    // Ajoutés à part : la macro `json!` a une profondeur limitée.
    let context = json!({
            "subject": { "type": "string", "description": "De quoi parle la question, en 2 à 5 mots : « Icônes des agents »." },
            "request": { "type": "string", "description": "Une phrase qui résume sa demande, en le vouvoyant : « Vous avez demandé des icônes sans fond. »" },
            "view": { "enum": ["card", "full"], "description": "Où « Ouvrir » montre `show` : `card`, la carte grandit ; `full`, la grande vue. Omis : Alfred choisit selon le contenu." }
    });
    if let (Some(properties), Value::Object(context)) = (tool["inputSchema"]["properties"].as_object_mut(), context) {
        properties.extend(context);
    }
    tool
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un script montre ce qu’il a relevé : une valeur absente ne fait pas perdre le mail (AP-124).
    /// AP-145 : un texte court tient dans la carte ; un long, une page ou plus de deux contenus ouvrent la grande vue.
    #[test]
    fn a_short_content_opens_in_the_card_and_the_rest_in_full() {
        let of = |bodies: &[&str]| {
            let items: Vec<Item> = bodies.iter().flat_map(|body| super::super::contents::of_text("c1", "Alfred", "Note", body).items).collect();
            room(&items)
        };
        assert_eq!(of(&["Bonjour."]), Room::Card);
        assert_eq!(of(&["Un.", "Deux."]), Room::Card);
        assert_eq!(of(&["Un.", "Deux.", "Trois."]), Room::Full);
        assert_eq!(of(&[&"mot ".repeat(200)]), Room::Full);
        assert_eq!(of(&["<html><body>Page</body></html>"]), Room::Full);
    }

    #[test]
    fn a_field_without_a_value_is_left_out() {
        let fields = json!([{ "label": "De", "value": "Paul" }, { "label": "À" }, { "label": "Cc", "value": null }, { "label": "Date", "value": " " }]);
        let question = ask(json!({ "question": "Mail de Paul", "items": [{ "title": "Devis", "show": { "label": "Devis", "fields": fields, "body": "Bonjour" } }] })).unwrap();
        let shown = question.items[0].show.as_ref().unwrap();
        assert_eq!(shown.fields.iter().map(|field| field.label.as_str()).collect::<Vec<_>>(), ["De"]);
    }

    /// Un champ inconnu ne bloque rien : il est ignoré, et l’agent l’apprend (AP-124).
    #[test]
    fn unknown_fields_of_a_show_are_named() {
        let args = serde_json::json!({ "question": "Bilan", "items": [
            { "title": "Un", "show": { "label": "Un", "body": "Texte", "format": "md", "html": "<p>" } },
            { "title": "Deux", "show": { "body": "Texte", "base": "/tmp", "format": "md" } },
        ] });
        assert_eq!(unknown(&args), ["`format`", "`html`"]);
        assert!(unknown(&serde_json::json!({ "question": "Oui ?", "choices": ["Oui"] })).is_empty());
    }

    fn ask(args: Value) -> AppResult<Question> {
        parse(&args, "conv", "Alfred", 0)
    }

    /// AP-159 : la question s’écrit comme un message : éléments et boutons, choix courts ou longs.
    #[test]
    fn a_question_is_written_like_a_message() {
        let text = |args: Value, name: Option<&str>| written(&ask(args).unwrap(), name);
        let items = json!({ "question": "Je lance le premier ?", "context": "2 tickets",
            "items": [{ "title": "PRJ-412", "detail": "Export\nvide", "status": "Je peux" }, { "title": "PRJ-415", "show": { "label": "Ticket", "body": "Texte entier du ticket." } }],
            "actions": [{ "label": "Lance le 1", "primary": true }, "Plus tard"] });
        assert_eq!(text(items, Some("T3 Code")), "2 tickets\n\nT3 Code : Je lance le premier ?\n\n- A. PRJ-412 — Export vide (Je peux)\n- B. PRJ-415\n\n- C. Lance le 1\n- D. Plus tard");
        assert_eq!(text(json!({ "question": "Je relance ?", "choices": ["Oui", "Non"] }), None), "Je relance ?\n\n- Oui\n- Non");
        let long = json!({ "question": "Quand ?", "choices": [{ "label": "Cette nuit", "description": "Personne ne travaille" }, "Demain matin"] });
        assert_eq!(text(long, None), "Quand ?\n\n- A. Cette nuit — Personne ne travaille\n- B. Demain matin");
        let letter = json!({ "question": "Je l’envoie ?", "items": [{ "title": "Réponse à Paul", "show": { "label": "Réponse", "body": "Bonjour Paul.", "action": { "label": "Envoyer" } } }] });
        assert_eq!(text(letter, None), "Je l’envoie ?\n\n- Réponse à Paul\n\n- Envoyer");
    }

    #[test]
    fn a_question_within_the_limits_is_kept_word_for_word() {
        let question = ask(json!({
            "question": "Je les ai lus. Je peux traiter le premier seul. Je lance le premier ?",
            "context": "2 nouveaux tickets Jira",
            "items": [
                { "title": "PRJ-412 · Export CSV vide", "detail": "Cause trouvée dans le filtre de dates.", "status": { "label": "Je peux", "tone": "success" } },
                { "title": "PRJ-415 · Nouveau tarif client", "status": "Besoin de toi",
                  "show": { "label": "Ticket PRJ-415", "body": "Il manque le montant validé.", "marks": [{ "text": "montant validé", "source": "PRJ-415" }] } },
            ],
            "actions": [{ "label": "Lance le 1", "primary": true }, "Plus tard"],
        }))
        .unwrap();
        assert_eq!(question.items.len(), 2);
        assert_eq!(question.items[0].id, "1");
        assert_eq!(question.items[1].status.as_ref().unwrap().label, "Besoin de toi");
        assert_eq!(question.actions[1].id, "2");
        assert!(question.actions[0].primary);
        assert_eq!(question.question, "Je les ai lus. Je peux traiter le premier seul. Je lance le premier ?");
    }

    /// AP-57 : une maquette se montre par son image ; l’accord et le refus la jugent, elle seule.
    /// Un modèle modeste donne le contenu comme il lui vient : texte, chemin d’image, objet, liste, sans titre (AP-113).
    #[test]
    fn a_content_given_alone_is_read_whatever_its_form() {
        let parsed = |args: Value| ask(spread(&args)).unwrap_or_else(|error| panic!("{args} : {}", error.message));
        let show = |question: &Question, rank: usize| question.items[rank].show.clone().unwrap();
        let text = parsed(json!({ "question": "Mail de Paul", "show": "Bonjour" }));
        assert_eq!((text.items.len(), show(&text, 0).label.as_str(), show(&text, 0).body.as_str()), (1, "Mail de Paul", "Bonjour"));
        assert!(!text.awaits());
        let object = parsed(json!({ "show": { "label": "Devis", "body": "12 400 €" } }));
        assert_eq!((object.question.as_str(), show(&object, 0).body.as_str()), ("Devis", "12 400 €"));
        let list = parsed(json!({ "question": "Mails", "show": ["Un", { "label": "Deux", "body": "2" }] }));
        assert_eq!((list.items.len(), list.items[1].title.as_str(), show(&list, 0).body.as_str()), (2, "Deux", "Un"));
        let image = spread(&json!({ "question": "Plan", "show": "C:\\Mes images\\plan é.PNG" }));
        assert_eq!(image["items"][0]["show"]["image"], "C:\\Mes images\\plan é.PNG");
        // Rien à décider : un titre trop long se raccourcit, le contenu reste entier.
        let long = "mot ".repeat(200);
        let cut = parsed(json!({ "question": long, "show": { "label": long, "body": long } }));
        assert!(cut.question.ends_with('…') && show(&cut, 0).label.ends_with('…'));
        assert_eq!(show(&cut, 0).body.trim(), long.trim());
    }

    #[test]
    fn an_image_needs_no_body_and_its_answer_judges_the_mockup() {
        let mut question = ask(json!({
            "question": "Je construis la page ainsi ?",
            "items": [{ "title": "Maquette : Builds", "show": { "label": "Maquette : Builds", "image": " /tmp/capture-1.png " } }],
        }))
        .unwrap();
        let show = question.items[0].show.as_mut().unwrap();
        assert_eq!((show.image.as_deref(), show.body.as_str()), (Some("/tmp/capture-1.png"), ""));
        // Une image quelconque ne juge aucune maquette.
        assert_eq!(said(&question, &Answer::Approve("1".into())), Said::default());
        question.items[0].show.as_mut().unwrap().mockup = Some("Builds".into());
        let judged = |accepted| Some(("/tmp/capture-1.png".to_string(), accepted));
        assert_eq!(said(&question, &Answer::Approve("1".into())).mockup, judged(true));
        assert_eq!(said(&question, &Answer::Decline("1".into())).mockup, judged(false));
        let change = said(&question, &Answer::Change { item: "1".into(), text: "le journal en bas".into() });
        assert_eq!((change.words.as_deref(), change.mockup), (Some("le journal en bas"), judged(false)));
        let text = answer_text(&question, &Answer::Approve("1".into()));
        assert!(text.contains("La maquette « Builds » est acceptée"), "{text}");
    }

    #[test]
    fn every_limit_is_refused_with_its_reason_never_cut() {
        let long = |n: usize| "a".repeat(n);
        let cases = [
            (json!({ "question": long(121), "actions": ["Oui"] }), "La question dépasse la limite : 121 caractères pour 120 au plus"),
            (json!({ "question": "Q ?", "items": [{ "title": long(51) }] }), "Le titre d’un élément dépasse la limite : 51 caractères pour 50 au plus"),
            (json!({ "question": "Q ?", "items": [{ "title": "T", "detail": long(71) }] }), "Le détail d’un élément dépasse la limite : 71 caractères pour 70 au plus"),
            (json!({ "question": "Q ?", "items": [{ "title": "1" }, { "title": "2" }, { "title": "3" }, { "title": "4" }, { "title": "5" }] }), "Trop d’éléments : 5 pour 4 au plus"),
            (json!({ "question": "Q ?", "choices": ["a", "b", "c", "d", "e"] }), "Trop de choix : 5 pour 4 au plus"),
            (json!({ "question": "Q ?", "choices": [long(21)] }), "Un choix dépasse la limite : 21 caractères pour 20 au plus"),
            (json!({ "question": "Q ?", "actions": ["a", "b", "c", "d"] }), "Trop de boutons : 4 pour 3 au plus"),
            (json!({ "question": "Q ?", "actions": [long(21)] }), "Un bouton dépasse la limite : 21 caractères pour 20 au plus"),
            (json!({ "question": "Q ?", "items": [{ "title": "T", "status": long(21) }] }), "L’étiquette d’état dépasse la limite"),
        ];
        for (args, reason) in cases {
            let error = ask(args.clone()).unwrap_err().message;
            assert!(error.contains(reason), "{args} → {error}");
        }
        // Le texte refusé est rendu en entier, pour que l’agent voie ce qu’il doit reformuler.
        assert!(ask(json!({ "question": long(130), "actions": ["Oui"] })).unwrap_err().message.contains(&long(130)));
    }

    #[test]
    fn the_shape_of_a_question_is_checked() {
        let refused = [
            (json!({ "question": "  " }), "La question est vide"),
            (json!({ "question": "Q ?" }), "sans réponse possible"),
            (json!({ "question": "Q ?", "actions": [{ "label": "a", "primary": true }, { "label": "b", "primary": true }] }), "Un seul bouton principal"),
            (json!({ "question": "Q ?", "items": [{ "id": "x", "title": "a" }, { "id": "x", "title": "b" }] }), "même identifiant"),
            (json!({ "question": "Q ?", "items": [{ "title": "a", "show": { "label": "L", "body": "corps" } }], "actions": ["a", "b", "c"] }), "« Montre-moi » en prend un"),
            (json!({ "question": "Q ?", "items": [{ "title": "a", "show": { "label": "L", "body": "corps", "marks": [{ "text": "absent" }] } }] }), "n’est pas dans le corps"),
            (json!({ "question": "Q ?", "items": [{ "title": "a", "status": { "label": "x", "tone": "rose" } }] }), "Ton inconnu"),
            (json!({ "question": "Q ?", "items": [{ "id": "__show", "title": "a" }] }), "Identifiant refusé"),
        ];
        for (args, reason) in refused {
            let error = ask(args.clone()).unwrap_err().message;
            assert!(error.contains(reason), "{args} → {error}");
        }
    }

    /// Des éléments et des choix : un élément et des boutons, dans l’ordre, chacun avec son `run`.
    #[test]
    fn choices_next_to_items_become_buttons() {
        let run = |name: &str| json!({ "command": [name] });
        let args = spread(&json!({
            "question": "Je réponds ?",
            "items": [{ "title": "Mail de Paul" }],
            "choices": [{ "label": "Envoyer", "description": "tel quel", "run": run("un") }, { "label": "Classer", "run": run("deux") }],
        }));
        assert!(args.get("choices").is_none(), "{args}");
        assert_eq!(args["actions"][0]["run"], run("un"));
        assert_eq!(args["actions"][1]["run"], run("deux"));
        let question = ask(args).unwrap();
        assert_eq!(question.items.len(), 1);
        assert!(question.choices.is_empty());
        assert_eq!(question.actions.iter().map(|action| (action.id.as_str(), action.label.as_str())).collect::<Vec<_>>(), [("1", "Envoyer"), ("2", "Classer")]);
        let text = answer_text(&question, &Answer::Action { id: "2".into(), item: None });
        assert!(text.contains("« Classer »"), "{text}");

        // Les `actions` passent devant ; un identifiant déjà pris reçoit un suffixe.
        let args = spread(&json!({
            "question": "Q ?",
            "show": "corps",
            "actions": ["Voir"],
            "choices": [{ "id": "1", "label": "Oui" }],
        }));
        let question = ask(args).unwrap();
        assert_eq!(question.actions.iter().map(|action| (action.id.as_str(), action.label.as_str())).collect::<Vec<_>>(), [("1", "Voir"), ("1-2", "Oui")]);
        // Sans élément, les choix restent des choix.
        assert_eq!(spread(&json!({ "question": "Q ?", "choices": ["Oui"] }))["choices"], json!(["Oui"]));
    }

    #[test]
    fn the_answer_reaches_the_agent_with_the_question() {
        let question = ask(json!({
            "question": "Je lance le premier ?",
            "items": [{ "title": "PRJ-412", "show": { "label": "Mail", "body": "Bonjour", "action": { "label": "Envoyer" } } }, { "title": "PRJ-415" }],
            "actions": [{ "id": "go", "label": "Lance le 1" }],
        }))
        .unwrap();
        let text = answer_text(&question, &Answer::Item("2".into()));
        assert!(text.contains("« Je lance le premier ? »") && text.contains("élément 2 — PRJ-415"), "{text}");
        let text = answer_text(&question, &Answer::Action { id: "go".into(), item: Some("1".into()) });
        assert!(text.contains("« Lance le 1 »") && text.contains("élément 1 — PRJ-412"), "{text}");
        let text = answer_text(&question, &Answer::Approve("1".into()));
        assert!(text.contains("Accord : « Envoyer » pour l’élément 1"), "{text}");
        let text = answer_text(&question, &Answer::Words("plutôt mardi".into()));
        assert!(text.contains("« plutôt mardi »"), "{text}");
    }

    #[test]
    fn short_spoken_answers_are_read_without_the_agent() {
        let question = ask(json!({
            "question": "Lequel ?",
            "items": [{ "title": "Un" }, { "title": "Deux", "show": { "label": "L", "body": "corps" } }],
            "actions": [{ "id": "later", "label": "Plus tard" }],
        }))
        .unwrap();
        assert_eq!(interpret("Le premier.", &question), Spoken::Pick(1));
        assert_eq!(interpret("le 2", &question), Spoken::Pick(2));
        assert_eq!(interpret("Montre-moi le 2", &question), Spoken::Show(2));
        assert_eq!(interpret("show me number two", &question), Spoken::Show(2));
        // Le premier élément n’a rien à montrer : l’agent s’en occupe.
        assert_eq!(interpret("montre-moi le premier", &question), Spoken::Free);
        assert_eq!(interpret("Plus tard", &question), Spoken::Action("later".into()));
        // Au-delà de la liste, ou une phrase : l’agent interprète.
        assert_eq!(interpret("le cinquième", &question), Spoken::Free);
        assert_eq!(interpret("traite le premier et réponds à Paul", &question), Spoken::Free);
        let choices = ask(json!({ "question": "Quand ?", "choices": ["Mardi", "Mercredi"] })).unwrap();
        assert_eq!(interpret("mercredi", &choices), Spoken::Pick(2));
        assert_eq!(interpret("le deuxième", &choices), Spoken::Pick(2));
        // Les mêmes rangs que devant ce qui est affiché (`gestures`).
        assert_eq!((interpret("zwei", &choices), interpret("dos", &choices)), (Spoken::Pick(2), Spoken::Pick(2)));

        assert_eq!(interpret_preview("Envoie", Some("Envoyer")), SpokenPreview::Approve);
        assert_eq!(interpret_preview("envoyer", Some("Envoyer")), SpokenPreview::Approve);
        assert_eq!(interpret_preview("Publier", Some("Publier")), SpokenPreview::Approve);
        assert_eq!(interpret_preview("Annule", Some("Envoyer")), SpokenPreview::Decline);
        assert_eq!(interpret_preview("Modifie : mets mardi 24", Some("Envoyer")), SpokenPreview::Change("mets mardi 24".into()));
        assert_eq!(interpret_preview("envoie-le plutôt à Marie demain", Some("Envoyer")), SpokenPreview::Free);
    }

    #[test]
    fn a_listed_answer_is_taken_by_its_letter() {
        let question = ask(json!({
            "question": "Comment avancer ?",
            "choices": ["Publier", "Garder l’ancienne"],
        }))
        .unwrap();
        // La lettre seule, ou annoncée, dans les cinq langues ; le rang aussi.
        for said in ["B", "b.", "option B", "la B", "la réponse B", "lettre b", "letter B", "choice B", "opción B", "opzione B", "Option B", "la deuxième", "2", "die zweite", "la segunda", "la seconda"] {
            assert_eq!(interpret(said, &question), Spoken::Pick(2), "{said}");
        }
        // « c » est aussi un mot vide, et au-delà de la liste ; une lettre dans une phrase n’est pas un choix.
        for said in ["C", "il a raison", "y a b", "a ou b"] {
            assert_eq!(interpret(said, &question), Spoken::Free, "{said}");
        }
        // Après les lignes viennent les boutons, avec la suite des lettres.
        let mixed = ask(json!({
            "question": "Lequel ?",
            "items": [{ "title": "Un" }, { "title": "Deux" }],
            "actions": [{ "id": "later", "label": "Plus tard" }],
        }))
        .unwrap();
        assert_eq!(interpret("A", &mixed), Spoken::Pick(1));
        assert_eq!(interpret("C", &mixed), Spoken::Action("later".into()));
        assert_eq!(interpret("la troisième", &mixed), Spoken::Action("later".into()));
        // Que des boutons : la première lettre est le premier.
        let buttons = ask(json!({ "question": "Publier ?", "actions": [{ "id": "go", "label": "Publier" }, { "id": "no", "label": "Attendre" }] })).unwrap();
        assert_eq!(interpret("option A", &buttons), Spoken::Action("go".into()));
        assert_eq!(interpret("le deuxième", &buttons), Spoken::Action("no".into()));
        assert_eq!(interpret("C", &buttons), Spoken::Free);
    }

    /// Cinq mails montrés, comme dans le jeu d’essai de la décision rapide (annexe A) : expéditeur dans la petite ligne.
    fn five_mails() -> Question {
        let mail = |who: &str, subject: &str| json!({ "title": who, "show": { "label": subject, "caption": format!("{who}, ce matin"), "body": "…" } });
        ask(json!({ "question": "Tes mails de la boîte pro.", "items": [
            mail("Boris", "Planning de janvier"), mail("Claire", "Devis 2026-118"), mail("Jenkins", "Build cassé sur main"),
            mail("Marc", "Jeudi ?"), mail("Sophie", "Facture de mars"),
        ] }))
        .unwrap()
    }

    /// AP-92 : les phrases d’affichage du jeu d’essai se lisent par des règles, sans tour d’agent.
    #[test]
    fn display_phrases_of_the_test_set_are_read_by_rules() {
        let mails = five_mails();
        let item = |id: &str| Some(SpokenPreview::Browse(Browse::Item(id.into())));
        for (said, expected) in [
            ("Affiche le suivant", Some(SpokenPreview::Browse(Browse::Next))),
            ("Mail suivant", Some(SpokenPreview::Browse(Browse::Next))),
            ("Passe au suivant", Some(SpokenPreview::Browse(Browse::Next))),
            ("Reviens au précédent", Some(SpokenPreview::Browse(Browse::Previous))),
            ("Montre-moi le mail d’avant", Some(SpokenPreview::Browse(Browse::Previous))),
            ("Affiche le dernier mail de Boris", item("1")),
            ("Ouvre celui de Jenkins", item("3")),
            ("Montre le mail de Sophie", item("5")),
            ("Va au premier", Some(SpokenPreview::Browse(Browse::First))),
            ("Ferme ça", Some(SpokenPreview::Close)),
            ("Cache les mails", Some(SpokenPreview::Close)),
            ("Agrandis le mail", None),
            // Ce qui n’est pas à l’écran, ou une vraie demande, va à l’agent.
            ("Affiche le dernier mail de Paul", None),
            ("Réponds à Marc que je suis d’accord pour jeudi", None),
            ("Passe au suivant et réponds-lui", None),
        ] {
            assert_eq!(interpret_browse(said, &mails, 1), expected, "{said}");
        }
    }

    /// AP-92 : une suite de photos ou de diapositives se parcourt par son numéro, ses bornes ou un mot de son titre.
    #[test]
    fn a_long_series_is_browsed_by_number_bounds_and_title() {
        let titles = ["Le chalet au matin", "Boris au sommet", "Le lac de Roy", "Pique-nique", "Le budget 2027"];
        let mut items: Vec<Value> = titles.iter().map(|title| json!({ "title": title, "show": { "label": title, "image": "/tmp/x.png" } })).collect();
        items.extend((6..=12).map(|n| json!({ "title": format!("Photo {n}"), "show": { "label": format!("Photo {n}"), "image": "/tmp/x.png" } })));
        let series = ask(json!({ "question": "Les photos du week-end.", "items": items })).unwrap();
        let item = |id: &str| Some(SpokenPreview::Browse(Browse::Item(id.into())));
        for (said, expected) in [
            ("la 4", item("4")),
            ("la slide 4", item("4")),
            ("montre-moi la photo 12", item("12")),
            ("la quatrième", item("4")),
            ("diapo numéro 11", item("11")),
            ("la photo de Boris", item("2")),
            ("la slide du budget", item("5")),
            ("la dernière", Some(SpokenPreview::Browse(Browse::Last))),
            ("reviens au début", Some(SpokenPreview::Browse(Browse::First))),
            ("die letzte", Some(SpokenPreview::Browse(Browse::Last))),
            ("siguiente", Some(SpokenPreview::Browse(Browse::Next))),
            ("avanti", Some(SpokenPreview::Browse(Browse::Next))),
            ("vorherige", Some(SpokenPreview::Browse(Browse::Previous))),
            ("la 13", None),
            ("la photo de Paul", None),
        ] {
            assert_eq!(interpret_browse(said, &series, 1), expected, "{said}");
        }
    }

    /// AP-92 : pas de boucle ; au bout, on y reste.
    #[test]
    fn browsing_stops_at_both_ends() {
        let mails = five_mails();
        assert_eq!(mails.browse("5", &Browse::Next), Some("5"));
        assert_eq!(mails.browse("1", &Browse::Previous), Some("1"));
        assert_eq!(mails.browse("3", &Browse::First), Some("1"));
        assert_eq!(mails.browse("3", &Browse::Last), Some("5"));
        assert_eq!(mails.browse("3", &Browse::Next), Some("4"));
    }

    /// AP-92 : une suite à lire va jusqu’à 50 contenus ; une carte à boutons garde 4 éléments.
    #[test]
    fn a_series_holds_fifty_contents_and_a_card_four_items() {
        let shows = |n: usize| (0..n).map(|i| json!({ "title": format!("P{i}"), "show": { "label": format!("P{i}"), "body": "…" } })).collect::<Vec<_>>();
        assert_eq!(ask(json!({ "question": "Les photos.", "items": shows(MAX_SHOWS) })).unwrap().items.len(), MAX_SHOWS);
        assert!(ask(json!({ "question": "Les photos.", "items": shows(MAX_SHOWS + 1) })).unwrap_err().to_string().contains("50"));
        let plain = (0..5).map(|i| json!({ "title": format!("T{i}") })).collect::<Vec<_>>();
        assert!(ask(json!({ "question": "Lequel ?", "items": plain })).is_err());
        assert!(ask(json!({ "question": "Lequel ?", "items": shows(5), "actions": ["Lance le 1"] })).is_err(), "des boutons : une carte");
    }

}
