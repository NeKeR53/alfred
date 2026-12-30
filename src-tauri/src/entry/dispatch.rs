//! Point d’entrée unique des commandes de l’interface. La fenêtre Tauri et le pont de développement passent tous
//! deux par ici, si bien qu’un navigateur de test exerce exactement le même code que l’application.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::space::{PlaceTarget, Space};
use crate::kernel::state::AppState;
use crate::{kernel::app_db, platform::git};

const LAST_SPACE: &str = "space.last";

/// Vue de l’espace pour l’interface, avec les réglages du poste qui la complètent (données d’exemple).
fn ui_snapshot(state: &AppState, space: &Space) -> AppResult<Value> {
    // Partage en équipe : une table partagée doit exister et avoir une clé texte, sinon deux membres s’écrasent.
    let mut snapshot = space.snapshot_with(&crate::functions::team_sync::problems)?;
    snapshot.examples = crate::studio::examples::modules(state);
    crate::skills::kept_scripts::annotate(state, space, &mut snapshot);
    Ok(serde_json::to_value(snapshot)?)
}

/// Traite une commande hors des fils d’exécution asynchrones : une commande qui lit le disque, git ou SQLite ne
/// retient jamais les autres (`blocking.rs`).
pub async fn dispatch(state: Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
    // Une fonction TypeScript d’une écoute revient par son cadre : ses lignes suivent son passage (A-35).
    let passage = args.get("passage").or_else(|| args.get("subject")?.get("passage")).and_then(Value::as_str);
    let pass = passage.and_then(crate::kernel::listening_pass::of);
    crate::kernel::listening_pass::within(pass, crate::kernel::blocking::off_workers(Box::pin(route(state, command, args)))).await
}

