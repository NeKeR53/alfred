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

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::viewer::{self, Kind, ShownFile};
use super::{consent, gestures, prepared, voices};
use crate::error::{AppError, AppResult};
use crate::i18n;

pub const MAX_QUESTION: usize = 120;
pub const MAX_CONTEXT: usize = 40;
pub const MAX_TITLE: usize = 50;
pub const MAX_DETAIL: usize = 70;
pub const MAX_ITEMS: usize = 4;
/// Une suite à lire, sans bouton (photos, diapositives, AP-92) : elle se montre en présentation.
pub const MAX_SHOWS: usize = 50;
pub const MAX_CHOICES: usize = 4;
pub const MAX_ACTIONS: usize = 3;
pub const MAX_LABEL: usize = 20;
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
    pub fn told_by(&mut self, voice: &crate::voice::library::Wanted) {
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

fn length(text: &str) -> usize {
    text.chars().count()
}

/// Refus d’un texte trop long : la raison, la longueur et la limite, et ce que l’agent doit faire.
fn too_long(what: &str, text: &str, max: usize) -> AppError {
    AppError::new(format!(
        "{what} dépasse la limite : {} caractères pour {max} au plus (« {text} »). Reformule plus court, sans couper ; le détail va dans `show` (« Montre-moi »).",
        length(text)
    ))
}

fn required(text: &str, what: &str) -> AppResult<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::new(format!("{what} est vide.")));
    }
    Ok(text.to_string())
}

fn bounded(text: &str, what: &str, max: usize) -> AppResult<String> {
    let text = required(text, what)?;
    if length(&text) > max {
        return Err(too_long(what, &text, max));
    }
    Ok(text)
}

/// Un titre de contenu à lire seulement : raccourci, avec « … ». Le contenu, lui, reste entier. Un script n’a personne pour
/// reformuler : un refus ne montrerait rien.
fn fitted(text: &str, what: &str, max: usize) -> AppResult<String> {
    let text = required(text, what)?;
    if length(&text) <= max {
        return Ok(text);
    }
    let cut: String = text.chars().take(max - 1).collect();
    Ok(format!("{}…", cut.trim_end()))
}

/// Ce texte est-il le chemin d’une image ?
pub fn is_image(text: &str) -> bool {
    viewer::shown_as(text) == Some(Kind::Image)
}

/// `show` donné seul, ou `items` sans titres : un élément nommé par contenu. Un texte seul est son corps, un chemin d’image
/// son image. Sans `question`, le titre du premier contenu la remplace.
/// Un contenu donné par un simple texte, ou par le chemin d’une image.
fn given(raw: &str) -> Value {
    if is_image(raw) { json!({ "image": raw }) } else { json!({ "body": raw }) }
}

pub fn spread(args: &Value) -> Value {
    let mut args = args.clone();
    let Some(object) = args.as_object_mut() else { return args };
    let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    let asked = text(object.get("question"));
    let shows = match object.remove("show") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(shows)) => shows,
        Some(show) => vec![show],
    };
    if !shows.is_empty() {
        let items = object.entry("items").or_insert(Value::Null);
        if items.is_null() {
            *items = json!([]);
        }
        if let Some(items) = items.as_array_mut() {
            items.extend(shows.into_iter().map(|show| json!({ "show": show })));
        }
    }
    // `say` à côté de `show` : les mots du seul contenu, ou un par contenu.
    if let Some(said) = object.remove("say").filter(|said| !said.is_null()) {
        let mut shown: Vec<&mut Value> = object.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten().filter(|item| !item["show"].is_null()).collect();
        let said = match (shown.len(), said) {
            (count, Value::Array(each)) if count > 1 => each,
            (_, said) => vec![said],
        };
        for (item, said) in shown.iter_mut().zip(said) {
            let show = &mut item["show"];
            if let Some(raw) = show.as_str() {
                *show = given(raw);
            }
            if let Some(show) = show.as_object_mut() {
                show.entry("say").or_insert(said);
            }
        }
    }
    // `voice` dans un contenu vaut pour tout le récit (AP-169).
    let inside: Vec<Value> = object
        .get_mut("items")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get_mut("show")?.as_object_mut()?.remove("voice"))
        .collect();
    if let Some(voice) = inside.into_iter().find(|voice| voice.is_string()) {
        object.entry("voice").or_insert(voice);
    }
    let mut first = None;
    for item in object.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(item) = item.as_object_mut().filter(|item| item.get("show").is_some_and(|show| !show.is_null())) else { continue };
        let title = text(item.get("title"));
        let Some(show) = item.get_mut("show") else { continue };
        if let Some(raw) = show.as_str() {
            *show = given(raw);
        } else if show.is_number() || show.is_boolean() {
            *show = json!({ "body": show.to_string() });
        }
        // Un fichier se nomme par son nom.
        let file = text(show.get("file")).map(|path| viewer::name_of(&path).to_string());
        let label = text(show.get("label")).or(file).or_else(|| title.clone()).or_else(|| asked.clone());
        let Some(label) = label else { continue };
        if let Some(show) = show.as_object_mut() {
            show.insert("label".into(), json!(label));
        }
        let title = title.unwrap_or(label);
        first.get_or_insert_with(|| title.clone());
        item.insert("title".into(), json!(title));
    }
    if let Some(title) = first.filter(|_| asked.is_none()) {
        object.insert("question".into(), json!(title));
    }
    choices_as_buttons(object);
    args
}

