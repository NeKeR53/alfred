//! Une présentation à l’heure dite (AP-170) : « lance-la à 14 h ». `ask_user` avec `openAt` la garde ici ; à l’heure, elle
//! s’ouvre en grand et se raconte seule, une fois.
//!
//! La veille sert aussi aux minuteurs, aux rappels et au silence (`desk/`, AP-175) : il n’y en a qu’une.
//! La base la garde : un redémarrage d’Alfred ne la perd pas. Rien ne s’ouvre devant un écran verrouillé, ni pendant un
//! appel ou une réunion : elle part dès que la place est libre, dans les [`GRACE_MS`]. Au-delà, elle s’annonce et sa carte dit
//! pourquoi elle n’est pas partie. Jamais un échec muet.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDateTime, NaiveTime, TimeZone};
use rusqlite::params;
use serde_json::{json, Value};

use super::questions::Question;
use super::{contents, pill, tell};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

pub const PREFIX: &str = "launch:";
/// Retard permis : au-delà, il est passé à autre chose.
const GRACE_MS: i64 = 10 * 60 * 1000;
/// L’horloge se relit au moins à ce rythme : une veille de l’ordinateur ne décale pas l’heure.
const LOOK: Duration = Duration::from_secs(15);
/// L’heure est là, mais pas la place : relire vite.
const RETRY: Duration = Duration::from_secs(2);

/// Ce qui l’empêche de s’ouvrir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Away,
    Meeting,
    Speaking,
}

struct Launch {
    id: String,
    at: i64,
    agent: String,
    question: Question,
}

pub fn migrate(db: &rusqlite::Connection) -> AppResult<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pill_launches (id TEXT PRIMARY KEY, at INTEGER NOT NULL, agent TEXT NOT NULL, data TEXT NOT NULL);")?;
    Ok(())
}

/// « 14:00 », « 14h30 », « 2026-12-29T09:00 », avec ou sans fuseau. Une heure seule déjà passée est celle de demain.
fn read_at(said: &str, now: DateTime<Local>) -> AppResult<i64> {
    let said = said.trim();
    let local = |at: NaiveDateTime| Local.from_local_datetime(&at).earliest();
    let hour = |said: &str| {
        let said = said.to_lowercase().replace(' ', "").replace('h', ":");
        let said = if said.ends_with(':') { format!("{said}00") } else { said };
        NaiveTime::parse_from_str(&said, "%H:%M").or_else(|_| NaiveTime::parse_from_str(&said, "%H:%M:%S")).ok()
    };
    let dated = || ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"].iter().find_map(|form| NaiveDateTime::parse_from_str(said, form).ok());
    if let Some(time) = hour(said) {
        let today = local(now.date_naive().and_time(time));
        let soon = today.filter(|at| at.timestamp_millis() > now.timestamp_millis() - 60_000);
        let found = soon.or_else(|| local((now.date_naive() + chrono::Days::new(1)).and_time(time)));
        return found.map(|at| at.timestamp_millis()).ok_or_else(|| AppError::new("Cette heure n’existe pas ce jour-là."));
    }
    let at = DateTime::parse_from_rfc3339(said).ok().map(|at| at.with_timezone(&Local)).or_else(|| dated().and_then(local));
    let at = at.ok_or_else(|| AppError::new("`openAt` est illisible : donne une heure (« 14:00 ») ou une date (« 2026-12-29T09:00 »), à l’heure de l’ordinateur."))?;
    if at.timestamp_millis() < now.timestamp_millis() - GRACE_MS {
        return Err(AppError::new("L’heure de `openAt` est déjà passée."));
    }
    Ok(at.timestamp_millis())
}

fn date_of(at: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(at).earliest().unwrap_or_else(Local::now)
}

/// Garde `question` pour l’heure dite ; rend la réponse à l’agent.
pub(super) fn plan(state: &Arc<AppState>, agent: &str, question: Question, said: &str) -> AppResult<Value> {
    let at = read_at(said, Local::now())?;
    let id = format!("{PREFIX}{}", uuid::Uuid::new_v4().simple());
    let question = contents::of_question(question);
    crate::kernel::blocking::run(|| -> AppResult<()> {
        let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
        db.execute("INSERT INTO pill_launches (id, at, agent, data) VALUES (?1, ?2, ?3, ?4)", params![id, at, agent, serde_json::to_string(&question)?])?;
        Ok(())
    })?;
    watch(state);
    let when = date_of(at);
    Ok(json!({
        "planned": true,
        "asked": id,
        "opened": false,
        "at": when.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
        "next": format!(
            "Programmé pour le {} à {} : Alfred l’ouvrira en grand et le racontera seul, une fois. Dis à l’utilisateur ce jour et cette heure, et la condition : ordinateur allumé et déverrouillé, Alfred ouvert, ni appel ni réunion. Sinon, il part dès que la place est libre, dans les {} minutes ; plus tard, il ne s’ouvre pas et une carte près de l’heure dit pourquoi. Pour le déplacer : le même `ask_user` avec `replaces`: \"{id}\" et la nouvelle heure. Pour l’annuler : `alfred close_question {id}`.",
            when.format("%d/%m/%Y"),
            when.format("%H:%M"),
            GRACE_MS / 60_000
        ),
    }))
}

