//! Élargir le métier d’un agent sans toucher à ses droits (AP-85, `docs/agents-et-pastille.md`).
//!
//! Alfred choisit un agent par ce que ses skills savent faire, pas par son nom. Quand la mission est trop étroite (« Mails »,
//! dont le skill lit aussi l’agenda), il l’élargit et renomme la fiche au lieu de créer un doublon. Seuls le nom, la mission
//! et l’icône changent : identifiant, fil, mémoire, automatisations, skills, capacités, dossiers, accords et consignes
//! restent. Aucun droit n’est donné, donc aucune carte ; le dernier changement s’annule.
//!
//! Seulement pendant que l’utilisateur demande quelque chose (AP-83) : jamais sur la foi d’un compte rendu ou d’un message.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    asked_by_user, built_in, checked_mission, checked_name, icon_names, lock_db, set_approval, set_draft, space_key, usable, write_files,
    fingerprint, all, Definition, ALFRED, CHANGED,
};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::space::Space;
use crate::state::AppState;

/// Ce qu’un élargissement change, et rien d’autre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

const TABLE: &str = "CREATE TABLE IF NOT EXISTS agent_widened (
    space TEXT NOT NULL, id TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL, PRIMARY KEY (space, id));";

/// La fiche est retirée : un agent du même nom, créé plus tard, ne reprend pas son ancien visage.
pub(super) fn forget(db: &rusqlite::Connection, space: &Space, id: &str) -> AppResult<()> {
    db.execute_batch(TABLE)?;
    db.execute("DELETE FROM agent_widened WHERE space = ?1 AND id = ?2", params![space_key(space), id])?;
    Ok(())
}

