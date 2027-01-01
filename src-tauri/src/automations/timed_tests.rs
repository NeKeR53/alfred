//! A-37 et A-38, avec l’heure donnée par l’essai. La source d’agenda est un script gardé, joué par Node
//! (`code_mode::testing::host`) : il rend les rendez-vous que l’essai y écrit.
// Sous Windows, les essais qui lancent un script shell sont absents : leurs aides le sont donc aussi.
#![cfg_attr(windows, allow(dead_code))]

use crate::automations::calendar::Anchor;
use crate::automations::instant::instant_in;
use crate::automations::instant::parse_instant;
use std::sync::Arc;
use std::time::Duration as Wait;

use chrono::{FixedOffset, MappedLocalTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{json, Value};

use super::super::tests::{call, journal, setup};
use super::super::agent_save;
use super::super::clock::tick_at;
use super::super::slot::{passage_key, running};
use super::*;
use crate::kernel::state::AppState;

fn utc(text: &str) -> DateTime<Utc> {
    parse_instant(text).unwrap_or_else(|| panic!("heure illisible : {text}"))
}

struct Desk {
    state: Arc<AppState>,
    space: Space,
    dir: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        Self { state, space, dir }
    }

    /// Un réveil de la boucle à `now`, puis l’attente de la lecture et des passages qu’il lance.
    async fn at(&self, now: &str) {
        self.tick(now);
        self.idle().await;
    }

    fn tick(&self, now: &str) -> Vec<String> {
        let now = utc(now);
        tick_at(&self.state, now.with_timezone(&chrono::Local).naive_local(), now)
    }

    async fn idle(&self) {
        let key = self.space.key();
        let mut calm = 0;
        for _ in 0..600 {
            let busy = reading().lock().unwrap().iter().any(|(space, _)| space == &key)
                || running().lock().unwrap().keys().any(|running| running.starts_with(&passage_key(&key, "")));
            calm = if busy { 0 } else { calm + 1 };
            if calm >= 3 {
                return;
            }
            tokio::time::sleep(Wait::from_millis(20)).await;
        }
        panic!("la boucle ne se calme pas");
    }

    fn create(&self, args: Value) -> String {
        let made = agent_save(&self.state, &args).unwrap_or_else(|error| panic!("{} : {}", args, error.message));
        assert_eq!(made["status"], "active", "{made}");
        made["id"].as_str().unwrap().to_string()
    }

    fn refused(&self, args: Value) -> String {
        agent_save(&self.state, &args).unwrap_err().message
    }

    /// Une « une fois » qui lance `outils/echo`.
    fn once(&self, name: &str, at: &str, late: Option<u32>) -> String {
        let mut trigger = json!({ "kind": "once", "at": at });
        if let Some(late) = late {
            trigger["lateMinutes"] = json!(late);
        }
        self.create(json!({ "name": name, "trigger": trigger, "function": "outils/echo" }))
    }

    /// Les passages partis : leur ligne au Journal, dans l’ordre.
    fn passages(&self, id: &str) -> Vec<Value> {
        let mut lines: Vec<Value> = journal(&self.state, &self.space)
            .into_iter()
            .filter(|line| line["subject"] == id)
            .filter(|line| line["summary"].as_str().is_some_and(|summary| summary.starts_with("heure dite →") || summary.starts_with("agenda →")))
            .collect();
        lines.reverse();
        lines
    }

    /// Ce que l’action a reçu à chaque passage : `$event`.
    fn events(&self, id: &str) -> Vec<Value> {
        self.passages(id).iter().map(|line| line["detail"]["output"]["recu"]["event"].clone()).collect()
    }

    fn said(&self, id: &str, needle: &str) -> usize {
        journal(&self.state, &self.space)
            .iter()
            .filter(|line| line["subject"] == id && line["summary"].as_str().is_some_and(|summary| summary.contains(needle)))
            .count()
    }

    async fn line(&self, id: &str) -> Value {
        let listed = call(&self.state, "automations.list", Value::Null).await.unwrap();
        listed["automations"].as_array().unwrap().iter().find(|line| line["id"] == id).unwrap().clone()
    }

    fn sql(&self, statement: &str) {
        lock_db(&self.state).unwrap().execute(statement, []).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// « Une seule fois »
// ---------------------------------------------------------------------------------------------------------------

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn once_leaves_at_its_time_and_only_once() {
    let desk = Desk::new();
    let id = desk.once("Rappel", "2030-01-05T09:50:00+01:00", None);
    let line = desk.line(&id).await;
    assert_eq!((&line["trigger"]["at"], &line["nextRunAt"]), (&json!("2030-01-05T08:50:00Z"), &json!("2030-01-05T08:50:00Z")), "{line}");

    desk.at("2030-01-05T09:49:59+01:00").await;
    assert!(desk.passages(&id).is_empty());
    assert_eq!(desk.tick("2030-01-05T09:50:00+01:00"), vec![id.clone()]);
    assert!(desk.tick("2030-01-05T09:50:00+01:00").is_empty(), "deux réveils d’affilée");
    desk.idle().await;
    desk.at("2030-01-05T09:50:15+01:00").await;
    desk.at("2030-01-06T09:50:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 1);

    let line = desk.line(&id).await;
    assert_eq!((&line["status"], &line["doneStatus"], &line["nextRunAt"]), (&json!("done"), &json!("ok"), &Value::Null), "{line}");
    // Une « faite » modifiée sans nouvelle date reste faite.
    desk.create_done(&id, "Rappel renommé");
    assert_eq!(desk.line(&id).await["status"], "done");
    // Une nouvelle date future la rend active.
    desk.create(json!({ "id": id, "trigger": { "kind": "once", "at": "2030-02-05T09:50:00+01:00" } }));
    assert_eq!(desk.line(&id).await["status"], "active");
    desk.at("2030-02-05T09:50:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 2);
}

impl Desk {
    fn create_done(&self, id: &str, name: &str) {
        agent_save(&self.state, &json!({ "id": id, "name": name })).unwrap();
    }
}

#[test]
fn once_refuses_a_past_or_unreadable_time() {
    let desk = Desk::new();
    let error = desk.refused(json!({ "name": "Hier", "trigger": { "kind": "once", "at": "2020-01-05T09:50" }, "function": "outils/echo" }));
    assert!(error.contains("Cette heure est passée"), "{error}");
    let error = desk.refused(json!({ "name": "Flou", "trigger": { "kind": "once", "at": "demain" }, "function": "outils/echo" }));
    assert!(error.contains("Heure illisible"), "{error}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn once_after_a_sleep_leaves_late_or_is_dropped() {
    let desk = Desk::new();
    let always = desk.once("Toujours", "2030-01-05T09:50:00+01:00", None);
    let limited = desk.once("Limitée", "2030-01-05T09:50:00+01:00", Some(10));
    // Réveil deux heures plus tard.
    desk.at("2030-01-05T11:50:00+01:00").await;
    assert_eq!((desk.passages(&always).len(), desk.passages(&limited).len()), (1, 0));
    let line = desk.line(&limited).await;
    assert_eq!((&line["status"], &line["doneStatus"]), (&json!("done"), &json!("dropped")), "{line}");
    assert_eq!(desk.said(&limited, "plus de 10 min de retard"), 1);
    desk.at("2030-01-05T11:50:15+01:00").await;
    assert_eq!(desk.said(&limited, "Abandonnée"), 1);
}

/// Le départ est écrit avant de lancer : un Alfred fermé entre les deux ne le relance pas, et il se voit coupé.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn once_does_not_leave_again_after_a_restart() {
    let desk = Desk::new();
    let id = desk.once("Envoi", "2030-01-05T09:50:00+01:00", None);
    desk.sql("UPDATE automations SET done_at = '2030-01-05T08:50:00Z', done_status = 'running', last_status = 'running'");
    let again = AppState::new(&desk.dir.path().join("data")).unwrap();
    again.set_space(Some(desk.space.clone()));
    let desk = Desk { state: again, space: desk.space, dir: desk.dir };
    desk.at("2030-01-05T09:51:00+01:00").await;
    assert!(desk.passages(&id).is_empty());
    let line = desk.line(&id).await;
    assert_eq!((&line["status"], &line["doneStatus"], &line["lastStatus"]), (&json!("done"), &json!("stopped"), &json!("stopped")), "{line}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn once_resumed_after_its_time_does_not_leave() {
    let desk = Desk::new();
    let id = desk.once("Appel", "2030-01-05T09:50:00+01:00", None);
    call(&desk.state, "automations.setEnabled", json!({ "id": id, "enabled": false })).await.unwrap();
    desk.at("2030-01-05T10:00:00+01:00").await;
    assert!(desk.passages(&id).is_empty());
    // L’heure est passée pendant la pause : on le range dans le passé réel pour « Reprendre ».
    desk.sql("UPDATE automations SET trigger = '{\"kind\":\"once\",\"at\":\"2020-01-05T08:50:00Z\"}'");
    let error = call(&desk.state, "automations.setEnabled", json!({ "id": id, "enabled": true })).await.unwrap_err();
    assert!(error.message.contains("Cette heure est passée"), "{}", error.message);
    assert_eq!(desk.line(&id).await["enabled"], false);
    // Une nouvelle date, puis « Reprendre » : elle part.
    desk.create_paused(&id, "2030-03-01T08:00:00+01:00");
    call(&desk.state, "automations.setEnabled", json!({ "id": id, "enabled": true })).await.unwrap();
    desk.at("2030-03-01T08:00:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 1);
}

impl Desk {
    fn create_paused(&self, id: &str, at: &str) {
        let made = agent_save(&self.state, &json!({ "id": id, "trigger": { "kind": "once", "at": at } })).unwrap();
        assert_eq!(made["status"], "paused", "{made}");
    }
}

/// L’Europe centrale de 2027 : heure d’été du 28 mars 2 h au 31 octobre 3 h.
#[derive(Clone, Debug)]
pub(in crate::automations) struct Paris2027;

impl Paris2027 {
    fn hours(hours: i32) -> FixedOffset {
        FixedOffset::east_opt(hours * 3600).unwrap()
    }

    fn date(month: u32, day: u32, hour: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2027, month, day).unwrap().and_hms_opt(hour, 0, 0).unwrap()
    }
}

impl TimeZone for Paris2027 {
    type Offset = FixedOffset;

    fn from_offset(_: &FixedOffset) -> Self {
        Self
    }

    fn offset_from_local_date(&self, local: &NaiveDate) -> MappedLocalTime<FixedOffset> {
        self.offset_from_local_datetime(&local.and_hms_opt(12, 0, 0).unwrap())
    }

    fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> MappedLocalTime<FixedOffset> {
        if *local >= Self::date(3, 28, 2) && *local < Self::date(3, 28, 3) {
            MappedLocalTime::None
        } else if *local >= Self::date(10, 31, 2) && *local < Self::date(10, 31, 3) {
            MappedLocalTime::Ambiguous(Self::hours(2), Self::hours(1))
        } else if *local >= Self::date(3, 28, 3) && *local < Self::date(10, 31, 2) {
            MappedLocalTime::Single(Self::hours(2))
        } else {
            MappedLocalTime::Single(Self::hours(1))
        }
    }

    fn offset_from_utc_date(&self, utc: &NaiveDate) -> FixedOffset {
        self.offset_from_utc_datetime(&utc.and_hms_opt(12, 0, 0).unwrap())
    }

    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
        Self::hours(if *utc >= Self::date(3, 28, 1) && *utc < Self::date(10, 31, 1) { 2 } else { 1 })
    }
}

#[test]
fn a_local_time_follows_summer_and_winter() {
    let at = |month, day, hour, minute| {
        let local = NaiveDate::from_ymd_opt(2027, month, day).unwrap().and_hms_opt(hour, minute, 0).unwrap();
        iso(instant_in(&Paris2027, local).unwrap())
    };
    assert_eq!(at(1, 5, 9, 50), "2027-01-05T08:50:00Z", "hiver");
    assert_eq!(at(7, 5, 9, 50), "2027-07-05T07:50:00Z", "été");
    assert_eq!(at(3, 28, 2, 30), "2027-03-28T01:30:00Z", "heure sautée : une heure plus tard, 3 h 30");
    assert_eq!(at(10, 31, 2, 30), "2027-10-31T00:30:00Z", "heure répétée : la première");
    // Avec un décalage explicite, l’instant est celui qui est écrit.
    assert_eq!(iso(utc("2027-10-31T02:30:00+01:00")), "2027-10-31T01:30:00Z");
}

// ---------------------------------------------------------------------------------------------------------------
// Agenda : la source
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn a_source_answer_is_read_or_refused() {
    let events = read_events(&json!({ "events": [
        { "id": "b", "title": "Point", "start": "2030-01-05T10:00:00+01:00", "end": "2030-01-05T11:00:00+01:00", "guests": ["a@b.fr"] },
        { "id": "a", "title": "Congé", "start": "2030-01-05", "end": "2030-01-06" },
    ] }))
    .unwrap();
    assert_eq!(events.iter().map(|event| (event.id.as_str(), event.all_day, event.guests)).collect::<Vec<_>>(), vec![("a", true, false), ("b", false, true)]);
    for bad in [json!("texte"), json!({ "events": {} }), json!({ "events": [{ "title": "sans id" }] }), json!({ "events": [{ "id": "x" }] }), json!({ "events": [{ "id": "x", "start": "bientôt" }] })] {
        assert!(read_events(&bad).is_err(), "{bad}");
    }
}

#[test]
fn the_calendar_trigger_reads_its_fields() {
    let desk = Desk::new();
    let trigger: Trigger = serde_json::from_value(json!({ "kind": "calendar", "source": "a/scripts/agenda.ts", "minutes": -10, "withGuests": true, "lateMinutes": 5 })).unwrap();
    let Trigger::Calendar(calendar) = &trigger else { panic!("{trigger:?}") };
    assert_eq!((calendar.on, calendar.anchor, calendar.minutes, calendar.with_guests, calendar.late_minutes), (On::Time, Anchor::Start, -10, true, Some(5)));
    assert_eq!(serde_json::from_value::<Trigger>(serde_json::to_value(&trigger).unwrap()).unwrap(), trigger);
    assert!(serde_json::from_value::<Trigger>(json!({ "kind": "calendar", "source": "a/scripts/agenda.ts", "minute": 1 })).is_err(), "faute de frappe");
    let error = desk.refused(json!({ "name": "Sans source", "trigger": { "kind": "calendar", "source": "outils/echo" }, "function": "outils/echo" }));
    assert!(error.contains("script gardé"), "{error}");
}

// ---------------------------------------------------------------------------------------------------------------
// Agenda : le parcours, avec un vrai script gardé
// ---------------------------------------------------------------------------------------------------------------

#[cfg(unix)]
fn event(id: &str, title: &str, start: &str, end: &str) -> Value {
    json!({ "id": id, "title": title, "start": start, "end": end })
}

#[cfg(unix)]
impl Desk {
    /// Agent « agenda », son skill et le cadre joué par Node.
    fn with_agenda() -> Self {
        Self::with_skill("agd")
    }

    /// Le même agent avec un skill nommé : `gog` pour les essais lancés à la main sur un vrai agenda.
    fn with_skill(name: &str) -> Self {
        let desk = Self::new();
        let skill = desk.space.root.join("skills").join(name);
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: Agenda.\n---\n`{name} list`.\n")).unwrap();
        crate::agents::agent_roster::save_by_user(
            &desk.state,
            &json!({ "id": "agenda", "name": "Agenda", "mission": "Tient l’agenda.", "skills": [name], "capabilities": ["automations"] }),
        )
        .unwrap();
        crate::skills::code_mode::testing::host(&desk.state);
        desk.source(&[]);
        desk
    }

    fn script(&self, code: &str) {
        let file = self.space.root.join(".alfred/agents/agenda/carnet/scripts/agenda.ts");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, code).unwrap();
    }

    fn source(&self, events: &[Value]) {
        self.script(&format!("// Rend les rendez-vous.\nreturn {};\n", json!({ "events": events })));
    }

    fn calendar(&self, name: &str, extra: Value) -> String {
        let mut trigger = json!({ "kind": "calendar", "source": "agenda/scripts/agenda.ts", "minutes": -10 });
        for (field, value) in extra.as_object().unwrap() {
            trigger[field] = value.clone();
        }
        self.create(json!({ "name": name, "trigger": trigger, "function": "outils/echo" }))
    }
}

/// Départ dix minutes avant ; déplacé avant le départ, déplacé après, annulé.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_departure_follows_its_meeting() {
    let desk = Desk::with_agenda();
    desk.source(&[event("p", "Point projet", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00")]);
    let id = desk.calendar("Avant réunion", json!({}));
    // L’agent de la source en répond.
    assert_eq!(desk.line(&id).await["owner"], "agenda");

    desk.at("2030-01-05T09:00:00+01:00").await;
    let line = desk.line(&id).await;
    assert_eq!((&line["nextRunAt"], &line["nextEvent"]["title"]), (&json!("2030-01-05T08:50:00Z"), &json!("Point projet")), "{line}");

    // Déplacé à la dernière minute : la relecture d’avant départ le voit.
    desk.source(&[event("p", "Point projet", "2030-01-05T14:00:00+01:00", "2030-01-05T15:00:00+01:00")]);
    desk.at("2030-01-05T09:50:00+01:00").await;
    assert!(desk.passages(&id).is_empty());
    desk.at("2030-01-05T13:50:00+01:00").await;
    desk.at("2030-01-05T13:50:15+01:00").await;
    assert_eq!(desk.passages(&id).len(), 1);
    assert_eq!(desk.events(&id)[0]["title"], "Point projet");

    // Déplacé après son départ : il repart avant la nouvelle heure.
    desk.source(&[event("p", "Point projet", "2030-01-05T16:00:00+01:00", "2030-01-05T17:00:00+01:00")]);
    desk.at("2030-01-05T14:00:00+01:00").await;
    desk.at("2030-01-05T15:50:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 2);

    // Annulé : rien ne part.
    desk.source(&[event("q", "Revue", "2030-01-06T10:00:00+01:00", "2030-01-06T11:00:00+01:00")]);
    desk.at("2030-01-06T09:00:00+01:00").await;
    desk.source(&[]);
    desk.at("2030-01-06T09:50:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 2);
}

/// Une source en panne ou illisible garde la dernière lecture ; la panne de plus de 30 minutes se dit une fois.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_source_keeps_the_last_reading() {
    let desk = Desk::with_agenda();
    desk.source(&[event("p", "Point", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00")]);
    let id = desk.calendar("Rappel", json!({}));
    desk.at("2030-01-05T09:00:00+01:00").await;
    desk.script("// En panne.\nthrow new Error(\"service injoignable\");\n");
    desk.at("2030-01-05T09:10:00+01:00").await;
    assert!(desk.line(&id).await["sourceError"].is_null(), "panne récente");
    desk.at("2030-01-05T09:45:00+01:00").await;
    desk.at("2030-01-05T09:46:00+01:00").await;
    assert_eq!(desk.said(&id, "Agenda illisible"), 1);
    assert!(desk.line(&id).await["sourceError"].as_str().unwrap().contains("service injoignable"));
    // La relecture d’avant départ échoue : l’action part sur la dernière lecture connue.
    desk.at("2030-01-05T09:50:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 1);
    // Réponse illisible : la même chose, rien n’est annulé.
    desk.script("// Illisible.\nreturn \"pas un agenda\";\n");
    desk.at("2030-01-05T10:00:00+01:00").await;
    assert!(desk.line(&id).await["sourceError"].as_str().unwrap().contains("events"));
    assert_eq!(desk.said(&id, "Agenda illisible"), 1);
    // La source revient : la panne s’efface.
    desk.source(&[]);
    desk.at("2030-01-05T10:10:00+01:00").await;
    assert!(desk.line(&id).await["sourceError"].is_null());
}

/// Une source lente ne retient ni la boucle ni les autres automatisations, et n’est pas lue deux fois à la fois.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_source_holds_nothing_else() {
    let desk = Desk::with_agenda();
    desk.script("// Lente.\nawait new Promise((done) => setTimeout(done, 3000));\nreturn { events: [] };\n");
    desk.calendar("Lente", json!({}));
    let once = desk.once("À côté", "2030-01-05T09:00:00+01:00", None);
    let started = std::time::Instant::now();
    desk.tick("2030-01-05T09:00:00+01:00");
    desk.tick("2030-01-05T09:05:00+01:00");
    assert!(started.elapsed() < Wait::from_secs(1), "la boucle n’attend pas la source");
    assert_eq!(reading().lock().unwrap().iter().filter(|(space, _)| space == &desk.space.key()).count(), 1);
    for _ in 0..100 {
        if desk.passages(&once).len() == 1 {
            break;
        }
        tokio::time::sleep(Wait::from_millis(20)).await;
    }
    assert_eq!(desk.passages(&once).len(), 1);
    assert!(started.elapsed() < Wait::from_secs(3), "l’autre est partie pendant la lecture");
    desk.idle().await;
}

/// Deux rendez-vous à la même minute, deux occurrences d’un même rendez-vous : un passage chacun, l’un après l’autre.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn each_meeting_has_its_own_run() {
    let desk = Desk::with_agenda();
    desk.source(&[
        event("a", "Un", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00"),
        event("b", "Deux", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00"),
        event("hebdo_20300112", "Hebdo", "2030-01-12T10:00:00+01:00", "2030-01-12T11:00:00+01:00"),
        event("hebdo_20300119", "Hebdo", "2030-01-19T10:00:00+01:00", "2030-01-19T11:00:00+01:00"),
    ]);
    let id = desk.calendar("Chaque réunion", json!({}));
    desk.at("2030-01-05T09:50:00+01:00").await;
    let titles: Vec<Value> = desk.events(&id).iter().map(|event| event["title"].clone()).collect();
    assert_eq!(titles, vec![json!("Un"), json!("Deux")]);
    desk.at("2030-01-12T09:50:00+01:00").await;
    desk.at("2030-01-19T09:50:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 4);
}

/// Après une veille : en retard tant que le rendez-vous n’est pas fini, puis abandonné ; 12 h après la fin au plus.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_late_departure_has_a_limit() {
    let desk = Desk::with_agenda();
    desk.source(&[event("p", "Point", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00")]);
    let before = desk.calendar("Avant", json!({}));
    let tight = desk.calendar("Serrée", json!({ "lateMinutes": 5 }));
    let after = desk.calendar("Après", json!({ "minutes": 15, "anchor": "end" }));
    desk.at("2030-01-05T09:00:00+01:00").await;
    desk.at("2030-01-05T10:30:00+01:00").await;
    assert_eq!((desk.passages(&before).len(), desk.passages(&tight).len()), (1, 0));
    assert_eq!(desk.said(&tight, "trop tard"), 1);
    desk.at("2030-01-05T23:00:00+01:00").await;
    assert_eq!(desk.passages(&after).len(), 1, "moins de 12 h après");
    desk.source(&[event("q", "Autre", "2030-01-06T10:00:00+01:00", "2030-01-06T11:00:00+01:00")]);
    desk.at("2030-01-05T23:10:00+01:00").await;
    desk.at("2030-01-07T00:00:00+01:00").await;
    assert_eq!(desk.passages(&before).len(), 1);
    assert_eq!((desk.said(&before, "trop tard"), desk.said(&after, "trop tard")), (1, 1));
}

/// Filtres, rendez-vous précis « fait », journées entières écartées.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn filters_choose_and_a_precise_meeting_ends_the_automation() {
    let desk = Desk::with_agenda();
    let mut invited = event("i", "Point client", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00");
    invited["guests"] = json!(["a@exemple.fr"]);
    desk.source(&[
        invited,
        event("s", "Point seul", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00"),
        json!({ "id": "j", "title": "Point de la journée", "start": "2030-01-05", "end": "2030-01-06", "allDay": true, "guests": 2 }),
        event("z", "Déjeuner", "2030-01-05T12:00:00+01:00", "2030-01-05T13:00:00+01:00"),
    ]);
    let filtered = desk.calendar("Clients", json!({ "title": "point", "withGuests": true }));
    let precise = desk.calendar("Le déjeuner", json!({ "event": "z" }));
    desk.at("2030-01-05T09:50:00+01:00").await;
    assert_eq!(desk.events(&filtered).iter().map(|event| event["id"].clone()).collect::<Vec<_>>(), vec![json!("i")]);
    desk.at("2030-01-05T11:50:00+01:00").await;
    assert_eq!(desk.passages(&precise).len(), 1);
    assert_eq!(desk.line(&precise).await["status"], "active", "le rendez-vous n’est pas fini");
    desk.at("2030-01-05T13:01:00+01:00").await;
    let line = desk.line(&precise).await;
    assert_eq!((&line["status"], &line["doneStatus"]), (&json!("done"), &json!("ok")), "{line}");

    desk.source(&[event("x", "Futur", "2030-01-07T10:00:00+01:00", "2030-01-07T11:00:00+01:00")]);
    let cancelled = desk.calendar("Revue", json!({ "event": "r" }));
    desk.source(&[event("r", "Revue", "2030-01-08T10:00:00+01:00", "2030-01-08T11:00:00+01:00")]);
    desk.at("2030-01-07T09:00:00+01:00").await;
    desk.source(&[]);
    desk.at("2030-01-07T09:10:00+01:00").await;
    let line = desk.line(&cancelled).await;
    assert_eq!((&line["status"], &line["doneStatus"]), (&json!("done"), &json!("cancelled")), "{line}");
}

/// Déplacé au-delà de la fenêtre lue : une lecture large le retrouve. Il n’est ni annulé, ni « fait », et l’action suit.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_meeting_moved_far_away_is_not_cancelled() {
    let desk = Desk::with_agenda();
    let place = |day: &str| {
        desk.script(&format!(
            "// Rend la fenêtre demandée.\nconst tous = {};\nreturn {{ events: tous.filter((e) => new Date(e.start) >= new Date(input.from) && new Date(e.start) < new Date(input.to)) }};\n",
            json!([event("r", "Revue", &format!("{day}T10:00:00+01:00"), &format!("{day}T11:00:00+01:00"))])
        ));
    };
    place("2030-01-08");
    let precise = desk.calendar("Revue", json!({ "event": "r" }));
    let change = desk.calendar("Ça bouge", json!({ "on": "change", "minutes": 0 }));
    let missing = desk.calendar("Introuvable", json!({ "event": "inconnu" }));
    desk.at("2030-01-07T09:00:00+01:00").await;
    assert_eq!((&desk.line(&missing).await["status"], desk.said(&missing, "introuvable")), (&json!("done"), 1));
    place("2030-03-04");
    desk.at("2030-01-07T09:10:00+01:00").await;
    desk.at("2030-01-07T09:20:00+01:00").await;
    let line = desk.line(&precise).await;
    assert_eq!((&line["status"], &line["nextRunAt"]), (&json!("active"), &json!("2030-03-04T08:50:00Z")), "{line}");
    let changes: Vec<Value> = desk.events(&change).iter().map(|event| event["change"].clone()).collect();
    assert_eq!(changes, vec![json!("moved")]);
    desk.at("2030-03-04T09:50:00+01:00").await;
    assert_eq!(desk.passages(&precise).len(), 1);
}

/// `on: change` : la première lecture est un repère ; ajout, déplacement, modification et annulation, même pendant une
/// veille ; un rendez-vous qui entre dans la fenêtre parce que le temps passe n’est pas un ajout.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_calendar_runs_the_automation() {
    let desk = Desk::with_agenda();
    let point = event("p", "Point", "2030-01-06T10:00:00+01:00", "2030-01-06T11:00:00+01:00");
    let kept = event("k", "Gardé", "2030-01-07T10:00:00+01:00", "2030-01-07T11:00:00+01:00");
    desk.source(&[point.clone(), kept.clone()]);
    let id = desk.calendar("Ça bouge", json!({ "on": "change", "minutes": 0 }));
    desk.at("2030-01-05T09:00:00+01:00").await;
    desk.at("2030-01-05T09:05:00+01:00").await;
    assert!(desk.passages(&id).is_empty(), "la première lecture est un repère");

    let mut moved = point.clone();
    moved["start"] = json!("2030-01-06T15:00:00+01:00");
    moved["end"] = json!("2030-01-06T16:00:00+01:00");
    let added = event("n", "Nouveau", "2030-01-07T09:00:00+01:00", "2030-01-07T09:30:00+01:00");
    // Bien au-delà de la fenêtre lue avant (J+8) : le temps l’y a fait entrer.
    let later = event("l", "Loin", "2030-01-15T10:00:00+01:00", "2030-01-15T11:00:00+01:00");
    let mut renamed = kept.clone();
    renamed["place"] = json!("Salle 2");
    desk.source(&[moved.clone(), added, renamed.clone(), later.clone()]);
    desk.at("2030-01-05T09:10:00+01:00").await;
    let mut seen: Vec<(Value, Value)> = desk.events(&id).iter().map(|event| (event["change"].clone(), event["event"]["id"].clone())).collect();
    seen.sort_by_key(|(change, id)| format!("{change}{id}"));
    assert_eq!(seen, vec![(json!("added"), json!("n")), (json!("moved"), json!("p")), (json!("updated"), json!("k"))]);
    let movement = desk.events(&id).into_iter().find(|event| event["change"] == "moved").unwrap();
    assert_eq!(movement["before"]["start"], "2030-01-06T10:00:00+01:00");

    // Une veille d’une nuit : l’annulation faite entre-temps est vue à la lecture suivante.
    desk.source(&[moved, renamed, later]);
    desk.at("2030-01-05T09:11:00+01:00").await;
    assert_eq!(desk.passages(&id).len(), 3, "avant l’intervalle, pas de lecture");
    wake(&desk.state);
    desk.at("2030-01-06T08:00:00+01:00").await;
    let last = desk.events(&id).pop().unwrap();
    assert_eq!((&last["change"], &last["event"]["id"]), (&json!("cancelled"), &json!("n")), "{last}");
    assert_eq!(desk.passages(&id).len(), 4);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn five_hundred_meetings_stay_quick() {
    let desk = Desk::with_agenda();
    let events: Vec<Value> = (0..500)
        .map(|n| {
            let start = utc("2030-01-05T12:00:00+01:00") + Duration::minutes(i64::from(n) * 10);
            event(&format!("e{n}"), &format!("Réunion {n}"), &iso(start), &iso(start + Duration::minutes(30)))
        })
        .collect();
    desk.source(&events);
    let id = desk.calendar("Grosse journée", json!({}));
    desk.calendar("Changements", json!({ "on": "change", "minutes": 0 }));
    desk.at("2030-01-05T09:00:00+01:00").await;
    let started = std::time::Instant::now();
    desk.tick("2030-01-05T09:00:15+01:00");
    let tick = started.elapsed();
    let started = std::time::Instant::now();
    let line = desk.line(&id).await;
    let list = started.elapsed();
    println!("500 rendez-vous : un réveil {tick:?}, la liste {list:?}");
    assert_eq!(line["nextEvent"]["title"], "Réunion 0");
    assert!(tick < Wait::from_millis(500) && list < Wait::from_millis(500), "{tick:?} {list:?}");
    desk.idle().await;
}

/// De bout en bout : un script gardé qui lit un fichier JSON d’essai, dans un espace temporaire.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_kept_script_reads_a_test_file_end_to_end() {
    let desk = Desk::with_agenda();
    let notes = desk.space.root.join(".alfred/agents/agenda/carnet");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("agenda.md"), json!([event("f", "Depuis le fichier", "2030-01-05T10:00:00+01:00", "2030-01-05T11:00:00+01:00")]).to_string()).unwrap();
    desk.script("// Lit un agenda d’essai.\nconst lu = await api.alfred.notebook_read({ path: \"agenda.md\" });\nif (input.from >= input.to) throw new Error(\"fenêtre vide\");\nreturn { events: JSON.parse(lu.content) };\n");
    let id = desk.calendar("Fichier", json!({}));
    desk.at("2030-01-05T09:50:00+01:00").await;
    let journal = journal(&desk.state, &desk.space);
    let read: Option<String> = lock_db(&desk.state).unwrap().query_row("SELECT error FROM calendar_reads", [], |row| row.get(0)).unwrap();
    assert_eq!(desk.events(&id).first().map(|event| event["title"].clone()), Some(json!("Depuis le fichier")), "{read:?} {journal:?}");
}

/// La vraie source d’un agenda de test, lancée à la main :
/// `CALENDAR_SOURCE=/chemin/agenda.ts cargo test --lib the_real_calendar_source -- --ignored --nocapture`.
/// Le script reçoit `{ from, to }` (J−1 à J+8) et doit rendre `{ events: [...] }`. L’essai ne fait que lire.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lit un vrai agenda : CALENDAR_SOURCE=<script.ts>"]
async fn the_real_calendar_source() {
    let path = std::env::var("CALENDAR_SOURCE").expect("CALENDAR_SOURCE=/chemin/agenda.ts");
    let code = std::fs::read_to_string(&path).expect("script de la source illisible");
    let desk = Desk::with_skill("gog");
    desk.script(&code);
    let now = Utc::now();
    let input = json!({ "from": iso(now - Duration::days(1)), "to": iso(now + Duration::days(8)) });
    let scope = super::super::agent_turn::space_scope(&desk.space, "agenda-reel");
    let (output, _) = crate::agents::agent_scripts::run(&desk.state, &desk.space, "agenda/scripts/agenda.ts", scope, input).await;
    let events = read_events(&output.expect("la source a échoué")).expect("réponse illisible");
    println!("{} rendez-vous lus", events.len());
    for event in events.iter().take(10) {
        println!("{} → {} | journée={} invités={} | {} | id={}", iso(event.start), iso(event.end), event.all_day, event.guests, event.title, event.id);
    }
}

/// Un vrai agenda de test, à l’heure réelle, avec la vraie boucle (un réveil toutes les 5 s) et le vrai `gog` :
/// `CALENDAR_SOURCE=/chemin/agenda.ts CALENDAR_SECONDS=240 cargo test --lib a_real_calendar_in_real_time -- --ignored --nocapture`.
/// Une « une fois » part après une minute ; chaque rendez-vous part 10 minutes avant. On déplace ou on annule un
/// rendez-vous pendant l’essai, à la main. L’essai ne fait que lire.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lit un vrai agenda : CALENDAR_SOURCE=<script.ts>"]
async fn a_real_calendar_in_real_time() {
    let path = std::env::var("CALENDAR_SOURCE").expect("CALENDAR_SOURCE=/chemin/agenda.ts");
    let seconds: u64 = std::env::var("CALENDAR_SECONDS").ok().and_then(|text| text.parse().ok()).unwrap_or(240);
    let desk = Desk::with_skill("gog");
    desk.script(&std::fs::read_to_string(&path).expect("script de la source illisible"));
    let single = desk.once("Une fois", &iso(Utc::now() + Duration::seconds(60)), None);
    let before = desk.calendar("Avant", json!({}));
    let changes = desk.calendar("Change", json!({ "on": "change", "minutes": 0 }));
    let started = std::time::Instant::now();
    let mut told = 0;
    while started.elapsed() < Wait::from_secs(seconds) {
        super::super::clock::tick(&desk.state, chrono::Local::now().naive_local());
        tokio::time::sleep(Wait::from_secs(5)).await;
        let lines: Vec<String> = [("une fois", &single), ("avant", &before), ("change", &changes)]
            .iter()
            .flat_map(|(name, id)| desk.passages(id).into_iter().map(move |line| format!("{name} : {}", line["detail"]["output"]["recu"]["event"])))
            .collect();
        if lines.len() != told {
            told = lines.len();
            println!("{} — {} départ(s)\n  {}", chrono::Local::now().format("%H:%M:%S"), told, lines.join("\n  "));
        }
    }
    let read: (Option<String>, Option<String>) =
        lock_db(&desk.state).unwrap().query_row("SELECT read_at, error FROM calendar_reads", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    println!("dernière lecture {read:?} ; une fois : {}", desk.line(&single).await["status"]);
}