/// Des éléments et des choix : les choix deviennent des boutons, à la suite des `actions`, chacun avec son `run`. La
/// précision d’un choix n’a pas de place sur un bouton.
fn choices_as_buttons(object: &mut serde_json::Map<String, Value>) {
    let filled = |key: &str| object.get(key).and_then(Value::as_array).is_some_and(|list| !list.is_empty());
    if !filled("items") || !filled("choices") || !matches!(object.get("actions"), None | Some(Value::Null | Value::Array(_))) {
        return;
    }
    let Some(Value::Array(choices)) = object.remove("choices") else { return };
    let mut actions = object.remove("actions").and_then(|actions| actions.as_array().cloned()).unwrap_or_default();
    let mut taken: Vec<String> = actions.iter().enumerate().filter_map(|(index, action)| id_of(action, index + 1).ok()).collect();
    for (index, choice) in choices.into_iter().enumerate() {
        let mut button = match choice {
            Value::String(label) => json!({ "label": label }),
            choice => json!({ "id": choice.get("id"), "label": choice.get("label"), "run": choice.get("run") }),
        };
        // Un identifiant refusé reste tel quel : `parse` dit pourquoi.
        if let Ok(wanted) = id_of(&button, index + 1) {
            let mut id = wanted.clone();
            let mut rank = 1;
            while taken.contains(&id) {
                rank += 1;
                let suffix = format!("-{rank}");
                id = wanted.chars().take(MAX_ID - suffix.len()).chain(suffix.chars()).collect();
            }
            taken.push(id.clone());
            button["id"] = json!(id);
        }
        actions.push(button);
    }
    object.insert("actions".into(), Value::Array(actions));
}

fn optional(text: Option<&str>, what: &str, max: usize) -> AppResult<Option<String>> {
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => bounded(text, what, max).map(Some),
        None => Ok(None),
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Identifiant donné par l’agent, ou son rang.
fn id_of(value: &Value, rank: usize) -> AppResult<String> {
    let id = match value.get("id") {
        Some(Value::String(id)) => id.trim().to_string(),
        Some(Value::Number(id)) => id.to_string(),
        _ => String::new(),
    };
    if id.is_empty() {
        return Ok(rank.to_string());
    }
    if id == SHOW_ACTION || length(&id) > MAX_ID {
        return Err(AppError::new(format!("Identifiant refusé : « {id} ».")));
    }
    Ok(id)
}

fn unique<'a>(ids: impl Iterator<Item = &'a str>, what: &str) -> AppResult<()> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(AppError::new(format!("Deux {what} ont le même identifiant « {id} ».")));
        }
    }
    Ok(())
}

fn array<'a>(args: &'a Value, key: &str) -> AppResult<Vec<&'a Value>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => Ok(values.iter().collect()),
        Some(_) => Err(AppError::new(format!("`{key}` est une liste."))),
    }
}

/// Les champs de `show` qu’Alfred ne connaît pas : il les ignore, et le dit à l’agent.
pub fn unknown(args: &Value) -> Vec<String> {
    const KNOWN: [&str; 14] = ["voice", "say", "label", "caption", "fields", "body", "base", "image", "file", "marks", "sources", "action", "title", "id"];
    let shows = args.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(|item| item.get("show")?.as_object());
    let mut found: Vec<String> = shows.flat_map(|show| show.keys()).filter(|key| !KNOWN.contains(&key.as_str())).map(|key| format!("`{key}`")).collect();
    found.sort();
    found.dedup();
    found
}

/// Les mots d’un récit : un texte, ou une liste. Une page sans mots garde sa place ; la mise en forme ne se dit pas.
fn said_of(value: Option<&Value>) -> Vec<String> {
    let clean = |value: &Value| {
        let text = crate::voice::reply::speakable(value.as_str().unwrap_or_default());
        text.chars().take(MAX_SAY).collect::<String>()
    };
    let mut said: Vec<String> = match value {
        Some(Value::Array(pages)) => pages.iter().map(clean).collect(),
        Some(text) => vec![clean(text)],
        None => Vec::new(),
    };
    while said.last().is_some_and(String::is_empty) {
        said.pop();
    }
    said
}

