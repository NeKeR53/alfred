//! Une automatisation ne lance jamais un agent d’elle-même : son script décide, et le dit par sa réponse (A-36,
//! `docs/automatisations.md`) : `{ why, launch: { agent, instruction, context, maxMinutes, conversation, page } }`.
//! Ici : la lecture de cette réponse, la phrase écrite à chaque passage, et les anciennes formes, qui se lisent encore
//! mais ne partent plus.

use super::definition::{Action, AgentPage, Automation, MAX_AGENT_MINUTES, PageDocument, legacy_reason};
use serde_json::{Map, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::valid_id;

/// Taille maximale de `context`, en caractères de son JSON compact.
pub const MAX_CONTEXT: usize = 100_000;
/// Longueur de `why` dans la phrase d’un passage.
const WHY_SHOWN: usize = 200;
/// Durée d’un agent lancé quand `maxMinutes` est omis.
const DEFAULT_MINUTES: u32 = 15;

/// Les deux réponses d’un script, telles qu’on les montre à qui doit les écrire.
pub const FORM: &str = "return { why: \"Aucun nouveau mail.\" }; quand il n’y a rien, et return { why: \"3 nouveaux mails.\", launch: { agent: \"courrier\", instruction: \"…\", context: { mails }, maxMinutes: 15 } }; quand il y a un cas";

const FIELDS: [&str; 6] = ["agent", "instruction", "context", "maxMinutes", "conversation", "page"];

/// Ce que `launch` demande.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    /// Agent à fiche ; rien : Alfred.
    pub agent: Option<String>,
    pub instruction: String,
    pub context: Value,
    pub max_minutes: u32,
    pub conversation: Option<String>,
    pub page: Option<AgentPage>,
}

/// La sortie demande-t-elle un agent ? `launch: null` vaut l’absence.
pub fn wants(output: &Value) -> bool {
    output.get("launch").is_some_and(|launch| !launch.is_null())
}

/// Le `why` d’une sortie, sur une ligne ; vide ou d’un autre type : rien.
pub fn why_of(output: &Value) -> Option<String> {
    let line = output.get("why")?.as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}

fn invalid(detail: impl std::fmt::Display) -> AppError {
    AppError::new(format!("`launch` : {detail}"))
}

/// Un texte facultatif : absent, `null` ou vide valent l’absence.
fn text(fields: &Map<String, Value>, name: &str) -> AppResult<Option<String>> {
    match fields.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.trim().to_string()).filter(|text| !text.is_empty())),
        Some(_) => Err(invalid(crate::kernel::i18n::fr(format!("« {name} » est un texte.")))),
    }
}

/// Les champs d’un objet, sans champ inconnu : une faute de frappe ne passe pas sans le dire.
fn object<'a>(value: &'a Value, known: &[&str], name: &str) -> AppResult<&'a Map<String, Value>> {
    let fields = value.as_object().ok_or_else(|| invalid(crate::kernel::i18n::fr(format!("« {name} » est un objet."))))?;
    match fields.keys().find(|field| !known.contains(&field.as_str())) {
        Some(unknown) => Err(invalid(crate::kernel::i18n::fr(format!(
            "champ inconnu « {unknown} » dans « {name} ». Champs possibles : {}.",
            known.join(", ")
        )))),
        None => Ok(fields),
    }
}

fn page(value: Option<&Value>) -> AppResult<Option<AgentPage>> {
    let Some(value) = value.filter(|value| !value.is_null()) else { return Ok(None) };
    let fields = object(value, &["reference", "document"], "page")?;
    let reference = text(fields, "reference")?.ok_or_else(|| invalid(crate::kernel::i18n::fr("« page » demande « reference » (« module/page »).")))?;
    let document = match fields.get("document").filter(|value| !value.is_null()) {
        Some(value) => {
            let fields = object(value, &["id", "title"], "page.document")?;
            Some(PageDocument { id: text(fields, "id")?.unwrap_or_default(), title: text(fields, "title")? })
        }
        None => None,
    };
    Ok(Some(AgentPage { reference, document }))
}

/// Le script le dit lui-même : ce passage n’a rien reçu et n’a rien fait.
pub(super) fn is_idle(output: &Value) -> bool {
    output.get("idle") == Some(&Value::Bool(true))
}

