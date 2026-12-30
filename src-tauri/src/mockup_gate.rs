//! Maquettes montrées et leur avis. `alfred mockup` note la maquette montrée (`shown`) ; l’interface rapporte ce que
//! l’utilisateur écrit lui-même (`agents.mockupGate.said`). Le choix « Valider cette maquette » l’accepte ; une nouvelle
//! version redemande un avis.
//!
//! Ce n’est plus un verrou : `place_page` ne refuse plus une page sans maquette acceptée (garde-fous d’Alfred retirés le
//! 2026-12-22, `docs/garde-fous.md`). Montrer la maquette d’abord reste la consigne des guides.
//!
//! Dans la pastille (AP-57), l’utilisateur juge l’image même (`ask_user`, `show.image`) : son accord vaut pour la
//! maquette de cette image (`judged_by_image`), où que l’agent qui pose la question travaille.
//!
//! Builder, à qui Alfred confie une page : sa maquette et l’avis se gardent dans la conversation d’Alfred, où
//! l’utilisateur répond.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{arg, AppError, AppResult};
use crate::state::AppState;

/// Les deux choix de la carte de validation (PLACEMENT.md, section 10).
pub const APPROVE: &str = "Valider cette maquette";
pub const REWORK: &str = "La retravailler";

const MAX_MOCKUPS: usize = 20;
const MAX_WORDS: usize = 20;

#[derive(Serialize, Deserialize, Default)]
struct Gate {
    /// L’utilisateur a écrit dans cette conversation : il peut répondre.
    present: bool,
    /// Maquettes montrées, la dernière à la fin.
    mockups: Vec<Mockup>,
}

#[derive(Serialize, Deserialize)]
struct Mockup {
    title: String,
    accepted: bool,
    /// Ce que l’utilisateur a écrit depuis qu’il la voit.
    words: Vec<String>,
    /// Son image sur le disque : la pastille la montre et la juge par elle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<String>,
}

fn with_gate<T>(state: &AppState, conversation: &str, change: impl FnOnce(&mut Gate) -> T) -> AppResult<T> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let text: Option<String> = db
        .query_row("SELECT data FROM mockup_gates WHERE conversation = ?1", params![conversation], |row| row.get(0))
        .optional()?;
    // Un état abîmé n’est pas un état neuf : il ferait oublier les maquettes validées, puis serait écrasé.
    let mut gate: Gate = text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default();
    let result = change(&mut gate);
    db.execute(
        "INSERT INTO mockup_gates (conversation, data) VALUES (?1, ?2) ON CONFLICT (conversation) DO UPDATE SET data = excluded.data",
        params![conversation, serde_json::to_string(&gate)?],
    )?;
    Ok(result)
}

/// Conversation où l’utilisateur juge la maquette : celle d’Alfred quand il a confié la page à Builder.
fn judged_in(state: &AppState, conversation: &str) -> String {
    use crate::agents::delegation;
    if crate::agent_roster::agent_of(state, conversation) != crate::agent_roster::BUILDER {
        return conversation.to_string();
    }
    delegation::coordinator_of(state, conversation)
        .filter(|coordinator| !delegation::runs_for_another(state, coordinator))
        .unwrap_or_else(|| conversation.to_string())
}

/// Où se note une maquette ou un mot de l’utilisateur : là où il la juge, et la conversation même. Builder mène la
/// mission dans son fil (AP-46), où l’utilisateur peut aussi répondre.
fn noted_in(state: &AppState, conversation: &str) -> Vec<String> {
    let judged = judged_in(state, conversation);
    if judged == conversation { vec![judged] } else { vec![judged, conversation.to_string()] }
}

/// La conversation part avec ses maquettes.
pub fn forget(db: &Connection, conversation: &str) -> AppResult<()> {
    db.execute("DELETE FROM mockup_gates WHERE conversation = ?1", params![conversation])?;
    Ok(())
}

/// Une maquette sans défaut vient d’être montrée : elle attend l’avis de l’utilisateur, même si une version d’avant
/// avait son accord.
pub fn shown(state: &AppState, conversation: &str, title: &str, capture: Option<&Path>) -> AppResult<()> {
    let capture = capture.map(|path| path.to_string_lossy().into_owned());
    for place in noted_in(state, conversation) {
        with_gate(state, &place, |gate| {
            gate.mockups.retain(|mockup| !same(&mockup.title, title));
            gate.mockups.push(Mockup { title: title.to_string(), accepted: false, words: Vec::new(), capture: capture.clone() });
            let extra = gate.mockups.len().saturating_sub(MAX_MOCKUPS);
            gate.mockups.drain(..extra);
        })?;
    }
    Ok(())
}

