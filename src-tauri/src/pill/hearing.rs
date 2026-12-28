//! L’écoute d’une réunion se dit dans la pastille, sans que l’utilisateur la cherche : « J’ouvre le micro » dès la
//! demande, puis « J’écoute la réunion », ou « L’écoute n’a pas démarré ». Avant, seule l’icône changeait ; l’activité
//! ne se lisait qu’au survol, et une écoute annoncée par Alfred ne se voyait pas.
//!
//! La phrase paraît même pendant qu’Alfred réfléchit : un tour qui ne finit pas ne la cache pas. Elle laisse la place à
//! une dictée, une question ou une réponse, puis revient si elle n’a pas été lue. Une panne garde sa raison dans l’icône.
//!
//! La phrase passe ; le signe ([`Recording`]) reste. Tant qu’une réunion s’enregistre, il est à l’écran avec « Arrêter » :
//! Échap, une réponse ou une panne d’affichage ne le retirent pas, seule la fin de l’enregistrement le retire.
//!
//! La réunion se montre aussi en grand ([`Big`]) : l’état est ici, sa transcription se lit dans la page.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Phase, Pill, Report};
use crate::state::AppState;

/// Ce que la pastille dit d’une écoute.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Note {
    meeting: String,
    text: String,
    /// Le micro s’ouvre encore : la phrase reste jusqu’à la suite.
    opening: bool,
    /// Déjà lue, ou fermée.
    told: bool,
    /// La panne, à relire d’un clic sur l’icône.
    failure: Option<Report>,
}

/// La réunion qui s’enregistre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recording {
    pub meeting: String,
    pub title: String,
    pub phase: Mic,
}

/// Où en est son micro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mic {
    Opening,
    On,
    /// Il ne donne aucun son.
    Muted,
}

/// La réunion montrée en grand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Big {
    pub id: String,
    pub view: Part,
}

/// Ce qui se lit d’abord, en grand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    #[default]
    Transcript,
    Summary,
}

impl Pill {
    /// La réunion ou la conversation qui s’enregistre.
    pub(super) fn recording_meeting(&self) -> Option<String> {
        self.recording.as_ref().map(|recording| recording.meeting.clone())
    }

    pub(super) fn records(&mut self, meeting: &str, title: &str, phase: Mic) {
        self.recording = Some(Recording { meeting: meeting.to_string(), title: title.to_string(), phase });
    }

    /// Le micro se tait, ou revient. Une autre réunion ne change rien.
    fn hears_mic(&mut self, meeting: &str, phase: Mic) {
        if let Some(recording) = self.recording.as_mut().filter(|recording| recording.meeting == meeting) {
            recording.phase = phase;
        }
    }

    fn records_no_more(&mut self, meeting: &str) -> bool {
        self.recording.take_if(|recording| recording.meeting == meeting).is_some()
    }

    /// Montre la réunion en grand ; les contenus d’un agent lui laissent la place. `false` : elle y est déjà.
    pub(super) fn enlarge(&mut self, id: &str, view: Option<Part>) -> bool {
        let same = self.meeting.as_ref().filter(|big| big.id == id).map(|big| big.view);
        let big = Big { id: id.to_string(), view: view.or(same).unwrap_or_default() };
        let changed = self.preview.is_some() || self.meeting.as_ref() != Some(&big);
        self.close_preview();
        self.quiet_preview = false;
        if same.is_none() {
            self.leaves_meeting();
        }
        self.meeting = Some(big);
        changed
    }

    /// Ferme la réunion montrée en grand (celle-ci seulement, avec `id`). `false` : rien n’était ouvert.
    pub(super) fn reduce(&mut self, id: Option<&str>) -> bool {
        let reduced = self.meeting.take_if(|big| id.is_none_or(|id| big.id == id));
        if let Some(big) = &reduced {
            self.closed = Some(super::orders::Closed::Meeting(big.id.clone()));
        }
        let reduced = reduced.is_some();
        if reduced {
            self.leaves_meeting();
        }
        reduced
    }

