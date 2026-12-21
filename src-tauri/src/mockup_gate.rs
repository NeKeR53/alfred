//! Pas de page sans maquette acceptée : `place_page` attend que l’utilisateur ait vu la maquette et dit oui.
//!
//! Pourquoi : les guides le demandaient déjà, mais l’agent codait sans rien montrer (signalé par Alexandre le
//! 16 décembre 2026). Une règle écrite ne suffit pas, comme pour `verify` (`verify_gate.rs`). `alfred mockup` note la
//! maquette montrée (`shown`). L’interface rapporte ce que l’utilisateur écrit lui-même (`agents.mockupGate.said`),
//! jamais un message d’Alfred. Le choix « Valider cette maquette » l’accepte ; un accord dit autrement se cite dans
//! `approval`, et doit se trouver dans ses messages. Une nouvelle version de la maquette redemande un accord.
//!
//! Dans la pastille (AP-57), l’utilisateur juge l’image même (`ask_user`, `show.image`) : son accord vaut pour la
//! maquette de cette image (`judged_by_image`), où que l’agent qui pose la question travaille.
//!
//! Personne ne répond dans une tâche déléguée ou une conversation lancée par une page : le verrou ne s’applique pas
//! tant que l’utilisateur n’y a rien écrit. Exception : Builder, à qui Alfred confie une page. Sa maquette et l’accord
//! se gardent dans la conversation d’Alfred, où l’utilisateur répond.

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

/// Refuse `place_page` sans maquette acceptée. `mockup` : le titre de la maquette, s’il n’est pas celui de la page (un
/// panneau montré avec sa page). `approval` : les mots de l’utilisateur qui valent accord.
pub fn require(state: &AppState, conversation: &str, page: &str, mockup: Option<&str>, approval: Option<&str>) -> AppResult<()> {
    let judged = judged_in(state, conversation);
    let refused = require_in(state, &judged, judged != conversation, page, mockup, approval);
    // L’utilisateur a pu répondre dans le fil de Builder plutôt qu’à Alfred.
    let answered_there = |gate: &mut Gate| gate.present && gate.mockups.iter().any(|found| same(&found.title, mockup.unwrap_or(page)));
    if refused.is_err() && judged != conversation && with_gate(state, conversation, answered_there)? && require_in(state, conversation, true, page, mockup, approval).is_ok() {
        return Ok(());
    }
    refused
}

fn require_in(state: &AppState, conversation: &str, entrusted: bool, page: &str, mockup: Option<&str>, approval: Option<&str>) -> AppResult<()> {
    let unattended = crate::agents::delegation::runs_for_another(state, conversation);
    let title = mockup.unwrap_or(page);
    let approval = approval.map(normal).filter(|words| !words.is_empty());
    with_gate(state, conversation, |gate| {
        if unattended && !gate.present {
            return Ok(());
        }
        let ask = if entrusted {
            "rends `needs_information` avec le chemin de l’image dans `summary` : Alfred la montre à l’utilisateur, puis te relance avec sa réponse".to_string()
        } else {
            format!("demande « {APPROVE} » ou « {REWORK} » (`alfred-question`), et termine ton tour")
        };
        let Some(found) = gate.mockups.iter_mut().find(|found| same(&found.title, title)) else {
            return Err(AppError::new(format!(
                "Page non créée : l’utilisateur n’a pas vu de maquette « {title} ». Montre-la (`alfred mockup \"{title}\" --code -`), {ask}. Si une autre maquette la montre déjà : `--mockup \"<titre de la maquette>\"`."
            )));
        };
        if !found.accepted {
            found.accepted = approval.is_some_and(|quoted| found.words.iter().any(|words| words.contains(&quoted)));
        }
        if found.accepted {
            return Ok(());
        }
        Err(AppError::new(format!(
            "Page non créée : la maquette « {title} » n’est pas acceptée. Avec l’utilisateur, {ask}. S’il a déjà dit oui autrement, cite ses mots exacts : `--approval \"…\"`."
        )))
    })?
}

