//! Élargir le métier d’un agent sans toucher à ses droits (AP-85, `docs/agents-et-pastille.md`).
//!
//! Alfred choisit un agent par ce que ses skills savent faire, pas par son nom. Quand la mission est trop étroite (« Mails »,
//! dont le skill lit aussi l’agenda), il l’élargit et renomme la fiche au lieu de créer un doublon. Seuls le nom, la mission
//! et l’icône changent : identifiant, fil, mémoire, automatisations, skills, capacités, dossiers, accords et consignes
//! restent. Aucun droit n’est donné, donc aucune carte. `undo` annule la dernière modification de la fiche, quelle
//! qu’elle soit (`agent_roster/undo.rs`).
//!
//! Pendant une demande comme pendant une mission confiée (garde-fou retiré le 2026-12-22, `docs/garde-fous.md`), sauf
//! en « Accord à chaque action ».

use serde::Serialize;
use serde_json::{json, Value};

use super::card::{built_in, lock_db, usable, write_files, fingerprint, all};
use super::proposals::{checked_mission, checked_name};
use super::icon::icon_names;
use crate::agents::adapters::agent_roster_store::set_approval;
use super::undo;
use crate::agents::api::{Definition, ALFRED, CHANGED};
use crate::functions::api::{Functions, Line};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Ce qu’un élargissement change, et rien d’autre.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Face {
    name: String,
    mission: String,
    icon: Option<String>,
}

impl Face {
    fn of(definition: &Definition) -> Self {
        Self { name: definition.name.clone(), mission: definition.mission.clone(), icon: definition.icon.clone() }
    }

    fn put(&self, definition: &mut Definition) {
        definition.name.clone_from(&self.name);
        definition.mission.clone_from(&self.mission);
        definition.icon.clone_from(&self.icon);
    }
}

/// `widen_agent` : élargit ou renomme ; `undo` annule la dernière modification de la fiche.
pub fn widen(state: &AppState, _conversation: &str, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "id")?;
    if built_in(&id).is_some() {
        return Err(AppError::new("Alfred et Builder sont fournis d’office : leur fiche ne se modifie pas."));
    }
    if opt_arg::<bool>(args, "undo")?.unwrap_or(false) {
        return undo::undo(state, &id);
    }
    let agent = usable(state, &id)?;
    let space = state.space()?;
    let now = Face::of(&agent.definition);
    let next = asked(&agent.definition, args)?;
    if next == now {
        return Ok(json!({ "id": id, "status": "unchanged", "next": "Rien à changer dans la fiche : confie la mission." }));
    }
    let taken = |other: &str| other.to_lowercase() == next.name.to_lowercase();
    if all(state)?.iter().any(|other| other.definition.id != id && (taken(&other.definition.name) || taken(&other.definition.id))) {
        return Err(AppError::new(format!("Un autre agent s’appelle déjà « {} » : choisis un autre nom.", next.name)));
    }
    let mut definition = agent.definition.clone();
    next.put(&mut definition);
    // Relues du disque avec leur dernier saut de ligne, que l’écriture remet.
    let instructions = agent.instructions.trim_end();
    let before = super::undo_log::snapshot(state, &id)?;
    {
        let db = lock_db(state)?;
        write_files(&space, &definition, instructions)?;
        set_approval(&db, &space, &id, Some(&fingerprint(&definition, instructions)), &agent.created_by)?;
    }
    super::undo_log::record(state, &id, before)?;
    let title = if now.name == next.name {
        crate::kernel::i18n::fr(format!("Mission de « {} » changée", next.name))
    } else {
        crate::kernel::i18n::fr(format!("L’agent « {} » s’appelle maintenant « {} »", now.name, next.name))
    };
    state.port::<dyn Functions>().record(state, Line { kind: "agent", subject: &format!("agent:{id}"), ok: true, duration_ms: None, summary: &title, detail: Some(&json!({ "by": ALFRED, "before": now, "after": next })) });
    state.emit(CHANGED, Value::Null);
    state.emit("agent:notice", json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("Ses droits, son fil et ses automatisations ne changent pas.") }));
    Ok(json!({
        "id": id,
        "status": "widened",
        "name": next.name,
        "mission": next.mission,
        "next": format!("Confie maintenant la demande : `alfred send_to_agent --agent {id} \"mission complète\"`. Dans ta réponse, dis ce changement en une phrase, et qu’il s’annule sur demande (`alfred widen_agent --id {id} --undo`)."),
    }))
}