async fn route(state: Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
    // Chaque domaine traite ses propres commandes ; le reste relève du socle ci-dessous.
    macro_rules! delegate {
        ($($($module:ident)::+),*) => {
            $(if let Some(result) = crate::$($module)::+::handle(&state, command, &args).await {
                return result;
            })*
        };
    }
    if let Some(result) = crate::skills::code_mode::handle_command(&state, command, &args).await {
        return result;
    }
    if let Some(result) = crate::functions::python::objects::handle(&state, command, &args).await {
        return result;
    }
    delegate!(entry::background, pill, agents::module_agent, skills::kept_scripts, accounts::vault, agents::agent_workspace, studio::examples, accounts::clients, functions::states, space::space_db, studio::function_tests, space::backups, functions::module_files, accounts::folders, functions::module_cli, accounts::folder_git, functions::module_documents, documents::ocr, documents::vision, functions::jobs, functions::module_search, functions::module_events, functions::module_history, functions::module_semantic, memory, studio::page_brief, ai::learned, ai::decisions, ai::model_files, ai::ai_providers, ai::ai_secret, functions::commands, functions, agents, agents::conversations, entry::agent_tools, agents::agent_pages, studio::mockup_gate, functions::webhooks, functions::schedules, automations, marketplace, accounts::permissions, studio::pages, space::reorganize, agents::composer, skills, skills::skills_apm, marketplace::update_policy, voice, meetings, space::badges, space::menu_sections, space::menu_zones, accounts::setup, entry::modules_overview, studio::creator_access, studio::creator_status, agents::agent_roster, agents::agent_folders, agents::agent_traces, agents::agent_panel, agents::agent_sessions, studio::module_features, functions::team_sync, space::spaces, space::user_themes, agents::conversation_views);
    match command {
        "app.info" => {
            let server = state.server()?;
            Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "serverPort": server.port,
                "pageBase": if cfg!(windows) { "http://alfred-page.localhost" } else { "alfred-page://localhost" },
                "platform": std::env::consts::OS,
                "home": crate::kernel::layout::home_dir().map(|path| path.to_string_lossy().to_string()),
            }))
        }
        // Ouvre la fenêtre et va au bon endroit, par l’événement que suit déjà la pastille (AP-172).
        "app.open" => {
            let mut target = serde_json::Map::new();
            for key in ["page", "settings", "conversation", "agent"] {
                if let Some(value) = opt_arg::<String>(&args, key)? {
                    target.insert(key.to_string(), Value::String(value));
                }
            }
            if !target.is_empty() {
                state.emit(crate::pill::OPEN_EVENT, Value::Object(target.clone()));
            }
            crate::entry::background::open(crate::entry::background::Reason::Conversation);
            Ok(json!({ "opened": true, "target": target }))
        }
        "ui.waiting" => {
            // Sans nom : toutes les demandes, avec le leur, pour une interface qui a perdu des événements.
            match opt_arg::<String>(&args, "name")? {
                Some(name) => {
                    let mut waiting = state.waiting_ui(&name);
                    // La même lecture rend à la cloche les contenus annoncés que personne n’a ouverts (AP-113).
                    if name == "agent:notify" {
                        match crate::kernel::blocking::run(|| crate::pill::contents::unread(&state)) {
                            Ok(unread) => waiting.extend(unread),
                            Err(error) => log::warn!("Contenus annoncés non relus : {}", error.message),
                        }
                    }
                    Ok(Value::Array(waiting))
                }
                None => Ok(json!(state.all_waiting_ui())),
            }
        }
        "ui.claim" => {
            let id: String = arg(&args, "requestId")?;
            Ok(Value::Bool(state.claim_ui(&id)))
        }
        "ui.running" => {
            state.set_running(arg(&args, "interface")?, arg(&args, "conversations")?);
            Ok(Value::Null)
        }
        "ui.idle" => {
            let conversation: String = arg(&args, "conversation")?;
            Ok(Value::Bool(state.is_idle(&conversation)))
        }
        "ui.resolve" => {
            let id: String = arg(&args, "requestId")?;
            let result = match opt_arg::<String>(&args, "error")? {
                Some(message) => Err(message),
                None => Ok(args.get("result").cloned().unwrap_or(Value::Null)),
            };
            state.resolve_ui(&id, result)?;
            Ok(Value::Null)
        }
        "settings.get" => {
            let key: String = arg(&args, "key")?;
            let db = state.app_db()?;
            Ok(app_db::get_setting(&db, &key)?.unwrap_or(Value::Null))
        }
        // Préférences lues ensemble (une page, un panneau) : un seul appel et un seul verrou de la base.
        "settings.getMany" => {
            let keys: Vec<String> = arg(&args, "keys")?;
            let db = state.app_db()?;
            let mut values = serde_json::Map::new();
            for key in keys {
                let value = app_db::get_setting(&db, &key)?.unwrap_or(Value::Null);
                values.insert(key, value);
            }
            Ok(Value::Object(values))
        }
        "settings.set" => {
            let key: String = arg(&args, "key")?;
            let value = args.get("value").cloned().unwrap_or(Value::Null);
            if key == crate::studio::creator_access::PROFILE_SETTING && value == "creator" {
                crate::studio::creator_access::require(&state).await?;
            }
            let db = state.app_db()?;
            app_db::set_setting(&db, &key, &value)?;
            // La langue de l’interface est aussi celle des messages du cœur.
            if key == crate::kernel::i18n::SETTING {
                crate::kernel::i18n::apply_setting(Some(&value));
                crate::entry::background::refresh_menu();
            }
            if key == crate::entry::background::KEEP_SETTING {
                crate::entry::background::apply_setting(Some(&value));
            }
            if key == crate::pill::home_life::SETTING {
                crate::entry::background::apply_home(Some(&value));
            }
            drop(db);
            if key == crate::pill::KEEP_SETTING {
                crate::pill::keep_changed(&state, &value);
            }
            Ok(Value::Null)
        }

        // Espace
        "space.restore" => {
            let last = {
                let db = state.app_db()?;
                app_db::get_setting(&db, LAST_SPACE)?
            };
            match last.as_ref().and_then(Value::as_str).map(PathBuf::from) {
                Some(path) if path.join(crate::space::SPACE_FILE).is_file() => {
                    open_space(&state, &path, None)?;
                    ui_snapshot(&state, &state.space()?)
                }
                _ => Ok(Value::Null),
            }
        }
        "space.open" => {
            let path: String = arg(&args, "path")?;
            let name: Option<String> = opt_arg(&args, "name")?;
            // Un espace de la liste des récents : son dossier doit encore en être un, sans quoi on en créerait un vide.
            let existing: Option<bool> = opt_arg(&args, "existing")?;
            let path = PathBuf::from(path);
            if existing == Some(true) && !path.join(crate::space::SPACE_FILE).is_file() {
                // `code` : l’écran reconnaît ce cas sans lire le texte, traduit.
                return Err(AppError::with_detail(
                    format!(
                        "Le dossier {} n’est plus un espace de travail : il a été déplacé ou supprimé. Retirez-le de la liste dans Réglages › Espaces.",
                        path.display()
                    ),
                    json!({ "code": "notASpace" }),
                ));
            }
            open_space(&state, &path, name.as_deref())?;
            ui_snapshot(&state, &state.space()?)
        }
        "space.close" => {
            let was_open = state.try_space().is_some();
            state.set_space(None);
            // Après : une fenêtre qui relit l’espace dès l’annonce ne doit plus trouver celui qui se ferme.
            if was_open {
                state.emit("space:switched", Value::Null);
            }
            if let Ok(mut watcher) = state.watcher.lock() {
                *watcher = None;
            }
            let db = state.app_db()?;
            app_db::set_setting(&db, LAST_SPACE, &Value::Null)?;
            Ok(Value::Null)
        }
        "space.snapshot" => ui_snapshot(&state, &state.space()?),
        "space.placePage" => {
            let space = state.space()?;
            let title: String = arg(&args, "title")?;
            let target: PlaceTarget = arg(&args, "target")?;
            let icon: Option<String> = opt_arg(&args, "icon")?;
            let description: Option<String> = opt_arg(&args, "description")?;
            let module: Option<String> = opt_arg(&args, "module")?;
            let placed =
                space.place_page(&title, icon, description.as_deref().unwrap_or(""), &target, module.as_deref())?;
            state.emit("space:changed", Value::Null);
            Ok(serde_json::to_value(placed)?)
        }
        "space.deletePage" => {
            let space = state.space()?;
            let reference: String = arg(&args, "reference")?;
            space.delete_page(&reference)?;
            crate::accounts::permissions::forget_page(&state, &reference)?;
            state.emit("space:changed", Value::Null);
            Ok(Value::Null)
        }
        "space.updateLayout" => {
            let space = state.space()?;
            let layout = opt_arg::<crate::space::Layout>(&args, "layout")?;
            if layout.is_some() {
                space.persist_menu()?;
            }
            // Une relecture de l’espace écrit aussi le menu calculé : sans verrou, elle remettait le masquage d’avant.
            let writing = crate::space::menu::write_lock();
            let mut manifest = space.manifest()?;
            let before = manifest.layout.clone();
            if let Some(layout) = layout {
                // Les pages de l’utilisateur ne se changent que par `space.menu.*` : la coquille ne les renvoie pas.
                let stored = manifest.layout.clone();
                manifest.layout =
                    crate::space::Layout { menu: stored.menu, menu_templates: stored.menu_templates, ..layout };
            }
            if let Some(name) = opt_arg::<String>(&args, "name")? {
                manifest.name = name;
            }
            if args.get("accent").is_some() {
                manifest.accent = opt_arg(&args, "accent")?;
            }
            space.write_manifest(&manifest)?;
            drop(writing);
            space.apply_placements(&before)?;
            state.emit("space:changed", Value::Null);
            ui_snapshot(&state, &space)
        }
        "space.menu.addPage" | "space.menu.addTab" | "space.menu.configure" | "space.menu.remove"
        | "space.menu.move" | "space.menu.moveTab" => {
            let space = state.space()?;
            ensure_shown_space(&space, &args)?;
            let (_, created) = menu_command(&space, command, &args)?;
            // Le compte d’un autre service, choisi ici par l’utilisateur : les fonctions du module y ont accès.
            grant_chosen_accounts(&state, &space, &args)?;
            state.emit("space:changed", Value::Null);
            let mut snapshot = ui_snapshot(&state, &space)?;
            if let (Some(created), Some(object)) = (created, snapshot.as_object_mut()) {
                object.insert("created".into(), Value::String(created));
            }
            Ok(snapshot)
        }
        // Photo de l’espace au début d’un tour de l’agent : un arbre git, sans commit ni index de l’utilisateur. C’est la
        // photo de fin du tour précédent de la conversation quand elle existe ; sinon une photo neuve, dans un budget
        // de 5 s (`turn_photos`, comme T3 Code). `slow` : le message part sans photo, et la photo de fin du tour sert
        // quand même de départ au suivant.
        "space.turnStart" => {
            let space = state.space()?;
            let conversation: Option<String> = opt_arg(&args, "conversation")?;
            let previous: Option<String> = opt_arg(&args, "previous")?;
            let start = crate::space::turn_photos::start(&space.root, conversation.as_deref().unwrap_or(""), previous.as_deref()).await;
            let waited = |waited: Option<std::time::Duration>| waited.map(|waited| waited.as_millis() as u64);
            Ok(match start {
                crate::space::turn_photos::Start::Tree { tree, waited: wait } => json!({ "tree": tree, "waitedMs": waited(wait) }),
                crate::space::turn_photos::Start::NoGit => json!({ "tree": null, "reason": crate::kernel::i18n::tr(crate::space::space_snapshots::NO_GIT) }),
                crate::space::turn_photos::Start::TimedOut { waited: wait } => json!({ "tree": null, "slow": "timeout", "waitedMs": waited(wait) }),
                crate::space::turn_photos::Start::Skipped => json!({ "tree": null, "slow": "skipped" }),
                crate::space::turn_photos::Start::Failed(error) => json!({ "tree": null, "reason": crate::kernel::i18n::tr(&format!("Ce tour ne pourra pas être annulé : {}", error)) }),
            })
        }
        // Photo de fin de tour : l’arbre seul. Le message suivant n’attend qu’elle, et elle devient sa photo de départ.
        // `late` : un message est parti sans l’attendre, son agent a pu écrire pendant.
        "space.turnEnd" => {
            let space = state.space()?;
            let conversation: Option<String> = opt_arg(&args, "conversation")?;
            let turn: Option<String> = opt_arg(&args, "turn")?;
            let (tree, late) =
                crate::space::turn_photos::end(&space.root, conversation.as_deref().unwrap_or(""), turn.as_deref().unwrap_or("")).await?;
            Ok(match tree {
                Some(tree) => json!({ "tree": tree, "late": late }),
                None => json!({ "tree": null, "reason": crate::kernel::i18n::tr(crate::space::space_snapshots::NO_GIT) }),
            })
        }
        // Fichiers et lignes changés entre deux photos : calculés après la photo de fin, sans retenir le message suivant.
        "space.turnChanges" => {
            let space = state.space()?;
            let before: String = arg(&args, "before")?;
            let after: String = arg(&args, "after")?;
            let changes = crate::kernel::blocking::run(|| crate::space::space_snapshots::changes(&space.root, &before, &after))?;
            let (files, lines): (Vec<_>, Vec<_>) = changes.into_iter().unzip();
            Ok(json!({ "files": files, "lines": lines }))
        }
        "space.undoTurn" => {
            let space = state.space()?;
            let commit = opt_arg::<String>(&args, "commit")?;
            let restored = crate::kernel::blocking::run(|| -> AppResult<_> {
                let (before, after) = match commit {
                    // Tour enregistré par un commit, du temps où Alfred commitait : il se défait sans nouveau commit.
                    Some(commit) => crate::space::space_snapshots::commit_trees(&space.root, &commit)?,
                    None => (arg::<String>(&args, "before")?, arg::<String>(&args, "after")?),
                };
                crate::space::space_snapshots::undo(&space.root, &before, &after)
            })?;
            // L’espace est remis en arrière : le prochain tour prend une photo neuve.
            crate::space::turn_photos::forget(&space.root);
            state.emit("space:changed", Value::Null);
            Ok(json!({ "restored": restored }))
        }
        "space.history" => {
            let space = state.space()?;
            let limit: Option<usize> = opt_arg(&args, "limit")?;
            let path: Option<String> = opt_arg(&args, "path")?;
            Ok(serde_json::to_value(crate::kernel::blocking::run(|| git::log(&space.root, limit.unwrap_or(50), path.as_deref()))?)?)
        }
        "space.commits" => {
            let space = state.space()?;
            let ids: Vec<String> = arg(&args, "ids")?;
            Ok(serde_json::to_value(crate::kernel::blocking::run(|| git::commits(&space.root, &ids))?)?)
        }
        // Remet un fichier dans son contenu d’avant un commit de l’utilisateur, sans commit.
        "space.restoreFile" => {
            let space = state.space()?;
            let commit: String = arg(&args, "commit")?;
            let path: String = arg(&args, "path")?;
            crate::space::space_snapshots::restore_before(&space.root, &commit, &path)?;
            state.emit("space:changed", Value::Null);
            Ok(Value::Null)
        }
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

