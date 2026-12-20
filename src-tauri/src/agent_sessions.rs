//! Sessions derrière le fil d’un agent (AP-15, `docs/agents-et-pastille.md`).
//!
//! Chaque agent a un seul fil avec l’utilisateur. La coquille, qui fait tourner les sessions des harnais, en ouvre une
//! neuve quand le dernier échange est trop ancien, quand la session devient trop longue, ou quand l’agent le demande
//! par `fresh_start` (un sujet nouveau). Le cœur tient ce qui touche le disque et la mémoire :
//!
//! - **Résumés** : `<carnet de l’agent>/sessions.md` (AP-9), une entrée par session fermée (`## <date> — <raison>`), les
//!   40 dernières gardées. `fresh_start` y écrit le résumé de l’agent ; la coquille, le relevé d’une session périmée
//!   ou trop longue (`roster.session.close`).
//! - **Reprise** (`roster.session.brief`) : ce que reçoit la session neuve. Les deux derniers résumés et les passages de
//!   la mémoire commune qui répondent à la nouvelle demande, bornés ; jamais l’ancienne conversation. La mémoire a 3 s :
//!   au-delà, la session part sans elle (le message n’attend pas une recherche lente).
//! - **Signal** : `fresh_start` émet `agent:fresh-start` ; la coquille ouvre la session neuve au message suivant.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

/// Note du carnet qui garde les résumés des sessions.
pub const SESSIONS_NOTE: &str = "sessions.md";
/// Événement vers la coquille : l’agent veut repartir d’une session neuve.
pub const FRESH_START_EVENT: &str = "agent:fresh-start";
/// Sujet d’une session neuve, comme le titre d’un repère du fil.
const MAX_REASON: usize = 120;
/// Résumé ou relevé d’une session.
const MAX_SUMMARY: usize = 4_000;
/// Entrées gardées dans `sessions.md` : les plus anciennes partent.
const KEPT_ENTRIES: usize = 40;
/// Résumés repris par une session neuve, et leur taille totale (caractères).
const BRIEF_ENTRIES: usize = 2;
const BRIEF_SUMMARIES: usize = 6_000;
/// Passages de la mémoire commune repris, et leur taille totale (caractères).
const MEMORY_HITS: usize = 5;
const BRIEF_MEMORY: usize = 3_000;
/// Temps laissé à la recherche dans la mémoire pour une reprise : au-delà, la session part sans.
const MEMORY_DEADLINE: Duration = Duration::from_secs(3);

fn sessions_note(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    let space = state.space()?;
    let agent = crate::agent_roster::agent_of(state, conversation);
    Ok(crate::agent_roster::notebook_dir(&space, &agent).join(SESSIONS_NOTE))
}

fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// Entrées de `sessions.md`, de la plus ancienne à la plus récente ; chacune commence par son titre `## `.
fn entries(content: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in content.lines() {
        if line.starts_with("## ") || found.is_empty() {
            found.push(String::new());
        }
        let last = found.last_mut().expect("une entrée au moins");
        last.push_str(line);
        last.push('\n');
    }
    found.into_iter().map(|entry| entry.trim().to_string()).filter(|entry| entry.starts_with("## ")).collect()
}

/// Ajoute une entrée datée à `sessions.md` et ne garde que les 40 dernières.
fn record(path: &Path, reason: &str, text: &str) -> AppResult<()> {
    let before = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    let when = chrono::Local::now().format("%Y-%m-%d %H:%M");
    let mut all = entries(&before);
    all.push(format!("## {when} — {}\n\n{}", cut(reason, MAX_REASON), cut(text, MAX_SUMMARY)));
    let start = all.len().saturating_sub(KEPT_ENTRIES);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, format!("{}\n", all[start..].join("\n\n")))?;
    Ok(())
}

fn reason_of(args: &Value) -> AppResult<String> {
    let reason = arg::<String>(args, "reason")?.replace('\n', " ").trim().to_string();
    if reason.is_empty() {
        return Err(AppError::new("Donne le sujet de la session neuve en quelques mots (`reason`)."));
    }
    if reason.chars().count() > MAX_REASON {
        return Err(AppError::new(format!("Sujet trop long : {MAX_REASON} caractères au plus.")));
    }
    Ok(reason)
}