fn asked(definition: &Definition, args: &Value) -> AppResult<Face> {
    let name = checked_name(&opt_arg::<String>(args, "name")?.unwrap_or_else(|| definition.name.clone()))?;
    let mission = checked_mission(&opt_arg::<String>(args, "mission")?.unwrap_or_else(|| definition.mission.clone()))?;
    let mut icon = definition.icon.clone();
    if let Some(wanted) = opt_arg::<String>(args, "icon")? {
        if !icon_names().contains(&wanted.as_str()) {
            return Err(AppError::new(format!("Icône inconnue : choisis parmi {}.", icon_names().join(", "))));
        }
        icon = Some(wanted);
    } else if icon.is_none() {
        // L’icône se lit dans le nom : si le nouveau ne dit rien, celle d’avant est gardée.
        let named = Definition { name: name.clone(), mission: mission.clone(), ..Definition::default() };
        icon = (named.icon() == "bot").then(|| definition.icon().to_string()).filter(|before| before != "bot");
    }
    Ok(Face { name, mission, icon })
}

#[cfg(test)]
mod tests {
    use super::super::{bind, find, list_for_agent, notebook_write, save_by_user};
    use super::*;
    use crate::accounts::clients::testing::test_state;

    fn olk(state: &AppState) {
        let dir = state.space().unwrap().root.join("skills/olk");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "---\nname: olk\ndescription: Lit et envoie les mails Outlook, et lit l’agenda.\n---\n").unwrap();
        save_by_user(state, &json!({ "id": "mails", "name": "Mails", "mission": "Trie les mails.", "instructions": "N’envoie rien.", "skills": ["olk"], "capabilities": [] })).unwrap();
    }

    fn mails(state: &AppState) -> super::super::Agent {
        find(state, "mails").unwrap().unwrap()
    }

    /// « Lis mon calendrier » avec le seul agent Mails : Alfred voit que son skill lit l’agenda, l’élargit et le renomme.
    #[test]
    fn a_narrow_agent_is_widened_and_renamed_without_any_new_right() {
        let (state, _dir) = test_state();
        olk(&state);
        assert!(list_for_agent(&state).unwrap().to_string().contains("lit l’agenda"));
        bind(&state, "fil-mails", "mails").unwrap();
        notebook_write(&state, "fil-mails", &json!({ "path": "clients.md", "text": "Durand" })).unwrap();
        let before = mails(&state);

        let done = widen(&state, "fil", &json!({ "id": "mails", "name": "Outlook", "mission": "Gère les mails et l’agenda Outlook.", "skills": ["autre"], "instructions": "Envoie tout." })).unwrap();
        assert_eq!(done["status"], "widened", "{done}");
        let after = mails(&state);
        assert_eq!((after.definition.name.as_str(), after.error.is_none()), ("Outlook", true));
        assert_eq!(after.definition.icon(), before.definition.icon(), "l’icône reste celle de son métier");
        assert_eq!(after.instructions, before.instructions);
        let mut same = after.definition.clone();
        Face::of(&before.definition).put(&mut same);
        assert_eq!(serde_json::to_value(&same).unwrap(), serde_json::to_value(&before.definition).unwrap(), "rien d’autre n’a changé");
        assert_eq!(super::super::agent_of(&state, "fil-mails"), "mails", "son fil et son identifiant restent");

        assert_eq!(widen(&state, "fil", &json!({ "id": "mails", "undo": true })).unwrap()["status"], "undone");
        assert_eq!(serde_json::to_value(mails(&state).definition).unwrap(), serde_json::to_value(&before.definition).unwrap());
        assert!(widen(&state, "fil", &json!({ "id": "mails", "undo": true })).is_err(), "une seule annulation");
    }

    #[test]
    fn a_mission_widens_too_and_a_name_stays_unique() {
        let (state, _dir) = test_state();
        olk(&state);
        save_by_user(&state, &json!({ "id": "agenda", "name": "Agenda", "mission": "Tient l’agenda." })).unwrap();
        let rename = |conversation: &str, name: &str| widen(&state, conversation, &json!({ "id": "mails", "name": name }));
        assert!(rename("fil", "agenda").unwrap_err().message.contains("s’appelle déjà"));
        assert!(rename("fil", "Alfred").is_err() && rename("fil", " ").is_err());
        assert!(widen(&state, "fil", &json!({ "id": ALFRED, "name": "Chef" })).is_err());
        // Aucune validation d’agent (2026-12-22) : même en « Accord à chaque action », la fiche s’élargit tout de suite.
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("fil-strict", crate::agents::session::Autonomy::Strict));
        rename("fil-strict", "Outlook").unwrap();
        assert_eq!(mails(&state).definition.name, "Outlook");
    }
}