fn same(a: &str, b: &str) -> bool {
    crate::space::slug(a) == crate::space::slug(b)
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
        crate::agent_requests::said(&conversation, &text);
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

    fn refused(state: &AppState, page: &str) -> String {
        require(state, "c", page, None, None).unwrap_err().message
    }

    #[test]
    fn une_page_attend_sa_maquette_puis_l_accord() {
        let (state, _dir) = crate::clients::testing::test_state();
        let message = refused(&state, "Builds");
        assert!(message.contains("alfred mockup \"Builds\"") && message.contains(APPROVE), "{message}");

        // Un oui d’avant la maquette ne vaut rien ; montrée, elle attend encore l’avis.
        said(&state, "c", "Valider cette maquette").unwrap();
        shown(&state, "c", "Builds", None).unwrap();
        assert!(refused(&state, "Builds").contains("n’est pas acceptée"));

        said(&state, "c", "La retravailler").unwrap();
        assert!(refused(&state, "Builds").contains("n’est pas acceptée"));

        said(&state, "c", "Valider cette maquette (recommandé)").unwrap();
        require(&state, "c", "Builds", None, None).unwrap();
        // Le panneau montré avec la page passe par la même maquette ; une autre page, non.
        require(&state, "c", "Détail d’un build", Some("Builds"), None).unwrap();
        assert!(refused(&state, "Factures").contains("« Factures »"));

        // Une nouvelle version redemande l’accord.
        shown(&state, "c", "Builds", None).unwrap();
        assert!(refused(&state, "Builds").contains("n’est pas acceptée"));
    }

    #[test]
    fn un_accord_dit_autrement_se_cite_mot_pour_mot() {
        let (state, _dir) = crate::clients::testing::test_state();
        shown(&state, "c", "Builds", None).unwrap();
        assert!(require(&state, "c", "Builds", None, Some("oui vas-y")).is_err(), "l’utilisateur n’a rien dit");
        said(&state, "c", "Oui,  vas-y comme ça").unwrap();
        assert!(require(&state, "c", "Builds", None, None).is_err());
        assert!(require(&state, "c", "Builds", None, Some("c’est parfait")).is_err());
        require(&state, "c", "Builds", None, Some("oui, vas-y")).unwrap();
    }

    /// Alfred confie une page à Builder : la maquette de Builder attend l’accord donné dans la conversation d’Alfred.
    #[test]
    fn la_maquette_de_builder_attend_l_accord_donne_a_alfred() {
        let (state, _dir) = crate::clients::testing::test_state();
        crate::agents::delegation::test_entrust(&state, "alfred", "builder-1");
        crate::agent_roster::bind_for_test(&state, "builder-1", crate::agent_roster::BUILDER);
        said(&state, "alfred", "Crée une page Builds").unwrap();
        let refusal = || require(&state, "builder-1", "Builds", None, None).unwrap_err().message;
        assert!(refusal().contains("needs_information"), "{}", refusal());
        shown(&state, "builder-1", "Builds", None).unwrap();
        assert!(refusal().contains("n’est pas acceptée"));
        said(&state, "alfred", APPROVE).unwrap();
        require(&state, "builder-1", "Builds", None, None).unwrap();
    }

    /// L’accord peut aussi se donner dans le fil de Builder, pendant la mission ou après (AP-46).
    #[test]
    fn l_accord_se_donne_aussi_dans_le_fil_de_builder() {
        let (state, _dir) = crate::clients::testing::test_state();
        crate::agents::delegation::test_entrust(&state, "alfred", "builder-1");
        crate::agent_roster::bind_for_test(&state, "builder-1", crate::agent_roster::BUILDER);
        said(&state, "alfred", "Crée une page Builds").unwrap();
        shown(&state, "builder-1", "Builds", None).unwrap();
        assert!(require(&state, "builder-1", "Builds", None, None).is_err());
        said(&state, "builder-1", APPROVE).unwrap();
        require(&state, "builder-1", "Builds", None, None).unwrap();
    }

    /// AP-57 : l’accord donné sur l’image, dans la pastille, vaut pour sa maquette seule, sans autre mot.
    #[test]
    fn l_image_jugee_dans_la_pastille_accepte_sa_maquette() {
        let (state, _dir) = crate::clients::testing::test_state();
        let (one, two) = (Path::new("/tmp/captures/capture-1.png"), Path::new("/tmp/captures/capture-2.png"));
        crate::agents::delegation::test_entrust(&state, "alfred", "builder-1");
        crate::agent_roster::bind_for_test(&state, "builder-1", crate::agent_roster::BUILDER);
        said(&state, "alfred", "Crée une page Builds").unwrap();
        shown(&state, "builder-1", "Builds", Some(one)).unwrap();
        shown(&state, "builder-1", "Factures", Some(two)).unwrap();
        assert_eq!(title_of_image(&state, one).unwrap().as_deref(), Some("Builds"));
        assert_eq!(title_of_image(&state, Path::new("/ailleurs/capture-1.png")).unwrap(), None);
        judged_by_image(&state, one, true).unwrap();
        require(&state, "builder-1", "Builds", None, None).unwrap();
        assert!(require(&state, "builder-1", "Factures", None, None).is_err(), "l’autre maquette attend encore");
        judged_by_image(&state, one, false).unwrap();
        assert!(require(&state, "builder-1", "Builds", None, None).is_err());

        // Une nouvelle version : l’accord donné sur l’ancienne image ne vaut plus rien.
        shown(&state, "builder-1", "Builds", Some(Path::new("/tmp/captures/capture-3.png"))).unwrap();
        judged_by_image(&state, one, true).unwrap();
        assert!(require(&state, "builder-1", "Builds", None, None).is_err());
    }

    #[test]
    fn sans_personne_pour_repondre_la_page_se_place() {
        let (state, _dir) = crate::clients::testing::test_state();
        let scope = crate::app_db::AgentScope { module: "ventes".into(), ..Default::default() };
        crate::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "c", &scope).unwrap();
        require(&state, "c", "Builds", None, None).unwrap();
        // L’utilisateur y écrit : il peut répondre, le verrou s’applique.
        said(&state, "c", "Ajoute une page Builds").unwrap();
        assert!(refused(&state, "Builds").contains("alfred mockup"));
        forget(&state.app_db.lock().unwrap(), "c").unwrap();
        require(&state, "c", "Builds", None, None).unwrap();
    }
}