/// Outil `fresh_start` : l’agent juge que la demande ouvre un sujet nouveau. Son résumé de ce qui précède va dans son
/// carnet ; la coquille ouvre une session neuve au message suivant.
pub fn fresh_start(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let reason = reason_of(args)?;
    let summary = opt_arg::<String>(args, "summary")?.map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
    if let Some(summary) = &summary {
        if summary.chars().count() > MAX_SUMMARY {
            return Err(AppError::new(format!("Résumé trop long : {MAX_SUMMARY} caractères au plus.")));
        }
        record(&sessions_note(state, conversation)?, &reason, summary)?;
    }
    state.emit(FRESH_START_EVENT, json!({ "conversation": conversation, "reason": reason, "summarized": summary.is_some() }));
    Ok(json!({
        "saved": summary.is_some(),
        "next": "C’est noté : la prochaine demande partira dans une session neuve, avec ce résumé et ta mémoire. Réponds maintenant à la demande en cours.",
    }))
}

/// `roster.session.close` : relevé d’une session fermée par la coquille (périmée ou trop longue), écrit dans le carnet
/// de l’agent de la conversation.
fn close(state: &AppState, args: &Value) -> AppResult<Value> {
    let conversation: String = arg(args, "conversation")?;
    let reason = reason_of(args)?;
    let digest: String = arg(args, "digest")?;
    if digest.trim().is_empty() {
        return Ok(json!({ "saved": false }));
    }
    record(&sessions_note(state, &conversation)?, &reason, &digest)?;
    Ok(json!({ "saved": true }))
}

/// Passages de la mémoire commune qui répondent à la demande, en lignes courtes.
fn memory_lines(state: &AppState, request: &str) -> AppResult<Option<String>> {
    if request.trim().is_empty() {
        return Ok(None);
    }
    let found = crate::memory::search(state, &json!({ "query": cut(request, 500), "limit": MEMORY_HITS }))?;
    let lines: Vec<String> = found["hits"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MEMORY_HITS)
        .map(|hit| {
            let title = hit["title"].as_str().or_else(|| hit["path"].as_str()).unwrap_or_default();
            let path = hit["path"].as_str().unwrap_or_default();
            let excerpt = hit["excerpt"].as_str().or_else(|| hit["snippet"].as_str()).or_else(|| hit["text"].as_str()).unwrap_or_default();
            format!("- {} ({path}) : {}", cut(title, 80), cut(&excerpt.replace('\n', " "), 400))
        })
        .collect();
    Ok((!lines.is_empty()).then(|| cut(&lines.join("\n"), BRIEF_MEMORY)))
}

/// Les deux derniers résumés du carnet, le plus récent gardé d’abord quand la limite coupe.
fn summaries(state: &AppState, conversation: &str) -> AppResult<Option<String>> {
    let content = match std::fs::read_to_string(sessions_note(state, conversation)?) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let all = entries(&content);
    let recent = &all[all.len().saturating_sub(BRIEF_ENTRIES)..];
    if recent.is_empty() {
        return Ok(None);
    }
    let mut kept: Vec<String> = Vec::new();
    let mut room = BRIEF_SUMMARIES;
    for entry in recent.iter().rev() {
        if room < 200 {
            break;
        }
        let part = cut(entry, room);
        room = room.saturating_sub(part.chars().count());
        kept.insert(0, part);
    }
    Ok(Some(kept.join("\n\n")))
}

/// `roster.session.brief` : ce que reçoit la session neuve du fil. Une panne de la mémoire ou du carnet ne bloque pas
/// la session : elle part sans, et la raison est rendue. `search` : la recherche dans la mémoire, bornée par `deadline`.
async fn brief<F>(state: &Arc<AppState>, args: &Value, deadline: Duration, search: F) -> AppResult<Value>
where
    F: FnOnce(&AppState, &str) -> AppResult<Option<String>> + Send + 'static,
{
    let conversation: String = arg(args, "conversation")?;
    let request = opt_arg::<String>(args, "request")?.unwrap_or_default();
    let mut errors: Vec<String> = Vec::new();
    let worker = state.clone();
    let summaries = match crate::vault::blocking(move || summaries(&worker, &conversation)).await {
        Ok(found) => found,
        Err(error) => {
            errors.push(error.message);
            None
        }
    };
    let worker = state.clone();
    // La recherche continue seule si le délai passe : elle ne retient plus la session.
    let searching = tokio::task::spawn_blocking(move || search(&worker, &request));
    let memory = match tokio::time::timeout(deadline, searching).await {
        Ok(Ok(Ok(lines))) => lines,
        Ok(Ok(Err(error))) => {
            errors.push(error.message);
            None
        }
        Ok(Err(_)) => {
            errors.push(AppError::new("La recherche dans la mémoire s’est arrêtée.").message);
            None
        }
        Err(_) => {
            errors.push(AppError::new("La mémoire n’a pas répondu à temps : la session part sans elle.").message);
            None
        }
    };
    Ok(json!({ "summaries": summaries, "memory": memory, "errors": errors }))
}

