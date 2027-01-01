//! Supervision d’une automatisation par son agent responsable, sans qu’il soit sur le chemin de chaque passage
//! (A-27 à A-32, `docs/automatisations.md`) : le compte rendu de chaque passage, déposé chez lui sans lancer de tour ;
//! son réveil sur exception ; sa revue régulière, qui applique sa correction ; les alertes de
//! l’utilisateur. Les passages d’agent passent par le chemin de l’étape agent (`run_agent`), avec ses limites (A-15).

use chrono::{NaiveDateTime, Timelike, Utc};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use super::adapters::store::{has_unseen_failure, lock_db, set_last_review, set_unseen_failure};
use super::agent_turn::run_agent;
use super::context::{holds, parse_condition};
use super::cron::{minute_of, to_local};
use super::definition::{Action, AgentRun, Automation, Purpose, Review};
use super::journal::{kept_output, log_line};
use super::owners::{owner_name, owner_of, trigger_owners};
use super::reports::Report;
use super::slot::{Slot, fired};
use super::trace::Trace;
use super::stuck;
use chrono::Datelike;

use super::adapters::supervision_store::*;

/// Heure des revues (A-29), en heure locale : chaque jour, ou chaque lundi.
const REVIEW_AT: (u32, u32) = (8, 30);
/// Durée d’un tour d’exception ou de revue, en minutes.
const SUPERVISION_MINUTES: u32 = 15;
/// Comptes rendus confiés à une revue, au plus.
const REVIEW_REPORTS: i64 = 50;

// ---------------------------------------------------------------------------------------------------------------
// Après un passage : alertes (A-32) et exception confiée au responsable (A-28)
// ---------------------------------------------------------------------------------------------------------------

/// Annonce à la coquille : `failure`, `acted`, ou `recovered` (une écoute a repris, A-35).
pub(super) fn alert(state: &AppState, automation: &Automation, report: &Report, kind: &str, error: Option<&str>) {
    state.emit(
        "automation:alert",
        json!({
            "kind": kind,
            "automation": automation.id,
            "name": automation.name,
            "owner": report.owner,
            "ownerName": owner_name(state, &report.owner),
            "error": error.map(crate::kernel::i18n::translate),
            "report": report.id,
        }),
    );
}

/// Fin d’un passage libéré par le filet (AP-185) : l’alerte « n’a pas été fait » est déjà partie. Le responsable
/// reprend le travail si l’exception lui est confiée, comme après un échec.
pub(super) fn after_death(state: &Arc<AppState>, automation: &Automation, report: Report, error: &AppError) {
    if automation.supervision.exceptions {
        wake(state, automation, report, crate::kernel::i18n::fr(format!("a échoué : {}", error.message)), Purpose::Exception);
    }
}

