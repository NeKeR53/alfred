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
    crate::kernel::app_db::get_setting(&db(state).unwrap(), key).unwrap()
}

/// Alfred se ferme, puis se rouvre comme au démarrage : la base se nettoie s’il le faut, avant de s’ouvrir.
fn restart(folder: &Path, state: Arc<AppState>) -> Arc<AppState> {
    let base = base(&state);
    drop(state);
    if scrub::needed(&base) {
        assert!(scrub::at_start(&base));
    }
    AppState::new(folder).unwrap()
}

/// Les empreintes des réunions d’avant : la colonne vide ne suffit pas, le fichier en garde des copies.
#[test]
fn old_prints_leave_the_file_too() {
    for (meetings, passes) in [(12, 1), (60, 8)] {
        let (folder, state) = state();
        let base = base(&state);
        let count = past(&state, meetings, passes);
        let before = kept(&state);
        assert!(!scrub::needed(&base), "rien d’effacé : le démarrage ne nettoie rien");
        assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), Some(meetings as usize * 3));
        assert!(left(&base, 0..count) > 0, "l’essai voit bien les copies que SQLite laisse");
        assert!(setting(&state, scrub::OLD_DONE).is_none(), "rien n’est dit fait avant la fin");
        let state = restart(folder.path(), state);
        assert_eq!((left(&base, 0..count), left(&base, KEPT.into_iter())), (0, 2), "{meetings} réunions, {passes} passes");
        assert_eq!(kept(&state), before);
        assert!(setting(&state, scrub::OLD_DONE).is_some() && !scrub::needed(&base));
        assert_eq!(identity::erase_old_prints(&db(&state).unwrap()).unwrap(), None, "une seule fois");
        assert!(!scrub::needed(&base));
    }
}

/// « Oublier Paul », une réunion supprimée, la fin d’une réunion : le démarrage suivant nettoie le fichier.
#[test]
fn forgetting_deleting_and_finishing_clean_the_file() {
    let (folder, state) = state();
    let base = base(&state);
    let count = past(&state, 12, 3);
    identity::erase_old_prints(&db(&state).unwrap()).unwrap();
    let state = restart(folder.path(), state);
    // Une réunion sans voix séparée n’a rien à effacer.
    create(&state, "muette", false);
    identity::drop_prints(&db(&state).unwrap(), "muette").unwrap();
    assert!(!scrub::needed(&base));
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
    let steps: [&dyn Fn(&AppState); 3] = [
        &|state| identity::drop_prints(&db(state).unwrap(), "finie").unwrap(),
        &|state| drop(delete(state, "supprimee").unwrap()),
        &|state| drop(forget_known_voice(state, "v-paul").unwrap()),
    ];
    let mut state = state;
    for step in steps {
        step(&state);
        assert!(scrub::needed(&base));
        state = restart(folder.path(), state);
        assert!(!scrub::needed(&base));
    }
    // La réunion « oubliee » n’est pas finie : elle garde Claire et l’inconnu de la dernière passe.
    assert_eq!((left(&base, 0..count), left(&base, live), left(&base, [KEPT[0]].into_iter()), left(&base, [KEPT[1]].into_iter())), (0, 2, 0, 1));
}

/// Base tenue par un autre programme, en écriture puis en lecture : Alfred s’ouvre quand même, rien n’est dit fait, et le
/// démarrage d’après finit.
#[test]
fn a_base_held_by_another_program_waits_for_the_next_start() {
    let (folder, first) = state();
    let base = base(&first);
    let count = past(&first, 12, 2);
    let before = kept(&first);
    identity::erase_old_prints(&db(&first).unwrap()).unwrap();
    drop(first);
    let other = rusqlite::Connection::open(&base).unwrap();
    for hold in ["BEGIN IMMEDIATE", "BEGIN; SELECT COUNT(*) FROM meetings"] {
        other.execute_batch(hold).unwrap();
        let start = Instant::now();
        assert!(!scrub::at_start(&base), "{hold}");
        assert!(start.elapsed() < Duration::from_secs(10), "{hold}");
        other.execute_batch("ROLLBACK").unwrap();
        let state = AppState::new(folder.path()).unwrap();
        assert!(setting(&state, scrub::OLD_DONE).is_none() && scrub::needed(&base), "{hold}");
        assert_eq!(kept(&state), before);
    }
    drop(other);
    assert!(scrub::at_start(&base));
    let state = AppState::new(folder.path()).unwrap();
    assert_eq!((left(&base, 0..count), kept(&state)), (0, before));
    assert!(setting(&state, scrub::OLD_DONE).is_some());
}