fn all(state: &AppState) -> AppResult<Vec<Launch>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let mut rows = db.prepare("SELECT id, at, agent, data FROM pill_launches ORDER BY at")?;
    let found: Vec<(String, i64, String, String)> = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect::<Result<_, _>>()?;
    Ok(found.into_iter().filter_map(|(id, at, agent, data)| Some(Launch { id, at, agent, question: serde_json::from_str(&data).ok()? })).collect())
}

/// Ce qui est programmé, pour l’agent qui veut l’annuler ou le déplacer.
pub(super) fn listed(state: &AppState) -> Vec<Value> {
    let found = crate::kernel::blocking::run(|| all(state)).unwrap_or_default();
    found.iter().map(|launch| json!({ "id": launch.id, "question": launch.question.question, "agent": launch.question.agent, "at": date_of(launch.at).format("%Y-%m-%dT%H:%M:%S%:z").to_string() })).collect()
}

/// Retire un départ programmé ; rend son titre. `None` : déjà parti, ou annulé.
pub(super) fn cancel(state: &AppState, id: &str) -> AppResult<Option<String>> {
    crate::kernel::blocking::run(|| {
        let title = all(state)?.into_iter().find(|launch| launch.id == id).map(|launch| launch.question.question);
        Ok(title.filter(|_| claim(state, id)))
    })
}

/// Le prend pour soi : un départ ne part qu’une fois.
fn claim(state: &AppState, id: &str) -> bool {
    let Ok(db) = state.app_db.lock() else { return false };
    db.execute("DELETE FROM pill_launches WHERE id = ?1", params![id]).is_ok_and(|gone| gone == 1)
}

