//! Les questions posées par un agent (`ask_user`) et les cartes d’accord doublées dans la pastille.

use super::targets;
use super::question;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
#[cfg(test)]
use super::Answer;
use super::{APP, NOT_ASKED, Question, closing, files, launch, news, now_ms, pill, prepared, questions, request, settled, shared, tell, viewer, window, publish};

/// Les images (AP-57) et les fichiers à montrer : présents, sinon l’agent l’apprend tout de suite. L’image d’une maquette
/// se valide par « Valider » : son accord ouvre `place_page`. Un autre bouton (« Envoyer » une capture) garde son sens.
pub(super) fn check_files(state: &AppState, question: &mut Question) -> AppResult<()> {
    for show in question.items.iter_mut().filter_map(|item| item.show.as_mut()) {
        if let Some(file) = &mut show.file {
            let (path, size) = state.port::<dyn crate::agents::api::Sessions>().file_to_show(&file.path)?;
            (file.path, file.size) = (path.to_string_lossy().into_owned(), Some(size));
            viewer::warm(state.port(), file);
        }
        let Some(image) = &show.image else { continue };
        let path = state.port::<dyn crate::agents::api::Sessions>().image_to_show(image)?;
        show.image = Some(path.to_string_lossy().into_owned());
        let Some(title) = state.port::<dyn crate::studio::api::Mockups>().title_of_image(state, &path)? else { continue };
        let validates = |label: &str| label.to_lowercase().starts_with("valid") || label == crate::kernel::i18n::tr("Valider");
        if show.action.as_ref().is_none_or(|action| validates(&action.label)) {
            let label = show.action.take().map(|action| action.label).unwrap_or_else(|| crate::kernel::i18n::tr("Valider"));
            show.action = Some(question::ShowAction { label, irreversible: false, done: None });
            show.mockup = Some(title);
        }
    }
    Ok(())
}

