//! La pastille d’Alfred (AP-2 à AP-5, `docs/agents-et-pastille.md`) : parler à Alfred sans ouvrir sa fenêtre.
//!
//! - **Raccourci global** (`shortcut.rs`) maintenu : la dictée commence à l’appui (micro de la voix d’Alfred, au nom
//!   de la pastille) ; au relâchement, le texte part. Un appui court ouvre la saisie au clavier. Échap ferme.
//! - **Conversation « Pastille »** de l’agent Alfred : ce qui est dit y part, par la coquille de la fenêtre principale
//!   qui fait tourner les conversations (`pill:agent`, comme les passages agentiques des automatisations). La réponse
//!   courte d’Alfred s’affiche dans la pastille ; une longue se lit dans une carte qui défile (AP-54).
//! - **Questions** (`questions.rs`, outil `ask_user`) : une à la fois, les autres attendent (« +n ») ; gardées dans la
//!   base d’Alfred, elles survivent à un redémarrage. La réponse (clic, touche, voix) revient à l’agent comme un
//!   message de sa conversation. Sans réponse, la question reste ; elle se retrouve aussi dans la conversation, où
//!   l’appel d’outil est écrit.
//! - **« Montre-moi »** : le calque plein écran, flouté par le système, montre le contenu d’un élément. L’accord
//!   d’une action annulable attend 5 s (« Annuler ») avant de partir vers l’agent : c’est ce minuteur, côté Alfred,
//!   qui la rend définitive. Une action irréversible part au seul accord explicite.
//! - **Accord des actions vers l’extérieur** (AP-5) : une carte d’accord d’Alfred (« Accord à chaque action ») est
//!   doublée dans la pastille quand aucune fenêtre d’Alfred n’a le focus ; répondre d’un côté ferme l’autre.
//! - **Conversation vocale continue** (AP-12, `live.rs`) : son raccourci (Alt+Maj+C) ; on parle, Alfred répond à
//!   voix haute, la pastille réécoute.
//! - **Répondre en réunion** (AP-13, `meeting.rs`) : un second raccourci ; Alfred repère la question posée en réunion,
//!   prépare une réponse courte, et la dit en son nom dans la réunion sur « Dire ».
//! - L’état vit ici ; les fenêtres (`windows.rs`) l’affichent (`pill.state`, événement `pill:state`) et ne s’ouvrent
//!   que si quelque chose est à montrer.
//! - **Un seul point de départ** (AP-103) : l’icône d’Alfred près de l’heure (`icon.rs`). Son anneau tourne quand il
//!   travaille. Le texte se déroule à côté d’elle (`stage.rs`), puis rentre :
//!   ce qui n’a pas été lu attend dans l’icône (`unread`).
//! - **La pile** (AP-130, `stack.rs`) : l’icône porte le nombre de ce qui attend. Un clic montre les cartes, l’une sur
//!   l’autre, et la ligne des agents.

mod adapters;
pub(crate) use adapters::screen::Screen;
pub(crate) use adapters::view_protocol::shown_bytes;
pub mod provide;

mod startup;
mod summon;
mod effects;
pub use startup::install;
pub(crate) use summon::{open_if_asked, has_tale};
#[cfg(target_os = "macos")]
pub use summon::show_news;
pub use summon::{on_escape, talk_live, talk};
use summon::{meeting_show, meeting_ended, meeting_close};
use effects::{pill_conversation, run, agent_works, open_target};
pub(crate) use effects::{news_of, first_aloud};
mod answers;
pub mod activities;
mod aloud;
mod route;
mod dismiss;
mod queue;
mod preview;
mod pointer;
mod replies;
mod view;
mod asking;
mod clipboard;
pub mod closing;
mod commands;
mod dictation;
pub(crate) mod consent;
pub(crate) mod contents;
mod exchange;
mod face;
pub mod files;
pub(crate) mod followup;
mod gestures;
pub(crate) mod heard_over;
pub mod hearing;
mod home;
pub mod home_life;
pub mod lessons;
pub(crate) mod media_words;
pub(crate) mod player;
mod prepared;
mod shown;
#[cfg(all(test, unix))]
mod tests_envoi_reel;
#[cfg(all(test, unix))]
mod tests_montre_reel;
pub mod icon;
mod kept;
mod ties;
pub(crate) mod launch;
pub mod live;
pub mod meeting;
pub mod orders;
mod publish;
mod news;
mod once;
pub(crate) mod opening;
pub(crate) mod request;
pub(crate) mod settled;
pub(crate) mod subject;
mod triage;
pub mod questions;
mod send;
pub mod shortcut;
mod stack;
pub mod stage;
mod tale;
pub mod tell;
pub(crate) mod typed;
pub mod veil;
pub mod viewer;
pub mod voices;
mod written;
pub mod panels;