/// Consigne, durée, conversation et page d’un agent (action agentique ou étape agent).
pub(super) fn check_agent(instruction: &str, max_minutes: u32, conversation: Option<&str>, page: Option<&AgentPage>) -> AppResult<()> {
    if let Some(page) = page {
        if page.document.as_ref().is_some_and(|document| document.id.is_empty() || document.id.chars().count() > 200) {
            return Err(AppError::new("Document invalide : son identifiant va de 1 à 200 caractères."));
        }
        if page.document.is_some() && conversation.is_some() {
            return Err(AppError::new("Un document se choisit pour une conversation neuve : la conversation existante a déjà le sien."));
        }
    }
    if conversation.is_some_and(|id| id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        return Err(AppError::new("Conversation invalide : choisissez-en une dans la liste."));
    }
    if instruction.trim().is_empty() {
        return Err(AppError::new("Donnez sa consigne à l’agent."));
    }
    if instruction.chars().count() > 8000 {
        return Err(AppError::new("La consigne dépasse 8 000 caractères."));
    }
    if !(1..=MAX_AGENT_MINUTES).contains(&max_minutes) {
        return Err(AppError::new(format!("La durée maximale va de 1 à {MAX_AGENT_MINUTES} minutes.")));
    }
    Ok(())
}

/// Lit la demande d’une sortie ; rien sans `launch`.
pub fn read(output: &Value) -> AppResult<Option<Launch>> {
    let Some(launch) = output.get("launch").filter(|launch| !launch.is_null()) else { return Ok(None) };
    if why_of(output).is_none() {
        return Err(AppError::new(format!("`launch` sans `why` : dites le cas trouvé. Forme attendue : {FORM}.")));
    }
    let fields = object(launch, &FIELDS, "launch")?;
    let agent = text(fields, "agent")?.filter(|agent| agent != crate::agents::api::ALFRED);
    let instruction = text(fields, "instruction")?.unwrap_or_default();
    let max_minutes = match fields.get("maxMinutes") {
        None | Some(Value::Null) => DEFAULT_MINUTES,
        Some(value) => value
            .as_u64()
            .filter(|minutes| (1..=u64::from(MAX_AGENT_MINUTES)).contains(minutes))
            .and_then(|minutes| u32::try_from(minutes).ok())
            .ok_or_else(|| invalid(crate::kernel::i18n::fr(format!("« maxMinutes » est un nombre entier de 1 à {MAX_AGENT_MINUTES}."))))?,
    };
    let conversation = text(fields, "conversation")?;
    let page = page(fields.get("page"))?;
    if agent.as_deref().is_some_and(|agent| !valid_id(agent)) {
        return Err(invalid(crate::kernel::i18n::fr("agent inconnu ; choisissez-en un dans la liste.")));
    }
    if agent.is_some() && page.is_some() {
        return Err(invalid(crate::kernel::i18n::fr("choisissez un agent à fiche ou l’agent d’une page, pas les deux.")));
    }
    check_agent(&instruction, max_minutes, conversation.as_deref(), page.as_ref()).map_err(|error| invalid(error.message))?;
    let context = fields.get("context").cloned().unwrap_or(Value::Null);
    let size = if context.is_null() { 0 } else { context.to_string().chars().count() };
    if size > MAX_CONTEXT {
        return Err(invalid(crate::kernel::i18n::fr(format!(
            "« context » fait {size} caractères, {MAX_CONTEXT} au plus : donnez seulement ce que l’agent doit traiter."
        ))));
    }
    Ok(Some(Launch { agent, instruction, context, max_minutes, conversation, page }))
}

/// La phrase d’un passage. `launched` : le nom de l’agent parti, s’il y en a un.
pub fn line(why: Option<&str>, launched: Option<&str>) -> String {
    let cut = |why: &str| {
        if why.chars().count() > WHY_SHOWN {
            format!("{}…", why.chars().take(WHY_SHOWN - 1).collect::<String>())
        } else {
            why.to_string()
        }
    };
    match (launched, why.map(cut)) {
        (Some(agent), why) => crate::kernel::i18n::fr(format!("Agent lancé ({agent}) : {}", why.unwrap_or_default())),
        (None, Some(why)) => {
            // « Agent non lancé : aucun nouveau mail. » ; un nom propre garde sa majuscule.
            let why = match why.split_whitespace().next() {
                Some("Aucun" | "Aucune" | "Rien" | "Pas") => {
                    let mut chars = why.chars();
                    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
                }
                _ => why,
            };
            crate::kernel::i18n::fr(format!("Agent non lancé : {why}"))
        }
        (None, None) => crate::kernel::i18n::fr("Aucun agent lancé.").into(),
    }
}