/// Outil `ask_user` : la question entre dans la file de la pastille ; la réponse reviendra comme un message.
pub async fn ask(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    // `show` seul devient un élément, avant toute lecture : son `action.run` se prépare comme les autres.
    let cwd = state.port::<dyn crate::agents::api::Sessions>().cwd_of(state, conversation).map(std::path::PathBuf::from);
    let given = crate::kernel::blocking::run(|| files::opened(args, cwd.as_deref()));
    let args = &questions::spread(&given);
    // Des éléments et des choix : `spread` a fait des choix des boutons.
    let buttons = given["choices"].as_array().is_some_and(|choices| !choices.is_empty()) && args["choices"].is_null();
    let ignored = questions::unknown(args);
    let agent_id = state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation);
    let agent = state.port::<dyn crate::agents::api::Roster>().find(state, &agent_id)
        .ok()
        .flatten()
        .map(|agent| agent.definition.name)
        .unwrap_or_else(|| "Alfred".to_string());
    // Un passage finit avant la réponse : elle ira au fil de l’agent (AP-53).
    let passage = tell::passage_of(state, conversation);
    // Un délégué finit aussi avant la réponse : elle ira à la conversation que l’utilisateur lit, en haut de la chaîne.
    let coordinator = passage.is_none().then(|| state.port::<dyn crate::agents::api::Delegations>().root_coordinator(state, conversation)).flatten();
    let target = passage.as_ref().map(|_| format!("{}{agent_id}", targets::AGENT_TARGET)).or_else(|| coordinator.clone());
    let mut question = questions::parse(args, target.as_deref().unwrap_or(conversation), &agent, now_ms())?;
    crate::kernel::blocking::run(|| check_files(state, &mut question))?;
    // La voix du récit (AP-169) : un nom inconnu ne bloque rien, la réponse le dit.
    let voice = crate::kernel::blocking::run(|| state.port::<dyn crate::voice::api::Voices>().wanted(state, args["voice"].as_str().unwrap_or_default()));
    question.told_by(&voice);
    if question.request.is_none() && passage.is_none() {
        question.request = request_of(state, conversation);
    }
    // Ce qui ne peut pas être préparé n’empêche pas la question : l’agent le fera après l’accord.
    let unready = crate::kernel::blocking::run(|| prepared::attach(state, conversation, &agent_id, args, &mut question));
    let ready = question.plan.is_some();
    let told = |mut answer: Value| {
        if ready {
            answer["prepared"] = json!("Alfred lancera l’action dès l’accord, une seule fois ; ton fil en gardera la trace. Ne la fais pas toi-même.");
        }
        let mut hints = Vec::new();
        hints.extend(voice.hint.clone());
        if buttons {
            hints.push("Avec des éléments, les choix sont montrés en boutons ; la `description` d’un choix n’est pas affichée sur un bouton.".to_string());
        }
        if !unready.is_empty() {
            hints.push(format!("Action non préparée : {} La question est posée quand même ; après la réponse « Accord : … », fais-le toi-même.", unready.join(" ")));
        }
        if !ignored.is_empty() {
            hints.push(format!("Champs inconnus de `show`, ignorés : {}. Un texte libre va dans `body`, en Markdown.", ignored.join(", ")));
        }
        if !hints.is_empty() {
            answer["hint"] = json!(hints.join(" "));
        }
        answer
    };
    question.passage.clone_from(&passage);
    question.turn = state.port::<dyn crate::agents::api::Sessions>().turn_of(state, conversation);
    let replaced = args["replaces"].as_str().map(str::trim).filter(|old| !old.is_empty());
    let asked_in = question.conversation.clone();
    let id = question.id.clone();
    let shows = question.only_shows() && question.proposal().is_none();
    // Rien ne couvre l’écran sans un geste de l’utilisateur, même pour répondre à sa demande : il est peut-être en cours de
    // quelque chose (AP-125). Le contenu s’annonce ; un clic, une touche ou « ouvre » le montre en grand.
    if shows && !question.awaits() {
        // À l’heure dite (AP-170) : gardé, il partira seul.
        if let Some(at) = args["openAt"].as_str().map(str::trim).filter(|at| !at.is_empty()) {
            let planned = launch::plan(state, &agent_id, question, at)?;
            if let Some(old) = replaced {
                closing::replace(state, conversation, old).await;
            }
            return Ok(told(planned));
        }
        // Il vient de demander à le voir : la grande vue s’ouvre, sans lui prendre le clavier (AP-150). Il a demandé de le
        // lancer : devant un plein écran, une réunion ou ce qu’il lisait (AP-170).
        let asked = if passage.is_none() { request::take(state, conversation, question.is_told(), args["openNow"] == true) } else { None };
        let free = news::may_come().await;
        let shown = tell::show(state, conversation, &agent_id, passage.as_deref(), question);
        if let Some(old) = replaced {
            closing::replace(state, conversation, old).await;
        }
        let (opened, busy) = {
            let mut pill = pill();
            let opened = match asked {
                Some(request::Asked::Launch) => pill.open_launched(&shown),
                Some(request::Asked::See) => free && pill.open_asked(&shown),
                None => false,
            };
            (opened, pill.is_speaking_or_writing())
        };
        if opened {
            publish(state, false);
            return Ok(told(json!({ "asked": shown, "shown": true, "opened": true, "next": "Ouvert en grand devant l’utilisateur, qui venait de le demander. Rien à attendre, ne le recopie pas : une phrase suffit." })));
        }
        // La vraie raison, une seule : l’agent sait quoi dire.
        let why = match asked {
            None if passage.is_some() => "Un passage d’automatisation s’annonce toujours.",
            None => "Rien dans son dernier message ne demandait de l’ouvrir ou de le lancer. S’il l’avait demandé, mets `openNow` la prochaine fois ; ne le remontre pas maintenant.",
            Some(_) if busy => "Il parlait ou écrivait à cet instant.",
            Some(_) if !free => "Un appel, une réunion écoutée ou une application en plein écran occupait l’écran.",
            Some(_) => "Il lisait déjà un autre contenu en grand.",
        };
        return Ok(told(json!({ "asked": shown, "shown": true, "announced": true, "opened": false, "next": "Annoncé : l’utilisateur a une notification et ouvre le contenu en grand quand il veut. Ne dis pas qu’il est ouvert. Rien à attendre, ne le recopie pas : une phrase suffit.", "why": why })));
    }
    // Le fil l’écrit comme un message (AP-159).
    let name = (agent_id != crate::agents::api::ALFRED).then_some(agent.as_str());
    let written = questions::written(&question, name);
    pill().enqueue(question)?;
    // La nouvelle est entrée : l’ancienne peut partir (AP-158).
    if let Some(old) = replaced.filter(|old| *old != id) {
        closing::replace(state, conversation, old).await;
    }
    let still = closing::others(&asked_in, &id);
    let told = |mut answer: Value| {
        if !still.is_empty() {
            answer["stillWaiting"] = json!(still);
            answer["waitingHint"] = json!("Ces questions attendent encore ici : retire celles qui ne tiennent plus (`alfred close_question <id>`).");
        }
        told(answer)
    };
    let waiting = pill().waiting();
    publish(state, false);
    // Écrite avant la fin du tour : la voix saura où elle se lit.
    crate::kernel::blocking::run(|| {
        let source = passage.as_deref().and_then(|run| tell::source_of(state, run));
        state.port::<dyn crate::agents::api::Traces>().record_asked(state, &agent_id, &asked_in, &written, source.as_deref());
    });
    // La réponse sera peut-être dite : Laya se tient prêt à la lire (AP-110).
    if let Some(shared) = shared() {
        shared.port::<dyn crate::ai::api::Decisions>().ready(&shared);
    }
    if let Some(passage) = passage {
        tell::asked(&passage);
        return Ok(told(json!({ "asked": id, "waiting": waiting, "next": "Alfred pose la question à l’utilisateur. La réponse arrivera dans ton fil, avec ce que tu as montré : termine ton tour sans l’attendre." })));
    }
    let next = if coordinator.is_some() {
        "Question posée dans la pastille. La réponse arrivera à ta coordinatrice : finis ta tâche sans l’attendre, avec ce qu’il lui faut pour continuer dans ton rapport.".to_string()
    } else if waiting > 1 {
        format!("Question posée dans la pastille ; {} autres passent avant. La réponse arrivera comme un message dans cette conversation : termine ton tour sans l’attendre.", waiting - 1)
    } else {
        "Question posée dans la pastille. La réponse arrivera comme un message dans cette conversation : termine ton tour sans l’attendre.".to_string()
    };
    Ok(told(json!({ "asked": id, "waiting": waiting, "next": next })))
}

