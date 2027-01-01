//! Les questions posées au modèle : leur lecture depuis la demande, et les questions toutes prêtes.

use serde_json::{json, Map, Value};

use std::sync::OnceLock;

use crate::kernel::error::{AppError, AppResult};

pub(super) const MAX_OPTIONS: usize = 50;
const MAX_QUESTIONS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Choice,
    Score,
    YesNo,
}

impl Kind {
    /// Nom donné au modèle, et indice de son plongement de type (`QTYPES` du paquet).
    pub(super) fn laya(self) -> (&'static str, u32) {
        match self {
            Kind::Choice => ("choice", 0),
            Kind::Score => ("score", 1),
            Kind::YesNo => ("noul", 2),
        }
    }
}

/// Une question prête pour le modèle : ses options rendues en texte, dans l’ordre où il les voit.
#[derive(Clone, Debug)]
pub(super) struct Question {
    pub(super) kind: Kind,
    pub(super) instructions: String,
    /// Les libellés rendus à l’appelant (choix) ; vide pour une échelle ou un oui/non.
    pub(super) labels: Vec<String>,
    pub(super) options: Vec<String>,
}

/// Un critère en texte : tel quel s’il est une chaîne, sinon en JSON sur une ligne (`render_criterion`).
pub(super) fn criterion(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => python_json(other),
    }
}

/// JSON écrit comme `json.dumps(..., ensure_ascii=False)` de Python : « , » entre les membres, « : » avant une valeur.
/// Les clés d’un objet sont dans l’ordre alphabétique (celui de `serde_json` dans Alfred).
pub(super) fn python_json(value: &Value) -> String {
    match value {
        Value::Array(items) => format!("[{}]", items.iter().map(python_json).collect::<Vec<_>>().join(", ")),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!("{}: {}", Value::String(key.clone()), python_json(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.to_string(),
    }
}

fn describe(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.is_empty() => None,
        Some(value) => Some(criterion(value)),
    }
}

/// Les choix d’une question `choice` : une liste de libellés, de paires `[libellé, description]` ou d’objets
/// `{ label, description }`, ou un objet libellé → description (rangé alors par ordre alphabétique).
fn choice_entries(id: &str, choices: &Value) -> AppResult<Vec<(String, Option<String>)>> {
    let invalid = || AppError::new(format!("Question « {id} » : `choices` attend une liste de choix."));
    let entries: Vec<(String, Option<String>)> = match choices {
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::String(label) => Ok((label.clone(), None)),
                Value::Array(pair) if !pair.is_empty() && pair.len() <= 2 => {
                    Ok((pair[0].as_str().map(str::to_string).unwrap_or_else(|| criterion(&pair[0])), describe(pair.get(1))))
                }
                Value::Object(map) => {
                    let label = map.get("label").and_then(Value::as_str).ok_or_else(invalid)?;
                    Ok((label.to_string(), describe(map.get("description"))))
                }
                Value::Number(_) | Value::Bool(_) => Ok((item.to_string(), None)),
                _ => Err(invalid()),
            })
            .collect::<AppResult<_>>()?,
        Value::Object(map) => map.iter().map(|(label, description)| (label.clone(), describe(Some(description)))).collect(),
        _ => return Err(invalid()),
    };
    let mut seen = std::collections::HashSet::new();
    for (label, _) in &entries {
        if label.trim().is_empty() || !seen.insert(label.as_str()) {
            return Err(AppError::new(format!("Question « {id} » : chaque choix a un libellé non vide et distinct.")));
        }
    }
    Ok(entries)
}