/// Comptes choisis pour une page, du service du besoin (`instance`) ou d’un autre service du même type
/// (`client/instance`) : le choix de l’utilisateur vaut accord pour les fonctions du module qui sert ce besoin, sans
/// demande d’accès à part au premier appel de la page. Seule l’interface passe ici, jamais l’agent.
fn grant_chosen_accounts(state: &AppState, space: &Space, args: &Value) -> AppResult<()> {
    let mut chosen: Vec<(String, String, String)> = Vec::new();
    let mut collect = |page: Option<&str>, accounts: Option<&Value>| {
        let module = page.and_then(|page| page.split('/').next()).unwrap_or_default().to_string();
        for (need, value) in accounts.and_then(Value::as_object).into_iter().flatten() {
            let Some(value) = value.as_str() else { continue };
            let client = match value.split_once('/') {
                Some((client, _)) => Some(client.to_string()),
                None => crate::accounts::clients::client_for(space, &module, need).ok().map(|client| client.id),
            };
            if let Some(client) = client {
                chosen.push((module.clone(), need.clone(), client));
            }
        }
    };
    for tab in args.get("tabs").and_then(Value::as_array).into_iter().flatten() {
        collect(tab.get("page").and_then(Value::as_str), tab.get("accounts"));
    }
    if let Some(tab) = args.get("tab") {
        collect(tab.get("page").and_then(Value::as_str), tab.get("accounts"));
    }
    if args.get("accounts").is_some() {
        let target: String = arg(args, "target")?;
        let template = space
            .snapshot()?
            .sections
            .iter()
            .flat_map(|section| section.pages.iter())
            .find(|page| page.reference == target)
            .map(|page| page.template.clone());
        collect(template.as_deref(), args.get("accounts"));
    }
    let key = space.root.to_string_lossy().to_string();
    let chosen_empty = chosen.is_empty();
    let db = state.app_db()?;
    for (module, need, client) in chosen {
        // Un besoin d’une dépendance (`dép/besoin`) est servi par les fonctions de ce module-là.
        let owner = need.split_once('/').map(|(owner, _)| owner.to_string()).unwrap_or(module);
        app_db::grant(&db, &key, &format!("function:{owner}/*"), &format!("client:{client}"))?;
    }
    drop(db);
    if !chosen_empty {
        state.emit(crate::accounts::permissions::GRANTS_CHANGED, Value::Null);
    }
    Ok(())
}