/// Étape « Demander à l’utilisateur » d’une automatisation (A-30) : la carte entre dans la file de la pastille comme
/// une question `ask_user`, et sa réponse (le libellé du choix, ou les mots dits) revient ici, par le registre des
/// cartes d’accord d’Alfred. Sans réponse à `wait` : rien, et la carte quitte la file.
pub async fn ask_and_wait(state: &AppState, question: Question, wait: Duration) -> AppResult<Option<String>> {
    let id = question.id.clone();
    let waiting = state.port::<dyn crate::agents::api::Approvals>().expect(&id).ok_or_else(|| AppError::new("La pastille est indisponible."))?;
    pill().enqueue(question)?;
    // Retirée quoi qu’il arrive : un passage arrêté pendant sa question ne la laisse pas affichée (AP-66).
    let _asked = Asked { state, id };
    publish(state, false);
    Ok(waiting(wait).await)
}

/// Question d’une automatisation tant que son passage l’attend.
struct Asked<'a> {
    state: &'a AppState,
    id: String,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        let forgotten = pill().forget(&self.id);
        if forgotten {
            publish(self.state, false);
        }
    }
}

/// Retire de la file la question `id` et la rend, pour les tests des autres domaines.

/// Les premiers mots de la demande à laquelle la question répond, quand l’agent ne l’a pas résumée (AP-145).
fn request_of(state: &AppState, conversation: &str) -> Option<String> {
    let data = crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Conversations>().saved(state, conversation, None))?;
    let turn = data["turns"].as_array()?.iter().rev().find(|turn| !NOT_ASKED.iter().any(|start| turn["id"].as_str().is_some_and(|id| id.starts_with(start))))?;
    super::subject::clean_request(turn["user"]["text"].as_str()?)
}

#[cfg(test)]
pub fn queued(id: &str) -> Option<Question> {
    let mut pill = pill();
    let question = pill.queue.iter().find(|question| question.id == id).cloned();
    pill.forget(id);
    question
}

/// Le contenu annoncé `id`, pour les tests des autres domaines.
#[cfg(test)]
pub fn announced_content(id: &str) -> Option<Question> {
    pill().contents.iter().find(|known| known.question.id == id).map(|known| known.question.clone())
}