// ---------------------------------------------------------------------------------------------------------------
// Outil et commandes
// ---------------------------------------------------------------------------------------------------------------

/// `fresh_start`, pour une conversation ouverte par l’utilisateur ou par un agent ; pas pour une tâche déléguée, qui
/// n’a pas de fil.
pub fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    if crate::agents::delegation::runs_for_another(state, conversation) {
        return Vec::new();
    }
    vec![json!({
        "name": "fresh_start",
        "description": "Tu as un seul fil avec l’utilisateur ; Alfred change de session derrière lui. Quand une demande ouvre un sujet sans lien avec ce qui précède, appelle `fresh_start` avec `reason` (le sujet nouveau, en quelques mots) et `summary` (ce qui précède, utile plus tard : décisions, faits, ce qui reste à faire ; 4 000 caractères au plus). Le résumé va dans ton carnet (`sessions.md`) ; la demande suivante partira dans une session neuve avec ce résumé et ta mémoire, sans l’ancienne conversation. Réponds ensuite à la demande en cours.",
        "group": "agents",
        "inputSchema": {
            "type": "object",
            "properties": { "reason": { "type": "string" }, "summary": { "type": "string" } },
            "required": ["reason"],
        },
    })]
}

/// Appel de `fresh_start` ; `None` pour un autre outil.
pub fn call(state: &AppState, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    (name == "fresh_start").then(|| fresh_start(state, conversation, args))
}

const COMMANDS: [&str; 2] = ["roster.session.brief", "roster.session.close"];

