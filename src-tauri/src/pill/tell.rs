//! Alfred vient dire et montrer ce qu’un travail de fond a trouvé (AP-51, `docs/agents-et-pastille.md`).
//!
//! Un agent qui travaille sans l’utilisateur (passage d’automatisation) ne lui parle pas : il le confie à Alfred par
//! `alfred notify`. Alfred le dit à voix haute, à son tour (jamais par-dessus une réunion ou une dictée), le montre
//! dans une carte de la pastille avec « Ouvrir », et en garde une trace dans son fil : il sait de quoi il a parlé.
//! Rien à signaler : personne ne dit rien.
//!
//! L’utilisateur est en appel, ou écoute autre chose : Alfred montre sans parler (AP-62). Un agent qui n’a pas pu faire
//! son travail le déclare (`alfred notify --failed`) : le passage échoue, Alfred montre une erreur sans la dire (AP-63).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::json;

use crate::agent_roster::ALFRED;
use crate::agent_traces::Kind;
use super::questions::Question;
use crate::state::AppState;
use crate::voice::reply;

/// Destination d’un compte rendu dans la pastille : le fil d’un agent, pas une conversation.
pub const AGENT_TARGET: &str = "agent:";
/// Destination d’un compte rendu : une page d’Alfred.
pub const PAGE_TARGET: &str = "page:";
/// Destination d’une nouvelle : une réunion, en grand dans la pastille.
pub const MEETING_TARGET: &str = "meeting:";
/// Événement : une nouvelle dite par la pastille, à garder dans la cloche de l’app, sans surimpression.
pub const TOLD_EVENT: &str = "pill:told";

/// Ce qu’un travail de fond a à dire.
#[derive(Debug, Default)]
pub struct Told<'a> {
    /// Agent qui l’a trouvé (identifiant).
    pub agent: &'a str,
    pub title: &'a str,
    pub body: Option<&'a str>,
    /// Phrase à dire, déjà vérifiée (`reply::check`) ; sans elle, le titre et le texte s’ils sont courts.
    pub say: Option<&'a str>,
    /// Automatisation ou conversation du passage : elle a parlé, l’alerte de fin ne le redit pas.
    pub run: Option<&'a str>,
    /// Une panne : montrée comme une erreur, jamais dite (AP-63).
    pub failed: bool,
    /// Ce que « Ouvrir » ouvre, à la place du fil de l’agent : une conversation, ou `page:<référence>`.
    pub open: Option<String>,
    /// La cloche en garde une ligne. `false` : l’appelant l’écrit lui-même.
    pub bell: bool,
    /// Le contenu à ouvrir en grand (AP-113, `contents::of_shows`) ; sans lui, un texte trop long pour une carte.
    pub show: Option<Question>,
}

fn failures() -> std::sync::MutexGuard<'static, HashMap<String, String>> {
    static FAILURES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    FAILURES.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// L’agent de ce passage déclare qu’il n’a pas pu faire son travail : le passage échouera avec cette cause (AP-63).
pub fn declare_failure(conversation: &str, cause: String) {
    failures().insert(conversation.to_string(), cause);
}

/// La panne déclarée pendant le passage, donnée une fois.
pub fn take_failure(conversation: &str) -> Option<String> {
    failures().remove(conversation)
}

fn told() -> std::sync::MutexGuard<'static, HashSet<String>> {
    static TOLD: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    TOLD.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Ce passage a-t-il déjà parlé à l’utilisateur ? La réponse n’est donnée qu’une fois.
pub fn take_told(run: &str) -> bool {
    told().remove(run)
}

/// Le passage d’automatisation que mène cette conversation : l’automatisation, sinon la conversation elle-même.
pub fn passage_of(state: &AppState, conversation: &str) -> Option<String> {
    crate::agent_tools::scope_of(state, conversation)
        .and_then(|scope| scope.module.strip_prefix("automatisation:").map(|rest| rest.split(':').next().unwrap_or(rest).to_string()))
        .or_else(|| conversation.starts_with("auto-").then(|| conversation.to_string()))
}

