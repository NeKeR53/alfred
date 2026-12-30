//! Ce qu’Alfred montre et demande hors de sa fenêtre.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn pill::api::…>()` (`docs/domaines.md`).
//! Aucun trait ne dit comment c’est montré : un Alfred sans écran les tient autrement.
#![allow(dead_code)]

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::AppResult;
use crate::state::AppState;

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

/// Montrer un contenu : un document joint à une annonce, une réunion, la suite d’une réunion.
pub trait Showing: Send + Sync {
    /// Lit et vérifie le contenu joint à une annonce (`show` de `args`). `voice` : qui le raconte.
    fn prepare(&self, state: &AppState, conversation: &str, agent: &str, title: &str, args: &Value, voice: Option<Teller<'_>>) -> AppResult<Content>;
    /// Montre la réunion : ouverte s’il vient de le demander dans `conversation`, sinon annoncée. `true` : ouverte.
    fn show_meeting(&self, state: &AppState, conversation: &str, meeting: &str, title: &str, part: Option<Part>) -> bool;
    fn close_meeting(&self, state: &AppState);
    /// La réunion a changé, ou vient de se montrer : ses questions sur les voix se revoient.
    fn meeting_changed(&self, state: &AppState, meeting: &str);
    /// Propose de garder la voix qui vient d’être nommée.
    fn offer_voice(&self, state: &Arc<AppState>, meeting: &str, name: &str);
    /// Une réunion effacée ne reste pas à l’écran.
    fn forget_meeting(&self, state: &AppState, meeting: &str);
    /// L’enregistrement est fini : dit ce qui est gardé, avant toute analyse.
    fn recording_kept(&self, state: &AppState, meeting: &str);
    /// La suite de la réunion est préparée : un choix à faire, une panne, ou rien.
    fn follow_up_ready(&self, state: &Arc<AppState>, meeting: &str, proposals: usize, failed: bool);
    /// Au lancement : la suite encore à choisir revient, sans s’ouvrir.
    fn restore_follow_up(&self, state: &AppState, meeting: &str);
    /// Les propositions cochées partent, les autres sont écartées.
    fn accept_follow_up<'a>(&'a self, state: &'a Arc<AppState>, meeting: String, checked: Vec<String>) -> BoxFuture<'a, AppResult<Value>>;
    /// Le compte rendu part en mail, préparé par un agent.
    fn mail_follow_up<'a>(&'a self, state: &'a Arc<AppState>, meeting: String) -> BoxFuture<'a, AppResult<Value>>;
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
    /// Son nom dans le système.
    fn user_name(&self) -> String;
    /// La voix gardée sous `name` est-elle la sienne ? `user` : [`Presence::user_name`].
    fn is_user(&self, name: &str, user: &str) -> bool;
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
    /// La phrase que l’agent a marquée pour la voix.
    fn marked_say(&self, reply: &str) -> Option<String>;
    /// La phrase que l’utilisateur a demandé à entendre.
    fn marked_aloud(&self, reply: &str) -> Option<String>;
    /// La voix demandée pour la phrase.
    fn marked_voice(&self, reply: &str) -> Option<String>;
    /// Les mots d’une demande, sans politesses.
    fn order_words(&self, text: &str) -> String;
    fn names_music(&self, said: &str) -> bool;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentKind {
    Allow,
    AllowAlways,
    Deny,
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

/// D’où vient la demande à laquelle un tour répond.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOrigin {
    Voice,
    Typed,
    Background,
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

/// Silence qui finit une phrase en conversation à voix haute, tant qu’il n’est pas réglé.
pub const LIVE_END_SILENCE_MS: u32 = 700;

/// Destination d’un compte rendu dans la pastille : le fil d’un agent, pas une conversation.
pub const AGENT_TARGET: &str = "agent:";

/// Laquelle prendre, partout où un agent apprend à parler à l’utilisateur : l’aide de `notify` et de `ask_user`, les
/// chartes, un passage, la pastille.
pub const WHICH: &str = "Annoncer un fait : `alfred notify \"<titre>\"`, une carte courte. Montrer un contenu (mail, ticket, document, image), ou répondre à « montre », « affiche », « ouvre », « lis-moi » : `alfred ask_user \"<titre>\" --show \"<le texte entier en Markdown, ou le chemin d’un fichier>\"`. S’il vient de demander à le voir, Alfred l’ouvre en grand tout de suite et la réponse dit `opened: true` ; sinon il l’annonce, et il l’ouvre quand il veut. Ne dis qu’il est ouvert que si `opened` est vrai. Une question s’affiche aussitôt devant lui : elle a toujours ses choix, ou finit par « ? ». Pas de question de politesse (« Autre chose ? », « Ça vous va ? ») : une réponse dont la dernière phrase finit par « ? » devient une question à laquelle il doit répondre. Il veut l’entendre (« raconte », « à voix haute ») : ajoute `--say \"<tes mots>\"`, ou, pour une phrase, marque-la `<say aloud>…</say>` dans ta réponse écrite.";

/// Consigne d’un passage sans l’utilisateur : comment lui faire dire un retour.
pub const HOW_TO_TELL: &str = "Si l’utilisateur doit savoir quelque chose (un résultat demandé, une décision à prendre, un problème), appelle une seule fois, à la fin, `alfred notify \"<titre court>\" --body \"<l’essentiel>\"` : Alfred le lui montre, sans voix. Ajoute `--say \"<une phrase>\"` seulement s’il a demandé à cette automatisation de lui parler. Il doit lire un contenu (mail, ticket, document, long rapport) : ajoute `--show \"<le texte entier en Markdown>\"`, ou `--show rapport.md`, « Ouvrir » le montre en grand. Rien à attendre : le passage finit normalement. Une action à valider (envoyer la réponse que tu as préparée) : à la place, `alfred ask_user` avec l’élément à montrer (`show` : destinataire, texte entier, `action` « Envoyer »), puis termine ton tour ; tu recevras la réponse dans ton fil. Rien de neuf : n’appelle ni l’un ni l’autre. Tu n’as pas pu faire ton travail (connexion refusée, script introuvable, accès manquant) : n’écris pas de compte rendu, appelle `alfred notify \"<la cause en une phrase>\" --failed`, puis termine ton tour : Alfred le montre comme une erreur, une seule fois tant que ça dure.";

/// Ce que `notify --failed` rend à un agent de fond.
pub fn failure_answer() -> serde_json::Value {
    json!({ "shown": true, "failed": true, "next": "Le passage est noté en échec avec cette cause. Termine ton tour, sans rien ajouter." })
}

/// Ce que `notify` rend à un agent de fond.
pub fn told_answer(content: bool) -> serde_json::Value {
    let next = if content {
        "Alfred le montre à l’utilisateur ; « Ouvrir » lui montre le contenu en grand. Rien à attendre, ne le répète pas."
    } else {
        "Alfred le montre à l’utilisateur. Ne le répète pas."
    };
    json!({ "shown": true, "told": true, "next": next })
}

/// La consigne, écrite une fois : la pastille et la charte d’un agent la donnent.
pub const INSTRUCTION: &str = "Commence ta réponse finale par une ligne que l’utilisateur ne voit pas : `<!-- sujet : Icônes des agents | Vous avez demandé des icônes sans fond. -->`. Avant la barre, ce dont tu parles en 2 à 5 mots, sans verbe ni ponctuation finale ; après la barre, une phrase qui résume sa demande, en le vouvoyant ; le tout dans sa langue. Garde le même sujet pour la suite d’une même demande, et, au retour d’une mission, celui de la demande d’origine. Ne parle jamais de cette ligne ; elle ne compte pas dans la longueur de ta réponse.";

/// Demande à la coquille : arrêter le tour de cette conversation, et dire s’il tournait.
pub const STOP_REQUEST: &str = "pill:stop";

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

pub const MAX_QUESTION: usize = 120;

pub const MAX_CONTEXT: usize = 40;

pub const MAX_TITLE: usize = 50;

pub const MAX_CHOICES: usize = 4;

pub const MAX_LABEL: usize = 20;

/// Ce qui se lit d’abord, en grand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    #[default]
    Transcript,
    Summary,
}

/// Mots d’une phrase, sans accents, ponctuation ni majuscules.
pub(crate) fn plain(text: &str) -> Vec<String> {
    let fold = |c: char| match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    };
    let text: String = text.to_lowercase().chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(fold).collect();
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Une lettre d’écart au plus : la transcription écrit parfois un nom de travers.
pub(crate) fn close(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    a.len().max(b.len()) - start - end <= 1
}

/// Les mots des accords connus, pour [`may_agree`].
pub fn vocabulary<'a>(agreements: impl Iterator<Item = &'a str>) -> std::collections::HashSet<String> {
    agreements.flat_map(plain).collect()
}

/// Politesses et tours qui ne changent pas l’ordre. Les plus longs d’abord.
pub(crate) const POLITE: &[&str] = &[
    "est ce que tu peux", "s il te plait", "s il vous plait", "tu veux bien", "vous pouvez", "tu peux", "vas y", "allez y", "du coup", "can you",
    "por favor", "per favore", "please", "thanks", "thank you", "merci", "bitte", "danke", "gracias", "grazie", "stp", "svp", "alfred", "allez",
    "okay", "ok", "juste", "alors", "donc", "maintenant", "bon", "now", "go fais le", "fais le", "fais ca", "let s",
];

/// Tours de plusieurs mots, lus comme un seul.
const IDIOMS: &[(&str, &str)] = &[
    ("ce que tu viens de fermer", "lastclosed"),
    ("ce que je viens de fermer", "lastclosed"),
    ("ce que j ai ferme", "lastclosed"),
    ("ce que tu as ferme", "lastclosed"),
    ("what i closed", "lastclosed"),
    ("depuis le debut", "depuis"),
    ("from the beginning", "depuis"),
    ("conversation continue", "conversation continu"),
    ("discussion continue", "conversation continu"),
    ("continuous conversation", "conversation continu"),
    ("conversacion continua", "conversacion continu"),
    ("conversazione continua", "conversazione continu"),
    ("en continu", "continu"),
    ("de continu", "continu"),
    ("de manera continua", "continu"),
    ("in continuo", "continu"),
    ("conversation vocale", "conversation"),
    ("d apres", "suivante"),
    ("d avant", "precedente"),
    ("en arriere", "precedente"),
    ("vuelve atras", "precedente"),
    ("torna indietro", "precedente"),
    ("go back", "precedente"),
    ("en grand", "grand"),
    ("full screen", "grand"),
    ("en cours", "cours"),
    ("tais toi", "tais"),
    ("shut up", "tais"),
    ("be quiet", "tais"),
    ("sei still", "tais"),
    ("stop talking", "tais"),
    ("de parler", "parler"),
    ("start over", "restart"),
    ("mach weiter", "machweiter"),
    ("hor auf", "arrete"),
    ("deja de", "arrete"),
    ("smetti di", "arrete"),
    ("show me", "show"),
];

/// Les mots sans politesses, tours remplacés.
pub(crate) fn bare_words(text: &str) -> Vec<String> {
    let words = plain(text);
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    let starts = |at: usize, phrase: &str| {
        let length = phrase.split(' ').count();
        (words.len() >= at + length && phrase.split(' ').zip(&words[at..]).all(|(expected, word)| expected == word)).then_some(length)
    };
    while at < words.len() {
        if let Some((length, token)) = IDIOMS.iter().find_map(|(phrase, token)| starts(at, phrase).map(|length| (length, *token))) {
            out.extend(token.split(' ').map(str::to_string));
            at += length;
        } else if let Some(length) = POLITE.iter().find_map(|phrase| starts(at, phrase)) {
            at += length;
        } else {
            out.push(words[at].clone());
            at += 1;
        }
    }
    out
}

/// Les mots sans politesses, pour relire un nom (« tu peux me montrer la photo de Boris »).
pub fn bare(text: &str) -> String {
    bare_words(text).join(" ")
}

/// La musique est-elle nommée ? « Pause », « suivante » seuls visent l’écran.
pub fn names_music(said: &str) -> bool {
    const MUSIC: &str = "musique chanson chansons morceau morceaux piste titre playlist album zik spotify podcast radio disque lecture son music song songs track tracks playback musik lied titel wiedergabe musica cancion tema pista reproduccion canzone brano pezzo riproduzione";
    plain(said).iter().any(|word| MUSIC.split(' ').any(|known| known == word))
}