    /// La phrase à montrer, si rien d’autre ne parle.
    pub(super) fn hearing(&self) -> Option<&Note> {
        let free = matches!(self.phase, Phase::Closed | Phase::Thinking) && (self.stack_seen() || self.shown().is_none()) && self.done.is_none();
        self.hearing.as_ref().filter(|note| free && !note.told)
    }

    /// Ses mots, pour la fenêtre.
    pub(super) fn hearing_text(&self) -> Option<String> {
        self.hearing().map(|note| note.text.clone())
    }

    /// Elle a été vue assez longtemps : elle peut s’en aller. Pas pendant l’ouverture du micro.
    pub(super) fn hearing_passes(&self) -> bool {
        self.hearing().is_some_and(|note| !note.opening)
    }

    /// La phrase est lue : une panne attend dans l’icône avec sa raison.
    pub(super) fn heard(&mut self) {
        let Some(note) = self.hearing.as_mut() else { return };
        note.told = true;
        if let Some(report) = note.failure.take() {
            self.keep(Phase::Report { report });
        }
    }

    fn hears(&mut self, meeting: &str, text: String, opening: bool) {
        self.hearing = Some(Note { meeting: meeting.to_string(), text, opening, told: false, failure: None });
    }

    fn hears_no_more(&mut self, meeting: &str) -> bool {
        self.hearing.take_if(|note| note.meeting == meeting && note.failure.is_none()).is_some()
    }

    fn cannot_hear(&mut self, text: String, report: Report) {
        self.hearing = Some(Note { meeting: String::new(), text, opening: false, told: false, failure: Some(report) });
    }
}

/// Dit `text` tout de suite. `opening` : jusqu’à la suite ; sinon, le temps de le lire.
pub(super) fn say(state: &AppState, meeting: &str, text: String, opening: bool) {
    super::pill().hears(meeting, text, opening);
    show(state);
}

/// L’enregistrement tourne, ou change d’état : le signe le montre à la prochaine publication.
pub(super) fn records(meeting: &str, title: &str, phase: Mic) {
    super::pill().records(meeting, title, phase);
}

pub(super) fn hears_mic(meeting: &str, phase: Mic) {
    super::pill().hears_mic(meeting, phase);
}

/// L’écoute est finie : il n’y a plus rien à en dire, et le signe s’en va.
pub(super) fn end(state: &AppState, meeting: &str) {
    let changed = {
        let mut pill = super::pill();
        let (said, recorded) = (pill.hears_no_more(meeting), pill.records_no_more(meeting));
        said || recorded
    };
    if changed {
        show(state);
    }
}

/// Un agent propose la réunion en grand : une nouvelle, que l’utilisateur ouvre d’un geste (AP-125). `true` : elle est déjà
/// en grand, et montre la partie demandée.
pub(crate) fn offer(state: &AppState, meeting: &str, title: &str, view: Option<Part>) -> bool {
    if super::pill().meeting.as_ref().is_some_and(|big| big.id == meeting) {
        enlarge(state, Some(meeting), view);
        return true;
    }
    let target = match view.unwrap_or_default() {
        Part::Transcript => format!("{}{meeting}", super::tell::MEETING_TARGET),
        Part::Summary => format!("{}{meeting}{SUMMARY}", super::tell::MEETING_TARGET),
    };
    let title = if title.is_empty() { crate::i18n::tr("Réunion") } else { title.to_string() };
    super::pill().told(Report { title: Some(title), asked_to_see: true, ..Report::of(&target, "") });
    show(state);
    false
}

/// La réunion qu’il vient de demander à voir s’ouvre en grand, sans prendre le clavier (AP-150). `false` : il dicte, écrit ou
/// lit déjà au centre ; elle s’annonce.
pub(crate) fn open_asked(state: &AppState, meeting: &str, view: Option<Part>) -> bool {
    {
        let mut pill = super::pill();
        if pill.transcribing || pill.is_taken() || pill.preview.is_some() || pill.meeting.is_some() {
            return false;
        }
        pill.enlarge(meeting, view);
        pill.quiet_preview = true;
    }
    show(state);
    super::voices::follow(state, meeting);
    true
}

