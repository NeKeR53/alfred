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
    named: Vec<(String, Vec<f32>)>,
    answer: Mutex<Option<bool>>,
    help: Mutex<Option<Help>>,
    /// Laya ne répond jamais.
    mute: bool,
    /// Les phrases que le récit prend à son compte.
    tale: Vec<String>,
}

impl World for Fake {
    fn print(&self, sentence: &Sentence) -> Option<Vec<f32>> {
        self.voices.lock().unwrap().get(&sentence.text).cloned()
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

    async fn direct(&self, request: Request) {
        self.seen.lock().unwrap().direct.push(request);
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
    room.say(PAUL, "Je t’aide", Some(Choice::Rest)).await;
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
    assert!(seen.reads.iter().all(|read| read.chars().count() <= adresse::MAX_READ));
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
    let speaker = |track, print: Option<&[f32]>, system, voices| who(track, print, Some(&ME), &others, system, voices);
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
    assert_eq!(who(0, Some(&between), None, &[], false, 1), (Speaker::User, None));
    assert_eq!(who(0, Some(&between), None, &[], false, 2), (Speaker::Unknown, None));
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
