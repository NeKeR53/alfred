//! A-40, avec une horloge d’essai : l’heure et le temps d’éveil sont donnés, rien ne dort. Les jours sont en 2101 : un
//! passage de l’essai note la vraie heure, toujours d’avant.
// Sous Windows, les essais qui lancent un script shell sont absents : leurs aides le sont donc aussi.
#![cfg_attr(windows, allow(dead_code, unused_imports))]


use rusqlite::params;
use std::time::Duration as Wait;

use chrono::Utc;

use super::super::tests::{call, journal, setup};
use super::super::timed::tests::Paris2027;
use super::super::agent_save;
use super::super::clock::tick_at;
use super::super::slot::{passage_key, running};
use super::super::origin::catch_up_label;
use super::*;
use crate::space::Space;

fn utc(text: &str) -> DateTime<Utc> {
    super::super::instant::parse_instant(text).unwrap_or_else(|| panic!("heure illisible : {text}"))
}

/// Le poste de l’essai : son horloge du mur, son temps d’éveil et la boucle.
struct Desk {
    state: Arc<AppState>,
    space: Space,
    dir: tempfile::TempDir,
    watch: Watch,
    now: DateTime<Utc>,
    awake: Duration,
}

impl Desk {
    /// Alfred s’ouvre à `at` : le premier tour de la boucle.
    fn new(at: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, space) = setup(dir.path());
        let mut desk = Self { state, space, dir, watch: Watch::default(), now: utc(at), awake: Duration::from_secs(1000) };
        desk.turn();
        desk
    }

    fn key(&self) -> String {
        self.space.key()
    }

    fn sql(&self, statement: &str, id: &str, value: Option<&str>) {
        lock_db(&self.state).unwrap().execute(statement, params![self.key(), id, value]).unwrap();
    }

    /// Une automatisation planifiée sur `outils/echo`, d’avant tous les jours de l’essai.
    fn cron(&self, name: &str, cron: &str) -> String {
        let made = agent_save(&self.state, &json!({ "name": name, "trigger": { "kind": "cron", "cron": cron }, "function": "outils/echo" })).unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        self.sql("UPDATE automations SET armed_at = ?3 WHERE space = ?1 AND id = ?2", &id, None);
        id
    }

    /// Ce qu’un passage à `at` aurait noté.
    fn ran(&self, id: &str, at: &str) {
        self.sql("UPDATE automations SET last_run_at = ?3 WHERE space = ?1 AND id = ?2", id, Some(at));
    }

    fn held(&self, id: &str) -> Option<String> {
        lock_db(&self.state)
            .unwrap()
            .query_row("SELECT missed_at FROM automations WHERE space = ?1 AND id = ?2", params![self.key(), id], |row| row.get(0))
            .unwrap()
    }

    /// Un tour de la boucle, comme dans `start` : le planning, puis le rattrapage.
    fn turn(&mut self) -> Vec<String> {
        tick_at(&self.state, self.now.naive_utc(), self.now);
        self.watch.turn(&self.state, self.now, self.awake, &Utc)
    }

    /// Le poste dort jusqu’à `at`, puis fait un tour.
    fn sleep_to(&mut self, at: &str) {
        self.now = utc(at);
        self.awake += Duration::from_secs(1);
        assert!(self.turn().is_empty(), "rien ne part au tour du réveil");
    }

    /// Le poste reste éveillé `seconds`, un tour toutes les 15 s. Rend les rattrapages lancés.
    async fn stay(&mut self, seconds: u64) -> Vec<String> {
        let mut launched = Vec::new();
        for _ in 0..seconds / 15 {
            self.now += Span::seconds(15);
            self.awake += Duration::from_secs(15);
            launched.extend(self.turn());
            self.idle().await;
        }
        launched
    }

    async fn idle(&self) {
        let prefix = passage_key(&self.key(), "");
        for _ in 0..600 {
            if !running().lock().unwrap().keys().any(|running| running.starts_with(&prefix)) {
                return;
            }
            tokio::time::sleep(Wait::from_millis(20)).await;
        }
        panic!("un passage ne finit pas");
    }

    /// Les passages partis : leur ligne au Journal.
    fn passages(&self, id: &str) -> Vec<Value> {
        journal(&self.state, &self.space).into_iter().filter(|line| line["subject"] == json!(id) && line["detail"]["trigger"].is_string()).collect()
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ten_missed_passes_leave_one_run_with_its_hour() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let id = desk.cron("Relevé", "*/30 * * * *");
    desk.sleep_to("2101-03-01T12:10:00Z");
    assert_eq!(desk.held(&id).as_deref(), Some("2101-03-01T12:00:00Z"), "la dernière seulement");
    assert!(desk.stay(105).await.is_empty(), "pas avant 2 minutes d’éveil");
    assert_eq!(desk.stay(15).await, vec![id.clone()]);
    assert_eq!(desk.held(&id), None);
    assert!(desk.stay(600).await.is_empty());

    let passages = desk.passages(&id);
    assert_eq!(passages.len(), 1, "{passages:?}");
    assert_eq!(passages[0]["summary"], "rattrapage de 12 h 00 → outils/echo — Aucun agent lancé.");
    assert_eq!(passages[0]["detail"]["output"]["recu"]["event"], json!({ "missed": "2101-03-01T12:00:00+00:00" }));
    let listed = call(&desk.state, "automations.list", Value::Null).await.unwrap();
    assert_eq!(listed["automations"][0]["lastTrigger"], "rattrapage de 12 h 00");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn each_missed_automation_runs_once() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let ids = [desk.cron("Courrier", "*/30 * * * *"), desk.cron("Décisions", "30 7 * * *"), desk.cron("Point", "0 8 * * *")];
    desk.sleep_to("2101-03-01T12:05:00Z");
    let mut launched = desk.stay(600).await;
    launched.sort();
    assert_eq!(launched, ids);
    for id in &ids {
        assert_eq!(desk.passages(id).len(), 1);
    }
}