const SUMMARY: &str = "#summary";

/// Ce que l’utilisateur ouvre depuis cette nouvelle : la réunion et sa partie.
pub(super) fn offered(target: &str) -> Option<(&str, Part)> {
    let meeting = target.strip_prefix(super::tell::MEETING_TARGET)?;
    Some(meeting.strip_suffix(SUMMARY).map_or((meeting, Part::Transcript), |meeting| (meeting, Part::Summary)))
}

/// L’utilisateur montre la réunion en grand, ou la ferme (`meeting` absent).
pub(crate) fn enlarge(state: &AppState, meeting: Option<&str>, view: Option<Part>) {
    let changed = match meeting {
        Some(id) => super::pill().enlarge(id, view),
        None => super::pill().reduce(None),
    };
    if changed {
        show(state);
    }
    if let Some(id) = meeting {
        super::voices::follow(state, id);
    }
}

/// Une réunion effacée ne reste pas à l’écran.
pub(crate) fn forget(state: &AppState, meeting: &str) {
    let changed = {
        let mut pill = super::pill();
        let target = format!("{}{meeting}", super::tell::MEETING_TARGET);
        // Chacun compte : la fenêtre, puis les nouvelles qui l’ouvraient.
        [pill.reduce(Some(meeting)), pill.forget_source(&target), pill.forget_source(&format!("{target}{SUMMARY}"))].contains(&true)
    };
    if changed {
        show(state);
    }
}

/// L’écoute demandée dans `conversation` n’a pas démarré : la pastille le dit, l’icône garde `reason`, la cloche aussi.
pub fn failed(state: &Arc<AppState>, conversation: &str, reason: &str) {
    let title = crate::i18n::tr("L’écoute n’a pas démarré");
    let report = Report { title: Some(title.clone()), failed: true, ..Report::of(conversation, reason) };
    super::tell::ring(state, conversation, None, Some(&report.stamp.id), &title, Some(reason), true, "Alfred", false);
    super::pill().cannot_hear(title, report);
    show(state);
}