/// Un passage de `automation` est fini : le suivant porte le même nom, et fait sa propre nouvelle, même si celle-ci n’est
/// pas encore ouverte.
pub fn passage_ended(automation: &str) {
    super::pill().work_ended(automation);
}

/// Un travail de fond montre une action à valider (AP-53) : Alfred dit la question, et s’en souvient. La carte est déjà
/// dans la file de la pastille.
pub fn asked(state: &AppState, agent: &str, name: &str, run: &str, question: &str) {
    told().insert(run.to_string());
    let source = source_of(state, run);
    if agent != ALFRED {
        crate::agent_traces::record_from(state, Kind::Information, agent, ALFRED, question, source.as_deref());
    }
    let Some(state) = super::shared() else { return };
    if let Some(phrase) = phrase((agent != ALFRED).then_some(name), question, None, None) {
        say_later(state, phrase, reply::Speaker { agent: agent.to_string(), source, shown: None });
    }
}

/// D’où vient le retour d’un passage : son automatisation, par son nom (AP-66).
fn source_of(state: &AppState, run: &str) -> Option<String> {
    let name = crate::blocking::run(|| crate::automations::name_of(state, run))?;
    Some(crate::i18n::tr(&crate::i18n::fr(format!("Automatisation « {name} »"))))
}

fn say_later(state: Arc<AppState>, phrase: String, speaker: reply::Speaker) {
    super::background(async move {
        if let Err(error) = reply::say_in_turn(&state, &phrase, false, &speaker).await {
            log::warn!("Retour d’un travail de fond non dit : {}", error.message);
        }
    });
}

/// Le texte commence-t-il par le nom de l’agent ? « Mailsoft » n’est pas « Mails », comme à l’écran (`words.tsx`).
fn starts_with_name(text: &str, name: &str) -> bool {
    text.to_lowercase()
        .strip_prefix(&name.to_lowercase())
        .is_some_and(|rest| !rest.starts_with(|next: char| next.is_alphanumeric() || "_’'-".contains(next)))
}

/// La phrase avec le nom de l’agent devant, s’il n’y est pas déjà (AP-64). Trop longue avec lui, elle se dit sans.
pub fn named(name: Option<&str>, phrase: &str) -> String {
    name.filter(|name| !phrase.to_lowercase().contains(&name.to_lowercase()))
        .and_then(|name| reply::check(&format!("{name} : {phrase}")).ok())
        .unwrap_or_else(|| phrase.to_string())
}

/// La phrase à dire : celle de l’agent, sinon le titre et le texte s’ils tiennent, sinon le titre. Le nom de l’agent
/// vient d’abord : l’utilisateur sait d’où vient la nouvelle.
pub fn phrase(name: Option<&str>, title: &str, body: Option<&str>, say: Option<&str>) -> Option<String> {
    if let Some(say) = say {
        return Some(named(name, say));
    }
    let title = title.trim().trim_end_matches(['.', ' ']);
    let from = name.filter(|name| !starts_with_name(title, name)).map(|name| format!("{name} : ")).unwrap_or_default();
    let end = if title.ends_with(['!', '?', '…']) { "" } else { "." };
    let whole = body.map(|body| format!("{from}{title}{end} {}", body.trim()));
    whole
        .into_iter()
        .chain([format!("{from}{title}{end}")])
        .find_map(|candidate| reply::check(&candidate).ok())
        .or_else(|| reply::fallback(title))
}

/// La cloche de l’app en garde une ligne, qui ouvre `content`, sinon `target`. `toast` : la pastille se tait, l’app le montre
/// elle-même. `news` : le numéro de sa carte dans la pile ; lue d’un côté, elle l’est de l’autre.
#[allow(clippy::too_many_arguments)]
pub(super) fn ring(state: &AppState, target: &str, content: Option<&str>, news: Option<&str>, title: &str, body: Option<&str>, failed: bool, source: &str, toast: bool) {
    let mut told = super::open_target(target);
    if let Some(content) = content {
        told["content"] = json!(content);
    }
    if let Some(news) = news {
        told["news"] = json!(news);
    }
    told["title"] = json!(title);
    told["body"] = json!(body);
    told["failed"] = json!(failed);
    told["source"] = json!(source);
    if toast {
        told["toast"] = json!(true);
    }
    state.emit(TOLD_EVENT, told);
}