/// Le soir d’avant se dit avec son jour.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_hour_of_the_evening_before_says_its_day() {
    let mut desk = Desk::new("2101-03-01T19:00:10Z");
    let id = desk.cron("Badminton", "0 20 * * *");
    desk.sleep_to("2101-03-02T07:10:00Z");
    assert_eq!(desk.stay(120).await, vec![id.clone()]);
    assert_eq!(desk.passages(&id)[0]["detail"]["trigger"], "rattrapage du 01/03 à 20 h 00");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn short_wakes_start_nothing_and_the_real_wake_starts_one() {
    let mut desk = Desk::new("2101-03-01T01:00:10Z");
    let id = desk.cron("Relevé", "0 * * * *");
    for at in ["2101-03-01T02:10:00Z", "2101-03-01T03:20:00Z", "2101-03-01T04:20:00Z", "2101-03-01T05:20:00Z", "2101-03-01T06:20:00Z"] {
        desk.sleep_to(at);
        assert!(desk.stay(60).await.is_empty(), "réveil court à {at}");
    }
    assert_eq!(desk.held(&id).as_deref(), Some("2101-03-01T06:00:00Z"));
    assert!(desk.passages(&id).is_empty());
    desk.sleep_to("2101-03-01T07:10:00Z");
    assert_eq!(desk.stay(300).await, vec![id.clone()]);
    assert_eq!(desk.passages(&id).len(), 1);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_normal_pass_in_a_short_wake_is_the_only_one() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let id = desk.cron("Relevé", "*/30 * * * *");
    desk.sleep_to("2101-03-01T07:45:00Z");
    desk.sleep_to("2101-03-01T07:59:30Z");
    assert!(desk.stay(60).await.is_empty());
    assert_eq!(desk.passages(&id)[0]["detail"]["trigger"], "planning");
    desk.ran(&id, "2101-03-01T08:00:00Z");
    desk.sleep_to("2101-03-01T08:05:00Z");
    assert!(desk.stay(300).await.is_empty());
    assert_eq!(desk.held(&id), None);
    assert_eq!(desk.passages(&id).len(), 1);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_five_minutes_away_is_the_catch_up() {
    for (wake, expected) in [("2101-03-01T07:53:00Z", 0), ("2101-03-01T07:52:00Z", 1)] {
        let mut desk = Desk::new("2101-03-01T07:00:10Z");
        let id = desk.cron("Relevé", "*/30 * * * *");
        desk.sleep_to(wake);
        assert_eq!(desk.stay(120).await.len(), expected, "réveil à {wake}");
        assert_eq!(desk.held(&id), None);
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_automation_already_run_since_does_not_run_again() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let by_hand = desk.cron("À la main", "30 7 * * *");
    let before = desk.cron("Avant", "30 7 * * *");
    desk.sleep_to("2101-03-01T08:00:00Z");
    desk.ran(&by_hand, "2101-03-01T08:00:20Z");
    desk.ran(&before, "2101-03-01T07:29:00Z");
    assert_eq!(desk.stay(120).await, vec![before.clone()]);
    assert_eq!(desk.held(&by_hand), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_removed_or_changed_automation_runs_nothing() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let paused = desk.cron("Pause", "30 7 * * *");
    let silently = desk.cron("Pause écrite en base", "30 7 * * *");
    let removed = desk.cron("Retirée", "30 7 * * *");
    let changed = desk.cron("Changée", "30 7 * * *");
    desk.sleep_to("2101-03-01T08:00:00Z");
    call(&desk.state, "automations.setEnabled", json!({ "id": paused, "enabled": false })).await.unwrap();
    assert_eq!(desk.held(&paused), None);
    call(&desk.state, "automations.setEnabled", json!({ "id": paused, "enabled": true })).await.unwrap();
    desk.sql("UPDATE automations SET enabled = 0 WHERE space = ?1 AND id = ?2 AND ?3 IS NULL", &silently, None);
    call(&desk.state, "automations.remove", json!({ "id": removed })).await.unwrap();
    agent_save(&desk.state, &json!({ "id": changed, "trigger": { "kind": "cron", "cron": "0 9 * * *" } })).unwrap();
    assert!(desk.stay(300).await.is_empty());
    assert_eq!(desk.held(&silently), None);
    assert_eq!(desk.held(&changed), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_automation_created_or_resumed_after_the_hour_is_not_concerned() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let id = desk.cron("Neuve", "30 7 * * *");
    desk.sql("UPDATE automations SET armed_at = ?3 WHERE space = ?1 AND id = ?2", &id, Some("2101-03-01T07:45:00Z"));
    desk.sleep_to("2101-03-01T08:00:00Z");
    assert_eq!(desk.held(&id), None);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_busy_automation_keeps_its_hour_without_a_refusal() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let id = desk.cron("Longue", "30 7 * * *");
    desk.sleep_to("2101-03-01T08:00:00Z");
    let slot = Slot::take(&desk.state, &desk.key(), &id).unwrap();
    for _ in 0..20 {
        desk.now += Span::seconds(15);
        desk.awake += Duration::from_secs(15);
        assert!(desk.turn().is_empty());
    }
    assert!(desk.held(&id).is_some());
    assert!(journal(&desk.state, &desk.space).iter().all(|line| line["status"] != "error"), "aucun refus");
    drop(slot);
    assert_eq!(desk.stay(15).await, vec![id.clone()]);
    assert_eq!(desk.passages(&id).len(), 1);
}

/// Alfred redémarre pendant l’attente : l’heure est en base ; elle part après 2 minutes d’éveil, une fois.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_held_hour_survives_a_restart() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let id = desk.cron("Relevé", "30 7 * * *");
    desk.sleep_to("2101-03-01T08:00:00Z");
    desk.stay(30).await;
    let state = AppState::new(&desk.dir.path().join("data")).unwrap();
    state.set_space(Some(desk.space.clone()));
    desk.state = state;
    desk.watch = Watch::default();
    desk.now = utc("2101-03-01T08:05:00Z");
    assert!(desk.turn().is_empty());
    assert!(desk.stay(105).await.is_empty());
    assert_eq!(desk.stay(15).await, vec![id.clone()]);
    assert_eq!(desk.passages(&id).len(), 1);
}

/// Alfred fermé à l’heure dite (ou un autre espace ouvert) : perdue, comme avant.
#[tokio::test(flavor = "multi_thread")]
async fn an_hour_passed_while_closed_is_lost() {
    let mut desk = Desk::new("2101-03-01T07:00:10Z");
    let id = desk.cron("Relevé", "30 7 * * *");
    desk.watch = Watch::default();
    desk.now = utc("2101-03-01T08:00:00Z");
    assert!(desk.turn().is_empty());
    assert!(desk.stay(300).await.is_empty());
    assert_eq!(desk.held(&id), None);

    desk.state.set_space(None);
    desk.sleep_to("2101-03-02T07:00:00Z");
    desk.state.set_space(Some(desk.space.clone()));
    desk.sleep_to("2101-03-02T08:00:00Z");
    assert_eq!(desk.held(&id), None, "l’espace n’était pas ouvert au tour d’avant");
}

/// Figé sans dormir : même calcul.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_frozen_computer_catches_up_too() {
    let mut desk = Desk::new("2101-03-01T07:29:50Z");
    let id = desk.cron("Relevé", "30 7 * * *");
    desk.now += Span::minutes(10);
    desk.awake += Duration::from_secs(600);
    assert!(desk.turn().is_empty());
    assert_eq!(desk.stay(120).await, vec![id]);
}

#[test]
fn summer_time_and_a_clock_set_back_invent_no_missed_hour() {
    let night = Cron::parse("30 2 * * *").unwrap();
    // 28 mars 2027 : 2 h 30 n’existe pas.
    assert_eq!(latest_missed(&night, utc("2027-03-28T00:00:00Z"), utc("2027-03-28T05:00:00Z"), &Paris2027), None);
    // 31 octobre 2027 : 2 h 30 deux fois, la dernière compte.
    assert_eq!(latest_missed(&night, utc("2027-10-30T23:00:00Z"), utc("2027-10-31T05:00:00Z"), &Paris2027), Some(utc("2027-10-31T01:30:00Z")));
    let often = Cron::parse("* * * * *").unwrap();
    assert_eq!(latest_missed(&often, utc("2027-01-05T12:00:00Z"), utc("2027-01-05T11:00:00Z"), &Paris2027), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pass_before_the_repeated_hour_is_not_played_again() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let made = agent_save(&state, &json!({ "name": "Nuit", "trigger": { "kind": "cron", "cron": "30 2 * * *" }, "function": "outils/echo" })).unwrap();
    let key = space.key();
    lock_db(&state)
        .unwrap()
        .execute(
            "UPDATE automations SET armed_at = NULL, last_run_at = '2027-10-31T00:30:00Z', last_trigger = 'planning' WHERE space = ?1 AND id = ?2",
            params![key, made["id"].as_str().unwrap()],
        )
        .unwrap();
    let mut watch = Watch::default();
    let second = Duration::from_secs(1);
    watch.turn(&state, utc("2027-10-31T00:45:00Z"), second, &Paris2027);
    watch.turn(&state, utc("2027-10-31T03:00:00Z"), second * 2, &Paris2027);
    assert!(watch.turn(&state, utc("2027-10-31T03:00:15Z"), second * 200, &Paris2027).is_empty());
}

#[test]
fn the_label_says_the_day_when_it_is_not_today() {
    let day = |text| NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap();
    let missed = day("2027-01-05").and_hms_opt(7, 30, 0).unwrap();
    assert_eq!(catch_up_label(missed, day("2027-01-05")), "rattrapage de 7 h 30");
    assert_eq!(catch_up_label(missed, day("2027-01-06")), "rattrapage du 05/01 à 7 h 30");
}
