//! Parler à l’utilisateur : lui dire et lui demander, savoir s’il est occupé, suivre ce qui se fait et ce qui se dit.
//!
//! La pastille tient ces contrats ; presque tous les domaines les demandent : `state.port::<dyn contracts::user::X>()`.
//! Aucun trait ne dit comment c’est montré : un Alfred sans écran les tient autrement.

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Attirer l’attention de l’utilisateur : lui dire, lui demander, retirer ce qui n’a plus d’objet.
pub trait Attention: Send + Sync {
    /// Ce qu’un travail de fond a trouvé ; il n’est dit à voix haute qu’avec `say`. Rend le contenu annoncé, s’il y en a un.
    fn tell(&self, state: &Arc<AppState>, news: News<'_>) -> Option<String>;
    /// Une annonce faite dans une conversation. S’il vient de demander à voir son contenu, il s’ouvre (AP-171).
    fn announce<'a>(&'a self, state: &'a Arc<AppState>, announcement: Announcement<'a>) -> BoxFuture<'a, Announced>;
    /// Une nouvelle d’Alfred seul, qui attend d’être fermée (un minuteur qui sonne).
    fn alert(&self, state: &AppState, title: &str, failed: bool);
    /// La réponse d’une commande faite sans agent ; dite si `aloud`.
    fn reply(&self, state: &Arc<AppState>, said: &str, aloud: bool);
    /// Le numéro de la dernière nouvelle de cette conversation : sa ligne dans l’historique est la même.
    fn news_of(&self, conversation: &str) -> Option<String>;
    /// La question d’une automatisation (`args` : ceux de `ask_user`). Rend la réponse ; rien si elle ne vient pas à temps.
    fn ask_for_automation<'a>(&'a self, state: &'a AppState, automation: &'a str, args: &'a Value, wait: Duration) -> BoxFuture<'a, AppResult<Option<String>>>;
    /// Un accord attendu dans une conversation, demandé aussi hors d’elle. `always` : même s’il la regarde. `true` s’il le
    /// voit : rien d’autre à répéter.
    fn ask_consent(&self, state: &AppState, consent: Consent<'_>, always: bool) -> bool;
    /// Il a répondu à cet accord là où il était demandé.
    fn consent_answered(&self, approval: &str);
    /// L’accord ne se demande plus (réponse, délai).
    fn consent_closed(&self, state: &AppState, approval: &str);
    /// Les questions que l’agent attend encore.
    fn questions_of(&self, state: &AppState, agent: &str) -> Vec<Value>;
    /// Ce qui attendait une réponse n’existe plus : les questions partent, sans message à personne.
    fn withdraw(&self, state: &AppState, gone: Gone<'_>);
    /// Ce qu’il dictait ne peut pas aboutir : le micro se ferme, et il l’apprend.
    fn dictation_failed<'a>(&'a self, state: &'a Arc<AppState>, message: &'a str) -> BoxFuture<'a, ()>;
    /// L’écoute de réunion demandée dans `conversation` n’a pas démarré.
    fn listening_refused(&self, state: &Arc<AppState>, conversation: &str, reason: &str);
}

/// Montrer un contenu : un document joint à une annonce, ou une réunion qu’il demande.
pub trait Showing: Send + Sync {
    /// Lit et vérifie le contenu joint à une annonce (`show` de `args`). `voice` : qui le raconte.
    fn prepare(&self, state: &AppState, conversation: &str, agent: &str, title: &str, args: &Value, voice: Option<Teller<'_>>) -> AppResult<Content>;
    /// Montre la réunion : ouverte s’il vient de le demander dans `conversation`, sinon annoncée. `true` : ouverte.
    fn show_meeting(&self, state: &AppState, conversation: &str, meeting: &str, title: &str, part: Option<Part>) -> bool;
    fn close_meeting(&self, state: &AppState);
}

/// Savoir si l’utilisateur est occupé.
pub trait Presence: Send + Sync {
    /// Alfred l’aide à répondre en réunion.
    fn in_meeting_reply(&self) -> bool;
    /// Une réponse en réunion est attendue de cette conversation.
    fn answering_in_meeting(&self, conversation: &str) -> bool;
    /// Il converse à voix haute avec Alfred.
    fn in_live_conversation(&self) -> bool;
    /// Pendant cette conversation, la phrase se dit ou se montre. `false` : aucune conversation.
    fn say_in_live(&self, phrase: &str) -> bool;
    /// Une présentation est ouverte.
    fn presenting(&self) -> bool;
    /// Une vidéo ou un son passe.
    fn media_playing(&self) -> bool;
}

/// Dire ce qui est en train de se faire.
pub trait Activity: Send + Sync {
    /// Ce qui est en cours, tel que l’interface le lit.
    fn view(&self) -> Value;
    fn tasks_of(&self, agent: &str) -> Vec<Task>;
    /// `coordinator` vient de confier ou de relancer une tâche.
    fn entrusted(&self, coordinator: &str);
    /// Les tâches déléguées au travail : (coordinatrice, finies, en tout).
    fn delegations(&self, state: &AppState, working: Vec<(String, usize, usize)>);
    /// Un passage d’automatisation travaille tant que la garde rendue vit.
    fn automation_running(&self, state: &AppState, automation: &str, name: &str, conversation: &str) -> Box<dyn Any + Send>;
    /// Le tour d’agent de cette conversation est fini.
    fn turn_ended(&self, state: &AppState, conversation: &str);
    /// Arrête ce que fait cet agent, sans attendre.
    fn stop_agent(&self, state: &Arc<AppState>, agent: &str);
    /// Où en est l’écoute d’une réunion.
    fn meeting(&self, state: &AppState, meeting: &str, sign: MeetingSign<'_>);
    /// Une phrase transcrite de l’enregistrement.
    fn heard(&self, meeting: &str, start_ms: u64, end_ms: u64, track: usize, text: &str);
    /// Le passage d’automatisation que mène cette conversation.
    fn passage_of(&self, state: &AppState, conversation: &str) -> Option<String>;
    /// Le passage suivant de `automation` fera sa propre nouvelle. N’attend jamais (AP-185).
    fn passage_ended(&self, automation: &str);
    /// L’agent de ce passage n’a pas pu faire son travail.
    fn declare_failure(&self, conversation: &str, cause: String);
    /// La panne déclarée, donnée une fois.
    fn take_failure(&self, conversation: &str) -> Option<String>;
    /// Ce passage a-t-il déjà donné sa nouvelle ? La réponse n’est donnée qu’une fois.
    fn take_told(&self, run: &str) -> bool;
    /// Un départ programmé a été posé : il se suit jusqu’à son heure.
    fn schedules_changed(&self, state: &Arc<AppState>);
    /// Le son d’Alfred est coupé ou rétabli.
    fn sound_changed(&self);
}

/// Ce que l’utilisateur et les agents se disent, et qu’Alfred suit.
pub trait Exchanges: Send + Sync {
    /// Il vient de dire `text` dans cette conversation.
    fn said_by_user(&self, state: &AppState, conversation: &str, text: &str);
    /// Le message qui part au harnais, avec ce que l’agent doit savoir : comment montrer, les questions qui attendent.
    fn outgoing(&self, state: &AppState, conversation: Option<&str>, message: Option<&str>, text: String) -> String;
    /// La coordinatrice relance ou complète une mission.
    fn mission_asked_again(&self, state: &AppState, coordinator: &str, mission: &str);
    fn conversation_deleted(&self, state: &AppState, conversation: &str);
    /// Sa réponse se lit-elle dans le fil d’Alfred (ni un autre agent, ni un délégué) ?
    fn in_alfred_thread(&self, state: &AppState, conversation: &str) -> bool;
    /// Alfred confie à `agent` une demande qu’un autre a rendue : la suggestion suit son choix.
    fn follows(&self, text: &str, agent: &str);
    /// Une demande corrigée repart seule vers le bon agent, en arrière-plan.
    fn resend(&self, state: &Arc<AppState>, request: String, text: String, agent: String, name: String);
    /// Ce qu’Alfred dit à la fin d’un tour, s’il a quelque chose à dire ; une seule fois par tour.
    fn closing_phrase(&self, state: &AppState, turn: TurnEnd<'_>) -> Option<String>;
    /// Gardée pour « répète ».
    fn said_aloud(&self, phrase: &str);
    /// La réponse sans ses marques cachées.
    fn without_marks(&self, reply: &str) -> String;
    /// Envoie une demande comme si l’utilisateur l’avait faite, avec ces contextes. `routed` : ce que l’aiguilleur en a
    /// décidé (`None` : elle va à Alfred). Rend `true` quand elle est partie jusqu’au bout.
    fn request_for_user(&self, state: Arc<AppState>, text: String, contexts: Vec<Value>, routed: Option<Routed>) -> BoxFuture<'static, bool>;
}

/// Ce qu’un travail de fond a trouvé.
#[derive(Default)]
pub struct News<'a> {
    /// Agent qui l’a trouvé (identifiant).
    pub agent: &'a str,
    pub title: &'a str,
    pub body: Option<&'a str>,
    /// Phrase à dire, déjà vérifiée : il a demandé à l’entendre.
    pub say: Option<&'a str>,
    /// La voix de la bibliothèque qui le dit.
    pub voice: Option<&'a str>,
    /// Automatisation ou conversation du passage : elle a donné sa nouvelle.
    pub run: Option<&'a str>,
    /// Une panne : montrée comme une erreur, jamais dite.
    pub failed: bool,
    /// Ce que « Ouvrir » ouvre, à la place du fil de l’agent : une conversation, ou `page:<référence>`.
    pub open: Option<String>,
    /// L’historique en garde une ligne. `false` : l’appelant l’écrit lui-même.
    pub bell: bool,
    /// Le contenu préparé par [`Showing::prepare`].
    pub show: Option<Content>,
}

/// Une annonce faite dans une conversation (`alfred notify`).
pub struct Announcement<'a> {
    pub conversation: &'a str,
    pub name: &'a str,
    pub title: &'a str,
    pub body: Option<&'a str>,
    pub show: Option<Content>,
    pub failed: bool,
    /// L’agent demande que le contenu s’ouvre.
    pub open_now: bool,
}

/// Ce qu’il est advenu d’une annonce.
#[derive(Debug, Default)]
pub struct Announced {
    /// Le contenu annoncé.
    pub content: Option<String>,
    /// Il la voit déjà : l’app ne prévient pas elle-même.
    pub told: bool,
    /// Elle suit une question répondue : rien à garder.
    pub settled: bool,
    pub opened: bool,
}

/// Un contenu préparé par celui qui le montre ; les autres ne font que le porter.
pub struct Content(Box<dyn Any + Send>);

impl Content {
    pub fn new(shown: impl Any + Send) -> Self {
        Self(Box::new(shown))
    }