impl Question {
    /// Lit une question du SDK : `{ type, question, choices }`.
    pub(super) fn parse(id: &str, definition: &Value) -> AppResult<Self> {
        let kind = match definition.get("type").and_then(Value::as_str).unwrap_or("choice") {
            "choice" => Kind::Choice,
            "score" => Kind::Score,
            "yesno" => Kind::YesNo,
            other => {
                return Err(AppError::new(format!(
                    "Question « {id} » : type « {other} » inconnu (choice, score ou yesno)."
                )))
            }
        };
        let instructions = match definition.get("question") {
            Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
            _ => return Err(AppError::new(format!("Question « {id} » : `question` est le texte de la question."))),
        };
        let choices = definition.get("choices").filter(|value| !value.is_null());
        let (labels, options) = match kind {
            Kind::Choice => {
                let entries = choice_entries(id, choices.ok_or_else(|| {
                    AppError::new(format!("Question « {id} » : une question à choix donne ses choix (`choices`)."))
                })?)?;
                let options = entries
                    .iter()
                    .map(|(label, description)| match description {
                        Some(description) => format!("{label}: {description}"),
                        None => label.clone(),
                    })
                    .collect();
                (entries.into_iter().map(|(label, _)| label).collect(), options)
            }
            Kind::Score => {
                let levels = choices.and_then(Value::as_array).filter(|levels| !levels.is_empty()).ok_or_else(|| {
                    AppError::new(format!("Question « {id} » : une échelle donne ses niveaux, du plus bas au plus haut (`choices`)."))
                })?;
                (Vec::new(), levels.iter().enumerate().map(|(index, level)| format!("level {index}: {}", criterion(level))).collect())
            }
            Kind::YesNo => {
                let side = |names: [&str; 2]| choices.and_then(|map| describe(names.iter().find_map(|name| map.get(*name))));
                let no = side(["no", "false"]).unwrap_or_else(|| "no, the statement does not hold".into());
                let yes = side(["yes", "true"]).unwrap_or_else(|| "yes, the statement holds".into());
                (Vec::new(), vec![format!("false: {no}"), format!("true: {yes}")])
            }
        };
        if options.is_empty() {
            return Err(AppError::new(format!("Question « {id} » : donnez au moins un choix.")));
        }
        if options.len() > MAX_OPTIONS {
            return Err(AppError::new(format!("Question « {id} » : {MAX_OPTIONS} choix au plus (moins de 20 de préférence).")));
        }
        Ok(Question { kind, instructions, labels, options })
    }
}

/// Les questions d’un appel, dans l’ordre : un objet `{ id: question }` ou une liste de paires `[id, question]`.
pub(super) fn parse_questions(value: &Value) -> AppResult<Vec<(String, Question)>> {
    let pairs: Vec<(String, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(id, definition)| (id.clone(), definition)).collect(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item.as_array().map(Vec::as_slice) {
                Some([Value::String(id), definition]) => Ok((id.clone(), definition)),
                _ => Err(AppError::new("`questions` attend un objet { identifiant: question }.")),
            })
            .collect::<AppResult<_>>()?,
        _ => return Err(AppError::new("`questions` attend un objet { identifiant: question }.")),
    };
    if pairs.is_empty() || pairs.len() > MAX_QUESTIONS {
        return Err(AppError::new(format!("Une décision pose entre 1 et {MAX_QUESTIONS} questions.")));
    }
    pairs.into_iter().map(|(id, definition)| Ok((id.clone(), Question::parse(&id, definition)?))).collect()
}

#[derive(serde::Deserialize)]
struct Preset {
    name: String,
    field: String,
    questions: Vec<(String, Value)>,
}

/// Les présets du paquet (`laya.presets`), recopiés tels quels : leurs questions sont en anglais, ce que le modèle
/// lit très bien quel que soit la langue du texte.
fn presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| serde_json::from_str(include_str!("../decisions_presets.json")).expect("présets de décision"))
}

/// Ce que demande un appel : le texte (l’« état » du paquet) et les questions, dans l’ordre.
pub(super) struct Request {
    pub(super) state: Value,
    pub(super) questions: Vec<(String, Question)>,
    /// Forme simple (`question` + `choices`) : la réponse est celle de l’unique question, sans enveloppe.
    pub(super) single: bool,
}

pub(super) fn parse_request(args: &Value) -> AppResult<Request> {
    let state = args.get("text").cloned().unwrap_or(Value::Null);
    let empty = match &state {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    };
    if empty {
        return Err(AppError::new("`text` est le texte à lire (une chaîne, ou un objet ou une liste de messages)."));
    }
    if let Some(name) = args.get("preset").and_then(Value::as_str) {
        let preset = presets().iter().find(|preset| preset.name == name).ok_or_else(|| {
            let names = presets().iter().map(|preset| preset.name.as_str()).collect::<Vec<_>>().join(", ");
            AppError::new(format!("Préset « {name} » inconnu ({names})."))
        })?;
        // Les questions d’un préset nomment le champ qu’elles lisent (`body`, `message`…) : un texte seul y est rangé.
        let state = if state.is_string() { json!({ preset.field.clone(): state }) } else { state };
        let questions = preset
            .questions
            .iter()
            .map(|(id, definition)| Ok((id.clone(), Question::parse(id, definition)?)))
            .collect::<AppResult<_>>()?;
        return Ok(Request { state, questions, single: false });
    }
    if let Some(questions) = args.get("questions").filter(|value| !value.is_null()) {
        return Ok(Request { state, questions: parse_questions(questions)?, single: false });
    }
    let mut definition = Map::new();
    definition.insert("type".into(), args.get("type").cloned().unwrap_or_else(|| json!("choice")));
    definition.insert("question".into(), args.get("question").cloned().unwrap_or(Value::Null));
    definition.insert("choices".into(), args.get("choices").cloned().unwrap_or(Value::Null));
    let question = Question::parse("decision", &Value::Object(definition))?;
    Ok(Request { state, questions: vec![("decision".into(), question)], single: true })
}
