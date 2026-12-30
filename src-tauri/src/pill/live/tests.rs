//! La conversation continue (AP-146) sans micro : phrases inventées, fausses empreintes de voix, faux Laya, faux agent.

use super::*;

const ME: [f32; 3] = [1.0, 0.0, 0.0];
const PAUL: [f32; 3] = [0.0, 1.0, 0.0];

#[derive(Default)]
struct Seen {
    reads: Vec<String>,
    direct: Vec<Request>,
    proposals: Vec<Proposal>,
    helps: Vec<Request>,
    shown: Vec<String>,
    said: Vec<(String, bool)>,
    learned: Vec<(String, String)>,
    marks: Vec<(u64, String)>,
    finished: u32,
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Seen>,
    voices: Mutex<HashMap<String, Vec<f32>>>,
    /// Le choix de Laya par phrase ; une phrase absente : pas sûr.
    choices: Mutex<HashMap<String, Choice>>,
    /// L’empreinte de la phrase qui commence à cet instant, quand un banc la connaît.
    printed: HashMap<u64, Vec<f32>>,
    named: Vec<(String, Vec<f32>)>,
    answer: Mutex<Option<bool>>,
    help: Mutex<Option<Help>>,
    /// Laya ne répond jamais.
    mute: bool,
    /// Les phrases que le récit prend à son compte.
    tale: Vec<String>,
    /// Ce que devient une demande partie, et après combien de temps.
    ends: Mutex<Option<(Duration, Ended)>>,
}

impl World for Fake {
    fn print(&self, sentence: &Sentence) -> Option<Vec<f32>> {
        self.printed.get(&sentence.start_ms).cloned().or_else(|| self.voices.lock().unwrap().get(&sentence.text).cloned())
    }

    fn saved(&self) -> Saved {
        (Some(ME.to_vec()), self.named.clone())
    }

    async fn read(&self, text: String) -> Option<Choice> {
        self.seen.lock().unwrap().reads.push(text.clone());
        if self.mute {
            std::future::pending::<()>().await;
        }
        let phrase = text.lines().last().unwrap_or_default().split_once(" : ").map_or("", |(_, phrase)| phrase);
        self.choices.lock().unwrap().get(phrase).copied()
    }

    async fn direct(&self, request: Request) -> Ended {
        self.seen.lock().unwrap().direct.push(request);
        let ends = self.ends.lock().unwrap().clone();
        match ends {
            Some((after, ended)) => {
                tokio::time::sleep(after).await;
                ended
            }
            None => std::future::pending().await,
        }
    }

    fn say(&self, phrase: &str, aloud: bool) {
        self.seen.lock().unwrap().said.push((phrase.into(), aloud));
    }

    async fn propose(&self, proposal: Proposal) -> Option<bool> {
        self.seen.lock().unwrap().proposals.push(proposal);
        *self.answer.lock().unwrap()
    }

    async fn help(&self, request: Request) -> Help {
        self.seen.lock().unwrap().helps.push(request);
        tokio::time::sleep(Duration::from_secs(5)).await;
        self.help.lock().unwrap().clone().unwrap_or(Help::Nothing)
    }

    fn show(&self, text: &str) {
        self.seen.lock().unwrap().shown.push(text.into());
    }

    fn learn(&self, text: &str, label: &str) {
        self.seen.lock().unwrap().learned.push((text.into(), label.into()));
    }

    fn mark(&self, start_ms: u64, state: &str) {
        self.seen.lock().unwrap().marks.push((start_ms, state.into()));
    }

    fn over_tale(&self, sentence: &Sentence) -> bool {
        self.tale.contains(&sentence.text)
    }

    fn finish(&self) {
        self.seen.lock().unwrap().finished += 1;
    }
}

struct Room {
    conversation: Arc<Conversation<Fake>>,
    at: std::sync::atomic::AtomicU64,
}

impl Room {
    fn new(world: Fake) -> Self {
        let conversation = Conversation::new(world);
        tokio::spawn(conversation.clone().run(None));
        Self { conversation, at: 0.into() }
    }

