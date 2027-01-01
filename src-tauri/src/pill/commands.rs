//! Les commandes de la pastille (`pill.*`), reçues de ses fenêtres et de la fenêtre principale.

use super::learning;
use super::activities::live_view;
use super::typed_notes;
use super::targets;
use super::slot;
use super::playing;
use super::answer;
use super::adapters::links;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::error::arg;
use crate::kernel::error::opt_arg;
use crate::kernel::state::AppState;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use super::{APP, Answer, Effect, MAX_TEXT, Phase, activities, background, clipboard, contents, gestures, hearing, home_life, icon, icon_left, icon_pressed, live, meeting, opening, orders, panels, pill, player, rest, run, send_dictation, settled, shortcut, shortcut_text, stage, stop_what_runs, subject, tell, veil, viewer, voice_request, voices, write, written, shown_path, publish};

/// « Copié » reste ce temps sur l’icône d’une carte.
const COPIED: Duration = Duration::from_millis(1_600);

/// Le sujet d’un tour que la coquille raconte (AP-143). `subject` : écrit par l’agent ; `mission` : la tâche dont il rend
/// compte ; `asked` : la demande du tour.
fn about_turn(state: &AppState, args: &Value) -> AppResult<Option<subject::Reminder>> {
    let mission = opt_arg::<String>(args, "mission")?;
    let mission = mission.as_deref();
    let key = mission.and_then(|id| crate::kernel::blocking::run(|| state.port::<dyn crate::agents::api::Delegations>().task_title(state, id)));
    let request = opt_arg::<String>(args, "asked")?.or_else(|| mission.and_then(|mission| state.port::<dyn crate::ai::api::Routing>().asked_for(mission)));
    let (written, summary) = (subject::written(args), subject::summary(args));
    Ok(subject::resolve(subject::About { written, summary, mission: key, request }))
}