/// Disque et mémoire : hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    if command == "roster.session.brief" {
        return Some(brief(state, args, MEMORY_DEADLINE, memory_lines).await);
    }
    let (worker, args) = (state.clone(), args.clone());
    Some(crate::vault::blocking(move || close(&worker, &args)).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    /// La reprise avec la vraie recherche dans la mémoire, et le délai des sessions.
    fn brief_now(state: &Arc<AppState>, args: Value) -> Value {
        tokio::runtime::Runtime::new().unwrap().block_on(brief(state, &args, MEMORY_DEADLINE, memory_lines)).unwrap()
    }

    fn veille(state: &AppState) -> String {
        let saved = crate::agent_roster::save_by_user(state, &json!({ "name": "Veille", "mission": "Suit les relances clients." })).unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        crate::agent_roster::bind(state, "c-veille", &id).unwrap();
        id
    }

    #[test]
    fn fresh_start_writes_the_summary_in_the_notebook_then_the_brief_reads_it_back() {
        let (state, _dir) = test_state();
        veille(&state);
        let done = fresh_start(&state, "c-veille", &json!({ "reason": "Budget 2027", "summary": "Relances Durand faites ; Martin à rappeler lundi." })).unwrap();
        assert_eq!(done["saved"], true);
        let note = sessions_note(&state, "c-veille").unwrap();
        let written = std::fs::read_to_string(&note).unwrap();
        assert!(written.starts_with("## ") && written.contains("Budget 2027") && written.contains("Martin à rappeler lundi."), "{written}");
        // Le carnet est celui de l’agent : Alfred ne le lit pas.
        assert!(!sessions_note(&state, "c-alfred").unwrap().exists());
        let brief = brief_now(&state, json!({ "conversation": "c-veille", "request": "Où en est le budget ?" }));
        assert!(brief["summaries"].as_str().unwrap().contains("Martin à rappeler lundi."));
        assert_eq!(brief["errors"], json!([]));
    }

    #[test]
    fn the_brief_keeps_only_the_two_last_summaries_never_the_old_conversation() {
        let (state, _dir) = test_state();
        veille(&state);
        for index in 0..5 {
            close(&state, &json!({ "conversation": "c-veille", "reason": format!("Session {index}"), "digest": format!("Relevé {index}") })).unwrap();
        }
        let brief = brief_now(&state, json!({ "conversation": "c-veille", "request": "" }));
        let summaries = brief["summaries"].as_str().unwrap();
        assert!(summaries.contains("Relevé 3") && summaries.contains("Relevé 4"), "{summaries}");
        assert!(!summaries.contains("Relevé 2") && !summaries.contains("Relevé 0"), "{summaries}");
        // Un long relevé est borné : la session neuve ne reçoit jamais une conversation entière.
        close(&state, &json!({ "conversation": "c-veille", "reason": "Longue", "digest": "x".repeat(50_000) })).unwrap();
        let brief = brief_now(&state, json!({ "conversation": "c-veille" }));
        assert!(brief["summaries"].as_str().unwrap().chars().count() <= BRIEF_SUMMARIES + 10);
    }

    #[tokio::test]
    async fn a_slow_memory_never_holds_the_new_session_back() {
        let (state, _dir) = test_state();
        veille(&state);
        close(&state, &json!({ "conversation": "c-veille", "reason": "Relances", "digest": "Durand relancé." })).unwrap();
        let slow = |_: &AppState, _: &str| -> AppResult<Option<String>> {
            std::thread::sleep(Duration::from_secs(2));
            Ok(Some("trop tard".into()))
        };
        let started = std::time::Instant::now();
        let args = json!({ "conversation": "c-veille", "request": "Et Durand ?" });
        let brief = brief(&state, &args, Duration::from_millis(50), slow).await.unwrap();
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        // Les résumés du carnet arrivent quand même ; la mémoire manque, et la raison est rendue.
        assert!(brief["summaries"].as_str().unwrap().contains("Durand relancé."));
        assert_eq!(brief["memory"], Value::Null);
        assert!(brief["errors"][0].as_str().unwrap().contains("à temps"), "{brief}");
        // Une mémoire en panne : même chose, avec sa raison.
        let broken = |_: &AppState, _: &str| -> AppResult<Option<String>> { Err(AppError::new("Index de la mémoire illisible.")) };
        let brief = super::brief(&state, &args, MEMORY_DEADLINE, broken).await.unwrap();
        assert_eq!(brief["errors"], json!(["Index de la mémoire illisible."]));
        assert!(brief["summaries"].is_string());
    }

    #[test]
    fn the_notebook_keeps_the_forty_last_sessions() {
        let (state, _dir) = test_state();
        veille(&state);
        for index in 0..45 {
            close(&state, &json!({ "conversation": "c-veille", "reason": format!("S{index}"), "digest": "Relevé." })).unwrap();
        }
        let written = std::fs::read_to_string(sessions_note(&state, "c-veille").unwrap()).unwrap();
        assert_eq!(entries(&written).len(), KEPT_ENTRIES);
        assert!(!written.contains("— S4\n") && written.contains("— S44"));
    }

    #[test]
    fn fresh_start_wants_a_short_subject_and_a_bounded_summary() {
        let (state, _dir) = test_state();
        veille(&state);
        assert!(fresh_start(&state, "c-veille", &json!({ "reason": "  " })).is_err());
        assert!(fresh_start(&state, "c-veille", &json!({ "reason": "x".repeat(121) })).is_err());
        assert!(fresh_start(&state, "c-veille", &json!({ "reason": "Sujet", "summary": "y".repeat(4_001) })).is_err());
        // Sans résumé : rien n’est écrit, la session neuve part quand même.
        assert_eq!(fresh_start(&state, "c-veille", &json!({ "reason": "Sujet" })).unwrap()["saved"], false);
        assert!(!sessions_note(&state, "c-veille").unwrap().exists());
    }

    #[test]
    fn fresh_start_is_offered_to_the_thread_and_answers_only_its_name() {
        let (state, _dir) = test_state();
        assert_eq!(tools(&state, "c-alfred")[0]["name"], "fresh_start");
        assert!(call(&state, "c-alfred", "notebook_read", &json!({})).is_none());
        assert!(call(&state, "c-alfred", "fresh_start", &json!({ "reason": "Nouveau sujet" })).unwrap().is_ok());
    }
}