/// Le contenu d’une annonce : celui que l’agent a joint, sinon son texte entier s’il est trop long pour une carte.
/// `conversation` : où partent les mots dits devant lui.
fn content_of(conversation: &str, name: &str, title: &str, body: Option<&str>, show: Option<Question>) -> Option<Question> {
    show.or_else(|| body.filter(|body| super::contents::is_long(body)).map(|body| super::contents::of_text(conversation, name, title, body)))
}

/// Garde le contenu montré par `run` et l’annonce : une nouvelle par travail, même s’il en montre plusieurs. Rend le
/// contenu, et si une nouvelle l’annonce déjà. L’utilisateur a le fil sous les yeux : la surimpression de l’app suffit.
/// `bell` : la cloche en garde une ligne ; sinon, l’appelant l’écrit.
fn put(state: &AppState, run: &str, question: Question, report: super::Report, bell: bool, source: &str) -> (String, bool) {
    let viewed = super::is_viewed(&report.conversation);
    let (id, joins) = {
        let mut pill = super::pill();
        match pill.joined(run, &question) {
            Some(id) => (id, true),
            None => {
                let id = pill.announce_from(run, question);
                if !viewed {
                    pill.told(super::Report { content: Some(id.clone()), ..report.clone() });
                }
                (id, false)
            }
        }
    };
    if bell {
        // Un contenu de plus : « 3 mails » remplace la ligne d’avant.
        let together = super::pill().contents.iter().find(|known| joins && known.question.id == id).map(|known| known.question.question.clone());
        let title = together.as_deref().or(report.title.as_deref()).unwrap_or_default();
        ring(state, &report.conversation, Some(&id), None, title, Some(report.text.as_str()).filter(|text| !text.is_empty()), report.failed, source, viewed && !joins);
    }
    (id, joins)
}

/// Ce que fait une conversation en ce moment : ses contenus vont ensemble.
fn work_of(state: &AppState, conversation: &str) -> String {
    let turn = crate::agents::session::turn_of(state, conversation).unwrap_or_default();
    format!("{conversation} {turn}")
}

/// L’agent au nom de qui parle la pastille ; rien pour Alfred.
pub(super) fn worker(state: &AppState, agent: &str) -> Option<super::activities::Worker> {
    let name = (agent != ALFRED).then(|| crate::agent_roster::find(state, agent).ok().flatten().map(|found| found.definition.name)).flatten()?;
    Some(super::activities::Worker { id: agent.to_string(), name, icon: None })
}

/// Une annonce faite dans une conversation (`alfred notify`), qui porte un contenu : la pastille montre la carte, sans
/// voix. Rend l’identifiant du contenu, et si la pastille le montre : sinon l’app prévient elle-même.
pub fn announce(state: &AppState, conversation: &str, name: &str, title: &str, body: Option<&str>, show: Option<Question>) -> Option<(String, bool)> {
    let question = content_of(conversation, name, title, body, show)?;
    let agent = worker(state, &crate::agent_roster::agent_of(state, conversation));
    let report = super::Report { title: Some(title.to_string()), agent, ..super::Report::of(conversation, &super::shown_text(body.unwrap_or_default())) };
    let (id, _) = put(state, &work_of(state, conversation), question, report, false, name);
    super::publish(state, false);
    Some((id, super::APP.get().is_some() && !super::is_viewed(conversation)))
}