pub(super) async fn command_result(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    let effect = match command {
        "pill.state" => return Ok(view_value()),
        // Place de l’icône et de sa barre (AP-103) ; `null` tant que la pastille ne s’est jamais montrée.
        "pill.place" => return Ok(json!(stage::place())),
        // Où la souris agit : ailleurs, les clics traversent la fenêtre.
        "pill.areas" => {
            stage::set_zones(arg(args, "areas")?);
            return Ok(Value::Null);
        }
        // La pastille s’est repliée : la fenêtre se cache.
        "pill.rest" => {
            rest();
            return Ok(Value::Null);
        }
        // La grande vue a son contenu : le fond flou monte avec lui.
        "pill.drawn" => {
            let dark: bool = arg(args, "dark")?;
            if let Some(app) = APP.get().cloned() {
                background(async move { veil::drawn(&app, dark).await });
            }
            if let Some(content) = opt_arg::<String>(args, "content")? {
                opening::seen(state, &content)?;
            }
            return Ok(Value::Null);
        }
        // Elle n’a rien pu montrer : elle se ferme, et le contenu attend.
        "pill.undrawn" => {
            let cause = veil::cause(&arg::<String>(args, "cause")?);
            opening::failed(cause, &opt_arg::<String>(args, "place")?.unwrap_or_default());
            return Ok(Value::Null);
        }
        "pill.accent" => {
            icon::set_accent(opt_arg::<String>(args, "color")?.as_deref());
            return Ok(Value::Null);
        }
        // Clic sur Alfred dans la fenêtre : le même que sur l’icône.
        "pill.icon" => {
            if home_life::pressed_twice() {
                icon_left();
                state.port::<dyn crate::kernel::contracts::app::MainWindow>().open(crate::kernel::contracts::app::Reason::DoubleClick);
            } else {
                icon_pressed();
            }
            return Ok(Value::Null);
        }
        // Les agents en ligne à côté de lui, dans la barre (AP-126).
        "pill.home" => {
            home_life::set_agents(arg(args, "agents")?);
            return Ok(Value::Null);
        }
        // Clic droit sur son visage, dans la barre : le menu de son icône.
        "pill.menu" => {
            state.port::<dyn crate::kernel::contracts::app::TrayMenu>().show_menu(panels::PILL);
            return Ok(Value::Null);
        }
        // Clic sur la phrase : la pile s’ouvre sur sa carte. Une réponse courte, entière, reste.
        "pill.read" => {
            let mut pill = pill();
            if pill.says_news() {
                pill.open_said();
            } else {
                pill.opened = matches!(pill.phase, Phase::Reply { .. });
            }
            Effect::None
        }
        // Un champ s’ouvre dans une carte : la fenêtre prend le clavier.
        "pill.stack" if opt_arg::<String>(args, "action")?.as_deref() == Some("field") => {
            let keys = pill().give_keys();
            publish(state, keys);
            return Ok(view_value());
        }
        // La pile (AP-130).
        "pill.stack" => {
            let target = opt_arg::<String>(args, "id")?.filter(|_| args["action"] == "tell");
            let threads = match target.as_deref().and_then(|target| target.strip_prefix(targets::AGENT_TARGET)) {
                Some(agent) => {
                    // La base se lit sans tenir la pastille.
                    let asking = pill().asking();
                    crate::kernel::blocking::run(|| asking.into_iter().filter(|thread| state.port::<dyn crate::agents::api::Roster>().agent_of(state, thread) == agent).collect())
                }
                None => Vec::new(),
            };
            pill().stack_command(args, &threads)?
        }
        // L’utilisateur regarde cette conversation dans Alfred : ses nouvelles sont lues.
        "pill.seen" => {
            let (conversation, agent) = (arg::<String>(args, "conversation")?, opt_arg::<String>(args, "agent")?);
            // Une page lue n’est pas un fil : celui qu’il regarde ne change pas.
            if !conversation.starts_with(targets::PAGE_TARGET) {
                pill().viewed = Some(conversation.clone());
            }
            if !pill().seen(&conversation, agent.as_deref()) {
                return Ok(Value::Null);
            }
            Effect::None
        }
        // Il ne regarde plus ce fil. Une autre fenêtre a pu en montrer un entre-temps.
        "pill.left" => {
            let conversation: String = arg(args, "conversation")?;
            let mut pill = pill();
            pill.viewed = pill.viewed.take().filter(|viewed| *viewed != conversation);
            return Ok(Value::Null);
        }
        "pill.dismiss" => {
            if stop_what_runs(state).await {
                return Ok(view_value());
            }
            pill().step_back();
            Effect::None
        }
        // « Fermer » d’un message ou d’une carte : lui seul (AP-61).
        "pill.close" => {
            pill().close(arg(args, "surface")?);
            super::ties::stop_voice().await;
            Effect::None
        }
        // Un lien suivi depuis la pop-up ou la grande vue (AP-166) : ouvert, il prend la place de ce qui le montrait.
        "pill.link" => {
            let url: String = arg(args, "url")?;
            let from = links::leaves(&url).then(|| pill().showing()).flatten();
            let opened = links::open(&url).await;
            let mut pill = pill();
            match (opened, from) {
                (Ok(()), Some(from)) => pill.leave_for_link(&from),
                (Ok(()), None) => {}
                // Le lien n’a mené nulle part : la vue reste, et la barre dit pourquoi.
                (Err(error), _) if pill.phase == Phase::Closed => pill.phase = Phase::Reply { text: error.message, reminder: None },
                (Err(error), _) => return Err(error),
            }
            Effect::None
        }
        // La réunion en grand, au centre de l’écran ; sans réunion, elle se ferme.
        "pill.meeting" => {
            let view = opt_arg::<hearing::Part>(args, "view")?;
            let shown = match opt_arg::<String>(args, "id")? {
                Some(id) => {
                    let shown = pill().enlarge(&id, view);
                    voices::follow(state, &id);
                    shown
                }
                None => pill().reduce(None),
            };
            if !shown {
                return Ok(view_value());
            }
            Effect::None
        }
        // L’accord pour l’action d’un contenu, donné dans la bulle (AP-104).
        "pill.approve" => {
            let (question, item) = (arg::<String>(args, "question")?, arg::<String>(args, "item")?);
            pill().approve(&question, &item)
        }
        // « Autre chose » : ce qu’il faut changer s’écrit.
        "pill.change" => {
            let (question, item) = (arg::<String>(args, "question")?, arg::<String>(args, "item")?);
            let mut pill = pill();
            pill.question(&question)?;
            pill.phase = Phase::Typing { change: Some((question, item)) };
            Effect::None
        }
        "pill.talk" => {
            write(state);
            return Ok(view_value());
        }
        "pill.submit" => {
            let text: String = arg(args, "text")?;
            let heard = gestures::understand(state, &text).await;
            let mut effect = pill().route_heard(&text, heard.as_ref());
            learning::learn_later(state);
            // Tapée, la demande n’est dite que si le réglage le veut (Réglages › Voix, AP-11).
            if state.port::<dyn crate::voice::api::Silencing>().reads_typed(state) {
                voice_request(&mut effect);
            }
            effect
        }
        "pill.answer" => {
            let question: String = arg(args, "question")?;
            let item: Option<String> = opt_arg(args, "item")?;
            // Écrits dans la carte : une modification d’un élément, ou une réponse.
            let text = opt_arg::<String>(args, "text")?.map(|text| text.trim().chars().take(MAX_TEXT).collect::<String>()).filter(|text| !text.is_empty());
            {
                let mut pill = pill();
                if let Some(asked) = pill.queue.iter_mut().find(|asked| asked.id == question) {
                    // La note reste sur la carte tant que la réponse n’est pas arrivée.
                    (asked.note, asked.problem) = (text.clone(), None);
                }
            }
            if let Some(text) = text {
                let answer = match item {
                    Some(item) => Answer::Change { item, text },
                    None => Answer::Words(text),
                };
                let effect = pill().answer(&question, answer);
                run(state, effect).await;
                return Ok(view_value());
            }
            let answer = match (opt_arg::<String>(args, "action")?, opt_arg::<String>(args, "choice")?) {
                (Some(action), _) => Answer::Action { id: action, item },
                (None, Some(choice)) => Answer::Choice(choice),
                (None, None) => Answer::Item(item.ok_or_else(|| AppError::new("Réponse sans élément, choix ni bouton."))?),
            };
            pill().answer(&question, answer)
        }
        "pill.show" => {
            let question: String = arg(args, "question")?;
            let item: Option<String> = opt_arg(args, "item")?;
            let mut pill = pill();
            // Sans élément choisi : celui qui se lit d’abord.
            let item = item.or_else(|| pill.question(&question).ok()?.front()).unwrap_or_default();
            pill.show(&question, &item)?
        }
        "pill.reveal" => {
            {
                let mut pill = pill();
                pill.reveal(&arg::<String>(args, "question")?)?;
                pill.give_keys();
            }
            publish(state, true);
            return Ok(view_value());
        }
        // « Retirer » une question du panneau de l’agent : elle n’attend plus, l’agent n’est pas relancé.
        "pill.forget" => {
            pill().forget(&arg::<String>(args, "question")?);
            Effect::None
        }
        // L’utilisateur répond dans un fil. Rend la question traitée : la fenêtre dit ensuite si le message est parti.
        "pill.typed" => {
            let typed: typed_notes::Typed = serde_json::from_value(args.clone())?;
            let answered = pill().typed(&typed);
            if answered.is_some() {
                publish(state, false);
            } else {
                orders::learn_voices(state);
                let mut order = pill().typed_order(&typed, super::ties::speaking());
                // Après les règles, la même couche de décision qu’à la voix (AP-174).
                if order.is_none() && typed.agent == crate::agents::api::ALFRED {
                    order = orders::decide(state, &typed.text).await;
                    if order.is_some() {
                        let mut pill = pill();
                        pill.decided = None;
                        pill.done_in_thread(&typed.conversation);
                    }
                }
                if let Some(order) = order {
                    orders::make(state, &order).await;
                }
            }
            return Ok(json!(answered));
        }
        "pill.typed.sent" => {
            let question: String = arg(args, "question")?;
            if arg::<bool>(args, "sent")? {
                // Le tour que son message vient d’ouvrir, s’il en a ouvert un (AP-182).
                if let Some(turn) = opt_arg::<String>(args, "turn")? {
                    pill().settle_turn(&turn);
                }
                pill().delivered(&question, false);
            } else {
                pill().release(&question);
            }
            Effect::None
        }
        "pill.withdraw" => {
            let (conversation, since) = (arg::<String>(args, "conversation")?, arg::<i64>(args, "since")?);
            if !pill().withdraw(&conversation, since) {
                return Ok(Value::Null);
            }
            Effect::None
        }
        // Le fichier de devant : de quoi l’ouvrir, ou un geste sur lui. La fenêtre le nomme, elle ne donne pas de chemin.
        "pill.file" => {
            let (question, item): (String, String) = (arg(args, "question")?, arg(args, "item")?);
            let gesture: Option<String> = opt_arg(args, "gesture")?;
            let path = shown_path(&question, &item).ok_or_else(|| AppError::new("Ce contenu n’est plus affiché."))?;
            let showing = state.port::<dyn crate::documents::api::Showing>();
            let work = move || match gesture {
                Some(gesture) => viewer::act_on(&path, &gesture).map(|()| Value::Null),
                None => viewer::prepare(&*showing, &question, &item, &path),
            };
            // Une conversion ou un partage réseau prend des secondes.
            return tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(AppError::new("Ce fichier n’a pas pu être lu.")));
        }
        "pill.preview" => {
            let action: String = arg(args, "action")?;
            let mut pill = pill();
            match action.as_str() {
                // Une flèche, ou un clic sur une fenêtre de derrière.
                "front" => {
                    pill.browse(&answer::Browse::Item(arg(args, "item")?));
                    Effect::None
                }
                // Le document de devant est ouvert ; une flèche ou une vignette y tourne une page.
                "pages" => {
                    pill.paged(&arg::<String>(args, "item")?, arg(args, "count")?);
                    Effect::None
                }
                "page" => {
                    pill.browse(&answer::Browse::Page(arg(args, "page")?));
                    Effect::None
                }
                "close" => {
                    if !pill.leave_clip() {
                        pill.close_preview();
                    }
                    Effect::None
                }
                other => return Err(AppError::new(format!("Action inconnue : « {other} »."))),
            }
        }
        // Où en est le lecteur (AP-179) : rien ne se redessine si rien ne change.
        "pill.media" => {
            let heard: playing::Heard = serde_json::from_value(args.clone())?;
            if !pill().media_heard(&heard) {
                return Ok(Value::Null);
            }
            Effect::None
        }
        // Un lien vers une vidéo du disque, suivi dans la grande vue (AP-179).
        "pill.video" => {
            player::open_linked(state, Some(arg(args, "href")?)).await;
            return Ok(view_value());
        }
        "pill.undo" => {
            let id: String = arg(args, "id")?;
            let effect = pill().undo(&id);
            learning::learn_later(state);
            effect
        }
        // « Ouvrir » : ce qui est annoncé, en grand (AP-113) ; sans contenu gardé, la conversation.
        "pill.open" => {
            // Le texte plié d’une carte (AP-155).
            if let Some(news) = opt_arg::<String>(args, "news")? {
                pill().open_news(&news);
                run(state, Effect::None).await;
                return Ok(view_value());
            }
            let (content, item) = (opt_arg::<String>(args, "content")?, opt_arg::<String>(args, "item")?);
            let shown = content.as_ref().is_some_and(|id| {
                contents::open(state, id).unwrap_or_else(|error| {
                    log::warn!("Contenu annoncé non relu : {}", error.message);
                    false
                })
            });
            // « Voir » d’une carte, sans conversation : un contenu qui n’est plus gardé se lit dans le texte de la carte,
            // jamais dans l’application (AP-149).
            let conversation = opt_arg::<String>(args, "conversation")?;
            if let (false, Some(content), None) = (shown, &content, &conversation) {
                pill().open_gone(content);
                run(state, Effect::None).await;
                return Ok(view_value());
            }
            if shown {
                // « Voir ici » d’un fichier parmi cinq : lui devant, les autres à sa suite.
                if let (Some(content), Some(item)) = (&content, &item) {
                    if let Err(error) = pill().show(content, item) {
                        log::warn!("Le premier contenu reste devant : {}", error.message);
                    }
                }
                run(state, Effect::None).await;
                return Ok(view_value());
            }
            pill().dismiss();
            Effect::Open { conversation: conversation.unwrap_or_default() }
        }
        // Un agent au travail, suivi par la coquille : la demande de la pastille, un fil, ou une tâche confiée.
        "pill.work" => {
            let conversation: String = arg(args, "conversation")?;
            let coordinator: Option<String> = opt_arg(args, "coordinator")?;
            let worker: activities::Worker = arg(args, "worker")?;
            let step = opt_arg::<activities::PlanStep>(args, "step")?.map(activities::PlanStep::checked).transpose()?;
            let work = activities::Work {
                conversation,
                coordinator,
                worker,
                title: opt_arg(args, "title")?,
                asked: opt_arg(args, "asked")?,
                quiet: opt_arg::<bool>(args, "quiet")?.unwrap_or(false),
                step,
            };
            if opt_arg::<bool>(args, "pill")?.unwrap_or(false) {
                let plan = work.step.as_ref().filter(|step| step.progress.is_some()).map(|step| step.label.clone());
                let changed = {
                    let mut pill = pill();
                    let changed = pill.plan != plan;
                    pill.plan = plan;
                    changed && pill.reflects()
                };
                if changed {
                    publish(state, false);
                }
            }
            activities::work(state, work);
            return Ok(Value::Null);
        }
        // Un travail a fini hors de la pastille : elle montre le compte rendu d’elle-même.
        "pill.report" => {
            let conversation: String = arg(args, "conversation")?;
            // Une question en bloc vient avec la réponse entière : ses choix y sont.
            let text = opt_arg::<String>(args, "written")?.filter(|reply| written::asks(reply)).map_or_else(|| arg(args, "text"), Ok)?;
            let since = opt_arg::<i64>(args, "since")?.unwrap_or(i64::MAX);
            let asks = opt_arg::<bool>(args, "asks")?.unwrap_or(false);
            let failed = opt_arg::<bool>(args, "failed")?.unwrap_or(false);
            // Alfred a confié le travail : rien n’est fini, l’agent rendra le résultat (AP-58).
            let entrusted = live_view::only_entrusts(&conversation, since, &text);
            // Sans pastille à l’écran, l’app prévient elle-même.
            // Lu avant de prendre la pastille : la fiche est sur le disque.
            let agent = crate::kernel::blocking::run(|| tell::worker(state, &state.port::<dyn crate::agents::api::Roster>().agent_of(state, &conversation)));
            let about = about_turn(state, args)?;
            // Le tour qui a fini (AP-161) : la réponse d’une demande de la pastille a pu l’annoncer.
            let turn = opt_arg::<String>(args, "turn")?;
            let turn = turn.as_deref();
            // Ce tour, et celui qui a lancé le sous-agent dont il rend le retour : descendent-ils d’une question
            // répondue (AP-182) ? Lu avant de prendre la pastille : la base de l’espace est sur le disque.
            let from = opt_arg::<Vec<String>>(args, "from")?.unwrap_or_default();
            let over = from
                .iter()
                .map(String::as_str)
                .chain(turn)
                .any(|turn| settled::follows_answer(state, turn));
            if let Some(turn) = turn.filter(|_| over) {
                pill().settle_turn(turn);
            }
            let told = pill().worked(turn, &conversation, &text, since, asks, failed, agent, about) && APP.get().is_some();
            // Une question écrite dans la réponse n’a pas de nouvelle : la ligne de ce tour est la sienne, et part avec elle.
            // Un seul verrou pour les deux lectures : repris dans la même expression, Alfred s’attendrait lui-même (AP-184).
            let news = {
                let pill = pill();
                let line = || pill.news_line(&conversation, turn).or_else(|| asks.then(|| pill.asked_line(&conversation)).flatten());
                (!entrusted).then(line).flatten()
            };
            publish(state, false);
            // `news` : la ligne de la cloche et la carte de la pile sont la même nouvelle.
            return Ok(json!({ "told": told, "entrusted": entrusted, "news": news, "settled": over }));
        }
        // La réponse d’une demande de la pastille : son tour est-il la suite d’une question répondue (AP-182) ?
        "pill.settled" => return Ok(json!(pill().is_settled(&arg::<String>(args, "turn")?))),
        // « Copier », sur une carte : un texte, ou des fichiers (AP-130).
        "pill.copy" => {
            let (text, paths) = (opt_arg::<String>(args, "text")?, opt_arg::<Vec<String>>(args, "paths")?.unwrap_or_default());
            crate::kernel::blocking::run(|| match &text {
                Some(text) => clipboard::copy_text(text),
                None => clipboard::copy_files(&paths),
            })?;
            // « Copié » se lit un instant sur l’icône de la carte. Une autre copie prend sa place.
            if let Some(what) = opt_arg::<String>(args, "what")? {
                let copy = pill().mark_copied(what);
                publish(state, false);
                let state = state.clone();
                background(async move {
                    tokio::time::sleep(COPIED).await;
                    if pill().unmark_copied(copy) {
                        publish(&state, false);
                    }
                });
            }
            return Ok(Value::Null);
        }
        // « Envoyer » pendant la dictée mains libres (AP-34).
        "pill.send" => {
            send_dictation(state);
            return Ok(view_value());
        }
        "pill.shortcuts.get" => return Ok(shortcut::statuses()),
        "pill.shortcuts.set" => {
            let slot = slot::Slot::from_id(&arg::<String>(args, "id")?)?;
            let wanted: String = arg(args, "shortcut")?;
            let wanted = if wanted.trim().is_empty() { String::new() } else { shortcut::normalize(&wanted)? };
            if shortcut::taken_by_other(slot, &wanted) {
                return Err(AppError::new(format!(
                    "Le raccourci {wanted} sert déjà à une autre action de la pastille : choisissez-en un autre."
                )));
            }
            crate::kernel::blocking::run(|| -> AppResult<()> {
                let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
                crate::kernel::app_db::set_setting(&db, slot.setting(), &json!(wanted))?;
                Ok(())
            })?;
            shortcut::remember(slot, &wanted);
            if let Some(app) = APP.get() {
                crate::kernel::blocking::run(|| shortcut::apply(app));
            }
            return Ok(shortcut::statuses());
        }
        "pill.shortcuts.pause" => {
            let paused: bool = arg(args, "paused")?;
            if let Some(app) = APP.get() {
                if paused {
                    let number = crate::kernel::blocking::run(|| shortcut::pause(app));
                    let app = app.clone();
                    background(async move {
                        tokio::time::sleep(shortcut::PAUSE_MAX).await;
                        shortcut::resume(&app, Some(number));
                    });
                } else {
                    crate::kernel::blocking::run(|| shortcut::resume(app, None));
                }
            }
            return Ok(Value::Null);
        }
        command => return Err(AppError::new(format!("Commande inconnue : {command}"))),
    };
    let focus = matches!(pill().phase, Phase::Typing { .. });
    if focus {
        publish(state, true);
    }
    run(state, effect).await;
    Ok(view_value())
}

/// Commandes des fenêtres de la pastille et des réglages.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("pill.") {
        return None;
    }
    if command.starts_with("pill.activities.") {
        return Some(activities::command(state, command, args).await);
    }
    if command.starts_with("pill.live.") {
        return Some(live::alfred::command(state, command, args, run).await);
    }
    if command.starts_with("pill.meeting.") {
        return Some(meeting::command(state, command, args).await);
    }
    Some(command_result(state, command, args).await)
}

pub(super) fn view_value() -> Value {
    let pill = pill();
    serde_json::to_value(pill.view(&shortcut_text(&pill))).unwrap_or(Value::Null)
}
