//! Les autorisations qui valent pour un agent : mode de sa fiche, de son fil, d’Alfred ; micro.

use serde_json::{json, Value};

use super::card::{lock_db, find};
use crate::agents::api::built_in_id;
use crate::kernel::state::AppState;
use crate::agents::adapters::agent_roster_store as store;

/// Le script gardé de cet agent tourne-t-il en « Ne jamais demander » dans un passage ? Oui si c’est le mode d’Alfred, ou
/// celui du fil de l’agent : ce qui marche à l’essai dans son fil marche aussi dans l’automatisation (AP-99). Une fiche avec ses
/// autorisations décide seule, comme pour tout passage (AP-100).
pub fn passage_is_free(state: &AppState, agent: &str) -> bool {
    if let Some(card) = card_autonomy(state, agent) {
        return card == "auto";
    }
    let own = || -> Option<String> {
        let space = state.space().ok()?;
        store::thread_autonomy(&*lock_db(state).ok()?, &space.root.to_string_lossy(), agent).ok().flatten()
    };
    default_autonomy(state) == "auto" || own().as_deref() == Some("auto")
}

/// Mode d’Alfred, donc de tout agent dont la fiche n’en dit pas (AP-68, AP-100) : celui de son fil, sinon celui d’une conversation neuve (`agents.defaults`,
/// réglage de la coquille). Une limite posée sur le seul fil d’Alfred ne vaut pas pour les autres. Même règle dans
/// `alfredAutonomy` (`threadActions.ts`).
pub fn default_autonomy(state: &AppState) -> String {
    let thread: Option<String> = state.space().ok().and_then(|space| {
        let db = lock_db(state).ok()?;
        store::alfred_thread_autonomy(&db, &space.root.to_string_lossy()).ok().flatten()
    });
    if let Some(thread) = thread.filter(|mode| matches!(mode.as_str(), "ask" | "auto")) {
        return thread;
    }
    let saved = lock_db(state).ok().and_then(|db| crate::kernel::app_db::get_setting(&db, "agents.defaults").ok().flatten());
    saved.and_then(|saved| saved["autonomy"].as_str().map(str::to_owned)).unwrap_or_else(|| "ask".into())
}

/// Nom d’un mode de permission, comme sur l’écran ; `None` : mode inconnu.
pub(super) fn mode_label(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "ask" => crate::kernel::i18n::fr("Demander hors de ses dossiers"),
        "auto" => crate::kernel::i18n::fr("Ne jamais demander"),
        "strict" => crate::kernel::i18n::fr("Toujours demander"),
        "workspace" => crate::kernel::i18n::fr("Seulement dans son dossier"),
        _ => return None,
    })
}

/// « Autorisations » de la fiche (AP-100) ; `None` : celles d’Alfred.
pub fn card_autonomy(state: &AppState, agent: &str) -> Option<String> {
    find(state, agent).ok().flatten()?.definition.autonomy.filter(|mode| mode_label(mode).is_some())
}

/// Mode appliqué dans une conversation enregistrée : celui choisi sous sa saisie, sinon celui de la fiche de son agent,
/// sinon le sien. Une page, un module, un passage et un délégué gardent le leur. Même règle dans `appliedAutonomy`
/// (`src/features/agent/autonomy.ts`).
pub fn applied_autonomy(state: &AppState, conversation: &Value) -> Option<String> {
    let own = conversation["autonomyOwn"] == json!(true) || ["origin", "module", "parent"].iter().any(|key| !conversation[*key].is_null());
    let agent = conversation["agent"].as_str().filter(|_| !own);
    agent.and_then(|agent| card_autonomy(state, agent)).or_else(|| conversation["autonomy"].as_str().map(str::to_owned))
}

/// Accès au micro d’un agent, la seule permission qu’Alfred garde : Alfred et Builder, et une fiche qui le donne.
pub fn microphone(state: &AppState, agent: &str) -> bool {
    built_in_id(agent) || find(state, agent).ok().flatten().is_some_and(|found| found.definition.microphone == Some(true))
}