/// Refus à l’enregistrement (A-36, demandé par Alexandre, `docs/garde-fous.md`) : un agent lancé directement, ou une
/// automatisation qui commence par un appel au modèle. `previous` : une automatisation déjà enregistrée qui commence
/// par un appel au modèle, sans changer d’action, se garde.
pub fn refuse_forms(automation: &Automation, previous: Option<&Automation>) -> AppResult<()> {
    if legacy_reason(automation).is_some() {
        return Err(AppError::new(format!(
            "Une automatisation ne lance pas un agent directement : elle lance un script, et le script décide. Prenez l’action `script`, ou des étapes de fonctions. La dernière répond : {FORM}. Voir `alfred guide automatiser`."
        )));
    }
    let Action::Steps { steps } = &automation.action else { return Ok(()) };
    let model = steps.first().and_then(|step| step.capability.as_deref()).filter(|capability| ["ai.decide", "ai.oneShot"].contains(capability));
    let kept = previous.is_some_and(|previous| previous.action == automation.action);
    match model {
        Some(capability) if !kept => Err(AppError::new(format!(
            "Étape 1 : une automatisation ne commence pas par un appel au modèle ({capability}). Un script cherche d’abord le cas avéré, puis répond : {FORM}. Voir `alfred guide automatiser`."
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn error(output: Value) -> String {
        read(&output).unwrap_err().message
    }

    #[test]
    fn launch_is_read_with_its_defaults_and_nulls() {
        for none in [json!({ "why": "Rien." }), json!({ "launch": null }), json!("texte"), json!(null), json!([1])] {
            assert_eq!(read(&none).unwrap(), None, "{none}");
        }
        let launch = read(&json!({ "why": "Un.", "launch": { "instruction": " Trie. " } })).unwrap().unwrap();
        assert_eq!(
            launch,
            Launch { agent: None, instruction: "Trie.".into(), context: Value::Null, max_minutes: 15, conversation: None, page: None }
        );
        let launch = read(&json!({ "why": "Un.", "launch": {
            "agent": "alfred", "instruction": "Trie.", "context": [1], "maxMinutes": 1440, "conversation": null, "page": null,
        } }))
        .unwrap()
        .unwrap();
        assert_eq!((launch.agent, launch.context, launch.max_minutes), (None, json!([1]), 1440));
    }

    #[test]
    fn a_wrong_launch_says_what_is_wrong() {
        let with = |launch: Value| json!({ "why": "Un.", "launch": launch });
        let no_why = error(json!({ "launch": { "instruction": "Trie." } }));
        assert!(no_why.starts_with("`launch` sans `why`") && no_why.contains("return { why:") && no_why.contains("launch: {"), "{no_why}");
        for (launch, expected) in [
            (json!(true), "`launch` : « launch » est un objet."),
            (json!({ "instruction": "Trie.", "max_minutes": 5 }), "champ inconnu « max_minutes »"),
            (json!({}), "`launch` : Donnez sa consigne à l’agent."),
            (json!({ "instruction": 3 }), "`launch` : « instruction » est un texte."),
            (json!({ "instruction": "x".repeat(8001) }), "dépasse 8 000 caractères"),
            (json!({ "instruction": "Trie.", "maxMinutes": 0 }), "de 1 à 1440"),
            (json!({ "instruction": "Trie.", "maxMinutes": 1441 }), "de 1 à 1440"),
            (json!({ "instruction": "Trie.", "maxMinutes": "5" }), "de 1 à 1440"),
            (json!({ "instruction": "Trie.", "agent": "Pas Un Id" }), "agent inconnu"),
            (json!({ "instruction": "Trie.", "conversation": "a b" }), "Conversation invalide"),
            (json!({ "instruction": "Trie.", "agent": "mails", "page": { "reference": "m/p" } }), "pas les deux"),
            (json!({ "instruction": "Trie.", "page": { "ref": "m/p" } }), "champ inconnu « ref » dans « page »"),
            (json!({ "instruction": "Trie.", "context": "x".repeat(MAX_CONTEXT) }), "100002 caractères, 100000 au plus"),
        ] {
            let said = error(with(launch.clone()));
            assert!(said.contains(expected), "{said}");
        }
        assert!(read(&with(json!({ "instruction": "Trie.", "context": "x".repeat(MAX_CONTEXT - 2) }))).is_ok());
    }

    #[test]
    fn each_passage_says_whether_the_agent_left() {
        assert_eq!(line(Some("3 nouveaux mails."), Some("Courrier")), "Agent lancé (Courrier) : 3 nouveaux mails.");
        assert_eq!(line(Some("Aucun nouveau mail."), None), "Agent non lancé : aucun nouveau mail.");
        assert_eq!(line(Some("Gmail est vide."), None), "Agent non lancé : Gmail est vide.");
        assert_eq!(line(None, None), "Aucun agent lancé.");
        assert_eq!(why_of(&json!({ "why": "  deux\nlignes " })).as_deref(), Some("deux lignes"));
        assert_eq!(why_of(&json!({ "why": 3 })), None);
        let long = line(Some(&"é".repeat(300)), None);
        assert_eq!(long.chars().count(), "Agent non lancé : ".chars().count() + 200);
        assert!(long.ends_with('…'));
    }
}