fn show_of(value: &Value, only_read: bool) -> AppResult<Show> {
    let bounded = if only_read { fitted } else { bounded };
    if !value.is_object() {
        return Err(AppError::new("`show` est un objet : { label, body, image?, file?, fields?, marks?, sources?, action? }."));
    }
    let label = bounded(str_field(value, "label").unwrap_or_default(), i18n::fr("Le nom du contenu (`show.label`)"), MAX_SHOW_LABEL)?;
    let caption = str_field(value, "caption").filter(|caption| !caption.trim().is_empty());
    let caption = caption.map(|caption| bounded(caption, i18n::fr("La petite ligne du contenu (`show.caption`)"), MAX_CAPTION)).transpose()?;
    let image = str_field(value, "image").map(|path| path.trim().to_string()).filter(|path| !path.is_empty());
    let file = str_field(value, "file").map(str::trim).filter(|path| !path.is_empty());
    // Une image a son propre champ : une maquette s’y juge.
    let time = |key: &str| {
        let written = match value.get(key) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Number(number)) => number.to_string(),
            Some(value) => value.as_str().unwrap_or_default().to_string(),
        };
        let said = || AppError::new(format!("`show.{key}` n’est pas un instant : des secondes, ou « 2:30 »."));
        super::media_words::instant(&written).map(Some).ok_or_else(said)
    };
    let (mut start, mut end) = (time("start")?, time("end")?);
    // `film.mp4#t=120` : le fichier, et son départ.
    let (file, linked) = match file.and_then(|path| path.split_once("#t=")) {
        Some((path, time)) if matches!(viewer::shown_as(path), Some(viewer::Kind::Video | viewer::Kind::Audio)) => {
            let mut times = time.split(',');
            let mut next = || times.next().and_then(super::media_words::instant);
            let (from, until) = (next(), next());
            (Some(path), (from, until))
        }
        _ => (file, (None, None)),
    };
    (start, end) = (start.or(linked.0), end.or(linked.1));
    let (image, file) = match file {
        Some(path) if image.is_none() && is_image(path) => (Some(path.to_string()), None),
        file => (image, file.map(|path| ShownFile { path: path.to_string(), kind: viewer::shown_as(path), size: None })),
    };
    let body = str_field(value, "body").unwrap_or_default();
    let body = match (&image, &file) {
        (Some(_), _) | (_, Some(_)) => body.trim().to_string(),
        (None, None) => required(body, i18n::fr("Le corps du contenu (`show.body`)"))?,
    };
    if length(&body) > MAX_BODY {
        return Err(too_long(i18n::fr("Le corps du contenu (`show.body`)"), &body.chars().take(60).collect::<String>(), MAX_BODY));
    }
    // Un champ sans valeur (un mail relevé sans « À ») ne montre rien : il part, le contenu reste.
    let fields = array(value, "fields")?;
    let empty = |field: &&Value| field.get("value").is_none_or(|said| said.is_null() || said.as_str().is_some_and(|text| text.trim().is_empty()));
    let fields: Vec<_> = fields.into_iter().filter(|field| !empty(field)).collect();
    if fields.len() > MAX_FIELDS {
        return Err(AppError::new(format!("Trop de champs dans `show.fields` : {} pour {MAX_FIELDS} au plus.", fields.len())));
    }
    let fields = fields
        .into_iter()
        .map(|field| {
            Ok(Field {
                label: bounded(str_field(field, "label").unwrap_or_default(), i18n::fr("Le libellé d’un champ"), MAX_LABEL)?,
                value: bounded(str_field(field, "value").unwrap_or_default(), i18n::fr("La valeur d’un champ"), MAX_FIELD_VALUE)?,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let marks = array(value, "marks")?;
    if marks.len() > MAX_MARKS {
        return Err(AppError::new(format!("Trop de passages surlignés : {} pour {MAX_MARKS} au plus.", marks.len())));
    }
    let marks = marks
        .into_iter()
        .map(|mark| {
            let text = required(str_field(mark, "text").unwrap_or_default(), i18n::fr("Un passage surligné (`show.marks`)"))?;
            if !body.contains(&text) {
                return Err(AppError::new(format!(
                    "Le passage surligné « {text} » n’est pas dans le corps : recopie-le tel qu’il y est écrit."
                )));
            }
            Ok(MarkSpan { text, source: optional(str_field(mark, "source"), i18n::fr("La source d’un passage"), MAX_SOURCE)? })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let sources = array(value, "sources")?;
    if sources.len() > MAX_SOURCES {
        return Err(AppError::new(format!("Trop de sources : {} pour {MAX_SOURCES} au plus.", sources.len())));
    }
    let sources = sources
        .into_iter()
        .map(|source| bounded(source.as_str().unwrap_or_default(), i18n::fr("Une source"), MAX_SOURCE))
        .collect::<AppResult<Vec<_>>>()?;
    let action = match value.get("action") {
        None | Some(Value::Null) => None,
        Some(action) => Some(ShowAction {
            label: bounded(str_field(action, "label").unwrap_or_default(), i18n::fr("Le bouton de l’action (`show.action.label`)"), MAX_LABEL)?,
            irreversible: action.get("irreversible").and_then(Value::as_bool).unwrap_or(false),
            done: optional(str_field(action, "done"), i18n::fr("Le message après l’action (`show.action.done`)"), MAX_DONE)?,
        }),
    };
    let base = str_field(value, "base").filter(|base| !base.is_empty()).map(str::to_string);
    Ok(Show { label, caption, fields, body, say: said_of(value.get("say")), voice: None, base, image, file, start, end, mockup: None, marks, sources, action })
}

/// L’objet de la demande (`object`), tel que l’agent le décrit.
fn sheet_of(value: &Value) -> AppResult<Sheet> {
    let text = |key: &str, max: usize| bounded(str_field(value, key).unwrap_or_default(), &i18n::fr(format!("`object.{key}`")), max);
    let texts = |key: &str, count: usize, max: usize| -> AppResult<Vec<String>> {
        let list = array(value, key)?;
        if list.is_empty() || list.len() > count {
            return Err(AppError::new(format!("`object.{key}` a de 1 à {count} éléments.")));
        }
        list.into_iter().map(|text| bounded(text.as_str().unwrap_or_default(), &i18n::fr(format!("`object.{key}`")), max)).collect()
    };
    Ok(match str_field(value, "kind").unwrap_or_default() {
        "send" => Sheet::Send { caption: text("caption", MAX_VALUE)?, body: text("body", MAX_QUESTION)? },
        "change" => Sheet::Change {
            caption: text("caption", MAX_VALUE)?,
            before: optional(str_field(value, "before"), &i18n::fr("`object.before`"), MAX_LABEL)?,
            after: text("after", MAX_LABEL)?,
        },
        "place" => {
            let days = texts("days", MAX_DAYS, MAX_SLOT)?;
            let rank = |value: &Value| value.as_u64().map(|rank| rank as usize).filter(|rank| *rank < days.len());
            let at = value.get("at").and_then(rank);
            let at = at.ok_or_else(|| AppError::new("`object.at` est le rang de la case choisie dans `days`, à partir de 0."))?;
            let busy = array(value, "busy")?.into_iter().filter_map(rank).collect();
            Sheet::Place { caption: text("caption", MAX_VALUE)?, at, slot: text("slot", MAX_SLOT)?, busy, days }
        }
        "file" => Sheet::File { title: text("title", MAX_TITLE)? },
        "launch" => Sheet::Launch { caption: text("caption", MAX_VALUE)?, steps: texts("steps", MAX_STEPS, MAX_VALUE)? },
        "confirm" => Sheet::Confirm { caption: text("caption", MAX_VALUE)?, title: text("title", MAX_TITLE)? },
        other => {
            return Err(AppError::new(format!("Genre d’objet inconnu : « {other} » (send, change, place, file, launch ou confirm).")));
        }
    })
}

/// Sans `object`, l’objet se lit dans le contenu proposé : une lettre pour un envoi, une case à cocher pour le reste.
fn sheet_from(question: &Question) -> Option<Sheet> {
    let (item, action) = question.proposal()?;
    let show = item.show.as_ref()?;
    let sends = ["envo", "send", "répond", "repond", "reply", "transf", "forward"];
    let label = action.label.to_lowercase();
    if !sends.iter().any(|verb| label.starts_with(verb)) {
        return Some(Sheet::Confirm { caption: item.detail.clone().unwrap_or_else(|| question.agent.clone()), title: item.title.clone() });
    }
    let to = show.fields.first().map(|field| format!("{} {}", field.label, field.value));
    Some(Sheet::Send { caption: to.unwrap_or_else(|| item.title.clone()), body: show.body.chars().take(MAX_QUESTION).collect() })
}

/// Lit et vérifie les arguments de `ask_user`. Rien n’est coupé : tout dépassement est refusé avec sa raison.
pub fn parse(args: &Value, conversation: &str, agent: &str, now: i64) -> AppResult<Question> {
    let context = optional(str_field(args, "context"), i18n::fr("Le contexte (`context`)"), MAX_CONTEXT)?;
    let items = array(args, "items")?;
    let choices = array(args, "choices")?;
    let actions = array(args, "actions")?;
    // Une suite de contenus à lire, sans bouton, va jusqu’à 50 ; une carte à boutons garde 4 éléments.
    let series = actions.is_empty() && !items.is_empty() && items.iter().all(|item| item.get("show").is_some_and(|show| !show.is_null()));
    let max_items = if series { MAX_SHOWS } else { MAX_ITEMS };
    // Rien à décider : les titres trop longs se raccourcissent, au lieu de ne rien montrer.
    let only_read = series && choices.is_empty() && items.iter().all(|item| item["show"].get("action").is_none_or(Value::is_null));
    let titled = if only_read { fitted } else { bounded };
    let question = titled(str_field(args, "question").unwrap_or_default(), i18n::fr("La question"), MAX_QUESTION)?;
    if items.len() > max_items {
        return Err(AppError::new(format!(
            "Trop d’éléments : {} pour {max_items} au plus. Garde les plus importants ; la suite dans une autre question.",
            items.len()
        )));
    }
    if choices.len() > MAX_CHOICES {
        return Err(AppError::new(format!("Trop de choix : {} pour {MAX_CHOICES} au plus.", choices.len())));
    }
    let items = items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            if !item.is_object() {
                return Err(AppError::new("Un élément est un objet : { title, detail?, status?, show? }."));
            }
            let status = match item.get("status") {
                None | Some(Value::Null) => None,
                Some(Value::String(label)) => Some(Status { label: bounded(label, i18n::fr("L’étiquette d’état"), MAX_LABEL)?, tone: None }),
                Some(status) => Some(Status {
                    label: bounded(str_field(status, "label").unwrap_or_default(), i18n::fr("L’étiquette d’état"), MAX_LABEL)?,
                    tone: match str_field(status, "tone") {
                        None => None,
                        Some(tone @ ("neutral" | "info" | "success" | "warning" | "danger")) => Some(tone.to_string()),
                        Some(other) => {
                            return Err(AppError::new(format!(
                                "Ton inconnu : « {other} » (neutral, info, success, warning ou danger)."
                            )))
                        }
                    },
                }),
            };
            Ok(Item {
                id: id_of(item, index + 1)?,
                title: titled(str_field(item, "title").unwrap_or_default(), i18n::fr("Le titre d’un élément"), MAX_TITLE)?,
                detail: str_field(item, "detail")
                    .filter(|detail| !detail.trim().is_empty())
                    .map(|detail| titled(detail, i18n::fr("Le détail d’un élément"), MAX_DETAIL))
                    .transpose()?,
                status,
                show: match item.get("show") {
                    None | Some(Value::Null) => None,
                    Some(show) => Some(show_of(show, only_read)?),
                },
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let choices = choices
        .into_iter()
        .enumerate()
        .map(|(index, choice)| {
            let (label, description) = match choice {
                Value::String(label) => (label.as_str(), None),
                _ => (str_field(choice, "label").unwrap_or_default(), str_field(choice, "description")),
            };
            Ok(Choice {
                id: id_of(choice, index + 1)?,
                label: bounded(label, i18n::fr("Un choix"), MAX_LABEL)?,
                description: optional(description, i18n::fr("La précision d’un choix"), MAX_CHOICE_DESCRIPTION)?,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let shows = items.iter().any(|item| item.show.is_some());
    let room = MAX_ACTIONS - usize::from(shows);
    if actions.len() > room {
        return Err(AppError::new(if shows {
            format!(
                "Trop de boutons : {} pour {room} au plus, car « Montre-moi » en prend un quand un élément a un contenu.",
                actions.len()
            )
        } else {
            format!("Trop de boutons : {} pour {MAX_ACTIONS} au plus.", actions.len())
        }));
    }
    let actions = actions
        .into_iter()
        .enumerate()
        .map(|(index, action)| {
            let (label, primary) = match action {
                Value::String(label) => (label.as_str(), false),
                _ => (str_field(action, "label").unwrap_or_default(), action.get("primary").and_then(Value::as_bool).unwrap_or(false)),
            };
            Ok(Action { id: id_of(action, index + 1)?, label: bounded(label, i18n::fr("Un bouton"), MAX_LABEL)?, primary })
        })
        .collect::<AppResult<Vec<_>>>()?;
    if actions.iter().filter(|action| action.primary).count() > 1 {
        return Err(AppError::new("Un seul bouton principal (`primary`)."));
    }
    if items.is_empty() && choices.is_empty() && actions.is_empty() {
        return Err(AppError::new(
            "Une question sans réponse possible : donne des éléments, des choix ou des boutons (« Oui », « Plus tard »).",
        ));
    }
    unique(items.iter().map(|item| item.id.as_str()), i18n::fr("éléments"))?;
    unique(choices.iter().map(|choice| choice.id.as_str()), i18n::fr("choix"))?;
    unique(actions.iter().map(|action| action.id.as_str()), i18n::fr("boutons"))?;
    let object = args.get("object").filter(|object| !object.is_null());
    let mut question = Question {
        id: uuid::Uuid::new_v4().simple().to_string(),
        conversation: conversation.to_string(),
        agent: agent.to_string(),
        context,
        question,
        subject: str_field(args, "subject").and_then(super::subject::clean),
        request: str_field(args, "request").and_then(super::subject::clean_request),
        room: None,
        note: None,
        problem: None,
        items,
        together: args.get("together").and_then(Value::as_bool).unwrap_or(false),
        choices,
        actions,
        sheet: object.map(sheet_of).transpose()?,
        done: optional(object.and_then(|object| str_field(object, "done")), &i18n::fr("`object.done`"), MAX_DONE)?,
        approval: None,
        automation: None,
        passage: None,
        plan: None,
        own: None,
        from_reply: false,
        full: None,
        turn: None,
        asked_at: now,
    };
    if question.sheet.is_none() {
        question.sheet = sheet_from(&question);
    }
    // Son avis passe devant : il sait ce qu’il montre.
    let said = str_field(args, "view").and_then(|view| serde_json::from_value(json!(view)).ok());
    question.room = question.items.iter().any(|item| item.show.is_some()).then(|| said.unwrap_or_else(|| self::room(&question.items)));
    Ok(question)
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

/// Ce que l’utilisateur a répondu.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Item(String),
    Choice(String),
    /// Un bouton, avec l’élément choisi s’il y en a un.
    Action { id: String, item: Option<String> },
    /// L’accord pour l’action du contenu montré (« Envoyer »).
    Approve(String),
    /// Le refus de l’action du contenu montré.
    Decline(String),
    /// Une modification demandée pour un élément.
    Change { item: String, text: String },
    /// Des mots, dits ou tapés, que l’agent interprète.
    Words(String),
}

/// Le message que reçoit l’agent : la question rappelée, puis la réponse.
pub fn answer_text(question: &Question, answer: &Answer) -> String {
    answer_told(question, answer, None)
}

/// `then` : ce qu’Alfred a déjà fait de cette réponse (AP-111), à la place de « Fais-le maintenant ».
pub fn answer_told(question: &Question, answer: &Answer, then: Option<&str>) -> String {
    let item = |id: &str| match question.item(id) {
        Some((rank, item)) => format!("élément {rank} — {}", item.title),
        None => format!("élément {id}"),
    };
    let label = |id: &str| question.actions.iter().find(|action| action.id == id).map(|action| action.label.clone());
    let reply = match answer {
        Answer::Item(id) => format!("l’utilisateur choisit l’{}.", item(id)),
        Answer::Choice(id) => match question.choices.iter().find(|choice| choice.id == *id) {
            Some(choice) => format!("l’utilisateur choisit « {} ».", choice.label),
            None => format!("l’utilisateur choisit le choix {id}."),
        },
        Answer::Action { id, item: selected } => {
            let button = label(id).unwrap_or_else(|| id.clone());
            match selected {
                Some(selected) => format!("l’utilisateur appuie sur « {button} » (avec l’{} choisi).", item(selected)),
                None => format!("l’utilisateur appuie sur « {button} »."),
            }
        }
        Answer::Approve(id) => {
            let action = question.item(id).and_then(|(_, item)| item.show.as_ref()).and_then(|show| show.action.as_ref());
            let verb = action.map(|action| action.label.clone()).unwrap_or_else(|| "Envoyer".into());
            match mockup_of(question, id) {
                _ if then.is_some() => format!("Accord : « {verb} » pour l’{}.", item(id)),
                Some((_, title)) => format!("Accord : « {verb} » pour l’{}. La maquette « {title} » est acceptée : la page peut être créée, telle que montrée. Fais-la créer maintenant, puis dis-le en une phrase.", item(id)),
                None => format!("Accord : « {verb} » pour l’{}. Fais-le maintenant, tel que montré, puis dis-le en une phrase.", item(id)),
            }
        }
        Answer::Decline(id) => format!("l’utilisateur refuse l’action proposée pour l’{} : ne fais rien.", item(id)),
        Answer::Change { item: id, text } => format!("l’utilisateur veut modifier l’{} : « {text} ». Prépare la nouvelle version et repose la question.", item(id)),
        Answer::Words(text) => format!("l’utilisateur répond : « {text} »."),
    };
    let reply = match then {
        Some(then) => format!("{reply} {then}"),
        None => reply,
    };
    let lead = format!("Réponse à ta question dans la pastille (« {} ») : ", question.question);
    if matches!(answer, Answer::Approve(_)) {
        format!("{lead}{reply}")
    } else {
        let mut chars = reply.chars();
        let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
        format!("{lead}{first}{}", chars.as_str())
    }
}

/// L’utilisateur a fermé la question sans répondre (AP-130). Un fait, pas une panne : l’agent décide de la suite.
pub fn closed_text(question: &Question) -> String {
    format!(
        "Question fermée sans réponse. L’utilisateur a fermé ta question dans la pastille (« {} ») : il l’a vue, et elle ne reviendra pas. Rien n’est accordé ni refusé. Continue sans sa réponse si tu le peux, sinon arrête là ce travail. Il ne lira pas de réponse à ce message.",
        question.question
    )
}

/// Ce que dit Alfred quand la réponse est faite (« Envoyé à Paul »).
pub fn done_text(question: &Question, answer: &Answer) -> Option<String> {
    match answer {
        Answer::Approve(id) => question.item(id)?.1.show.as_ref()?.action.as_ref()?.done.clone(),
        _ => question.done.clone(),
    }
}

/// Le bouton ou le choix de cette réponse, tel que l’utilisateur le lit.
pub fn label_of(question: &Question, answer: &Answer) -> Option<String> {
    match answer {
        Answer::Approve(id) => Some(question.item(id)?.1.show.as_ref()?.action.as_ref()?.label.clone()),
        Answer::Action { id, .. } => question.actions.iter().find(|action| action.id == *id).map(|action| action.label.clone()),
        Answer::Choice(id) => question.choices.iter().find(|choice| choice.id == *id).map(|choice| choice.label.clone()),
        _ => None,
    }
}

/// La maquette que montre l’élément : son image et son titre.
fn mockup_of<'a>(question: &'a Question, item: &str) -> Option<(&'a str, &'a str)> {
    let show = question.item(item)?.1.show.as_ref()?;
    Some((show.image.as_deref()?, show.mockup.as_deref()?))
}

/// Ce qu’une réponse dit au contrôle des maquettes (`mockup_gate.rs`) : les mots de l’utilisateur, tels quels, et son
/// avis sur la maquette montrée.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub words: Option<String>,
    pub mockup: Option<(String, bool)>,
}

pub fn said(question: &Question, answer: &Answer) -> Said {
    let judged = |id: &str, accepted: bool| mockup_of(question, id).map(|(image, _)| (image.to_string(), accepted));
    match answer {
        Answer::Approve(id) => Said { words: None, mockup: judged(id, true) },
        Answer::Decline(id) => Said { words: None, mockup: judged(id, false) },
        Answer::Change { item, text } => Said { words: Some(text.clone()), mockup: judged(item, false) },
        Answer::Words(text) => Said { words: Some(text.clone()), mockup: None },
        Answer::Choice(id) => Said {
            words: question.choices.iter().find(|choice| choice.id == *id).map(|choice| choice.label.clone()),
            mockup: None,
        },
        Answer::Action { id, .. } => Said {
            words: question.actions.iter().find(|action| action.id == *id).map(|action| action.label.clone()),
            mockup: None,
        },
        Answer::Item(_) => Said::default(),
    }
}

/// Question d’un passage d’automatisation (AP-53) : le fil de l’agent reçoit la réponse sans avoir vu le contenu montré.
/// Il part donc avec elle, tel que l’utilisateur l’a lu.
pub fn shown_context(question: &Question, answer: &Answer) -> Vec<Value> {
    if !question.conversation.starts_with(super::tell::AGENT_TARGET) {
        return Vec::new();
    }
    let chosen = match answer {
        Answer::Item(id) | Answer::Approve(id) | Answer::Decline(id) | Answer::Change { item: id, .. } => Some(id),
        Answer::Action { item, .. } => item.as_ref(),
        Answer::Choice(_) | Answer::Words(_) => None,
    };
    let texts: Vec<String> = question
        .items
        .iter()
        .filter(|item| chosen.is_none_or(|id| *id == item.id))
        .map(|item| {
            let mut lines = vec![item.title.clone()];
            lines.extend(item.detail.clone());
            if let Some(show) = &item.show {
                lines.extend(show.fields.iter().map(|field| format!("{} : {}", field.label, field.value)));
                lines.extend(show.image.iter().map(|image| format!("Image : {image}")));
                lines.extend(show.file.iter().map(|file| format!("Fichier : {}", file.path)));
                lines.push(String::new());
                lines.push(show.body.clone());
            }
            lines.join("\n")
        })
        .collect();
    if texts.is_empty() {
        return Vec::new();
    }
    vec![json!({ "title": "Ce que tu as montré à l’utilisateur pendant l’automatisation", "text": texts.join("\n\n---\n\n") })]
}

/// Ce que des mots dits à la voix veulent dire pour la question affichée, si Alfred le reconnaît sans l’agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Spoken {
    /// L’élément ou le choix de ce rang (à partir de 1).
    Pick(usize),
    /// « Montre-moi le 2 ».
    Show(usize),
    /// Un bouton de la question.
    Action(String),
    /// Rien de reconnu : l’agent interprète.
    Free,
}

/// Rang dit par un mot : « 1 », « un », « premier », « first », « zweite », « primero », « terzo »…
fn rank_of(word: &str) -> Option<usize> {
    let word = consent::plain(word).pop().unwrap_or_default();
    match word.as_str() {
        // Devant une question, « un » désigne la première ligne.
        "un" | "une" | "one" => Some(1),
        digit if digit.len() == 1 && digit != "0" && digit.parse::<usize>().is_ok() => digit.parse().ok(),
        word => gestures::ordinal(word),
    }
}

/// La lettre d’un choix dit seul (AP-155) : « A », « option B », « la réponse C ». Une lettre dans une phrase n’en est
/// pas une : « il a raison ».
fn letter_of(said: &[String]) -> Option<usize> {
    const BEFORE: [&str; 18] =
        ["option", "opción", "opcion", "opzione", "choix", "choice", "réponse", "reponse", "lettre", "letter", "letra", "lettera", "buchstabe", "la", "le", "l", "the", "die"];
    let (letter, before) = said.split_last()?;
    let [letter @ b'a'..=b'z'] = letter.as_bytes() else { return None };
    before.iter().all(|word| BEFORE.contains(&word.as_str())).then(|| usize::from(letter - b'a') + 1)
}

pub(super) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .flat_map(|word| word.split('-').map(str::to_string).collect::<Vec<_>>())
        .filter(|word| !word.is_empty())
        .collect()
}

fn normalized(text: &str) -> String {
    words(text).join(" ")
}

/// Lit une réponse courte dite à la voix : « le premier », « montre-moi le 2 », « plus tard ». Le reste va à l’agent.
pub fn interpret(text: &str, question: &Question) -> Spoken {
    let said = words(text);
    let count = question.items.len().max(question.choices.len());
    if said.is_empty() {
        return Spoken::Free;
    }
    let phrase = said.join(" ");
    // Un bouton dit par son libellé exact.
    if let Some(action) = question.actions.iter().find(|action| normalized(&action.label) == phrase) {
        return Spoken::Action(action.id.clone());
    }
    // Un choix dit par son libellé.
    if let Some(index) = question.choices.iter().position(|choice| normalized(&choice.label) == phrase) {
        return Spoken::Pick(index + 1);
    }
    // Les lignes à choisir de la carte, dans son ordre : les éléments quand l’un d’eux se prend, sinon les choix ; puis les
    // boutons. La lettre et le rang désignent la même ligne.
    let picks = if question.items.is_empty() || question.items.iter().any(|item| item.show.is_none()) { count } else { 0 };
    let listed = |rank: usize| match rank.checked_sub(picks + 1) {
        None => Some(Spoken::Pick(rank)),
        Some(at) => question.actions.get(at).map(|action| Spoken::Action(action.id.clone())),
    };
    if let Some(spoken) = letter_of(&said).and_then(listed) {
        return spoken;
    }
    let showing = said.iter().any(|word| matches!(word.as_str(), "montre" | "montrez" | "affiche" | "voir" | "show"));
    let filler = |word: &str| {
        matches!(
            word,
            "le" | "la" | "l" | "les" | "moi" | "numéro" | "numero" | "n" | "the" | "number" | "me" | "et" | "c" | "est"
                | "prends" | "choisis" | "ok" | "alors" | "plutôt" | "plutot" | "montre" | "montrez" | "affiche" | "voir"
                | "show" | "pick" | "take" | "élément" | "element" | "item" | "choix" | "option" | "opción" | "opcion"
                | "opzione" | "el" | "il" | "die" | "der" | "das"
        )
    };
    let ranks: Vec<usize> = said.iter().filter(|word| !filler(word)).filter_map(|word| rank_of(word)).collect();
    let rest = said.iter().filter(|word| !filler(word) && rank_of(word).is_none()).count();
    match (ranks.as_slice(), rest) {
        ([rank], 0) if *rank <= count => {
            if showing {
                let shows = question.items.get(rank - 1).is_some_and(|item| item.show.is_some());
                if shows {
                    return Spoken::Show(*rank);
                }
                return Spoken::Free;
            }
            Spoken::Pick(*rank)
        }
        // Au-delà des lignes, ou sans aucune : le rang d’un bouton de la liste.
        ([rank], 0) if !showing && picks == count => listed(*rank).unwrap_or(Spoken::Free),
        _ => Spoken::Free,
    }
}

/// Où aller parmi les contenus montrés.
#[derive(Debug, Clone, PartialEq)]
pub enum Browse {
    Next,
    Previous,
    First,
    Last,
    Item(String),
    /// Une page du seul document montré, à partir de 1.
    Page(usize),
}

/// Mots qui ne disent rien de l’élément voulu : verbes d’affichage, articles, noms de genre (« le mail », « la slide »).
const FILLERS: &[&str] = &[
    "affiche", "affichez", "afficher", "montre", "montrez", "montrer", "ouvre", "ouvrez", "ouvrir", "va", "allez", "aller",
    "passe", "passez", "passer", "voir", "vois", "moi", "me", "m", "au", "aux", "à", "a", "le", "la", "les", "l", "un", "une",
    "celui", "celle", "ceux", "de", "du", "des", "d", "ça", "ca", "numéro", "numero", "n", "no", "mail", "mails", "message",
    "messages", "photo", "photos", "image", "images", "slide", "slides", "diapo", "diapos", "diapositive", "diapositives",
    "page", "pages", "ticket", "tickets", "élément", "éléments", "element", "contenu", "show", "open", "go", "to", "the",
    "number", "please", "stp", "svp", "die", "der", "das", "den", "zum", "el", "al", "il",
];
// Les mots de place, dans les cinq langues, sans accents.
const NEXT: &[&str] = &["suivant", "suivante", "apres", "next", "siguiente", "nachste", "nachsten", "nachstes", "weiter", "successivo", "successiva", "prossimo", "prossima", "avanti"];
const PREVIOUS: &[&str] = &["precedent", "precedente", "avant", "reviens", "revenir", "retour", "previous", "back", "anterior", "atras", "vorherige", "vorherigen", "vorige", "vorigen", "zuruck", "indietro"];
const FIRST: &[&str] = &["premier", "premiere", "debut", "first", "start", "primero", "primera", "erste", "ersten", "erstes", "primo", "prima"];
/// En plus de `gestures::LAST`.
const END: &[&str] = &["fin", "end"];
const CLOSE: &[&str] = &["ferme", "fermer", "fermez", "cache", "cacher", "cachez", "close", "hide"];

/// « Suivant », « la 4 », « la photo de Boris », « la dernière », « ferme », dit devant les contenus de `question`
/// (AP-90, AP-92). `pages` : les pages du seul document montré, 1 s’il ne se parcourt pas. Ce qui n’est pas à l’écran, ou une vraie demande, n’est pas compris ici : l’agent s’en charge.
pub fn interpret_browse(text: &str, question: &Question, pages: usize) -> Option<SpokenPreview> {
    let said = words(text);
    if said.is_empty() || said.len() > 8 {
        return None;
    }
    let phrase = said.join(" ");
    // Un accord attendu ne se confond pas avec « c’est bon ».
    if !question.awaits() && ["c est bon", "merci", "ok", "ok merci", "thanks", "thank you", "that s all"].contains(&phrase.as_str()) {
        return Some(SpokenPreview::Close);
    }
    let is = |word: &str, known: &[&str]| known.contains(&word);
    let rest: Vec<&str> = said.iter().map(String::as_str).filter(|word| !is(word, FILLERS)).collect();
    // « Ferme ça », « cache les mails » : rien d’autre que fermer.
    if rest.iter().any(|word| is(word, CLOSE)) {
        return rest.iter().all(|word| is(word, CLOSE)).then_some(SpokenPreview::Close);
    }
    let contents: Vec<&Item> = question.contents().collect();
    if contents.len() < 2 && pages < 2 {
        return None;
    }
    let to = |item: &Item| Some(SpokenPreview::Browse(Browse::Item(item.id.clone())));
    let at = |word: &str, known: &[&str]| consent::plain(word).first().is_some_and(|word| known.contains(&word.as_str()));
    let last = |word: &str| at(word, gestures::LAST) || at(word, END);
    let named: Vec<&str> = rest.iter().copied().filter(|word| !last(word) && ![NEXT, PREVIOUS, FIRST].iter().any(|known| at(word, known))).collect();
    if named.is_empty() {
        // Seulement des mots de place : « passe au suivant », « reviens au début ».
        let has = |known: &[&str]| rest.iter().any(|word| at(word, known));
        return match (has(NEXT), has(PREVIOUS), has(FIRST), rest.iter().any(|word| last(word))) {
            (true, false, false, false) => Some(SpokenPreview::Browse(Browse::Next)),
            (false, _, true, false) => Some(SpokenPreview::Browse(Browse::First)),
            (false, false, false, true) => Some(SpokenPreview::Browse(Browse::Last)),
            (false, true, false, false) => Some(SpokenPreview::Browse(Browse::Previous)),
            _ => None,
        };
    }
    // « La 4 », « la quatrième », « diapo numéro 11 ».
    if let [word] = named.as_slice() {
        let rank = word.parse::<usize>().ok().or_else(|| rank_of(word));
        if let Some(rank) = rank.filter(|_| pages > 1) {
            return Some(SpokenPreview::Browse(Browse::Page(rank)));
        }
        if let Some(rank) = rank {
            return question.items.get(rank.wrapping_sub(1)).filter(|item| item.show.is_some()).and_then(to);
        }
    }
    if pages > 1 {
        return None;
    }
    // « La photo de Boris », « celui de Jenkins » : tous les mots dans le titre ou la petite ligne d’un seul contenu.
    let mut found = contents.iter().filter(|item| {
        let show = item.show.as_ref();
        let label = show.map(|show| show.label.as_str()).unwrap_or_default();
        let caption = show.and_then(|show| show.caption.as_deref()).unwrap_or_default();
        let known = words(&format!("{} {label} {caption}", item.title));
        named.iter().all(|word| known.iter().any(|known| known == word))
    });
    match (found.next(), found.next()) {
        (Some(item), None) => to(item),
        // Deux contenus portent ce nom : l’agent demandera lequel.
        _ => None,
    }
}

/// Ce que des mots dits pendant « Montre-moi » veulent dire.
#[derive(Debug, Clone, PartialEq)]
pub enum SpokenPreview {
    /// Un autre contenu devant : « suivant », « montre-moi le calendrier ».
    Browse(Browse),
    /// « Ferme ».
    Close,
    Approve,
    Decline,
    Change(String),
    Free,
}

/// « Envoie », « annule », « modifie : … » ; le libellé du bouton principal dit tel quel vaut aussi l’accord. Un accord
/// et un refus sont des phrases entières (`consent.rs`) : « envoie pas » ou « non, envoie-le » vont à l’agent.
pub fn interpret_preview(text: &str, action_label: Option<&str>) -> SpokenPreview {
    let said = words(text);
    let Some(first) = said.first() else { return SpokenPreview::Free };
    let labelled = action_label.is_some_and(|label| normalized(label) == said.join(" ")) && !text.contains('?');
    if labelled || consent::agrees(text) {
        return SpokenPreview::Approve;
    }
    if consent::refuses(text) {
        return SpokenPreview::Decline;
    }
    // « Modifie pas », « change rien » : rien à changer.
    let nothing = ["pas", "rien", "plus", "nothing", "not"];
    if ["modifie", "modifiez", "change", "changez", "corrige", "edit"].contains(&first.as_str())
        && !said.get(1).is_some_and(|second| nothing.contains(&second.as_str()))
    {
        let rest = text.trim().splitn(2, char::is_whitespace).nth(1).unwrap_or("").trim().trim_start_matches([':', ',']).trim();
        return SpokenPreview::Change(rest.to_string());
    }
    SpokenPreview::Free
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