/// Un contenu montré par `ask_user`, demandé à l’instant ou non : il s’annonce, un geste l’ouvre en grand (AP-113, AP-125).
/// Rend son identifiant.
pub fn show(state: &AppState, conversation: &str, agent: &str, passage: Option<&str>, question: Question) -> String {
    let question = super::contents::of_question(question);
    let (title, source) = (question.question.clone(), question.agent.clone());
    let report = super::Report { title: Some(title.clone()), agent: worker(state, agent), ..super::Report::of(&question.conversation, "") };
    let run = passage.map_or_else(|| work_of(state, conversation), str::to_string);
    let (id, joins) = put(state, &run, question, report, true, &source);
    super::publish(state, false);
    if let Some(passage) = passage {
        told().insert(passage.to_string());
        let from = source_of(state, passage);
        if agent != ALFRED {
            crate::agent_traces::record_from(state, Kind::Information, agent, ALFRED, &title, from.as_deref());
        }
        if !joins {
            say_content(&id, title, (agent != ALFRED).then_some(source), None, reply::Speaker { agent: agent.to_string(), source: from, shown: None });
        }
    }
    id
}

/// Dit la nouvelle d’un contenu, un instant après : un script qui en montre trois à la suite se dit une fois,
/// « 3 mails ».
fn say_content(id: &str, first: String, name: Option<String>, say: Option<String>, speaker: reply::Speaker) {
    const TOGETHER: std::time::Duration = std::time::Duration::from_millis(1_500);
    // Sans fenêtre (tests), Alfred n’a pas de voix.
    let Some(state) = super::APP.get().and_then(|_| super::shared()) else { return };
    let id = id.to_string();
    super::background(async move {
        tokio::time::sleep(TOGETHER).await;
        let Some(title) = super::pill().contents.iter().find(|known| known.question.id == id).map(|known| known.question.question.clone()) else { return };
        // La phrase de l’agent parle de son premier contenu seulement.
        let say = say.filter(|_| title == first);
        if let Some(phrase) = phrase(name.as_deref(), &title, None, say.as_deref()) {
            say_later(state, phrase, speaker);
        }
    });
}

/// Alfred le dit, le montre et s’en souvient. Rend le contenu annoncé, s’il y en a un.
pub fn tell(state: &Arc<AppState>, told_by: Told<'_>) -> Option<String> {
    let Told { agent, title, body, say, run, failed, open, bell, show } = told_by;
    if let Some(run) = run {
        told().insert(run.to_string());
    }
    let worker = worker(state, agent);
    let name = worker.as_ref().map(|worker| worker.name.clone());
    let text = match body {
        Some(body) => format!("{title}\n\n{body}"),
        None => title.to_string(),
    };
    let source = run.and_then(|run| source_of(state, run));
    if agent != ALFRED {
        crate::agent_traces::record_from(state, Kind::Information, agent, ALFRED, &text, source.as_deref());
    }
    let thread = format!("{AGENT_TARGET}{agent}");
    let shown_by = name.as_deref().unwrap_or("Alfred");
    // Une page à ouvrir est déjà ce qui est annoncé ; un contenu joint passe avant elle.
    let page = show.is_none() && open.as_ref().is_some_and(|open| open.starts_with(PAGE_TARGET));
    let question = if page { None } else { content_of(open.as_deref().filter(|open| !open.starts_with(PAGE_TARGET)).unwrap_or(&thread), shown_by, title, body, show) };
    let target = open.unwrap_or(thread);
    let report = super::Report { title: Some(title.to_string()), agent: worker, failed, ..super::Report::of(&target, &super::shown_text(body.unwrap_or_default())) };
    let speaker = reply::Speaker { agent: agent.to_string(), source, shown: None };
    let Some(question) = question else {
        if bell {
            ring(state, &target, None, Some(&report.stamp.id), title, body, failed, shown_by, false);
        }
        super::pill().told(report);
        super::publish(state, false);
        // Sans fenêtre (tests), Alfred n’a pas de voix ; une panne se lit, elle ne se dit pas.
        if !failed && super::APP.get().is_some() {
            if let Some(phrase) = phrase(name.as_deref(), title, body, say) {
                say_later(state.clone(), phrase, speaker);
            }
        }
        return None;
    };
    let work = run.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string);
    let (id, joins) = put(state, &work, question, report, bell, shown_by);
    super::publish(state, false);
    if !failed && !joins {
        let say = say.map(str::to_string).or_else(|| phrase(name.as_deref(), title, body, None));
        say_content(&id, title.to_string(), name, say, speaker);
    }
    Some(id)
}