    pub fn into_inner<T: Any>(self) -> Option<T> {
        self.0.downcast().ok().map(|shown| *shown)
    }
}

/// La voix de la bibliothèque qui raconte un contenu.
#[derive(Debug, Clone, Copy)]
pub struct Teller<'a> {
    pub id: Option<&'a str>,
    pub name: Option<&'a str>,
}

/// Un accord attendu de l’utilisateur.
pub struct Consent<'a> {
    pub conversation: &'a str,
    pub id: &'a str,
    pub title: &'a str,
    pub detail: &'a str,
    pub options: &'a [ConsentOption<'a>],
}

#[derive(Debug, Clone, Copy)]
pub struct ConsentOption<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub kind: ConsentKind,
}

/// Ce qui attendait une réponse et n’existe plus.
#[derive(Debug, Clone, Copy)]
pub enum Gone<'a> {
    /// Conversation archivée.
    Conversation(&'a str),
    /// Agent supprimé.
    Agent(&'a str),
    /// Automatisation supprimée, ou son passage arrêté.
    Automation(&'a str),
}

/// Un moment de l’écoute d’une réunion.
#[derive(Debug, Clone, Copy)]
pub enum MeetingSign<'a> {
    /// L’écoute est demandée, le micro n’a pas encore répondu.
    Opening { title: &'a str },
    /// Elle s’enregistre. `continuous` : la conversation continue.
    Started { title: &'a str, continuous: bool },
    /// La page qui a lancé l’enregistrement.
    Page(&'a str),
    /// La conversation de l’agent qui l’a lancée.
    Conversation(&'a str),
    /// Le micro ne donne plus de son (`false`), ou est revenu.
    Mic(bool),
    Ended,
}

/// La fin d’un tour d’agent.
#[derive(Debug, Clone, Copy)]
pub struct TurnEnd<'a> {
    pub conversation: &'a str,
    pub turn: Option<&'a str>,
    pub since: i64,
    pub text: &'a str,
    /// La question qui finit la réponse écrite.
    pub asked: Option<&'a str>,
    pub origin: TurnOrigin,
    pub working: bool,
}

/// Destination d’un compte rendu dans la pastille : le fil d’un agent, pas une conversation.
pub const AGENT_TARGET: &str = "agent:";

/// Une tâche en cours : une conversation qui travaille, vue par l’utilisateur comme une tâche de son agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub conversation: String,
    /// L’action, montrée à la suite du nom de l’agent (AP-121) : mission, automatisation, sinon l’activité qu’il déclare.
    /// Vide : il travaille, sans plus.
    pub title: String,
    /// La demande de l’utilisateur, jamais montrée : Alfred la lit pour dire ce que fait un agent.
    #[serde(skip)]
    pub asked: String,
    /// L’étape en cours.
    pub step: String,
    /// Toutes les étapes de son plan : la carte de l’agent les montre (AP-130).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<Stage>,
    pub started_at: i64,
}

/// Une étape du plan d’un agent. `status` : `completed`, `inProgress` ou `pending`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub text: String,
    pub status: String,
}

/// Ce qui se lit d’abord, en grand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    #[default]
    Transcript,
    Summary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsentKind {
    Allow,
    AllowAlways,
    Deny,
}

/// D’où vient la demande à laquelle un tour répond (AP-134).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnOrigin {
    /// L’utilisateur a parlé : il attend sa réponse à voix haute.
    Voice,
    /// L’utilisateur a écrit : sa réponse se lit.
    Typed,
    /// Personne ne l’attend : automatisation, message d’un autre agent.
    Background,
}

/// Un agent choisi par l’aiguilleur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub name: String,
}

/// Ce que l’aiguilleur a fait d’une demande : sa ligne dans le journal, et l’agent qui la reçoit seul (`None` : Alfred
/// la traite).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routed {
    pub request: String,
    pub target: Option<Target>,
    /// La suite de l’échange en cours, sans aucun doute : il continue.
    pub follows: bool,
}