pub(super) fn show(state: &AppState) {
    if let Some(shared) = super::shared().filter(|shared| std::ptr::eq(Arc::as_ptr(shared), state)) {
        super::publish(&shared, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(pill: &Pill) -> Option<String> {
        serde_json::to_value(pill.view("")).unwrap()["hearing"].as_str().map(str::to_string)
    }

    fn report() -> Report {
        Report { title: Some("L’écoute n’a pas démarré".into()), failed: true, ..Report::of("c1", "aucun micro") }
    }

    /// La réunion au centre de l’écran.
    fn enlarged(pill: &Pill) -> Option<&str> {
        pill.meeting.as_ref().map(|big| big.id.as_str())
    }

    /// Alfred réfléchit encore (son tour peut ne jamais finir) : l’écoute se voit quand même, sans survol.
    #[test]
    fn listening_shows_by_itself_even_while_alfred_thinks() {
        let mut pill = Pill::default();
        pill.route("résume la réunion d’hier");
        assert_eq!(pill.windows(), (false, false), "seule l’icône tourne");
        pill.hears("m1", "J’ouvre le micro".into(), true);
        assert_eq!(text(&pill).as_deref(), Some("J’ouvre le micro"));
        assert_eq!(pill.windows(), (true, false));
        assert!(pill.passing().is_none(), "elle reste jusqu’à la suite");
        pill.hears("m1", "J’écoute la réunion".into(), false);
        assert_eq!(text(&pill).as_deref(), Some("J’écoute la réunion"));
        let (what, _) = pill.passing().expect("elle s’en va seule");
        pill.pass(what);
        assert_eq!((text(&pill), pill.windows()), (None, (false, false)));
        assert_eq!(pill.phase, Phase::Thinking, "la demande en cours continue");
    }

    /// Le signe reste à l’écran du premier au dernier moment : ni Échap, ni une réponse, ni une panne ne le retirent.
    #[test]
    fn the_sign_stays_as_long_as_the_meeting_records() {
        let recording = |pill: &Pill| serde_json::to_value(pill.view("")).unwrap()["recording"].clone();
        let mut pill = Pill::default();
        pill.records("m1", "Point projet", Mic::Opening);
        assert_eq!(recording(&pill), serde_json::json!({ "meeting": "m1", "title": "Point projet", "phase": "opening" }));
        pill.records("m1", "Point projet", Mic::On);
        pill.dismiss();
        pill.press();
        pill.dismiss();
        assert_eq!((recording(&pill)["phase"].as_str(), pill.windows()), (Some("on"), (true, false)));
        pill.hears_mic("m1", Mic::Muted);
        pill.hears_mic("m2", Mic::On);
        assert_eq!(recording(&pill)["phase"], "muted");
        pill.start_listening();
        assert_eq!(recording(&pill)["phase"], "muted", "il reste pendant une dictée");
        pill.dismiss();
        assert!(!pill.records_no_more("m2") && pill.records_no_more("m1"));
        assert_eq!((recording(&pill), pill.windows()), (serde_json::Value::Null, (false, false)));
    }

    /// En grand : Échap ferme d’abord ce qu’on dit, puis la réunion. L’enregistrement, lui, continue.
    #[test]
    fn a_meeting_in_big_closes_without_stopping_the_recording() {
        let mut pill = Pill::default();
        pill.records("m1", "Point projet", Mic::On);
        assert!(pill.enlarge("m1", None) && !pill.enlarge("m1", None));
        assert_eq!(pill.windows(), (true, true));
        assert!(pill.enlarge("m1", Some(Part::Summary)));
        assert_eq!(serde_json::to_value(pill.view("")).unwrap()["meeting"], serde_json::json!({ "id": "m1", "view": "summary" }));
        pill.start_typing();
        pill.step_back();
        assert_eq!((pill.phase.clone(), enlarged(&pill)), (Phase::Closed, Some("m1")));
        pill.step_back();
        assert_eq!((enlarged(&pill), pill.windows()), (None, (true, false)));
        pill.enlarge("m1", None);
        assert!(!pill.reduce(Some("m2")) && pill.reduce(Some("m1")));
    }

    /// Une dictée prend la place ; la phrase pas encore lue revient ensuite. L’écoute finie n’a plus rien à dire.
    #[test]
    fn it_gives_way_and_comes_back_unread() {
        let mut pill = Pill::default();
        pill.hears("m1", "J’écoute la réunion".into(), false);
        pill.start_listening();
        assert_eq!(text(&pill), None);
        pill.phase = Phase::Closed;
        assert!(text(&pill).is_some());
        assert!(!pill.hears_no_more("m2") && pill.hears_no_more("m1"));
        assert_eq!(text(&pill), None);
    }

    /// La panne se dit, sa raison attend dans l’icône, et une nouvelle demande repart.
    #[test]
    fn a_failure_is_told_and_its_reason_waits_in_the_icon() {
        let mut pill = Pill::default();
        pill.route("écoute la réunion");
        pill.hears("m1", "J’ouvre le micro".into(), true);
        pill.cannot_hear("L’écoute n’a pas démarré".into(), report());
        assert!(!pill.hears_no_more("m1"), "la fin de l’ouverture n’efface pas la panne");
        assert_eq!(text(&pill).as_deref(), Some("L’écoute n’a pas démarré"));
        let (what, _) = pill.passing().unwrap();
        pill.pass(what);
        assert!(matches!(pill.unread.back(), Some(report) if report.failed && report.text == "aucun micro"));
        pill.hears("m2", "J’ouvre le micro".into(), true);
        assert_eq!(text(&pill).as_deref(), Some("J’ouvre le micro"));
        // Échap ferme la phrase ; la suite se redit.
        pill.dismiss();
        assert_eq!(text(&pill), None);
        pill.hears("m2", "J’écoute la réunion".into(), false);
        assert!(text(&pill).is_some());
    }
}