/// Après le passage : le premier échec d’une panne prévient toujours l’utilisateur ; « Me prévenir quand elle agit » le prévient d’une
/// action ; une exception réveille le responsable si elle lui est confiée. Un passage normal ne lance aucun tour.
pub(super) fn after_run(state: &Arc<AppState>, space: &Space, automation: &Automation, result: &AppResult<Value>, trace: &Trace, report: Report) {
    // Arrêté par l’utilisateur (AP-66) : il le sait. Ni alerte, ni reprise par le responsable.
    if trace.stopped {
        return;
    }
    let key = space.key();
    let alert = |kind: &str, error: Option<&str>| alert(state, automation, &report, kind, error);
    // Alfred montre une action, sauf si le passage a déjà donné sa nouvelle ; et un échec, une fois tant qu’il
    // dure (AP-63) : le compteur de l’agent et l’Historique gardent les suivants.
    let activity = state.port::<dyn crate::kernel::contracts::user::Activity>();
    let spoke = [Some(automation.id.as_str()), report.value["conversation"].as_str()]
        .into_iter()
        .flatten()
        .fold(false, |spoke, run| activity.take_told(run) || spoke);
    let attention = state.port::<dyn crate::kernel::contracts::user::Attention>();
    let tell = |title: String, body: Option<String>, failed: bool| {
        attention.tell(
            state,
            crate::kernel::contracts::user::News {
                agent: &report.owner,
                title: &crate::kernel::i18n::translate(&title),
                body: body.as_deref(),
                failed,
                ..Default::default()
            },
        );
    };
    if result.is_ok() && stuck::mended(state, &key, &automation.id) {
        tell(crate::kernel::i18n::fr(format!("« {} » a repris", automation.name)), None, false);
        alert("recovered", None);
    }
    match result {
        Err(error) => {
            let known = lock_db(state).ok().is_some_and(|db| {
                has_unseen_failure(&db, &key, &automation.id)
                    // La panne dure : la voir ne la fait pas revenir au passage suivant (AP-63).
                    || failed_before(&db, &key, &automation.id, report.id)
            });
            if !known {
                tell(crate::kernel::i18n::fr(format!("L’automatisation « {} » a échoué", automation.name)), Some(crate::kernel::i18n::translate(&error.message)), true);
            }
            let flagged = lock_db(state).and_then(|db| {
                set_unseen_failure(&db, &key, &automation.id)?;
                Ok(())
            });
            if let Err(error) = flagged {
                log::warn!("échec de l’automatisation {} non signalé : {}", automation.id, error.message);
            }
            state.emit(crate::agents::api::CHANGED, Value::Null);
            if !known {
                alert("failure", Some(&error.message));
            }
        }
        Ok(_) if automation.supervision.notify && trace.acted && !trace.unanswered => {
            // Le passage a déjà parlé : sa nouvelle suffit, dans la pastille comme dans la cloche.
            if !spoke {
                tell(crate::kernel::i18n::fr(format!("L’automatisation « {} » a agi", automation.name)), None, false);
                alert("acted", None);
            }
        }
        Ok(_) => {}
    }
    if !automation.supervision.exceptions || trace.unanswered {
        return;
    }
    let why = match result {
        Err(error) => Some(crate::kernel::i18n::fr(format!("a échoué : {}", error.message))),
        Ok(_) => automation.supervision.exception_if.as_deref().and_then(|condition| {
            let steps = match &automation.action {
                Action::Steps { steps } => steps.len(),
                _ => 1,
            };
            let parsed = parse_condition(condition, steps).ok()?;
            holds(&parsed, &trace.context).then(|| crate::kernel::i18n::fr(format!("remplit la condition d’exception « {condition} »")))
        }),
    };
    if let Some(why) = why {
        wake(state, automation, report, why, Purpose::Exception);
    }
}

