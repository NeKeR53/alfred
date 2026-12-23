//! Les octets d’une empreinte effacée quittent la base, son journal et son index partagé. Les empreintes sont inventées.

use std::collections::HashSet;
use std::time::Instant;

use super::super::{identity, scrub};
use super::*;

/// Une empreinte inventée, toujours la même pour un même numéro.
fn print(number: u64) -> Vec<u8> {
    let mut seed = number.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / 16_777_216.0 - 0.5
    };
    store::embedding_to_blob(&(0..256).map(|_| next()).collect::<Vec<_>>())
}

/// Combien de ces empreintes ont encore un morceau, même de 11 octets, dans l’un des trois fichiers.
fn left(base: &Path, prints: impl Iterator<Item = u64>) -> usize {
    let mut pieces = std::collections::HashMap::new();
    let mut quick = vec![false; 1 << 24];
    for number in prints {
        for piece in print(number).as_chunks::<4>().0.windows(2) {
            let piece = u64::from_le_bytes([piece[0], piece[1]].concat().try_into().unwrap());
            quick[(piece & 0xFF_FFFF) as usize] = true;
            pieces.insert(piece, number);
        }
    }
    let mut seen: HashSet<u64> = HashSet::new();
    for suffix in ["", "-wal", "-shm"] {
        let Ok(bytes) = std::fs::read(format!("{}{suffix}", base.display())) else { continue };
        let mut window = 0u64;
        for byte in bytes {
            window = window >> 8 | u64::from(byte) << 56;
            if quick[(window & 0xFF_FFFF) as usize] {
                seen.extend(pieces.get(&window).copied());
            }
        }
    }
    seen.len()
}

fn base(state: &AppState) -> PathBuf {
    state.data_dir.join("alfred.sqlite")
}

fn speakers(state: &AppState, meeting: &str, prints: std::ops::Range<u64>) {
    let db = db(state).unwrap();
    db.execute("DELETE FROM meeting_speakers WHERE meeting = ?1", [meeting]).unwrap();
    for (speaker, number) in prints.enumerate() {
        db.execute(
            "INSERT INTO meeting_speakers (meeting, speaker, name, voice, embedding, speech_ms) VALUES (?1, ?2, ?3, ?4, ?5, 5000)",
            rusqlite::params![meeting, speaker as i64, (speaker == 0).then_some("Paul"), (speaker == 0).then_some("v-paul"), print(number)],
        )
        .unwrap();
    }
}

fn create(state: &AppState, id: &str, old: bool) {
    let db = db(state).unwrap();
    store::create(&db, &store::NewMeeting { id, title: "Point", source: "record", status: "ready", language: "fr", model: "essai" }).unwrap();
    for at in 0..20 {
        store::add_segment(&db, id, at * 5_000, (at + 1) * 5_000, &format!("Passage {at}.")).unwrap();
    }
    if old {
        db.execute("UPDATE meetings SET drops_prints = 0 WHERE id = ?1", [id]).unwrap();
    }
}

fn keep(state: &AppState, id: &str, name: &str, number: u64) {
    db(state).unwrap().execute("INSERT INTO meeting_voices (id, name, embedding, samples, updated_at) VALUES (?1, ?2, ?3, 1, '2026-12-01')", rusqlite::params![id, name, print(number)]).unwrap();
}

const KEPT: [u64; 2] = [900_001, 900_002];

/// `meetings` réunions d’avant de 3 voix, séparées `passes` fois, et deux voix gardées exprès. Rend le nombre
/// d’empreintes écrites.
fn past(state: &AppState, meetings: u64, passes: u64) -> u64 {
    keep(state, "v-paul", "Paul", KEPT[0]);
    keep(state, "v-claire", "Claire", KEPT[1]);
    for meeting in 0..meetings {
        create(state, &format!("ancienne-{meeting}"), true);
    }
    for pass in 0..passes {
        for meeting in 0..meetings {
            let first = (pass * meetings + meeting) * 3;
            speakers(state, &format!("ancienne-{meeting}"), first..first + 3);
        }
    }
    meetings * passes * 3
}