/// Un autre programme écrit pendant les nettoyages : aucune ligne ne se perd, la base reste saine et garde son fichier.
#[test]
fn another_program_that_writes_loses_nothing() {
    let (_dir, state) = state();
    let base = base(&state);
    past(&state, 12, 2);
    drop(state);
    let file = std::fs::metadata(&base).unwrap();
    let stop = AtomicBool::new(false);
    let written = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut written = 0i64;
            while !stop.load(Ordering::SeqCst) {
                // Comme `sqlite3` lancé à la main : la base s’ouvre, s’écrit et se ferme.
                let other = rusqlite::Connection::open(&base).unwrap();
                other.busy_timeout(Duration::from_secs(20)).unwrap();
                other.execute("INSERT INTO conversations (id, space, updated_at, data) VALUES (?1, 'essai', '2026-12-01', ?1)", [format!("c{written}")]).unwrap();
                written += 1;
            }
            written
        });
        for _ in 0..20 {
            let _ = scrub::at_start(&base);
        }
        stop.store(true, Ordering::SeqCst);
        writer.join().unwrap()
    });
    let db = rusqlite::Connection::open(&base).unwrap();
    assert_eq!(db.query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get::<_, i64>(0)).unwrap(), written);
    assert_eq!(db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0)).unwrap(), "ok");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let now = std::fs::metadata(&base).unwrap();
        assert_eq!((now.ino(), now.mode()), (file.ino(), file.mode()));
    }
    #[cfg(not(unix))]
    drop(file);
}

/// Une base absente ou abîmée ne se nettoie pas, et ne change pas : `app_db::open` s’en occupe.
#[test]
fn a_missing_or_damaged_base_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("alfred.sqlite");
    assert!(!scrub::needed(&base) && !base.exists());
    let garbage = b"ceci n'est pas une base ".repeat(400);
    std::fs::write(&base, &garbage).unwrap();
    assert!(!scrub::needed(&base) && !scrub::at_start(&base));
    assert_eq!(std::fs::read(&base).unwrap(), garbage);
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

/// Mesure sur de grosses bases : `ALFRED_BASE_MO=23,250,1000`.
#[test]
#[ignore = "mesure : de grosses bases, à lancer seul"]
fn how_long_a_big_base_takes() {
    for megabytes in std::env::var("ALFRED_BASE_MO").unwrap_or("23,250".into()).split(',').map(|size| size.trim().parse::<u64>().unwrap()) {
        let (folder, state) = state();
        let base = base(&state);
        let count = past(&state, 60, 8);
        weight(&state, megabytes);
        let before = kept(&state);
        identity::erase_old_prints(&db(&state).unwrap()).unwrap();
        let stays = left(&base, 0..count);
        drop(state);
        let start = Instant::now();
        assert!(scrub::needed(&base));
        let asked = start.elapsed();
        assert!(scrub::at_start(&base));
        let took = start.elapsed();
        let state = AppState::new(folder.path()).unwrap();
        assert_eq!((left(&base, 0..count), left(&base, KEPT.into_iter()), kept(&state)), (0, 2, before));
        let size = std::fs::metadata(&base).unwrap().len() / 1_000_000;
        println!("{size} Mo : {stays} empreintes lisibles avant, 0 après ; question {} ms, nettoyage {} ms", asked.as_millis(), took.as_millis());
    }
}

/// Disque plein, sur un petit volume réel : `ALFRED_PETIT_DISQUE=/Volumes/…` (200 Mo).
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
    drop(state);
    // Le reste du volume, sauf 40 Mo : la place d’Alfred, pas celle du nettoyage.
    let filler = dir.join("plein");
    let mut file = std::fs::File::create(&filler).unwrap();
    while std::io::Write::write_all(&mut file, &[1u8; 1_000_000]).is_ok() {}
    let full = file.metadata().unwrap().len();
    file.set_len(full - 40_000_000).unwrap();
    assert!(!scrub::at_start(&base));
    let journal = std::fs::metadata(dir.join("alfred.sqlite-wal")).map_or(0, |file| file.len());
    assert_eq!(journal, 0, "le journal ne garde pas la place qui reste");
    let state = AppState::new(&dir).unwrap();
    assert!(setting(&state, scrub::OLD_DONE).is_none() && scrub::needed(&base));
    assert_eq!(kept(&state), before);
    // Fermé d’abord : un fichier ouvert garde sa place.
    drop(file);
    std::fs::remove_file(filler).unwrap();
    let state = restart(&dir, state);
    assert_eq!((left(&base, 0..count), kept(&state)), (0, before));
    drop(state);
    std::fs::remove_dir_all(dir).unwrap();
}