    fn sentence(&self, text: &str, track: usize) -> Sentence {
        let start_ms = self.at.fetch_add(3_000, Ordering::Relaxed);
        Sentence { start_ms, end_ms: start_ms + 2_000, track, text: text.into() }
    }

    /// La phrase est dite par `voice`, lue par Laya comme `choice`, et le temps passe.
    async fn say(&self, voice: [f32; 3], text: &str, choice: Option<Choice>) {
        let world = &self.conversation.world;
        world.voices.lock().unwrap().insert(text.into(), voice.to_vec());
        match choice {
            Some(choice) => world.choices.lock().unwrap().insert(text.into(), choice),
            None => world.choices.lock().unwrap().remove(text),
        };
        self.conversation.heard(self.sentence(text, 0));
        tokio::time::sleep(Duration::from_secs(3)).await;
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.conversation.world.seen.lock().unwrap()
    }

    fn answer(&self, answer: Option<bool>) {
        *self.conversation.world.answer.lock().unwrap() = answer;
    }

    fn sent(&self) -> Vec<String> {
        self.seen().direct.iter().map(|request| request.text.clone()).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn two_people_talking_send_nothing_and_every_sentence_is_read() {
    let room = Room::new(Fake::default());
    for (voice, text) in [(ME, "Tu as vu le match hier ?"), (PAUL, "Oui, la fin était folle"), (ME, "Il faut qu’on rappelle le plombier"), (PAUL, "Je m’en occupe")] {
        room.say(voice, text, Some(Choice::Rest)).await;
    }
    let seen = room.seen();
    assert_eq!(seen.reads.len(), 4);
    assert!(seen.direct.is_empty() && seen.proposals.is_empty() && seen.helps.is_empty() && seen.shown.is_empty());
    assert!(seen.reads[1].starts_with("Vous : Tu as vu le match hier ?\nAutre : "), "{}", seen.reads[1]);
}

#[tokio::test(start_paused = true)]
async fn what_the_tale_takes_is_neither_read_nor_sent() {
    let room = Room::new(Fake { tale: vec!["Pause".into()], ..Fake::default() });
    room.say(ME, "Pause", Some(Choice::Request)).await;
    let seen = room.seen();
    assert!(seen.reads.is_empty() && seen.direct.is_empty() && seen.proposals.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_by_name_leaves_at_once_and_once() {
    let room = Room::new(Fake::default());
    room.say(ME, "Alfred, trouve-nous un train pour Lyon", Some(Choice::Request)).await;
    assert_eq!(room.sent(), ["Alfred, trouve-nous un train pour Lyon"]);
    let seen = room.seen();
    assert!(seen.proposals.is_empty());
    assert_eq!(seen.marks, [(0, "entrusted".to_string())]);
}

#[tokio::test(start_paused = true)]
async fn a_story_about_alfred_does_nothing() {
    let room = Room::new(Fake::default());
    room.say(ME, "Alfred a trouvé le train hier", Some(Choice::Rest)).await;
    room.say(ME, "Alfred a trouvé le train hier soir", None).await;
    let seen = room.seen();
    assert!(seen.direct.is_empty() && seen.proposals.is_empty());
}

#[tokio::test(start_paused = true)]
async fn without_the_name_alfred_proposes_and_never_twice() {
    for yes in [true, false] {
        let room = Room::new(Fake::default());
        room.answer(Some(yes));
        room.say(ME, "Trouve-nous un train pour Lyon", Some(Choice::Request)).await;
        room.say(ME, "Trouve-nous un train pour Lyon !", Some(Choice::Request)).await;
        assert_eq!(room.sent().len(), usize::from(yes));
        let seen = room.seen();
        assert_eq!(seen.proposals.len(), 1, "la même proposition ne revient pas");
        assert_eq!((&seen.proposals[0].by, &seen.proposals[0].offer), (&By::User, &None));
        let label = if yes { "demande" } else { "rien" };
        assert_eq!(seen.learned, [("Vous : Trouve-nous un train pour Lyon".to_string(), label.to_string())]);
        assert_eq!(seen.marks.last().unwrap().1, if yes { "accepted" } else { "ignored" });
    }
}

#[tokio::test(start_paused = true)]
async fn the_request_of_someone_else_is_proposed_and_teaches_nothing() {
    for (named, name) in [(Vec::new(), None), (vec![("Paul".to_string(), PAUL.to_vec())], Some("Paul".to_string()))] {
        let room = Room::new(Fake { named, ..Fake::default() });
        room.answer(Some(false));
        room.say(PAUL, "Alfred, envoie-moi le devis", Some(Choice::Request)).await;
        let seen = room.seen();
        assert!(seen.direct.is_empty());
        assert_eq!(seen.proposals[0].by, By::Other(name));
        assert!(seen.learned.is_empty(), "les mots d’une autre personne ne s’apprennent pas");
    }
}

#[tokio::test(start_paused = true)]
async fn one_search_at_a_time_and_nothing_found_shows_nothing() {
    let room = Room::new(Fake::default());
    room.say(ME, "C’est quand le rendez-vous chez le notaire ?", Some(Choice::Help)).await;
    room.say(ME, "Et l’adresse du notaire, déjà ?", Some(Choice::Help)).await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(room.seen().helps.len(), 1);
    assert!(room.seen().shown.is_empty() && room.seen().proposals.is_empty());

    *room.conversation.world.help.lock().unwrap() = Some(Help::Answer("Jeudi à 10 h.".into()));
    room.say(ME, "On le voit quand, le notaire ?", Some(Choice::Help)).await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(room.seen().shown, ["Jeudi à 10 h."]);

    *room.conversation.world.help.lock().unwrap() = Some(Help::Propose("Je l’ajoute à l’agenda ?".into()));
    room.answer(Some(false));
    room.say(ME, "Faudrait pas l’oublier", Some(Choice::Help)).await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    let asked = room.seen().proposals[0].clone();
    assert_eq!((asked.offer.as_deref(), asked.heard.as_str()), (Some("Je l’ajoute à l’agenda ?"), "Faudrait pas l’oublier"));
    assert!(room.seen().direct.is_empty(), "rien ne part vers l’extérieur sans Oui");
}

#[tokio::test(start_paused = true)]
async fn a_follow_up_is_for_alfred_for_twenty_seconds() {
    let room = Room::new(Fake::default());
    room.answer(None);
    room.say(ME, "Alfred, quel temps mardi ?", Some(Choice::Request)).await;
    room.conversation.replied("Beau mardi.");
    tokio::time::sleep(Duration::from_secs(10)).await;
    room.say(ME, "Et jeudi ?", Some(Choice::Request)).await;
    assert_eq!(room.sent(), ["Alfred, quel temps mardi ?", "Et jeudi ?"]);
    assert!(room.seen().direct[1].context.contains("Alfred : Beau mardi."), "sa réponse est marquée à son nom");
    room.conversation.replied("Pluie jeudi.");
    tokio::time::sleep(Duration::from_secs(40)).await;
    room.say(ME, "Et vendredi ?", Some(Choice::Request)).await;
    assert_eq!(room.sent().len(), 2);
    assert_eq!(room.seen().proposals.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn alone_alfred_speaks_and_a_second_voice_keeps_him_quiet() {
    let room = Room::new(Fake::default());
    assert!(room.conversation.replied("Bonjour."));
    room.say(ME, "Je range le garage", Some(Choice::Rest)).await;
    assert!(room.conversation.replied("D’accord."));
    room.say(PAUL, "Je viens t’aider", Some(Choice::Rest)).await;
    assert!(room.conversation.replied("Voilà."), "une voix entendue une seule fois n’est pas encore une personne");
    room.say(PAUL, "Passe-moi le balai", Some(Choice::Rest)).await;
    assert!(!room.conversation.replied("Voilà."), "à plusieurs, tout se montre");
}

#[tokio::test(start_paused = true)]
async fn without_an_answer_from_laya_only_the_name_of_the_user_goes() {
    let room = Room::new(Fake { mute: true, ..Fake::default() });
    room.say(ME, "Alfred, trouve-nous un train", None).await;
    room.say(ME, "Trouve-nous un hôtel", None).await;
    room.say(PAUL, "Alfred, envoie le devis", None).await;
    assert_eq!(room.sent(), ["Alfred, trouve-nous un train"]);
    assert!(room.seen().proposals.is_empty());
}

#[tokio::test(start_paused = true)]
async fn only_thanks_alfred_or_alfred_stop_end_the_conversation() {
    for said in ["Merci Alfred", "merci, Alfred !", "Ok, merci Alfred.", "Alfred, arrête.", "Thank you Alfred", "Danke Alfred", "Gracias, Alfred", "Grazie Alfred"] {
        assert!(is_end_phrase(said), "{said}");
    }
    for said in ["merci", "stop", "c’est bon", "Merci beaucoup", "Alfred, arrête la musique", "Il faut dire merci Alfred", ""] {
        assert!(!is_end_phrase(said), "{said}");
    }
    let room = Room::new(Fake::default());
    for said in ["merci", "stop", "c’est bon"] {
        room.say(ME, said, Some(Choice::Rest)).await;
    }
    assert_eq!(room.seen().finished, 0);
    room.say(ME, "Merci Alfred", None).await;
    assert_eq!(room.seen().finished, 1);
}

#[tokio::test(start_paused = true)]
async fn a_correction_right_after_a_request_teaches_it_was_not_for_alfred() {
    let room = Room::new(Fake::default());
    room.say(ME, "Alfred, note ça", Some(Choice::Request)).await;
    room.say(ME, "Non, je ne te parlais pas", None).await;
    assert_eq!(room.seen().learned, [("Vous : Alfred, note ça".to_string(), "rien".to_string())]);
}

#[tokio::test(start_paused = true)]
async fn a_long_conversation_stays_bounded_and_asks_no_agent_for_nothing() {
    let room = Room::new(Fake::default());
    for index in 0..1_500 {
        let voice = if index % 3 == 0 { PAUL } else { ME };
        room.say(voice, &format!("Phrase numéro {index}"), Some(Choice::Rest)).await;
    }
    let seen = room.seen();
    assert_eq!(seen.reads.len(), 1_500);
    assert!(seen.reads.iter().all(|read| read.chars().count() <= crate::ai::learned::adresse::MAX_READ));
    assert!(seen.direct.is_empty() && seen.helps.is_empty() && seen.proposals.is_empty());
    drop(seen);
    let inner = room.conversation.inner();
    assert!(inner.history.len() <= MAX_HISTORY && inner.voices.len() <= MAX_VOICES && inner.queue.is_empty());
}

#[tokio::test]
async fn a_full_queue_keeps_the_sentences_that_call_alfred() {
    // Personne ne lit : la transcription remplit la file.
    let conversation = Conversation::new(Fake::default());
    for index in 0..40 {
        let text = if index % 10 == 0 { format!("Alfred, demande {index}") } else { format!("Bavardage {index}") };
        conversation.heard(Sentence { start_ms: index, end_ms: index + 1, track: 0, text });
    }
    let inner = conversation.inner();
    assert!(inner.queue.len() <= MAX_WAITING + 4, "{}", inner.queue.len());
    assert_eq!(inner.queue.iter().filter(|(sentence, _)| sentence.text.starts_with("Alfred")).count(), 4);
}

#[test]
fn who_speaks_follows_the_track_and_the_kept_voice() {
    let others = vec![("Paul".to_string(), PAUL.to_vec())];
    let unknown = [0.0, 0.0, 1.0];
    let between = [1.0, 2.0, 0.0];
    let speaker = |track, print: Option<&[f32]>, system, voices| who(track, print, Some(&ME), &others, system, voices, true);
    // Un passage court et douteux, seul : c’est lui.
    assert_eq!(who(0, Some(&unknown), Some(&ME), &others, false, 1, false), (Speaker::User, None));
    // Seul, une vraie phrase qui lui ressemble un peu est la sienne ; à plusieurs, ou sans ressemblance, non.
    let faint = [0.32, 0.0, 0.947];
    assert_eq!(speaker(0, Some(&faint), false, 1), (Speaker::User, None));
    assert_eq!(speaker(0, Some(&faint), false, 2), (Speaker::Other, None));
    assert_eq!(speaker(0, Some(&unknown), false, 1), (Speaker::Other, None));
    // En visio.
    assert_eq!(speaker(0, None, true, 2), (Speaker::User, None));
    assert_eq!(speaker(1, None, true, 2), (Speaker::Other, None));
    assert_eq!(speaker(1, Some(&ME), true, 2), (Speaker::User, None));
    assert_eq!(speaker(0, Some(&unknown), true, 2), (Speaker::Other, None));
    // Dans une pièce.
    assert_eq!(speaker(0, Some(&ME), false, 3), (Speaker::User, None));
    assert_eq!(speaker(0, Some(&PAUL), false, 2), (Speaker::Other, Some("Paul".into())));
    assert_eq!(speaker(0, None, false, 1), (Speaker::User, None));
    assert_eq!(speaker(0, None, false, 2), (Speaker::Unknown, None));
    // Sans voix gardée à soi.
    assert_eq!(who(0, Some(&between), None, &[], false, 1, true), (Speaker::User, None));
    assert_eq!(who(0, Some(&between), None, &[], false, 2, true), (Speaker::Unknown, None));
}

#[test]
fn the_help_tool_keeps_one_of_three_answers() {
    for (args, kept) in [
        (json!({ "kind": "answer", "text": "Jeudi." }), Help::Answer("Jeudi.".into())),
        (json!({ "kind": "propose", "text": "Je réserve ?" }), Help::Propose("Je réserve ?".into())),
        (json!({ "kind": "nothing" }), Help::Nothing),
    ] {
        agent_tool("essai-aide", &args).unwrap();
        assert_eq!(helps().remove("essai-aide"), Some(kept));
    }
    assert!(agent_tool("essai-aide", &json!({ "kind": "answer" })).is_err());
    assert!(agent_tool("essai-aide", &json!({ "kind": "answer", "text": "a".repeat(MAX_HELP + 1) })).is_err());
    assert_eq!(tool()["name"], "conversation_help");
}

#[test]
fn settings_stay_within_bounds() {
    assert_eq!(Settings::default(), Settings { end_silence_ms: 700, idle_seconds: 0, barge_in: true });
    assert_eq!(Settings::default().endpointing().end_silence_ms, DICTATION_SILENCE_MS, "la dictée garde son silence");
    // L’ancien défaut gardé avec un autre réglage ne coupe plus la conversation ; un délai choisi, si.
    let old = json!({ "endSilenceMs": 1_200, "idleSeconds": 30, "bargeIn": true });
    assert_eq!(settings_of(Some(old.clone())), Settings { end_silence_ms: 1_200, idle_seconds: 0, barge_in: true });
    let mut chosen = old;
    chosen[IDLE_CHOSEN] = json!(true);
    assert_eq!(settings_of(Some(chosen)).idle_seconds, 30);
    let wild = Settings { end_silence_ms: 50, idle_seconds: 5, barge_in: false }.clamped();
    assert_eq!((wild.end_silence_ms, wild.idle_seconds), (400, 10));
}

#[test]
fn the_last_phrase_counts_voices_and_requests() {
    assert_eq!(kept(24, 2, 4), "Conversation gardée : 24 min, 2 voix, 4 demandes.");
    assert_eq!(kept(1, 1, 1), "Conversation gardée : 1 min, 1 voix, 1 demande.");
    assert_eq!(kept(3, 0, 0), "Conversation gardée : 3 min, aucune voix, aucune demande.");
}

#[tokio::test(start_paused = true)]
async fn a_baby_next_to_him_never_makes_alfred_quiet() {
    let room = Room::new(Fake::default());
    for sound in ["Ho", "Na, na.", "Lala", "Ho ho"] {
        room.say(PAUL, sound, Some(Choice::Rest)).await;
    }
    assert!(room.conversation.replied("Bonjour."), "des sons courts ne font pas une personne");
    assert_eq!(room.conversation.close().0, 1);
}

#[tokio::test(start_paused = true)]
async fn every_request_keeps_its_place_and_none_stays_without_a_word() {
    let room = Room::new(Fake::default());
    room.say(ME, "Alfred, cherche un train", Some(Choice::Request)).await;
    room.say(ME, "Alfred, cherche un hôtel", Some(Choice::Request)).await;
    assert_eq!(room.seen().said, [(BEHIND.to_string(), true)]);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(room.seen().said.iter().filter(|(phrase, _)| phrase == STILL).count(), 2, "chacune dit qu’elle tarde, une fois");
    room.conversation.replied("Le train est à 9 h.");
    room.conversation.replied("L’hôtel est réservé.");
    assert_eq!(room.seen().marks.iter().filter(|(_, mark)| mark == "answered").map(|(at, _)| *at).collect::<Vec<_>>(), [0, 3_000]);
}

#[tokio::test(start_paused = true)]
async fn a_request_that_ends_without_a_word_or_fails_is_told() {
    for (ended, told) in [(Ended::Done, SHOWN.to_string()), (Ended::Failed("Le service ne répond pas.".into()), "Je n’ai pas pu le faire : Le service ne répond pas.".to_string()), (Ended::Running, NO_ANSWER.to_string())] {
        let room = Room::new(Fake::default());
        *room.conversation.world.ends.lock().unwrap() = Some((Duration::from_secs(1), ended.clone()));
        room.say(ME, "Alfred, cherche un train", Some(Choice::Request)).await;
        tokio::time::sleep(Duration::from_secs(700)).await;
        let seen = room.seen();
        assert_eq!(seen.said.last().unwrap(), &(told, true), "{ended:?}");
        assert_eq!(seen.marks.last().unwrap().1, "answered");
    }
}

/// Banc d’AP-173 : une conversation enregistrée (copie) rejouée à son rythme, sans micro ni agent. Laya n’est pas relancé :
/// une phrase sur laquelle l’application avait demandé ou agi est lue « demande », les autres restent sans avis. Les
/// empreintes et la sûreté viennent du banc des voix (`meetings/diarize/banc.rs`).
#[tokio::test(start_paused = true)]
#[ignore = "mesure : sur les sorties du banc des voix"]
async fn banc_de_la_conversation() {
    let root = std::path::PathBuf::from(std::env::var("ALFRED_BANC").expect("ALFRED_BANC"));
    let out = std::path::PathBuf::from(std::env::var("ALFRED_BANC_OUT").expect("ALFRED_BANC_OUT"));
    let id = std::env::var("ALFRED_BANC_ID").expect("ALFRED_BANC_ID");
    let db = rusqlite::Connection::open_with_flags(root.join("reunions.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let bench: Value = serde_json::from_str(&std::fs::read_to_string(out.join(format!("{id}.json"))).unwrap()).unwrap();
    let saved = crate::meetings::store::voices(&db).unwrap();
    let me = std::env::var("ALFRED_BANC_MOI").expect("ALFRED_BANC_MOI");
    let user = saved.iter().find(|voice| voice.name == me).map(|voice| voice.embedding.clone());
    let others = saved.into_iter().filter(|voice| voice.name != me).map(|voice| (voice.name, voice.embedding)).collect();
    let mut statement = db.prepare("select idx, start_ms, end_ms, text, ifnull(speaker, 0), ifnull(track, 0), ask is not null from meeting_segments where meeting = ?1 order by start_ms").unwrap();
    let rows: Vec<(i64, u64, u64, String, i64, i64, bool)> = statement
        .query_map([&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let chunks = bench["chunks"].as_array().unwrap();
    let chunk = |idx: i64| chunks.iter().find(|c| c["idx"].as_i64() == Some(idx));
    let conversation = Conversation::new(Fake::default());
    let _ = conversation.saved.set((user, others));
    tokio::spawn(conversation.clone().run(None));
    let started = Instant::now();
    let mut kept = 0;
    for (idx, start_ms, end_ms, text, speaker, track, asked) in rows {
        if speaker == -1 {
            tokio::time::sleep_until(started + Duration::from_millis(start_ms)).await;
            conversation.replied(&text);
            continue;
        }
        let measured = chunk(idx);
        let ps: Vec<f64> = measured.and_then(|c| c["tokens"].as_array()).into_iter().flatten().filter_map(|t| t[1].as_f64()).collect();
        let sure = (!ps.is_empty()).then(|| (ps.iter().sum::<f64>() / ps.len() as f64) as f32);
        if crate::meetings::chunker::is_noise(&text, "fr", sure) {
            continue;
        }
        kept += 1;
        tokio::time::sleep_until(started + Duration::from_millis(end_ms)).await;
        let print: Vec<f32> = measured.and_then(|c| c["print"].as_array()).into_iter().flatten().filter_map(Value::as_f64).map(|v| v as f32).collect();
        let world = &conversation.world;
        world.voices.lock().unwrap().insert(text.clone(), print);
        if asked {
            world.choices.lock().unwrap().insert(text.clone(), Choice::Request);
        }
        conversation.heard(Sentence { start_ms, end_ms, track: track as usize, text });
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_secs(700)).await;
    let (persons, requests) = conversation.close();
    let seen = conversation.world.seen.lock().unwrap();
    eprintln!("phrases lues {kept} ; personnes {persons} ; demandes {requests}");
    for request in &seen.direct {
        eprintln!("partie      {:6} {}", request.start_ms, request.text.chars().take(60).collect::<String>());
    }
    for proposal in &seen.proposals {
        eprintln!("carte Oui/Non {:6} {:?} {}", proposal.start_ms, proposal.by, proposal.heard.chars().take(60).collect::<String>());
    }
    eprintln!("dit {:?}", seen.said);
    eprintln!("marques {:?}", seen.marks);
}

/// Banc d’AP-186 : les phrases d’un montage (sorties de `banc_du_corpus` avec `prints`) rejouées à leur rythme. La
/// référence dit où sont les demandes « Alfred… » ; on compte les manquées, les proposées et les fausses. Laya n’est pas
/// lancé : avec `oracle`, chaque phrase est lue juste (demande ou rien), sans lui, sans avis.
/// `ALFRED_BANC_CONV=<liste {"result", "ref", "out"}.json> cargo test --lib banc_conversation_du_corpus -- --ignored`.
#[tokio::test(start_paused = true)]
#[ignore = "mesure : sur les sorties du banc du corpus"]
async fn banc_conversation_du_corpus() {
    let read = |path: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap() };
    let floats = |value: &Value| -> Vec<f32> { value.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|v| v as f32).collect() };
    let jobs = read(&std::env::var("ALFRED_BANC_CONV").expect("ALFRED_BANC_CONV"));
    for job in jobs.as_array().unwrap() {
        let result = read(job["result"].as_str().unwrap());
        let reference = read(job["ref"].as_str().unwrap());
        let requests: Vec<(u64, u64)> = reference["requests"].as_array().unwrap().iter().map(|r| ((r[0].as_f64().unwrap() * 1000.0) as u64, (r[1].as_f64().unwrap() * 1000.0) as u64)).collect();
        // Une phrase est à une demande quand elle commence avant sa fin et finit après son début.
        let asked = |start: u64, end: u64| requests.iter().position(|(a, b)| start < *b && end > *a);
        let sentences = result["transcribed"].as_array().unwrap();
        let mut out = json!({ "requests": requests.len(), "sentences": sentences.len() });
        for oracle in [true, false] {
            let printed: HashMap<u64, Vec<f32>> = sentences.iter().zip(result["prints"].as_array().unwrap()).map(|(s, p)| (s[1].as_u64().unwrap(), floats(p))).collect();
            let conversation = Conversation::new(Fake { printed, ..Fake::default() });
            let _ = conversation.saved.set((Some(floats(&result["enrolled"])), Vec::new()));
            tokio::spawn(conversation.clone().run(None));
            let started = Instant::now();
            for s in sentences {
                let (start_ms, end_ms) = (s[1].as_u64().unwrap(), s[2].as_u64().unwrap());
                let text = s[5].as_str().unwrap().to_string();
                if oracle {
                    let choice = if asked(start_ms, end_ms).is_some() { Choice::Request } else { Choice::Rest };
                    conversation.world.choices.lock().unwrap().insert(text.clone(), choice);
                }
                tokio::time::sleep_until(started + Duration::from_millis(end_ms)).await;
                conversation.heard(Sentence { start_ms, end_ms, track: s[3].as_u64().unwrap_or(0) as usize, text });
                tokio::time::sleep(Duration::from_millis(50)).await;
                // Chaque demande partie reçoit sa réponse : la file d’attente n’est pas ce que mesure ce banc.
                conversation.replied("D’accord.");
            }
            tokio::time::sleep(Duration::from_secs(700)).await;
            let (persons, counted) = conversation.close();
            let seen = conversation.world.seen.lock().unwrap();
            let span = |start_ms: u64| sentences.iter().find(|s| s[1].as_u64() == Some(start_ms)).and_then(|s| asked(start_ms, s[2].as_u64().unwrap()));
            let direct: Vec<Option<usize>> = seen.direct.iter().map(|r| span(r.start_ms)).collect();
            let proposed: Vec<Option<usize>> = seen.proposals.iter().map(|p| span(p.start_ms)).collect();
            let went: std::collections::HashSet<usize> = direct.iter().flatten().copied().collect();
            let offered: std::collections::HashSet<usize> = proposed.iter().flatten().copied().filter(|i| !went.contains(i)).collect();
            out[if oracle { "oracle" } else { "sansLaya" }] = json!({
                "persons": persons,
                "counted": counted,
                "went": went.len(),
                "offeredOnly": offered.len(),
                "missed": requests.len() - went.len() - offered.len(),
                "falseDirect": direct.iter().filter(|d| d.is_none()).count(),
                "falseProposals": proposed.iter().filter(|d| d.is_none()).count(),
                "aloud": seen.said.iter().filter(|(_, aloud)| *aloud).count(),
            });
        }
        std::fs::write(job["out"].as_str().unwrap(), out.to_string()).unwrap();
    }
}

#[test]
fn the_kept_voice_is_found_by_the_shown_name_in_any_order() {
    for (name, user) in [("Camille", "Camille Martin"), ("Camille", "MARTIN Camille (EXT)"), ("Camille Martin", "MARTIN Camille"), ("Moi", ""), ("Hélène", "helene petit")] {
        assert!(is_user(name, user), "{name} / {user}");
    }
    for (name, user) in [("Paul", "Camille Martin"), ("Camille Petit", "Camille Martin"), ("", "Camille Martin"), ("Camille", "")] {
        assert!(!is_user(name, user), "{name} / {user}");
    }
}

/// AP-179 : pendant une vidéo, son son n’est pas sa voix.
#[test]
fn the_sound_of_a_video_is_never_taken_for_him() {
    // La piste du système est la vidéo.
    assert!(of_the_video(SYSTEM_TRACK, Some(&ME), Some(&ME), true));
    // Au micro : une autre voix que la sienne vient du haut-parleur, même avec « Alfred » ou un ordre.
    assert!(of_the_video(0, Some(&ME), Some(&PAUL), true));
    assert!(!of_the_video(0, Some(&ME), Some(&ME), false));
    // Trop court pour une empreinte : un ordre de la vidéo seulement.
    assert!(of_the_video(0, Some(&ME), None, false));
    assert!(!of_the_video(0, Some(&ME), None, true));
    // Sa voix n’est pas connue : rien ne les distingue.
    assert!(!of_the_video(0, None, Some(&PAUL), false));
}
