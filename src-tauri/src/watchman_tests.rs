//! Le gardien des verrous (AP-185), sans attente réelle et avec un témoin à la place du système.

use super::*;

const SECOND: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Witness {
    told: Vec<String>,
    restarts: usize,
}

impl Effects for Witness {
    fn notify(&mut self, _title: &str, body: &str) {
        self.told.push(body.to_string());
    }

    fn running(&mut self) -> Vec<String> {
        vec!["releve".into()]
    }

    fn restart(&mut self) {
        self.restarts += 1;
    }
}

/// Une garde neuve, comme après un redémarrage : seul le fichier reste.
fn guard(dir: &Path, restart_allowed: bool) -> Guard {
    Guard::new(dir.join(FILE), restart_allowed)
}

fn blocked() -> Vec<Held> {
    vec![Held { name: "pastille", place: "src/pill/mod.rs:1".into(), seconds: 61 }]
}

/// La pastille tenue : le journal nomme le fichier et la ligne à 30 s, le redémarrage est demandé à 60 s.
#[test]
fn a_held_lock_is_named_then_asks_for_a_restart() {
    static LOCK: crate::held::Mutex<()> = crate::held::Mutex::new("essai-gardien", ());
    let held = LOCK.lock().unwrap();
    let line = line!() - 1;
    let taken = LOCK.taken().expect("pris");
    let mut watch = Watch::default();
    let mut logged = Vec::new();
    let start = Duration::from_secs(1_000);
    for probe in 0..=12 {
        let after = probe * 5;
        let found = watch.look(start + SECOND * after, &[taken], |line| logged.push(line.to_string()));
        assert_eq!(found.len(), usize::from(after >= 60), "à {after} s");
        assert_eq!(logged.len(), usize::from(after >= 30), "à {after} s");
    }
    assert_eq!(logged.len(), 1, "une seule ligne");
    assert!(logged[0].contains("essai-gardien") && logged[0].contains(&format!("{}:{line}", file!())), "{}", logged[0]);
    drop(held);
    assert!(LOCK.taken().is_none(), "rendu : plus rien");
    // Repris depuis : c’est une autre prise, le compte repart.
    let _again = LOCK.lock().unwrap();
    assert!(watch.look(start + SECOND * 120, &[LOCK.taken().unwrap()], |_| {}).is_empty());
}

#[test]
fn restarts_are_bounded_to_two_an_hour() {
    let dir = tempfile::tempdir().unwrap();
    let mut witness = Witness::default();
    for epoch in [10, 20, 30, 40] {
        guard(dir.path(), true).act(&blocked(), Duration::from_secs(100), epoch, &mut witness);
    }
    assert_eq!(witness.restarts, 2);
    assert_eq!(witness.told.last().unwrap(), "Relancez-le pour reprendre.");
    guard(dir.path(), true).act(&blocked(), Duration::from_secs(100), 3_700, &mut witness);
    assert_eq!(witness.restarts, 3, "une heure après, il peut de nouveau");
}

/// Un Mac lent, une veille, un réveil : ni le temps seul ni le nombre d’essais seul ne font un gel.
#[test]
fn a_slow_mac_a_sleep_or_a_wake_is_not_a_freeze() {
    static LOCK: crate::held::Mutex<()> = crate::held::Mutex::new("essai-lent", ());
    let start = Duration::from_secs(1_000);
    let held = LOCK.lock().unwrap();
    let taken = LOCK.taken().unwrap();
    // En veille, le temps d’éveil ne bouge pas, même après beaucoup d’essais.
    let mut watch = Watch::default();
    for _ in 0..100 {
        assert!(watch.look(start, &[taken], |_| panic!("rien à noter")).is_empty());
    }
    // Un gardien ralenti voit un long temps en deux essais : pas encore.
    let mut watch = Watch::default();
    for after in [0, 3_600] {
        assert!(watch.look(start + SECOND * after, &[taken], |_| panic!("rien à noter")).is_empty());
    }
    // Un verrou très demandé, rendu et repris entre les essais : jamais un gel.
    drop(held);
    let mut watch = Watch::default();
    for probe in 0..60 {
        let held = LOCK.lock().unwrap();
        assert!(watch.look(start + SECOND * probe * 5, &[LOCK.taken().unwrap()], |_| panic!("rien à noter")).is_empty());
        drop(held);
    }
}

