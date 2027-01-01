//! La lecture d’une demande d’agent : ses limites et ses formes.

use super::super::shown_file;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use serde_json::Value;
use serde_json::json;
use super::{Action, Choice, Field, Item, Kind, MAX_ACTIONS, MAX_BODY, MAX_CAPTION, MAX_CHOICES, MAX_CHOICE_DESCRIPTION, MAX_CONTEXT, MAX_DAYS, MAX_DETAIL, MAX_DONE, MAX_FIELDS, MAX_FIELD_VALUE, MAX_ID, MAX_ITEMS, MAX_LABEL, MAX_MARKS, MAX_QUESTION, MAX_SAY, MAX_SHOWS, MAX_SHOW_LABEL, MAX_SLOT, MAX_SOURCE, MAX_SOURCES, MAX_STEPS, MAX_TITLE, MAX_VALUE, MarkSpan, Question, SHOW_ACTION, Sheet, Show, ShowAction, ShownFile, Status, i18n, room};

pub(super) fn length(text: &str) -> usize {
    text.chars().count()
}

/// Refus d’un texte trop long : la raison, la longueur et la limite, et ce que l’agent doit faire.
pub(super) fn too_long(what: &str, text: &str, max: usize) -> AppError {
    AppError::new(format!(
        "{what} dépasse la limite : {} caractères pour {max} au plus (« {text} »). Reformule plus court, sans couper ; le détail va dans `show` (« Montre-moi »).",
        length(text)
    ))
}

pub(super) fn required(text: &str, what: &str) -> AppResult<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::new(format!("{what} est vide.")));
    }
    Ok(text.to_string())
}

pub(super) fn bounded(text: &str, what: &str, max: usize) -> AppResult<String> {
    let text = required(text, what)?;
    if length(&text) > max {
        return Err(too_long(what, &text, max));
    }
    Ok(text)
}

/// Un titre de contenu à lire seulement : raccourci, avec « … ». Le contenu, lui, reste entier. Un script n’a personne pour
/// reformuler : un refus ne montrerait rien.
pub(super) fn fitted(text: &str, what: &str, max: usize) -> AppResult<String> {
    let text = required(text, what)?;
    if length(&text) <= max {
        return Ok(text);
    }
    let cut: String = text.chars().take(max - 1).collect();
    Ok(format!("{}…", cut.trim_end()))
}

/// Ce texte est-il le chemin d’une image ?
pub fn is_image(text: &str) -> bool {
    shown_file::shown_as(text) == Some(Kind::Image)
}

/// `show` donné seul, ou `items` sans titres : un élément nommé par contenu. Un texte seul est son corps, un chemin d’image
/// son image. Sans `question`, le titre du premier contenu la remplace.
/// Un contenu donné par un simple texte, ou par le chemin d’une image.
pub(super) fn given(raw: &str) -> Value {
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
        let file = text(show.get("file")).map(|path| shown_file::name_of(&path).to_string());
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
pub(super) fn choices_as_buttons(object: &mut serde_json::Map<String, Value>) {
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

pub(super) fn optional(text: Option<&str>, what: &str, max: usize) -> AppResult<Option<String>> {
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => bounded(text, what, max).map(Some),
        None => Ok(None),
    }
}

pub(super) fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Identifiant donné par l’agent, ou son rang.
pub(super) fn id_of(value: &Value, rank: usize) -> AppResult<String> {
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

pub(super) fn unique<'a>(ids: impl Iterator<Item = &'a str>, what: &str) -> AppResult<()> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(AppError::new(format!("Deux {what} ont le même identifiant « {id} ».")));
        }
    }
    Ok(())
}

pub(super) fn array<'a>(args: &'a Value, key: &str) -> AppResult<Vec<&'a Value>> {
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
pub(super) fn said_of(value: Option<&Value>) -> Vec<String> {
    let clean = |value: &Value| {
        let text = crate::voice::api::spoken::speakable(value.as_str().unwrap_or_default());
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

pub(super) fn show_of(value: &Value, only_read: bool) -> AppResult<Show> {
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
        super::super::media_words::instant(&written).map(Some).ok_or_else(said)
    };
    let (mut start, mut end) = (time("start")?, time("end")?);
    // `film.mp4#t=120` : le fichier, et son départ.
    let (file, linked) = match file.and_then(|path| path.split_once("#t=")) {
        Some((path, time)) if matches!(shown_file::shown_as(path), Some(shown_file::Kind::Video | shown_file::Kind::Audio)) => {
            let mut times = time.split(',');
            let mut next = || times.next().and_then(super::super::media_words::instant);
            let (from, until) = (next(), next());
            (Some(path), (from, until))
        }
        _ => (file, (None, None)),
    };
    (start, end) = (start.or(linked.0), end.or(linked.1));
    let (image, file) = match file {
        Some(path) if image.is_none() && is_image(path) => (Some(path.to_string()), None),
        file => (image, file.map(|path| ShownFile { path: path.to_string(), kind: shown_file::shown_as(path), size: None })),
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
pub(super) fn sheet_of(value: &Value) -> AppResult<Sheet> {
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
pub(super) fn sheet_from(question: &Question) -> Option<Sheet> {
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
        subject: str_field(args, "subject").and_then(super::super::subject::clean),
        request: str_field(args, "request").and_then(super::super::subject::clean_request),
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