mod question;
mod answer;
mod gesture;
mod ranks;
mod order;
mod shown_file;
mod plan;
mod voice_naming;
mod listening;
mod story;
mod playing;
mod opened;
mod cards;
mod answered_turns;
mod told_turns;
mod lesson;
mod typed_notes;
mod announcement;
mod slot;
mod speaking;
mod meeting_view;
mod lock;
mod ended_runs;
mod targets;
mod asks;
mod announcing;
mod checking;
mod live_session;
mod warmup;
mod learning;
mod dismissed;
mod held_back;
mod meeting_session;
mod meeting_shown;
mod sound;
mod home_place;
mod presence;
mod speak_later;
mod narrate;
mod agents_row;
mod app_screen;
mod channels;
mod context;
mod effect;
mod leader;
mod limits;
mod phase;
mod report;
mod sent;
mod served;
mod spawn;
mod state;
mod stop;
mod surface;

use agents_row::Agents;
use app_screen::APP;
pub use channels::{AGENT_REQUEST, OPEN_EVENT, STATE_EVENT};
pub(crate) use kept::KEEP_SETTING;
use channels::{CONVERSATION_SETTING, NOT_ASKED, QUESTIONS_SETTING, WINDOW_SHORTCUTS};
#[cfg(windows)]
use channels::PROMOTED_SETTING;
use context::pill_context;
pub use effect::Effect;
use effect::leaves;
use leader::other_leader;
pub(crate) use leader::in_alfred_thread;
pub use limits::{SHORT_REPLY, UNDO_MS};
use limits::{now_ms, shown_text, AGENTS_AFTER, BRIEF_MS, FRESH, HEARING_MS, MAX_TEXT, RECENT, REPLY_MS};
pub use phase::{Done, Phase, Undo};
pub use report::{Report};
pub use sent::SentView;
use sent::{Handed, Sent};
use served::{served, shown_path};
pub(crate) use spawn::{background, shared};
pub use state::Pill;
use lock::{is_viewed, pill};
pub(crate) use lock::{freeze, taken};
#[cfg(all(test, unix))]
pub(crate) use lock::hold_for_test;
use stop::stop_what_runs;
use surface::{Pages, Passing, Showing, Surface};
pub use commands::handle;

pub use view::{View};
use view::shortcut_text;

pub(crate) use publish::conversation_deleted;
use meeting::free_escape;
use subject::known_about as about;
use aloud::{speak_reply, voice_context, voice_request, voiced};
pub use aloud::end_of_turn;
#[cfg(test)]
use aloud::spoken;
pub(crate) use asking::{answered_already, approval_answered};
#[cfg(all(test, unix))]
pub use asking::queued_for;
#[cfg(test)]
pub use asking::{announced_as, announced_content, launched, queued};
pub use asking::{approval_closed, ask, ask_and_wait, mirror_approval};
pub use dictation::on_shortcut;
pub(crate) use dictation::listening_failed;
use asking::check_files;
use dictation::{cancel_listening, prepare_to_hear, send_dictation, write};
#[cfg(test)]
use dictation::{silence_verdict, Silence, NO_SPEECH_MS};
pub use pointer::{icon_left, icon_pointed, icon_pressed};
use pointer::toggle_agents;
use gestures::{Act, Heard};
#[cfg(test)]
pub(crate) use send::arrows;
pub(crate) use send::{follows, send, send_corrected_later};
use send::{ask_agent, perform, send_routed, send_to_alfred, FreeRequest};
pub(crate) use publish::{keep_changed, refresh_icon};
use publish::{holds_still, publish, rest};
use questions::{Answer, Question};

#[cfg(test)]
use limits::MAX_SHOWN;
#[cfg(test)]
use crate::voice::api::vad::{Endpointer, Endpointing};
#[cfg(test)]
use serde_json::{json, Value};
#[cfg(test)]
use crate::kernel::state::AppState;

#[cfg(test)]
mod tests_dit;

#[cfg(test)]
mod tests_une_fois;

#[cfg(test)]
mod tests;
