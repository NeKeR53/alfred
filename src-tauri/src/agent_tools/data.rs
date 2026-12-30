//! Base de l’espace, attente d’un événement et Journal.

use super::*;

pub(super) fn tools() -> Vec<Value> {
    vec![
        tool(
            "db_schema",
            "Tables de la base de l’espace de travail, leurs colonnes et leur nombre de lignes.",
            json!({ "module": { "type": "string" } }),
            &[],
        ),
        tool(
            "db_query",
            "Exécute une requête SQL (lecture ou écriture de lignes) sur les tables d’un module. La structure se modifie par un fichier de migration `modules/<module>/migrations/NNNN_nom.sql`, puis `check`.",
            json!({
                "module": { "type": "string" },
                "sql": { "type": "string" },
                "params": { "type": "array", "description": "Valeurs des paramètres `?1`, `?2`…" },
            }),
            &["module", "sql"],
        ),
        tool(
            "wait_for_event",
            "Attend un événement de module (« module/evenement », par exemple la fin d’une CI) : quand il arrive, ou à l’échéance, Alfred dépose son contenu dans cette conversation et te relance, même après un redémarrage. Termine ton tour après l’avoir posé. `match` filtre le contenu (chaque clé doit valoir la même chose).",
            json!({
                "event": { "type": "string", "description": "« module/evenement »." },
                "match": { "type": "object" },
                "timeoutMinutes": { "type": "integer", "minimum": 1, "maximum": 10080, "description": "Échéance, 60 par défaut." },
                "label": { "type": "string", "description": "Ce que tu attends, montré à l’utilisateur." },
            }),
            &["event"],
        ),
        tool(
            "cancel_wait",
            "Annule un suivi posé par `wait_for_event` dans cette conversation.",
            json!({ "id": { "type": "string" } }),
            &["id"],
        ),
        tool(
            "read_journal",
            "Dernières exécutions enregistrées : fonctions, webhooks, requêtes des clients, appels IA, avec leur durée et leur erreur éventuelle.",
            json!({
                "kind": { "enum": ["function", "webhook", "client", "ai", "schedule", "automation", "job", "event", "command", "agent"] },
                "limit": { "type": "integer", "minimum": 1, "maximum": 200 },
            }),
            &[],
        ),
    ]
}

pub(super) fn call(call: Call<'_>) -> Option<Run<'_>> {
    let Call { state, space, conversation, args, .. } = call;
    Some(match call.name {
        "db_schema" => Box::pin(async move {
            let module: Option<String> = opt_arg(args, "module")?;
            space_db::schema(space, module.as_deref())
        }),
        "db_query" => Box::pin(db_query(call)),
        "wait_for_event" => Box::pin(async move {
            let watch = crate::agents::watches::create(state, conversation, args)?;
            Ok(json!({
                "watch": watch,
                "next": "Le suivi est posé : termine ton tour. Alfred te relancera avec le contenu de l’événement, ou à l’échéance.",
            }))
        }),
        "cancel_wait" => Box::pin(async move {
            crate::agents::watches::cancel(state, &arg::<String>(args, "id")?, Some(conversation))?;
            Ok(json!({ "cancelled": true }))
        }),
        "read_journal" => Box::pin(async move {
            functions::handle(state, "journal.list", args)
                .await
                .unwrap_or_else(|| Err(AppError::new("Journal indisponible.")))
        }),
        _ => return None,
    })
}

async fn db_query(call: Call<'_>) -> AppResult<Value> {
    let Call { space, args, .. } = call;
    let module: String = arg(args, "module")?;
    let sql: String = arg(args, "sql")?;
    space.module(&module)?;
    let parameters: Vec<rusqlite::types::Value> = args
        .get("params")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .map(|value| match value {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Bool(flag) => rusqlite::types::Value::Integer(i64::from(*flag)),
                    Value::Number(number) => number
                        .as_i64()
                        .map(rusqlite::types::Value::Integer)
                        .unwrap_or_else(|| rusqlite::types::Value::Real(number.as_f64().unwrap_or_default())),
                    Value::String(text) => rusqlite::types::Value::Text(text.clone()),
                    other => rusqlite::types::Value::Text(other.to_string()),
                })
                .collect()
        })
        .unwrap_or_default();
    // Sans durée limite : le harnais décide. Sa commande abandonnée, la requête s’arrête avec elle.
    let request = space_db::Request { module, actor: "agent".into(), sql, parameters, write: true, limit: None };
    space_db::run_watched(space.clone(), request).await
}