/// Laquelle prendre, partout où un agent apprend à parler à l’utilisateur : l’aide de `notify` et de `ask_user`, les
/// chartes, un passage, la pastille.
pub const WHICH: &str = "Annoncer un fait : `alfred notify \"<titre>\"`, une carte courte. Montrer un contenu (mail, ticket, document, image), ou répondre à « montre », « affiche », « ouvre », « lis-moi » : `alfred ask_user \"<titre>\" --show \"<le texte entier en Markdown, ou le chemin d’un fichier>\"`. Alfred l’annonce toujours par une notification, même quand l’utilisateur vient de le demander : il l’ouvre en grand quand il veut.";

/// Consigne d’un passage sans l’utilisateur : comment lui faire dire un retour.
pub const HOW_TO_TELL: &str = "Si l’utilisateur doit savoir quelque chose (un résultat demandé, une décision à prendre, un problème), appelle une seule fois, à la fin, `alfred notify \"<titre court>\" --body \"<l’essentiel>\" --say \"<une phrase à dire>\"` : Alfred vient le lui dire à voix haute et le lui montrer. Il doit lire un contenu (mail, ticket, document, long rapport) : ajoute `--show \"<le texte entier en Markdown>\"`, ou `--show rapport.md`, « Ouvrir » le montre en grand. Rien à attendre : le passage finit normalement. Une action à valider (envoyer la réponse que tu as préparée) : à la place, `alfred ask_user` avec l’élément à montrer (`show` : destinataire, texte entier, `action` « Envoyer »), puis termine ton tour ; tu recevras la réponse dans ton fil. Rien de neuf : n’appelle ni l’un ni l’autre. Tu n’as pas pu faire ton travail (connexion refusée, script introuvable, accès manquant) : n’écris pas de compte rendu, appelle `alfred notify \"<la cause en une phrase>\" --failed`, puis termine ton tour : Alfred le montre comme une erreur, une seule fois tant que ça dure.";

/// Ce que `notify --failed` rend à un agent de fond.
pub fn failure_answer() -> serde_json::Value {
    json!({ "shown": true, "failed": true, "next": "Le passage est noté en échec avec cette cause. Termine ton tour, sans rien ajouter." })
}