/// `widen_agent` : élargit, renomme, ou annule le dernier changement (`undo`).
pub fn widen(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    if !asked_by_user(state, conversation) {
        return Err(AppError::new(
            "La fiche d’un agent ne s’élargit que pendant une demande de l’utilisateur, dans une conversation qui n’attend pas un accord à chaque action. Propose-le-lui en une phrase.",
        ));
    }
    let id: String = arg(args, "id")?;
    if built_in(&id).is_some() {
        return Err(AppError::new("Alfred et Builder sont fournis d’office : leur fiche ne se modifie pas."));
    }
    let agent = usable(state, &id)?;
    let space = state.space()?;
    let now = Face::of(&agent.definition);
    let undo = opt_arg::<bool>(args, "undo")?.unwrap_or(false);
    let next = if undo { previous(state, &space, &id, &now)? } else { asked(&agent.definition, args)? };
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
    {
        let db = lock_db(state)?;
        write_files(&space, &definition, instructions)?;
        set_approval(&db, &space, &id, Some(&fingerprint(&definition, instructions)), &agent.created_by)?;
        // Une proposition qui attend garde ses autres changements : son accord ne ramène pas l’ancien nom.
        if let Some((mut draft, instructions)) = agent.draft {
            next.put(&mut draft);
            set_draft(&db, &space, &id, Some((&draft, &instructions)))?;
        }
        if undo {
            forget(&db, &space, &id)?;
        } else {
            db.execute_batch(TABLE)?;
            db.execute(
                "INSERT OR REPLACE INTO agent_widened (space, id, before, after) VALUES (?1, ?2, ?3, ?4)",
                params![space_key(&space), id, serde_json::to_string(&now)?, serde_json::to_string(&next)?],
            )?;
        }
    }
    let title = if now.name == next.name {
        crate::i18n::fr(format!("Mission de « {} » changée", next.name))
    } else {
        crate::i18n::fr(format!("L’agent « {} » s’appelle maintenant « {} »", now.name, next.name))
    };
    crate::functions::journal(state, "agent", &format!("agent:{id}"), true, None, &title, Some(&json!({ "by": ALFRED, "before": now, "after": next })));
    state.emit(CHANGED, Value::Null);
    state.emit("agent:notice", json!({ "title": crate::i18n::tr(&title), "description": crate::i18n::tr("Ses droits, son fil et ses automatisations ne changent pas.") }));
    Ok(json!({
        "id": id,
        "status": if undo { "undone" } else { "widened" },
        "name": next.name,
        "mission": next.mission,
        "next": if undo {
            format!("L’agent a retrouvé son nom et sa mission : « {} ». Dis-le en une phrase.", next.name)
        } else {
            format!("Confie maintenant la demande : `alfred send_to_agent --agent {id} \"mission complète\"`. Dans ta réponse, dis ce changement en une phrase, et qu’il s’annule sur demande (`alfred widen_agent --id {id} --undo`).")
        },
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

/// Le visage d’avant, si la fiche n’a pas changé depuis l’élargissement.
fn previous(state: &AppState, space: &Space, id: &str, now: &Face) -> AppResult<Face> {
    let db = lock_db(state)?;
    db.execute_batch(TABLE)?;
    let kept: Option<(String, String)> = db
        .query_row("SELECT before, after FROM agent_widened WHERE space = ?1 AND id = ?2", params![space_key(space), id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((before, after)) = kept else {
        return Err(AppError::new("Aucun élargissement à annuler pour cet agent."));
    };
    if serde_json::from_str::<Face>(&after)? != *now {
        return Err(AppError::new("La fiche a changé depuis cet élargissement : elle se corrige dans Réglages › Agents."));
    }
    Ok(serde_json::from_str(&before)?)
}

/// Agent qui a déjà tous ces skills : un nouvel agent avec les mêmes ferait un doublon.
pub fn already_covers(state: &AppState, skills: &[String]) -> AppResult<Option<Definition>> {
    if skills.is_empty() {
        return Ok(None);
    }
    Ok(all(state)?
        .into_iter()
        .filter(|agent| !agent.built_in && agent.valid && agent.error.is_none())
        .map(|agent| agent.definition)
        .find(|definition| skills.iter().all(|skill| definition.skills.contains(skill))))
}

#[cfg(test)]
mod tests {
    use super::super::{bind, find, list_for_agent, notebook_write, prepare, save_by_user, whom_to_entrust};
    use super::*;
    use crate::clients::testing::test_state;

    fn olk(state: &AppState) {
        let dir = state.space().unwrap().root.join("skills/olk");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "---\nname: olk\ndescription: Lit et envoie les mails Outlook, et lit l’agenda.\n---\n").unwrap();
        save_by_user(state, &json!({ "id": "mails", "name": "Mails", "mission": "Trie les mails.", "instructions": "N’envoie rien.", "skills": ["olk"], "withoutAsking": ["espace"], "capabilities": [] })).unwrap();
    }

    fn mails(state: &AppState) -> super::super::Agent {
        find(state, "mails").unwrap().unwrap()
    }

    /// « Lis mon calendrier » avec le seul agent Mails : Alfred voit que son skill lit l’agenda, l’élargit et le renomme.
    #[test]
    fn a_narrow_agent_is_widened_and_renamed_without_any_new_right() {
        let (state, _dir) = test_state();
        olk(&state);
        assert!(whom_to_entrust(&state).contains("lit l’agenda"), "{}", whom_to_entrust(&state));
        assert!(list_for_agent(&state).unwrap().to_string().contains("lit l’agenda"));
        bind(&state, "fil-mails", "mails").unwrap();
        notebook_write(&state, "fil-mails", &json!({ "path": "clients.md", "text": "Durand" })).unwrap();
        let before = mails(&state);

        let done = widen(&state, "fil", &json!({ "id": "mails", "name": "Outlook", "mission": "Gère les mails et l’agenda Outlook.", "skills": ["autre"], "withoutAsking": ["exterieur"], "instructions": "Envoie tout." })).unwrap();
        assert_eq!(done["status"], "widened", "{done}");
        let after = mails(&state);
        assert_eq!((after.definition.name.as_str(), after.valid), ("Outlook", true));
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
    fn only_a_request_of_the_user_widens_and_a_name_stays_unique() {
        let (state, _dir) = test_state();
        olk(&state);
        save_by_user(&state, &json!({ "id": "agenda", "name": "Agenda", "mission": "Tient l’agenda." })).unwrap();
        let rename = |conversation: &str, name: &str| widen(&state, conversation, &json!({ "id": "mails", "name": name }));
        assert!(rename("fil", "agenda").unwrap_err().message.contains("s’appelle déjà"));
        assert!(rename("fil", "Alfred").is_err() && rename("fil", " ").is_err());
        assert!(widen(&state, "fil", &json!({ "id": ALFRED, "name": "Chef" })).is_err());
        // Le compte rendu d’un worker, ou un agent, ne renomme personne.
        crate::agent_requests::TEST_TURNS.lock().unwrap().push(("fil-rapport", "task:t1:1"));
        bind(&state, "fil-mails-2", "mails").unwrap();
        crate::agents::delegation::test_entrust(&state, "fil", "worker-elargi");
        for conversation in ["fil-rapport", "fil-mails-2", "worker-elargi"] {
            assert!(rename(conversation, "Outlook").is_err(), "{conversation}");
        }
        assert_eq!(mails(&state).definition.name, "Mails");
    }

    /// Une proposition de droits qui attend n’est ni activée ni perdue.
    #[test]
    fn a_waiting_proposal_keeps_waiting_with_the_new_name() {
        let (state, _dir) = test_state();
        olk(&state);
        prepare(&state, &json!({ "id": "mails", "withoutAsking": ["exterieur"] })).unwrap();
        widen(&state, "fil", &json!({ "id": "mails", "name": "Outlook" })).unwrap();
        let agent = mails(&state);
        assert_eq!(agent.definition.without_asking, ["espace"]);
        let (draft, _) = agent.draft.unwrap();
        assert_eq!((draft.name.as_str(), draft.without_asking), ("Outlook", vec!["exterieur".to_string()]));
    }
}