/// Lance le responsable pour une exception ou une revue : une conversation neuve, par le chemin de l’étape agent
/// (A-15 : fonctions de l’espace, rien qui change sa structure ; activité dans la pastille). Une seule à la fois par
/// automatisation.
fn wake(state: &Arc<AppState>, automation: &Automation, report: Report, why: String, purpose: Purpose) {
    let (state, automation) = (state.clone(), automation.clone());
    crate::kernel::blocking::spawn(async move {
        let Ok(space) = state.space() else { return };
        let key = space.key();
        let what = if purpose == Purpose::Review { crate::kernel::i18n::fr("revue") } else { crate::kernel::i18n::fr("exception") };
        let Some(_slot) = Slot::take(&state, &key, &format!("{}:superviser", automation.id)) else {
            let summary = crate::kernel::i18n::fr(format!("{what} non confiée : l’agent responsable s’en occupe déjà"));
            log_line(&state, "automation", &automation.id, true, None, &summary, None);
            return;
        };
        // Le filet (AP-185) lui laisse le temps de son tour.
        _slot.1.expect(Duration::from_secs(u64::from(SUPERVISION_MINUTES) * 60 + 90));
        let owner = report.owner.clone();
        if owner != crate::agents::api::ALFRED {
            let problem = crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Roster>().automation_problem(&state, &space, &owner).ok().flatten());
            if let Some(problem) = problem {
                let summary = crate::kernel::i18n::fr(format!("{what} non confiée à l’agent {owner}"));
                log_line(&state, "automation", &automation.id, false, None, &summary, Some(&json!({ "error": problem })));
                return;
            }
        }
        let instruction = match purpose {
            Purpose::Review => review_instruction(&automation, &why),
            _ => format!(
                "Le passage de l’automatisation « {} » {why}. Tu en es responsable. Son compte rendu est sous « Données de l’automatisation ». \
Examine ce qui s’est passé. Si le travail n’a pas été fait, fais-le avec les fonctions de l’espace, sans rien refaire de ce qui a réussi. \
Si l’automatisation elle-même est à corriger, dis-le dans ton compte rendu : l’utilisateur décidera.",
                automation.name
            ),
        };
        let run = AgentRun {
            agent: (owner != crate::agents::api::ALFRED).then_some(owner.as_str()),
            instruction: &instruction,
            max_minutes: SUPERVISION_MINUTES,
            conversation: None,
            page: None,
            purpose,
        };
        let started = Instant::now();
        let (result, conversation) = run_agent(&state, &space, &automation, run, report.value.clone()).await;
        let summary = crate::kernel::i18n::fr(format!("{what} confiée à l’agent {owner}"));
        let mut detail = json!({ "conversation": conversation, "report": report.id, "why": why });
        match &result {
            Ok(output) => detail["output"] = kept_output(output),
            Err(error) => detail["error"] = json!(error.message),
        }
        let duration = Some(started.elapsed().as_millis() as u64);
        log_line(&state, "automation", &automation.id, result.is_ok(), duration, &summary, Some(&detail));
        state.emit("automations:changed", Value::Null);
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Revue régulière (A-29)
// ---------------------------------------------------------------------------------------------------------------

fn review_instruction(automation: &Automation, period: &str) -> String {
    format!(
        "Revue {period} de l’automatisation « {name} » (identifiant « {id} »), dont tu es responsable. Sa définition et les comptes rendus de ses passages sont sous « Données de l’automatisation ». \
Repère ce qui se répète : échecs, décisions peu sûres, questions restées sans réponse, travail refait à la main. \
Si une correction aiderait, applique-en une seule : `alfred create_automation` avec `id` « {id} », la définition corrigée et `reason` (une phrase qui dit ce qui se répète et ce que la correction change). \
Elle s’applique tout de suite ; la version d’avant reste au Journal. Si tout va bien, ne change rien. Termine par un compte rendu de trois lignes au plus.",
        name = automation.name,
        id = automation.id,
    )
}

/// La revue de l’automatisation est-elle due à cette minute ?
fn review_due(automation: &Automation, minute: NaiveDateTime) -> bool {
    let at = (minute.hour(), minute.minute()) == REVIEW_AT;
    match automation.supervision.review {
        Review::Never => false,
        Review::Daily => at,
        Review::Weekly => at && minute.weekday() == chrono::Weekday::Mon,
    }
}

/// Un réveil de la boucle du planning : lance la revue de chaque automatisation active dont c’est l’heure, si elle a
/// tourné depuis la dernière. Une revue ne part qu’une fois par minute prévue, même après un redémarrage.
pub(super) fn reviews(state: &Arc<AppState>, space: &Space, all: &[Automation], minute: NaiveDateTime) {
    let key = space.key();
    for automation in all.iter().filter(|automation| automation.is_active() && review_due(automation, minute)) {
        let fired_key = format!("{key}\u{0}{}\u{0}revue", automation.id);
        let already = fired().lock().ok().and_then(|map| map.get(&fired_key).copied()) == Some(minute)
            || automation.last_review.as_deref().and_then(to_local).map(minute_of) == Some(minute);
        if already {
            continue;
        }
        if let Ok(mut map) = fired().lock() {
            map.insert(fired_key, minute);
        }
        let days = if automation.supervision.review == Review::Weekly { 7 } else { 1 };
        let since = automation
            .last_review
            .clone()
            .unwrap_or_else(|| (Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%dT%H:%M:%SZ").to_string());
        let read = lock_db(state).and_then(|db| {
            set_last_review(&db, &key, &automation.id, &crate::kernel::app_db::now())?;
            read_reports(&db, &key, Some(&automation.id), None, Some(&since), REVIEW_REPORTS)
        });
        let reports = match read {
            Ok(reports) => reports,
            Err(error) => {
                log::warn!("revue de l’automatisation {} non lancée : {}", automation.id, error.message);
                continue;
            }
        };
        // Rien n’a tourné depuis la dernière revue : rien à revoir, aucun tour.
        if reports.is_empty() {
            continue;
        }
        let owner = owner_of(automation, &trigger_owners(state));
        let context = json!({
            "automation": {
                "id": automation.id, "name": automation.name, "action": automation.action,
                "trigger": automation.trigger, "supervision": automation.supervision,
            },
            "since": since,
            "reports": reports.iter().map(|report| json!({ "id": report["id"], "at": report["at"], "status": report["status"], "text": report["text"] })).collect::<Vec<_>>(),
        });
        let period = if days == 7 { crate::kernel::i18n::fr("hebdomadaire") } else { crate::kernel::i18n::fr("quotidienne") };
        let report = Report { id: reports[0]["id"].as_i64().unwrap_or_default(), owner, value: context };
        wake(state, automation, report, period.to_string(), Purpose::Review);
    }
}