/// Tout ce que la base garde, empreintes des réunions et réglages à part.
fn kept(state: &AppState) -> String {
    let db = db(state).unwrap();
    let mut all = String::new();
    for query in [
        "SELECT json_array(id, title, created_at, status) FROM meetings ORDER BY id",
        "SELECT json_array(meeting, speaker, name, voice, speech_ms) FROM meeting_speakers ORDER BY meeting, speaker",
        "SELECT json_array(meeting, idx, start_ms, end_ms, text, speaker) FROM meeting_segments ORDER BY meeting, idx",
        "SELECT json_array(id, name, hex(embedding), samples) FROM meeting_voices ORDER BY id",
        "SELECT json_array(meeting, kind, ref, text) FROM meeting_search ORDER BY rowid",
    ] {
        let mut statement = db.prepare(query).unwrap();
        for row in statement.query_map([], |row| row.get::<_, String>(0)).unwrap() {
            all.push_str(&row.unwrap());
        }
    }
    all
}

fn setting(state: &AppState, key: &str) -> Option<Value> {
    crate::app_db::get_setting(&db(state).unwrap(), key).unwrap()
}

const TO_CLEAN: &str = "meetings.printsToClean";

fn once(state: &AppState) -> bool {
    scrub::once(&state.app_db, &base(state)).unwrap()
}

/// Les empreintes des réunions d’avant : la colonne vide ne suffit pas, le fichier en garde des copies.
#[test]
fn old_prints_leave_the_file_too() {
    for (meetings, passes) in [(12, 1), (60, 8)] {
        let (_dir, state) = state();
        let base = base(&state);
        let count = past(&state, meetings, passes);
        let before = kept(&state);
        assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), Some(meetings as usize * 3));
        assert!(left(&base, 0..count) > 0, "l’essai voit bien les copies que SQLite laisse");
        assert!(setting(&state, scrub::OLD_DONE).is_none(), "rien n’est dit fait avant la fin");
        assert!(once(&state));
        assert_eq!((left(&base, 0..count), left(&base, KEPT.into_iter())), (0, 2), "{meetings} réunions, {passes} passes");
        assert_eq!(kept(&state), before);
        assert!(setting(&state, scrub::OLD_DONE).is_some() && setting(&state, TO_CLEAN).is_none());
        assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), None, "une seule fois");
        // Alfred continue d’écrire et de lire avec la même connexion.
        create(&state, "ensuite", false);
        assert_eq!(store::list(&db(&state).unwrap()).unwrap().len(), meetings as usize + 1);
    }
}

/// « Oublier Paul », une réunion supprimée, la fin d’une réunion : le nettoyage part seul, sans bloquer la commande.
#[tokio::test(flavor = "multi_thread")]
async fn forgetting_deleting_and_finishing_clean_the_file() {
    let (_dir, state) = state();
    let base = base(&state);
    let count = past(&state, 12, 3);
    identity::erase_old_prints(&db(&state).unwrap()).unwrap();
    assert!(once(&state));
    // Trois réunions d’aujourd’hui, chacune séparée plusieurs fois.
    let today = ["finie", "supprimee", "oubliee"];
    for id in today {
        create(&state, id, false);
    }
    for pass in 0..5 {
        for (at, id) in today.into_iter().enumerate() {
            let first = 10_000 + (pass * 3 + at as u64) * 3;
            speakers(&state, id, first..first + 3);
        }
    }
    let live = 10_000..10_045;
    assert!(left(&base, live.clone()) > 0);
    identity::drop_prints(&db(&state).unwrap(), "finie").unwrap();
    let start = Instant::now();
    delete(&state, "supprimee").unwrap();
    forget_known_voice(&state, "v-paul").unwrap();
    assert!(start.elapsed() < Duration::from_secs(1), "la commande n’attend pas le nettoyage");
    // La réunion encore en cours garde les siennes : Claire et l’inconnu de la dernière passe.
    let until = Instant::now() + Duration::from_secs(60);
    while setting(&state, TO_CLEAN).is_some() {
        assert!(Instant::now() < until, "le nettoyage n’a pas fini");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!((left(&base, 0..count), left(&base, live), left(&base, [KEPT[0]].into_iter()), left(&base, [KEPT[1]].into_iter())), (0, 2, 0, 1));
}

/// Alfred fermé avant le nettoyage, base occupée par une écriture, puis par une lecture : rien n’est dit fait, et l’essai
/// suivant finit.
#[test]
fn a_cut_or_a_busy_base_leaves_the_work_to_the_next_start() {
    let (folder, first) = state();
    let base = base(&first);
    let count = past(&first, 12, 2);
    let before = kept(&first);
    identity::erase_old_prints(&db(&first).unwrap()).unwrap();
    drop(first);
    let state = AppState::new(folder.path()).unwrap();
    assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), Some(0), "le démarrage suivant reprend");
    let other = rusqlite::Connection::open(&base).unwrap();
    for hold in ["BEGIN IMMEDIATE", "BEGIN; SELECT COUNT(*) FROM meetings"] {
        other.execute_batch(hold).unwrap();
        assert!(!once(&state), "{hold}");
        assert!(setting(&state, scrub::OLD_DONE).is_none() && setting(&state, TO_CLEAN).is_some(), "{hold}");
        other.execute_batch("ROLLBACK").unwrap();
        assert_eq!(kept(&state), before);
    }
    drop(other);
    assert!(once(&state));
    assert_eq!((left(&base, 0..count), kept(&state)), (0, before));
    assert!(setting(&state, scrub::OLD_DONE).is_some());
}