/// Après une minute de gel : un seul redémarrage, une notification, et le retour sans grande fenêtre.
#[test]
fn a_freeze_gives_one_restart_one_notification_and_no_window() {
    static LOCK: crate::held::Mutex<()> = crate::held::Mutex::new("essai-un-seul", ());
    let dir = tempfile::tempdir().unwrap();
    let mut witness = Witness::default();
    let mut guard = guard(dir.path(), RESTART);
    let mut watch = Watch::default();
    let _held = LOCK.lock().unwrap();
    for probe in 0..100 {
        let now = Duration::from_secs(1_000) + SECOND * probe * 5;
        let stuck = watch.look(now, &[LOCK.taken().unwrap()], |_| {});
        guard.act(&stuck, now, 10 + u64::from(probe) * 5, &mut witness);
        assert_eq!(witness.restarts, usize::from(probe >= 12), "essai {probe}");
    }
    assert_eq!(witness.told, ["Il redémarre pour reprendre."]);
    let mut args: Vec<std::ffi::OsString> = vec!["alfred".into()];
    hide(&mut args);
    hide(&mut args);
    assert_eq!(args.len(), 2, "le drapeau une seule fois");
    assert!(crate::background::starts_hidden(args.iter()));
}

/// Éteint : prévenu une fois, sans redémarrage.
#[test]
fn switched_off_it_only_warns_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut witness = Witness::default();
    let mut guard = guard(dir.path(), false);
    for _ in 0..3 {
        guard.act(&blocked(), Duration::from_secs(100), 10, &mut witness);
    }
    assert_eq!(witness.restarts, 0);
    assert_eq!(witness.told, ["Relancez-le pour reprendre."]);
}

/// Réunion ou dictée : prévenu seulement tant que le son arrive ; l’enregistrement fini et le gel là, il redémarre.
#[test]
fn a_recording_that_advances_is_never_cut() {
    let dir = tempfile::tempdir().unwrap();
    let mut witness = Witness::default();
    let mut guard = guard(dir.path(), true);
    for epoch in 0..5 {
        recording_beat();
        guard.act(&blocked(), crate::awake::now(), 10 + epoch, &mut witness);
    }
    assert_eq!(witness.restarts, 0);
    assert_eq!(witness.told, ["L’enregistrement continue. Alfred redémarrera quand il sera fini."]);
    guard.act(&blocked(), crate::awake::now() + RECORDING_ALIVE * 2, 20, &mut witness);
    assert_eq!(witness.restarts, 1, "il ne reçoit plus rien : le redémarrage part");
}

/// Le gel d’essai : jamais sous l’identifiant de l’utilisateur, et une seule fois par demande.
#[test]
fn the_trial_freeze_exists_in_a_trial_copy_only() {
    let value = Some(std::ffi::OsString::from("/essai/gel"));
    assert_eq!(trial_file("app.alfred.desktop", value.clone()), None);
    assert_eq!(trial_file("app.alfred.essai", value), Some(PathBuf::from("/essai/gel")));
    assert_eq!(trial_file("app.alfred.essai", None), None);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("gel");
    std::fs::write(&file, "pastille\n").unwrap();
    assert_eq!(asked(&file).as_deref(), Some("pastille"));
    assert_eq!(asked(&file), None, "au retour, rien ne regèle");
}

#[test]
fn coming_back_says_what_resumed_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut witness = Witness::default();
    guard(dir.path(), true).act(&blocked(), Duration::from_secs(100), 10, &mut witness);
    let file = dir.path().join(FILE);
    let (title, body) = came_back(&file, |id| (id == "releve").then(|| "Relevé".to_string())).unwrap();
    assert_eq!((title.as_str(), body.as_str()), ("Alfred a redémarré après un blocage.", "Il reprend : Relevé."));
    assert!(came_back(&file, |_| None).is_none());
}