/// L’espace que montrait la fenêtre (`space`, son dossier) doit être celui qui est ouvert : un autre, ouvert entre-temps
/// ailleurs, recevrait sinon une écriture pensée pour le premier.
pub fn ensure_shown_space(space: &Space, args: &Value) -> AppResult<()> {
    let Some(shown) = opt_arg::<String>(args, "space")? else { return Ok(()) };
    if Path::new(&shown) == space.root.as_path() {
        return Ok(());
    }
    Err(AppError::new(format!(
        "Un autre espace de travail est ouvert ({}) : rien n’a été écrit. Rechargez la fenêtre (Cmd+R).",
        space.root.display()
    )))
}

/// Pages de l’utilisateur : l’opération demandée, sa description et, pour un ajout, l’identifiant créé.
pub fn menu_command(space: &Space, command: &str, args: &Value) -> AppResult<(String, Option<String>)> {
    use crate::space::menu::NewTab;
    match command {
        "space.menu.addPage" => {
            let section: String = arg(args, "section")?;
            let tabs: Vec<NewTab> = arg(args, "tabs")?;
            let label: Option<String> = opt_arg(args, "label")?;
            let id = space.add_menu_page(&section, tabs, label.clone(), opt_arg(args, "icon")?)?;
            Ok((crate::kernel::i18n::fr(format!("Page {} ajoutée", label.unwrap_or_else(|| id.clone()))), Some(id)))
        }
        "space.menu.addTab" => {
            let page: String = arg(args, "page")?;
            let tab: NewTab = arg(args, "tab")?;
            let id = space.add_menu_tab(&page, tab)?;
            Ok((crate::kernel::i18n::fr(format!("Onglet {id} ajouté à la page {page}")), Some(id)))
        }
        "space.menu.configure" => {
            let target: String = arg(args, "target")?;
            space.configure_menu_item(&target, opt_arg(args, "label")?, opt_arg(args, "icon")?, opt_arg(args, "accounts")?)?;
            Ok((crate::kernel::i18n::fr(format!("Page {target} modifiée")), None))
        }
        "space.menu.remove" => {
            let target: String = arg(args, "target")?;
            space.remove_menu_item(&target)?;
            Ok((crate::kernel::i18n::fr(format!("Page {target} retirée du menu")), None))
        }
        "space.menu.move" => {
            let target: String = arg(args, "target")?;
            space.move_menu_item(&target, arg(args, "delta")?)?;
            Ok((crate::kernel::i18n::fr(format!("Page {target} déplacée")), None))
        }
        "space.menu.moveTab" => {
            let tab: String = arg(args, "tab")?;
            let to: String = arg(args, "to")?;
            space.move_menu_tab(&tab, &to)?;
            Ok((crate::kernel::i18n::fr(format!("Onglet {tab} déplacé vers {to}")), None))
        }
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

/// Ouvre (ou crée) l’espace, le mémorise pour le prochain lancement et surveille son dossier : toute écriture de
/// l’agent recharge la navigation et les pages affichées.
fn open_space(state: &Arc<AppState>, path: &std::path::Path, name: Option<&str>) -> AppResult<()> {
    use notify::Watcher;

    crate::marketplace::refuse_as_workspace(state, path)?;
    let space = Space::open_or_create(path, name)?;
    // Ancien format : origine et publications des modules passent de module.json à alfred.lock.json, sans commit.
    crate::marketplace::migrate_space(state, &space);
    crate::space::docs::materialize(&space)?;
    // La copie du jour passe avant les migrations en attente, qui feraient sinon la leur. Sans migration en attente,
    // rien ne change la base : la copie se fait en arrière-plan, et l’espace s’affiche sans l’attendre.
    if crate::space::space_db::has_pending_migrations(&space) {
        if let Err(error) = crate::space::backups::ensure_daily(&space) {
            log::error!("sauvegarde quotidienne impossible : {}", error.message);
        }
    } else {
        crate::space::backups::daily_in_background(state, &space);
    }
    // Skills APM : mises à jour vérifiées en arrière-plan, à l’ouverture puis chaque jour.
    crate::skills::skills_apm::check_in_background(state, &space);
    // Modules en Automatique : mis à jour en arrière-plan, à l’ouverture puis chaque jour.
    crate::marketplace::auto_update_in_background(state, &space);
    // Les migrations écrites pendant qu’Alfred était fermé passent dès l’ouverture : les pages trouvent leurs tables.
    // Une migration en échec n’empêche pas d’ouvrir l’espace ; `check` la signale.
    if let Err(error) = crate::space::space_db::apply_migrations(&space) {
        log::error!("migrations non appliquées à l’ouverture : {}", error.message);
    }
    // Les services restés après la suppression de leur module (avant que le retrait ne les emporte) s’en vont.
    if let Err(error) = crate::accounts::clients::forget_unused(state, &space) {
        log::error!("services sans module non retirés : {}", error.message);
    }
    // Une seule écriture du menu, ici : un espace d’avant les pages de l’utilisateur reprend son menu tel qu’il
    // s’affichait ; ailleurs, les modèles nouveaux y entrent une fois. Rien n’est commité : le git de l’espace
    // appartient à l’utilisateur.
    if let Err(error) = space.persist_menu() {
        log::error!("menu non repris : {}", error.message);
    }
    // Les tâches de fond et les livraisons d’événements interrompues à la fermeture reprennent.
    crate::functions::jobs::kick();
    crate::functions::module_events::kick();
    // Un espace injoignable pendant la reprise des places de l’IA : ses modules gardent leur service.
    if let Err(error) = crate::ai::ai_providers::adopt_space(state, &space.root) {
        log::error!("services des modules non repris : {}", error.message);
    }
    let root = space.root.clone();
    let previous = state.try_space().map(|space| space.root);
    state.set_space(Some(space));
    // Le premier espace s’annonce aussi : la pastille et les listes déjà chargées ont lu « aucun espace ».
    if previous.as_ref() != Some(&root) {
        state.emit("space:switched", json!({ "path": root.to_string_lossy() }));
    }
    {
        let db = state.app_db()?;
        app_db::set_setting(&db, LAST_SPACE, &Value::String(root.to_string_lossy().to_string()))?;
    }

    let watched = Arc::downgrade(state);
    let watch_root = root.clone();
    // macOS annonce le chemin réel : un espace ouvert par un lien (`/tmp`, dossier lié) ne serait jamais relu.
    let real_root = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
    // Une rafale d’écritures (l’agent, un `git pull`) s’annonce au plus quatre fois par seconde.
    let changed = crate::kernel::blocking::Coalesced::new(std::time::Duration::from_millis(250), move || {
        if let Some(state) = watched.upgrade() {
            state.emit("space:changed", Value::Null);
        }
    });
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        // Un fichier `.py` d’un module a changé : son noyau Python redémarre.
        crate::functions::python::kernel::kernels().files_changed(&event.paths);
        let relevant = event.paths.iter().any(|path| {
            let relative = path.strip_prefix(&watch_root).or_else(|_| path.strip_prefix(&real_root));
            relative.is_ok_and(|relative| {
                !relative.starts_with(".git") && !relative.starts_with(crate::space::LOCAL_DIR)
            })
        });
        if relevant {
            crate::space::forget_manifests();
            changed.notify();
        }
    })
    .map_err(|error| AppError::new(format!("Surveillance du dossier impossible : {error}")))?;
    watcher
        .watch(&root, notify::RecursiveMode::Recursive)
        .map_err(|error| AppError::new(format!("Surveillance du dossier impossible : {error}")))?;
    if let Ok(mut current) = state.watcher.lock() {
        *current = Some(watcher);
    }
    Ok(())
}