/// Ce que `notify` rend à un agent de fond.
pub fn answer(content: bool) -> serde_json::Value {
    let next = if content {
        "Alfred le dit à l’utilisateur ; « Ouvrir » lui montre le contenu en grand. Rien à attendre, ne le répète pas."
    } else {
        "Alfred le dit à l’utilisateur et le lui montre. Ne le répète pas."
    };
    json!({ "shown": true, "told": true, "next": next })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    #[test]
    fn the_phrase_names_the_agent_and_stays_short() {
        assert_eq!(phrase(Some("Mails"), "3 mails attendent une réponse", Some("Paul, Léa et Marc."), None).unwrap(), "Mails : 3 mails attendent une réponse. Paul, Léa et Marc.");
        // Un texte long ou à puces reste à lire : la voix dit le titre.
        assert_eq!(phrase(Some("Mails"), "3 mails attendent une réponse.", Some(&"mot ".repeat(90)), None).unwrap(), "Mails : 3 mails attendent une réponse.");
        assert_eq!(phrase(Some("Mails"), "Mails a trié la boîte", None, None).unwrap(), "Mails a trié la boîte.");
        assert_eq!(phrase(Some("Mails"), "Mailsoft est à jour", None, None).unwrap(), "Mails : Mailsoft est à jour.");
        assert_eq!(phrase(None, "Relevé fait", Some("- un\n- deux"), None).unwrap(), "Relevé fait.");
        assert_eq!(phrase(Some("Mails"), "x", None, Some("Paul attend votre réponse.")).unwrap(), "Mails : Paul attend votre réponse.");
        assert_eq!(named(Some("Mails"), "Mails a trié la boîte."), "Mails a trié la boîte.");
        assert_eq!(named(None, "C’est fait."), "C’est fait.");
    }

    /// Un travail de fond qui a un retour : une carte de la pastille qui mène au fil de l’agent, et une trace chez Alfred.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_background_agent_speaks_through_alfred() {
        let (state, _dir) = test_state();
        let saved = crate::agent_roster::save_by_user(&state, &json!({ "name": "Courrier", "mission": "Trie les mails." })).unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        tell(&state, Told { agent: &id, title: "Paul attend une réponse", body: Some("Le devis du portail."), run: Some("auto-1"), ..Told::default() });
        let traces = crate::agent_traces::list(&state, 10).unwrap();
        assert_eq!((traces[0]["from"].as_str(), traces[0]["to"].as_str(), traces[0]["kind"].as_str()), (Some(id.as_str()), Some("alfred"), Some("information")));
        assert!(take_told("auto-1") && !take_told("auto-1"));
    }

    /// Une nouvelle : une seule ligne pour la cloche, qui ouvre ce que la pastille ouvre ; aucune si l’appelant l’écrit.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_bell_keeps_one_line_of_what_the_pill_says() {
        let (state, _dir) = test_state();
        let mut events = state.events.subscribe();
        tell(&state, Told { agent: ALFRED, title: "La réunion est transcrite", open: Some("page:reunions/liste".into()), bell: true, ..Told::default() });
        tell(&state, Told { agent: ALFRED, title: "Relevé fait", ..Told::default() });
        let mut kept = Vec::new();
        while let Ok(event) = events.try_recv() {
            if event.name == TOLD_EVENT {
                kept.push(event.payload.clone());
            }
        }
        // Son numéro est celui de sa carte dans la pile.
        assert!(kept.iter().all(|line| line["news"].as_str().is_some_and(|id| id.starts_with("news:"))));
        kept.iter_mut().for_each(|line| line["news"] = json!(null));
        assert_eq!(kept, [json!({ "news": null, "page": "reunions/liste", "title": "La réunion est transcrite", "body": null, "failed": false, "source": "Alfred" })]);
    }

    /// AP-53 : le brouillon d’un passage se valide dans la pastille ; l’accord part au fil de l’agent, avec le texte lu.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_background_draft_is_approved_in_the_pill_and_sent_by_the_thread() {
        let (state, _dir) = test_state();
        let saved = crate::agent_roster::save_by_user(&state, &json!({ "name": "Brouillons", "mission": "Répond aux mails." })).unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        {
            let db = state.app_db.lock().unwrap();
            let passage = crate::app_db::AgentScope { module: "automatisation:relances".into(), ..Default::default() };
            crate::app_db::set_agent_scope(&db, "auto-9", &passage).unwrap();
            db.execute("INSERT INTO agent_bindings (conversation, agent) VALUES ('auto-9', ?1)", [&id]).unwrap();
        }
        let card = json!({ "question": "J’ai préparé une réponse à Paul. Je l’envoie ?", "items": [{ "id": "1", "title": "Réponse à Paul",
            "show": { "label": "Réponse à Paul", "fields": [{ "label": "À", "value": "paul@exemple.fr" }], "body": "Bonjour Paul, voici le devis.", "action": { "label": "Envoyer", "irreversible": true } } }] });
        crate::agent_tools::run_tool(&state, "auto-9", "ask_user", &card).await.unwrap();
        assert!(take_told("relances"), "l’alerte de fin ne le redit pas");
        let mut pill = super::super::pill();
        let target = format!("{AGENT_TARGET}{id}");
        let asked = pill.queue.iter().find(|question| question.conversation == target).cloned().expect("la question attend");
        assert_eq!(asked.agent, "Brouillons");
        match pill.approve(&asked.id, "1") {
            super::super::Effect::Send { conversation, text, contexts, .. } => {
                assert_eq!(conversation.as_deref(), Some(target.as_str()));
                assert!(text.contains("Accord : « Envoyer »"), "{text}");
                let shown = contexts[0]["text"].as_str().unwrap();
                assert!(shown.contains("À : paul@exemple.fr") && shown.contains("Bonjour Paul, voici le devis."), "{shown}");
            }
            other => panic!("{other:?}"),
        }
        pill.forget(&asked.id);
    }
}