/// Suit les départs programmés, s’il y en a : une seule tâche, qui s’arrête avec le dernier.
pub(crate) fn watch(state: &Arc<AppState>) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    // Une échéance plus proche vient d’être posée : la veille la relit sans attendre.
    static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();
    if RUNNING.swap(true, Ordering::SeqCst) {
        WAKE.notify_one();
        return;
    }
    let state = Arc::downgrade(state);
    super::background(async move {
        let mut held = HashMap::new();
        loop {
            let Some(state) = state.upgrade() else { break };
            let next = match crate::kernel::blocking::run(|| all(&state)) {
                // Les minuteurs, les rappels et la fin d’un silence (AP-175) partagent cette veille.
                Ok(planned) => planned.first().map(|launch| launch.at).into_iter().chain(crate::kernel::blocking::run(|| state.port::<dyn crate::desk::api::Timers>().next_due(&state))).min(),
                Err(error) => {
                    log::warn!("Départs programmés non lus : {}", error.message);
                    Some(i64::MAX)
                }
            };
            let Some(next) = next else {
                RUNNING.store(false, Ordering::SeqCst);
                // Programmé entre la lecture et l’arrêt : il est suivi quand même.
                let empty = crate::kernel::blocking::run(|| all(&state).is_ok_and(|planned| planned.is_empty()) && state.port::<dyn crate::desk::api::Timers>().next_due(&state).is_none());
                if empty || RUNNING.swap(true, Ordering::SeqCst) {
                    return;
                }
                continue;
            };
            let left = Duration::from_millis(next.saturating_sub(super::now_ms()).max(0) as u64);
            if left.is_zero() {
                crate::kernel::blocking::run(|| state.port::<dyn crate::desk::api::Timers>().due(&state, super::now_ms()));
                look(&state, super::now_ms(), &mut held).await;
            }
            drop(state);
            // Échu : seul un départ empêché reste à relire vite ; le reste vient d’être fait.
            let _ = tokio::time::timeout(if left.is_zero() { RETRY } else { left.min(LOOK) }, WAKE.notified()).await;
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
}

/// Ce qui l’empêche de s’ouvrir en ce moment.
async fn hindrance(state: &AppState) -> Option<Held> {
    if tokio::task::spawn_blocking(super::stage::away).await.unwrap_or(false) {
        Some(Held::Away)
    } else if super::ties::in_call().await || state.port::<dyn crate::meetings::api::Recording>().recording() || super::meeting::active() {
        Some(Held::Meeting)
    } else {
        pill().is_speaking_or_writing().then_some(Held::Speaking)
    }
}

/// Les départs dont l’heure est venue, à `now`. Rend ceux qui ont quitté la liste, et s’ils se sont ouverts.
async fn look(state: &Arc<AppState>, now: i64, held: &mut HashMap<String, Held>) -> Vec<(String, bool)> {
    let planned = match crate::kernel::blocking::run(|| all(state)) {
        Ok(planned) => planned,
        Err(error) => {
            log::warn!("Départs programmés non lus : {}", error.message);
            return Vec::new();
        }
    };
    let mut left = Vec::new();
    for launch in planned.into_iter().filter(|launch| launch.at <= now) {
        let hindrance = hindrance(state).await;
        let late = now - launch.at > GRACE_MS;
        if let Some(why) = hindrance {
            held.insert(launch.id.clone(), why);
            if !late {
                continue;
            }
        }
        let why = held.remove(&launch.id);
        if !crate::kernel::blocking::run(|| claim(state, &launch.id)) {
            continue;
        }
        let Launch { id, at, agent, mut question } = launch;
        if late {
            question.question = missed(&question.question, at, why);
        }
        question.asked_at = super::now_ms();
        let conversation = question.conversation.clone();
        let shown = tell::show_alone(state, &conversation, &agent, &id, question);
        let opened = !late && pill().open_launched(&shown);
        if late {
            log::warn!("Présentation programmée non lancée : l’heure était passée.");
        } else if opened {
            log::info!("Présentation lancée à l’heure dite.");
        } else {
            log::warn!("Présentation programmée annoncée sans s’ouvrir.");
        }
        super::publish(state, false);
        left.push((shown, opened));
    }
    left
}

/// Le titre de la carte d’un départ manqué : l’heure, et pourquoi.
fn missed(title: &str, at: i64, why: Option<Held>) -> String {
    let hour = date_of(at).format("%H:%M").to_string();
    let told = match why {
        Some(Held::Away) => crate::kernel::i18n::fr(format!("{title} : prévu à {hour}, pas lancé, l’écran était verrouillé")),
        Some(Held::Meeting) => crate::kernel::i18n::fr(format!("{title} : prévu à {hour}, pas lancé, vous étiez en appel ou en réunion")),
        Some(Held::Speaking) => crate::kernel::i18n::fr(format!("{title} : prévu à {hour}, pas lancé, vous parliez ou écriviez")),
        None => crate::kernel::i18n::fr(format!("{title} : prévu à {hour}, pas lancé, l’ordinateur était en veille ou Alfred fermé")),
    };
    crate::kernel::i18n::tr(&told)
}

#[cfg(test)]
mod tests {
    use super::super::{request, stage};
    use super::*;
    use crate::accounts::clients::testing::test_state;
    use crate::voice::elsewhere::tests::{pretend, pretend_call, ONE};

    fn show(extra: Value) -> Value {
        let mut args = json!({ "question": "Présentation du badminton", "items": [
            { "title": "Un", "show": { "label": "Un", "body": "Le volant.", "say": "Voici le volant." } },
            { "title": "Deux", "show": { "label": "Deux", "body": "Le terrain.", "say": "Voici le terrain." } },
        ] });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        args
    }

    async fn ask(state: &Arc<AppState>, conversation: &str, extra: Value) -> Value {
        crate::entry::agent_tools::run_tool(state, conversation, "ask_user", &show(extra)).await.unwrap()
    }

    fn at_of(state: &AppState, id: &str) -> Option<i64> {
        all(state).unwrap().into_iter().find(|launch| launch.id == id).map(|launch| launch.at)
    }

    fn title(id: &str) -> String {
        pill().contents.iter().find(|known| known.question.id == id).unwrap().question.question.clone()
    }

    #[test]
    fn an_hour_is_read_as_it_is_written() {
        let now = Local.with_ymd_and_hms(2026, 12, 28, 10, 30, 20).unwrap();
        let read = |said: &str| read_at(said, now).map(|at| date_of(at).format("%d %H:%M").to_string());
        for (said, at) in [("14:00", "28 14:00"), ("14h", "28 14:00"), ("14 h 30", "28 14:30"), ("9:05", "29 09:05"), ("10:30", "28 10:30"), ("2026-12-29T09:00", "29 09:00"), ("2026-12-29 09:00", "29 09:00")] {
            assert_eq!(read(said).unwrap(), at, "{said}");
        }
        let zoned = (now + chrono::Duration::hours(2)).to_rfc3339();
        assert_eq!(read(&zoned).unwrap(), "28 12:30");
        assert!(read("tantôt").is_err() && read("2026-12-27T09:00").is_err());
    }

    /// Les mots de ce matin : « Relance la présentation avec ma voix ». Elle s’ouvre et se raconte, sans clic.
    #[tokio::test(flavor = "multi_thread")]
    async fn asked_to_start_it_opens_and_tells_itself() {
        let _one = ONE.lock().await;
        pretend(false, false);
        let (state, _dir) = test_state();
        request::spoke(&state, "a170-relance", "Relance la présentation avec ma voix. Go, fais-le.");
        request::delivered(&state, "a170-relance", Some("pill-1"));
        let told = ask(&state, "a170-relance", json!({})).await;
        assert_eq!((&told["opened"], &told["announced"]), (&json!(true), &Value::Null), "{told}");
        // Sans nouvelle demande, le contenu suivant s’annonce, et dit pourquoi.
        let told = ask(&state, "a170-relance", json!({ "openNow": true })).await;
        assert_eq!((&told["opened"], &told["announced"]), (&json!(false), &json!(true)), "{told}");
        assert!(told["why"].as_str().unwrap().contains("ne demandait"), "{told}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_starts_alone_at_the_hour_and_only_once() {
        let _one = ONE.lock().await;
        pretend(false, false);
        let (state, _dir) = test_state();
        let told = ask(&state, "a170-heure", json!({ "openAt": "2099-01-02T14:00" })).await;
        let id = told["asked"].as_str().unwrap().to_string();
        assert!(told["planned"] == true && told["next"].as_str().unwrap().contains("02/01/2099 à 14:00"), "{told}");
        let at = at_of(&state, &id).unwrap();
        let mut held = HashMap::new();
        assert!(look(&state, at - 1, &mut held).await.is_empty(), "pas avant l’heure");
        // Relu dans la base : c’est ce que trouve un Alfred redémarré.
        let left = look(&state, at + 500, &mut held).await;
        assert!(left.len() == 1 && left[0].1, "{left:?}");
        assert_eq!(title(&left[0].0), "Présentation du badminton");
        assert!(look(&state, at + 1_000, &mut held).await.is_empty(), "une fois");
    }

    /// Écran verrouillé, appel, ordinateur en veille : elle part au retour, ou sa carte dit pourquoi.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_missed_hour_is_never_silent() {
        let _one = ONE.lock().await;
        pretend(false, false);
        let (state, _dir) = test_state();
        let mut held = HashMap::new();
        let plan = |at: &str| json!({ "openAt": at });
        for (at, calls) in [("2099-01-02T14:00", false), ("2099-01-03T14:00", true)] {
            let id = ask(&state, "a170-manque", plan(at)).await["asked"].as_str().unwrap().to_string();
            let due = at_of(&state, &id).unwrap();
            if calls { pretend_call() } else { stage::pretend_away(true) }
            assert!(look(&state, due, &mut held).await.is_empty(), "rien ne s’ouvre");
            pretend(false, false);
            stage::pretend_away(false);
            let left = look(&state, due + GRACE_MS, &mut held).await;
            assert!(left.len() == 1 && left[0].1, "la place est libre à temps : {left:?}");
        }
        // Toujours verrouillé dix minutes plus tard, puis un ordinateur en veille à l’heure dite.
        for (away, why) in [(true, "verrouillé"), (false, "en veille")] {
            let id = ask(&state, "a170-manque", plan("2099-01-04T14:00")).await["asked"].as_str().unwrap().to_string();
            let due = at_of(&state, &id).unwrap();
            stage::pretend_away(away);
            let left = look(&state, due + GRACE_MS + 1, &mut held).await;
            stage::pretend_away(false);
            assert!(left.len() == 1 && !left[0].1, "{left:?}");
            let title = title(&left[0].0);
            assert!(title.contains("14:00") && title.contains(why), "{title}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_is_moved_listed_and_cancelled() {
        let _one = ONE.lock().await;
        let (state, _dir) = test_state();
        let first = ask(&state, "a170-annule", json!({ "openAt": "2099-01-02T14:00" })).await["asked"].as_str().unwrap().to_string();
        let second = ask(&state, "a170-annule", json!({ "openAt": "2099-01-02T15:00", "replaces": first })).await["asked"].as_str().unwrap().to_string();
        assert_eq!(listed(&state).iter().map(|one| one["id"].as_str().unwrap().to_string()).collect::<Vec<_>>(), [second.clone()]);
        let close = |id: String| {
            let state = state.clone();
            async move { crate::entry::agent_tools::run_tool(&state, "a170-annule", "close_question", &json!({ "id": id })).await.unwrap() }
        };
        assert_eq!(close(second.clone()).await["closed"], true);
        assert_eq!(close(second).await["closed"], false);
        assert!(all(&state).unwrap().is_empty());
        assert!(crate::entry::agent_tools::run_tool(&state, "a170-annule", "ask_user", &show(json!({ "openAt": "tantôt" }))).await.is_err());
    }
}