/// Les conversations dont une maquette attend avec cette image, et son titre. Une version remplacée n’y est plus.
fn holding(state: &AppState, image: &Path) -> AppResult<Vec<(String, String)>> {
    let Some(name) = image.file_name().map(|name| name.to_string_lossy().into_owned()) else { return Ok(Vec::new()) };
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let mut statement = db.prepare("SELECT conversation, data FROM mockup_gates WHERE instr(data, ?1) > 0")?;
    let rows = statement
        .query_map(params![name], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = Vec::new();
    for (conversation, data) in rows {
        let gate: Gate = serde_json::from_str(&data)?;
        if let Some(mockup) = gate.mockups.iter().find(|mockup| mockup.is_image(image)) {
            found.push((conversation, mockup.title.clone()));
        }
    }
    Ok(found)
}

/// Le titre de la maquette que cette image montre, s’il y en a une.
pub fn title_of_image(state: &AppState, image: &Path) -> AppResult<Option<String>> {
    Ok(holding(state, image)?.into_iter().next().map(|(_, title)| title))
}

/// L’utilisateur a jugé cette image dans la pastille : la maquette qu’elle montre est acceptée, ou à retravailler.
pub fn judged_by_image(state: &AppState, image: &Path, accepted: bool) -> AppResult<()> {
    for (conversation, _) in holding(state, image)? {
        with_gate(state, &conversation, |gate| {
            gate.present = true;
            for mockup in gate.mockups.iter_mut().filter(|mockup| mockup.is_image(image)) {
                mockup.accepted = accepted;
            }
        })?;
    }
    Ok(())
}

impl Mockup {
    fn is_image(&self, image: &Path) -> bool {
        self.capture.as_deref().is_some_and(|capture| Path::new(capture) == image)
    }
}

/// L’utilisateur a écrit `text` : un choix de la carte vaut pour la dernière maquette montrée.
pub fn said(state: &AppState, conversation: &str, text: &str) -> AppResult<()> {
    let text = normal(text);
    for place in noted_in(state, conversation) {
        said_in(state, &place, &text)?;
    }
    Ok(())
}

fn said_in(state: &AppState, conversation: &str, text: &str) -> AppResult<()> {
    with_gate(state, conversation, |gate| {
        gate.present = true;
        if text.starts_with(&normal(REWORK)) {
            if let Some(last) = gate.mockups.last_mut() {
                last.accepted = false;
                last.words.clear();
            }
            return;
        }
        if text.starts_with(&normal(APPROVE)) {
            if let Some(last) = gate.mockups.last_mut() {
                last.accepted = true;
            }
            return;
        }
        for mockup in &mut gate.mockups {
            mockup.words.push(text.to_string());
            let extra = mockup.words.len().saturating_sub(MAX_WORDS);
            mockup.words.drain(..extra);
        }
    })
}

fn same(a: &str, b: &str) -> bool {
    crate::space::types::slug(a) == crate::space::types::slug(b)
}

fn normal(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// L’interface appelle `said` pour chaque message que l’utilisateur écrit ou choisit lui-même.
pub async fn handle(state: &std::sync::Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command != "agents.mockupGate.said" {
        return None;
    }
    Some((|| {
        let conversation: String = arg(args, "conversation")?;
        let text: String = arg(args, "text")?;
        // Ce qu’il demande à voir s’ouvre en grand quand l’agent le montre (AP-150).
        crate::pill::request::spoke(state, &conversation, &text);
        said(state, &conversation, &text)?;
        Ok(json!(null))
    })())
}

/// Pour les tests des autres domaines : la maquette de cette page est montrée et acceptée.
#[cfg(test)]
pub fn accept(state: &AppState, conversation: &str, title: &str) {
    shown(state, conversation, title, None).unwrap();
    said(state, conversation, APPROVE).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_etat_abime_est_une_erreur_et_n_est_pas_ecrase() {
        let (state, _dir) = crate::clients::testing::test_state();
        state
            .app_db
            .lock()
            .unwrap()
            .execute("INSERT INTO mockup_gates (conversation, data) VALUES ('c', '{ abîmé')", [])
            .unwrap();
        assert!(shown(&state, "c", "Builds", None).is_err());
        let kept: String =
            state.app_db.lock().unwrap().query_row("SELECT data FROM mockup_gates WHERE conversation = 'c'", [], |row| row.get(0)).unwrap();
        assert_eq!(kept, "{ abîmé");
    }
}