/// Du volume autour des empreintes, en Mo.
fn weight(state: &AppState, megabytes: u64) {
    let db = db(state).unwrap();
    let tx = db.unchecked_transaction().unwrap();
    for at in 0..megabytes * 64 {
        let text: String = (0..12).map(|part| base64_of(&print(1_000_000 + at * 12 + part))).collect();
        tx.execute("INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, 'essai', '2026-12-01', ?2)", rusqlite::params![format!("c{at}"), text]).unwrap();
    }
    tx.commit().unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Écrit et lit d’abord, comme une transaction d’Alfred. Rend son attente.
fn write(state: &AppState) -> Duration {
    let start = Instant::now();
    let db = db(state).unwrap();
    let tx = db.unchecked_transaction().unwrap();
    let count = crate::app_db::get_setting(&tx, "essai").unwrap().and_then(|value| value.as_i64()).unwrap_or(0);
    crate::app_db::set_setting(&tx, "essai", &json!(count + 1)).unwrap();
    tx.commit().unwrap();
    start.elapsed()
}

/// Une écriture, `after` le début d’une réécriture. Rend son attente et le résultat de l’essai.
fn write_at(state: &Arc<AppState>, after: Duration) -> (Duration, bool) {
    let cleaning = state.clone();
    let cleaner = std::thread::spawn(move || once(&cleaning));
    // La réécriture attend d’abord une seconde calme.
    std::thread::sleep(Duration::from_secs(1) + after);
    let waited = write(state);
    (waited, cleaner.join().unwrap())
}

/// La réécriture ne prend jamais le verrou d’écriture : une transaction qui a déjà lu n’attendrait pas, SQLite la
/// refuserait aussitôt. Les écritures partent juste après la copie, là où le journal se vide.
#[test]
fn no_write_is_refused_between_the_copy_and_the_swap() {
    let (_dir, state) = state();
    past(&state, 12, 2);
    let mut written = 0;
    for _ in 0..5 {
        let stop = Arc::new(AtomicBool::new(false));
        let mut writer = None;
        let swapped = crate::app_db_rewrite::rewrite(&state.app_db, &base(&state), |_| {
            let (state, stop, (first, started)) = (state.clone(), stop.clone(), std::sync::mpsc::channel());
            writer = Some(std::thread::spawn(move || {
                let mut count = 0;
                while !stop.load(Ordering::SeqCst) {
                    write(&state);
                    count += 1;
                    let _ = first.send(());
                }
                count
            }));
            started.recv().unwrap();
            Ok(())
        });
        stop.store(true, Ordering::SeqCst);
        written += writer.unwrap().join().expect("aucune écriture n’est refusée");
        assert!(!swapped.unwrap(), "une base qui a changé n’est pas remplacée");
    }
    assert_eq!(setting(&state, "essai"), Some(json!(written)), "rien ne se perd");
}

/// Une écriture arrive à chaque moment de la réécriture : elle réussit toujours, sans attendre longtemps, et rien ne se
/// perd. Le nettoyage finit ensuite.
#[test]
fn a_write_always_goes_first() {
    let (_dir, state) = state();
    let base = base(&state);
    let count = past(&state, 12, 2);
    weight(&state, 10);
    let before = kept(&state);
    identity::erase_old_prints(&db(&state).unwrap()).unwrap();
    let moments = [5u64, 15, 30, 60, 120];
    for after in moments {
        let (waited, _) = write_at(&state, Duration::from_millis(after));
        assert!(waited < Duration::from_secs(4), "l’écriture a attendu {waited:?}");
    }
    assert_eq!(setting(&state, "essai"), Some(json!(moments.len())));
    assert!(once(&state));
    assert_eq!((left(&base, 0..count), kept(&state)), (0, before));
}

/// Mesure sur de grosses bases : `ALFRED_BASE_MO=23,250,1000`.
#[test]
#[ignore = "mesure : de grosses bases, à lancer seul"]
fn how_long_a_big_base_takes() {
    for megabytes in std::env::var("ALFRED_BASE_MO").unwrap_or("23,250".into()).split(',').map(|size| size.trim().parse::<u64>().unwrap()) {
        let (_dir, state) = state();
        let base = base(&state);
        let count = past(&state, 60, 8);
        weight(&state, megabytes);
        let before = kept(&state);
        identity::erase_old_prints(&db(&state).unwrap()).unwrap();
        let stays = left(&base, 0..count);
        // Alfred lit sans arrêt pendant la réécriture : l’échange des deux fichiers se voit dans la pire attente.
        let cleaning = state.clone();
        let start = Instant::now();
        let cleaner = std::thread::spawn(move || (once(&cleaning), start.elapsed()));
        let mut read = Duration::ZERO;
        while !cleaner.is_finished() {
            let start = Instant::now();
            assert!(setting(&state, "absent").is_none());
            read = read.max(start.elapsed());
            std::thread::sleep(Duration::from_millis(1));
        }
        let (done, took) = cleaner.join().unwrap();
        assert!(done);
        let alone = took - Duration::from_secs(1);
        assert_eq!((left(&base, 0..count), left(&base, KEPT.into_iter()), kept(&state)), (0, 2, before));
        // Une écriture à cinq moments de la réécriture.
        let (mut worst, mut cut) = (Duration::ZERO, 0);
        for step in 0..5 {
            scrub::mark(&db(&state).unwrap()).unwrap();
            let (waited, done) = write_at(&state, alone * step / 5);
            worst = worst.max(waited);
            cut += usize::from(!done);
        }
        let size = std::fs::metadata(&base).unwrap().len() / 1_000_000;
        println!("{size} Mo : {stays} empreintes lisibles avant, 0 après ; réécriture {} ms ; pire attente d’une lecture {} ms, d’une écriture {} ms, {cut} essais à refaire sur 5", alone.as_millis(), read.as_millis(), worst.as_millis());
    }
}

/// Disque plein, sur un petit volume réel : `ALFRED_PETIT_DISQUE=/Volumes/…` (60 Mo).
#[test]
#[ignore = "demande un petit volume"]
fn a_full_disk_changes_nothing_and_is_tried_again() {
    let dir = PathBuf::from(std::env::var("ALFRED_PETIT_DISQUE").unwrap()).join("essai");
    let state = AppState::new(&dir).unwrap();
    let base = base(&state);
    let count = past(&state, 12, 2);
    weight(&state, 20);
    let before = kept(&state);
    identity::erase_old_prints(&db(&state).unwrap()).unwrap();
    // Le reste du volume, sauf 5 Mo.
    let filler = dir.join("plein");
    let mut file = std::fs::File::create(&filler).unwrap();
    while std::io::Write::write_all(&mut file, &[1u8; 1_000_000]).is_ok() {}
    let full = file.metadata().unwrap().len();
    file.set_len(full - 5_000_000).unwrap();
    let error = scrub::once(&state.app_db, &base).unwrap_err();
    println!("disque plein : {}", error.message);
    assert!(!dir.join("alfred-nettoyage.sqlite").exists(), "la copie coupée ne garde pas la place");
    assert!(setting(&state, scrub::OLD_DONE).is_none() && setting(&state, TO_CLEAN).is_some());
    assert_eq!(kept(&state), before);
    // Fermé d’abord : un fichier ouvert garde sa place.
    drop(file);
    std::fs::remove_file(filler).unwrap();
    assert!(once(&state));
    assert_eq!((left(&base, 0..count), kept(&state)), (0, before));
    drop(state);
    std::fs::remove_dir_all(dir).unwrap();
}