/// Le dernier contenu annoncé sous ce titre, pour les tests des autres domaines.
#[cfg(test)]
pub fn announced_as(title: &str) -> Option<Question> {
    pill().contents.iter().rev().find(|known| known.question.question == title).map(|known| known.question.clone())
}

/// Lance l’action préparée du bouton `action`, pour les tests des autres domaines.
#[cfg(test)]
pub async fn launched(state: &Arc<AppState>, question: &Question, action: &str) -> String {
    format!("{:?}", prepared::run(state, question, &Answer::Action { id: action.into(), item: None }).await)
}

/// Question posée par l’étape « Demander à l’utilisateur » de l’automatisation `automation`, pour les tests.
#[cfg(all(test, unix))]
pub fn queued_for(automation: &str) -> Option<Question> {
    pill().queue.iter().find(|question| question.automation.as_deref() == Some(automation)).cloned()
}

/// Une carte d’accord d’Alfred (« Accord à chaque action », dossier, écoute) : doublée dans la pastille si l’utilisateur n’est pas
/// dans Alfred, ou s’il attend une réponse dans la pastille. `always` : même s’il est dans Alfred. Une carte déjà
/// doublée ne l’est pas deux fois. Rend `true` si la pastille la montre : le système n’a rien à répéter.
pub fn mirror_approval(
    state: &AppState,
    conversation: &str,
    id: &str,
    title: &str,
    detail: &str,
    options: &[crate::agents::api::ApprovalOption],
    always: bool,
) -> bool {
    let Some(app) = APP.get() else { return false };
    let focused = !always && window::alfred_focused(app);
    if !pill().mirrors(id, focused) {
        return false;
    }
    let kind = |kind: crate::agents::api::OptionKind| match kind {
        crate::agents::api::OptionKind::Allow => "allow",
        crate::agents::api::OptionKind::AllowAlways => "allowAlways",
        crate::agents::api::OptionKind::Deny => "deny",
    };
    let agent_id = state.port::<dyn crate::agents::api::Roster>().agent_of(state, conversation);
    let agent = state.port::<dyn crate::agents::api::Roster>().find(state, &agent_id).ok().flatten().map(|agent| agent.definition.name).unwrap_or_else(|| "Alfred".into());
    let question = Question {
        id: uuid::Uuid::new_v4().simple().to_string(),
        conversation: conversation.to_string(),
        agent: agent.clone(),
        context: None,
        question: title.to_string(),
        items: Vec::new(),
        together: false,
        choices: Vec::new(),
        actions: Vec::new(),
        sheet: Some(question::Sheet::Confirm { caption: agent.clone(), title: title.to_string() }),
        done: None,
        approval: Some(question::Approval {
            id: id.to_string(),
            detail: detail.to_string(),
            options: options.iter().map(|option| question::ApprovalOption { id: option.id.clone(), kind: kind(option.kind).into() }).collect(),
        }),
        automation: None,
        passage: None,
        plan: None,
        own: None,
        from_reply: false,
        full: None,
        asked_at: now_ms(),
        subject: None,
        request: request_of(state, conversation),
        room: None,
        note: None,
        problem: None,
        turn: state.port::<dyn crate::agents::api::Sessions>().turn_of(state, conversation),
    };
    let queued = pill().enqueue(question);
    match queued {
        Ok(_) => publish(state, false),
        Err(error) => {
            log::warn!("Carte d’accord non doublée dans la pastille : {}", error.message);
            return false;
        }
    }
    true
}

/// Ce que fait cette conversation descend-il d’une question répondue (AP-182) ?
pub(crate) fn answered_already(state: &AppState, conversation: &str) -> bool {
    settled::working_follows_answer(state, conversation)
}

/// L’utilisateur a répondu à la carte d’accord dans sa conversation (AP-182).
pub(crate) fn approval_answered(id: &str) {
    pill().approval_answered(id);
}

/// La carte d’accord s’est fermée (réponse, délai) : son double quitte la pastille.
pub fn approval_closed(state: &AppState, id: &str) {
    if APP.get().is_none() {
        return;
    }
    if pill().forget_approval(id) {
        publish(state, false);
    }
}
