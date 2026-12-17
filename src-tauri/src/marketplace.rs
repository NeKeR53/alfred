//! Marketplaces : modules partagés et mis à jour par des dépôts git.
//!
//! Un marketplace est un dépôt git ordinaire contenant un dossier par module. Il est cloné hors de l’espace, dans
//! les données d’Alfred, et ce clone n’est jamais modifié à la main : il suit la branche par défaut du distant.
//! Installer un module copie son dossier dans l’espace, identique à celui du marketplace, et note d’où il vient dans
//! `alfred.lock.json` (`module_lock`) ; il reste en lecture seule tant qu’il n’est pas détaché ou que l’utilisateur
//! n’a pas accepté de le modifier sur place (il reste alors lié à son marketplace, marqué « modifié sur place »).
//! Rien n’est jamais fusionné en silence : une mise à jour remplace le dossier entier, sur accord. L’espace
//! appartient à l’utilisateur : Alfred n’y commite rien, sauf le fichier verrouillé à la publication d’un module.
//! Une opération sur plusieurs modules (une mise à jour avec ses dépendances) réussit en entier ou ne change rien.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, RwLock, RwLockWriteGuard};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::module_lock::{self, Lock, SKIPPED};
use crate::space::{self, ModuleManifest, Origin, Space, MODULE_FILE};
use crate::state::AppState;
use crate::{app_db, git, git_network, transpile, update_policy};

const SETTING: &str = "marketplaces";
const CHANGELOG: &str = "CHANGELOG.md";

const COMMANDS: [&str; 19] = [
    "marketplace.rollback",
    "marketplace.list",
    "marketplace.add",
    "marketplace.remove",
    "marketplace.refresh",
    "marketplace.modules",
    "marketplace.install",
    "marketplace.updates",
    "marketplace.update",
    "marketplace.updateAll",
    "marketplace.updatePlan",
    "marketplace.publishPlan",
    "marketplace.pin",
    "marketplace.detach",
    "marketplace.allowEdits",
    "marketplace.uninstall",
    "marketplace.publish",
    "marketplace.suggestVersion",
    "marketplace.publications",
];

/// Une seule opération à la fois : deux commandes ne doivent pas déplacer le même clone, ni remplacer les mêmes
/// modules (vérification périodique pendant une publication, par exemple).
static OPERATIONS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Contenu des clones et des modules installés : une lecture locale le partage ; une opération qui les change le tient
/// seule. L’attente du réseau ne le tient jamais ([`network`]) : avec un dépôt qui ne répond pas, le catalogue et les
/// mises à jour connues s’affichent quand même.
static CLONES: RwLock<()> = RwLock::new(());

thread_local! {
    /// Tenu par ce fil pour toute une opération.
    static HELD: RefCell<Option<RwLockWriteGuard<'static, ()>>> = const { RefCell::new(None) };
}

fn hold() -> RwLockWriteGuard<'static, ()> {
    CLONES.write().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Attend le réseau sans retenir les lectures : rien n’est encore changé, l’opération reprend les clones ensuite.
fn network<T>(work: impl FnOnce() -> T) -> T {
    let held = HELD.with(|held| held.borrow_mut().take()).is_some();
    let result = work();
    if held {
        let guard = hold();
        HELD.with(|held| *held.borrow_mut() = Some(guard));
    }
    result
}

/// Change un clone, seul.
fn exclusive<T>(work: impl FnOnce() -> T) -> T {
    let _guard = if HELD.with(|held| held.borrow().is_some()) { None } else { Some(hold()) };
    work()
}

/// Ce qu’une commande fait des clones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Réglages seulement.
    None,
    /// Lit l’état connu : n’attend jamais le réseau.
    Read,
    /// Rafraîchit des clones, puis lit : une à la fois, sans retenir les lectures.
    Refresh,
    /// Change des modules ou un clone : une à la fois, seule.
    Change,
}

fn reach(command: &str, args: &Value) -> Reach {
    let refresh = args.get("refresh").and_then(Value::as_bool).unwrap_or(false);
    match command {
        "marketplace.list" | "marketplace.publications" => Reach::None,
        "marketplace.modules" => Reach::Read,
        "marketplace.updates" | "marketplace.suggestVersion" if !refresh => Reach::Read,
        "marketplace.updates" | "marketplace.suggestVersion" | "marketplace.refresh" | "marketplace.add"
        | "marketplace.updatePlan" | "marketplace.publishPlan" => Reach::Refresh,
        _ => Reach::Change,
    }
}

/// Traite les commandes de ce module ; `None` quand la commande ne le concerne pas.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let outcome = serve(state, command, args).await;
    // Le droit de créer dépend de ces dépôts : il suit leur liste et leur rafraîchissement.
    crate::creator_access::follow(state, command, args);
    Some(outcome)
}

async fn serve(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    let (state, command, args) = (state.clone(), command.to_string(), args.clone());
    let reach = reach(&command, &args);
    // Une lecture n’attend pas derrière un rafraîchissement réseau en cours.
    let _guard = if matches!(reach, Reach::Refresh | Reach::Change) { Some(OPERATIONS.lock().await) } else { None };
    // Git et le disque sont bloquants : tout le traitement quitte le fil asynchrone.
    let outcome = tokio::task::spawn_blocking(move || match reach {
        Reach::None | Reach::Refresh => run(&state, &command, &args),
        Reach::Read => {
            let _shared = CLONES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
            run(&state, &command, &args)
        }
        Reach::Change => {
            let guard = hold();
            HELD.with(|held| *held.borrow_mut() = Some(guard));
            let _release = FreeClones;
            run(&state, &command, &args)
        }
    })
    .await;
    outcome.unwrap_or_else(|_| Err(AppError::new("L’opération sur les marketplaces a été interrompue.")))
}

/// Rend les clones à la fin d’une opération, même interrompue par une panique.
struct FreeClones;

impl Drop for FreeClones {
    fn drop(&mut self) {
        HELD.with(|held| held.borrow_mut().take());
    }
}

fn run(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "marketplace.list" => list(state).map(|mut value| {
            crate::i18n::translate_fields(&mut value, &["error"]);
            value
        }),
        "marketplace.add" => add(state, &arg::<String>(args, "url")?, opt_arg(args, "name")?),
        "marketplace.remove" => remove(state, &arg::<String>(args, "id")?),
        "marketplace.refresh" => refresh(state, opt_arg::<String>(args, "id")?.as_deref()),
        "marketplace.modules" => modules(state, &arg::<String>(args, "id")?),
        "marketplace.publications" => publications(state),
        "marketplace.install" => install(
            state,
            &arg::<String>(args, "marketplace")?,
            &arg::<String>(args, "module")?,
            opt_arg::<String>(args, "version")?.as_deref(),
        ),
        "marketplace.updates" => {
            if opt_arg::<bool>(args, "refresh")?.unwrap_or(false) {
                // Un marketplace injoignable garde son erreur dans la liste ; les autres sont vérifiés quand même.
                refresh(state, None)?;
            }
            // Raisons d’attente et blocages sont écrits en français : ils se montrent dans la langue de l’utilisateur.
            updates(state).map(|mut value| {
                crate::i18n::translate_fields(&mut value, &["blocked", "approval", "label", "error"]);
                value
            })
        }
        "marketplace.update" => {
            let space = state.space()?;
            let wanted = Wanted {
                replace: opt_arg::<bool>(args, "replaceChanges")?.unwrap_or(false),
                version: opt_arg::<String>(args, "version")?,
                fetch: opt_arg::<bool>(args, "refresh")?.unwrap_or(true),
            };
            let updated = update_one(state, &space, &arg::<String>(args, "module")?, &wanted)?;
            state.emit("space:changed", Value::Null);
            Ok(updated)
        }
        "marketplace.updateAll" => update_all(state, opt_arg::<Vec<PlannedUpdate>>(args, "modules")?),
        "marketplace.updatePlan" => update_plan(state).map(|mut value| {
            crate::i18n::translate_fields(&mut value, &["blocked", "approval", "label", "error", "message"]);
            value
        }),
        "marketplace.publishPlan" => publish_plan(state, &arg::<String>(args, "marketplace")?).map(|mut value| {
            crate::i18n::translate_fields(&mut value, &["blocked", "approval", "label", "error", "message"]);
            value
        }),
        "marketplace.pin" => pin(state, &arg::<String>(args, "module")?, arg(args, "pinned")?),
        "marketplace.detach" => detach(state, &arg::<String>(args, "module")?),
        "marketplace.allowEdits" => allow_edits(state, &arg::<String>(args, "module")?),
        "marketplace.rollback" => rollback(state, &arg::<String>(args, "module")?),
        "marketplace.uninstall" => uninstall(state, &arg::<String>(args, "module")?, arg(args, "deleteData")?),
        "marketplace.publish" => publish(
            state,
            &arg::<String>(args, "module")?,
            &arg::<String>(args, "marketplace")?,
            &arg::<String>(args, "version")?,
            opt_arg::<String>(args, "notes")?.as_deref().unwrap_or(""),
        ),
        "marketplace.suggestVersion" => suggest_version(
            state,
            &arg::<String>(args, "module")?,
            &arg::<String>(args, "marketplace")?,
            opt_arg::<bool>(args, "refresh")?.unwrap_or(false),
        ),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Marketplaces branchés
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Marketplace {
    id: String,
    url: String,
    name: String,
    added_at: String,
    #[serde(default)]
    last_checked: Option<String>,
    /// Dernier échec de rafraîchissement, effacé au rafraîchissement réussi suivant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// Sortie de git de ce dernier échec, sans identifiants, montrée repliée sous le message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_detail: Option<String>,
}

fn load(state: &AppState) -> AppResult<Vec<Marketplace>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    // Une liste illisible n’est pas une liste vide : l’ajout suivant l’écraserait.
    match app_db::get_setting(&db, SETTING)? {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => serde_json::from_value(value)
            .map_err(|error| AppError::new(format!("La liste des marketplaces est illisible : {error}"))),
    }
}

/// Identifiant et adresse de chaque marketplace branché.
pub(crate) fn addresses(state: &AppState) -> AppResult<Vec<(String, String)>> {
    Ok(load(state)?.into_iter().map(|marketplace| (marketplace.id, marketplace.url)).collect())
}

fn save(state: &AppState, marketplaces: &[Marketplace]) -> AppResult<()> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    app_db::set_setting(&db, SETTING, &serde_json::to_value(marketplaces)?)
}

fn clone_dir(state: &AppState, id: &str) -> PathBuf {
    state.data_dir.join("marketplaces").join(id)
}

fn find(state: &AppState, id: &str) -> AppResult<Marketplace> {
    load(state)?
        .into_iter()
        .find(|marketplace| marketplace.id == id)
        .ok_or_else(|| AppError::new(format!("Le marketplace « {id} » n’est pas branché.")))
}

/// Deux écritures de la même adresse (`…/depot`, `…/depot.git`, `…/depot/`) désignent le même dépôt.
fn normalized_url(url: &str) -> &str {
    let url = url.trim().trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url)
}

fn same_url(left: &str, right: &str) -> bool {
    normalized_url(left) == normalized_url(right)
}

fn default_name(url: &str) -> String {
    let name = normalized_url(url).rsplit(['/', ':', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() {
        "Marketplace".to_string()
    } else {
        name.to_string()
    }
}

/// L’adresse est recopiée dans les réglages et dans `alfred.lock.json`, que l’utilisateur versionne avec son espace :
/// elle ne doit porter aucun identifiant.
fn carries_credentials(address: &str) -> bool {
    let Ok(parsed) = url::Url::parse(address) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    parsed.password().is_some() || parsed.username().len() >= 30 || has_known_token(parsed.username())
}

fn list(state: &AppState) -> AppResult<Value> {
    let mut marketplaces = load(state)?;
    for marketplace in &mut marketplaces {
        if marketplace.error.is_none() && !clone_dir(state, &marketplace.id).join(".git").exists() {
            marketplace.error = Some(crate::i18n::fr("Le clone local est absent. Rafraîchir pour le recréer.").to_string());
        }
    }
    Ok(serde_json::to_value(marketplaces)?)
}

fn add(state: &AppState, url: &str, name: Option<String>) -> AppResult<Value> {
    let url = url.trim();
    if url.is_empty() {
        return Err(AppError::new("Indiquer l’adresse git du marketplace."));
    }
    if url.starts_with('-') {
        return Err(AppError::new("Adresse git invalide."));
    }
    if carries_credentials(url) {
        return Err(AppError::new(
            "L’adresse contient un mot de passe ou un jeton. Le retirer : Alfred utilise les identifiants git déjà configurés sur ce poste.",
        ));
    }
    let mut marketplaces = load(state)?;
    if marketplaces.iter().any(|marketplace| same_url(&marketplace.url, url)) {
        return Err(AppError::new("Ce marketplace est déjà branché."));
    }
    let name = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty()).unwrap_or_else(|| default_name(url));
    let base = space::slug(&name);
    let id = (1..)
        .map(|index| if index == 1 { base.clone() } else { format!("{base}-{index}") })
        .find(|id| !marketplaces.iter().any(|marketplace| &marketplace.id == id))
        .unwrap_or_default();

    let target = clone_dir(state, &id);
    // Reste d’un marketplace débranché dont le dossier n’a pas pu être supprimé.
    remove_tree(&target)?;
    clone_into(url, &target)?;
    if target.join(space::SPACE_FILE).exists() {
        remove_tree(&target)?;
        return Err(AppError::new(
            "Cette adresse est celle d’un espace de travail, pas d’un marketplace. Un marketplace est un dépôt git qui contient un dossier par module ; publiez-y vos modules depuis leur fiche.",
        ));
    }

    let marketplace = Marketplace {
        id,
        url: url.to_string(),
        name,
        added_at: app_db::now(),
        last_checked: Some(app_db::now()),
        error: None,
        error_detail: None,
    };
    marketplaces.push(marketplace.clone());
    save(state, &marketplaces)?;
    Ok(serde_json::to_value(marketplace)?)
}

/// Un espace de travail n’est pas un marketplace, et inversement : chacun a sa forme (`alfred.json` et `modules/`
/// pour l’un, un dossier par module à la racine pour l’autre). Refuse d’ouvrir comme espace de travail un clone de
/// marketplace d’Alfred, ou un dossier qui a la forme d’un marketplace.
pub fn refuse_as_workspace(state: &AppState, path: &Path) -> AppResult<()> {
    let refusal = || {
        AppError::new(
            "Ce dossier est un marketplace (un catalogue de modules partagé), pas un espace de travail. Ajoutez son adresse dans Réglages › Marketplace pour importer ses modules, et choisissez un autre dossier pour l’espace de travail.",
        )
    };
    let clones = state.data_dir.join("marketplaces");
    let canonical = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if canonical(path).starts_with(canonical(&clones)) {
        return Err(refusal());
    }
    if path.join(space::SPACE_FILE).exists() {
        return Ok(());
    }
    if path.join(MODULE_FILE).is_file() || !catalog_ids(path).is_empty() {
        return Err(refusal());
    }
    // Un dépôt git nu (celui d’un marketplace sur un serveur ou un partage) n’a pas de fichiers où ranger un
    // espace de travail.
    let bare = !path.join(".git").exists()
        && path.join("HEAD").is_file()
        && path.join("objects").is_dir()
        && path.join("refs").is_dir();
    if bare {
        return Err(AppError::new(
            "Ce dossier est un dépôt git nu, comme celui d’un marketplace : il ne peut pas contenir un espace de travail. S’il s’agit d’un marketplace, ajoutez son adresse dans Réglages › Marketplace, et choisissez un autre dossier pour l’espace de travail.",
        ));
    }
    Ok(())
}

fn remove(state: &AppState, id: &str) -> AppResult<Value> {
    let mut marketplaces = load(state)?;
    let before = marketplaces.len();
    marketplaces.retain(|marketplace| marketplace.id != id);
    if marketplaces.len() == before {
        return Err(AppError::new(format!("Le marketplace « {id} » n’est pas branché.")));
    }
    // Les modules déjà installés restent dans l’espace ; ils seront signalés sans source.
    save(state, &marketplaces)?;
    remove_tree(&clone_dir(state, id))?;
    Ok(Value::Null)
}

/// Marketplaces rafraîchis en même temps.
const PARALLEL_REFRESH: usize = 4;

/// Rafraîchit un marketplace, ou tous. Pour un seul, l’échec est renvoyé ; pour tous, il est noté sur chaque
/// marketplace fautif sans empêcher de vérifier les autres.
fn refresh(state: &AppState, only: Option<&str>) -> AppResult<Value> {
    let mut marketplaces = load(state)?;
    if let Some(id) = only {
        if !marketplaces.iter().any(|marketplace| marketplace.id == id) {
            return Err(AppError::new(format!("Le marketplace « {id} » n’est pas branché.")));
        }
    }
    let mut failure = None;
    let mut wanted: Vec<&mut Marketplace> =
        marketplaces.iter_mut().filter(|marketplace| only.is_none_or(|id| marketplace.id == id)).collect();
    // Quelques-uns à la fois : un marketplace qui ne répond pas ne fait pas attendre les autres.
    let outcomes: Vec<AppResult<()>> = network(|| {
        let mut outcomes = Vec::new();
        for group in wanted.chunks(PARALLEL_REFRESH) {
            outcomes.extend(std::thread::scope(|scope| {
                let running: Vec<_> = group
                    .iter()
                    .map(|marketplace| {
                        let (clone, url) = (clone_dir(state, &marketplace.id), marketplace.url.as_str());
                        scope.spawn(move || sync_clone(&clone, url))
                    })
                    .collect();
                running
                    .into_iter()
                    .map(|task| task.join().unwrap_or_else(|_| Err(AppError::new("Le rafraîchissement a été interrompu."))))
                    .collect::<Vec<_>>()
            }));
        }
        outcomes
    });
    for (marketplace, outcome) in wanted.iter_mut().zip(outcomes) {
        match outcome {
            Ok(()) => {
                marketplace.error = None;
                marketplace.error_detail = None;
            }
            Err(error) => {
                marketplace.error = Some(error.message.clone());
                marketplace.error_detail = Some(git_network::redact(&stderr_of(&error))).filter(|text| !text.is_empty());
                failure = Some(error);
            }
        }
        marketplace.last_checked = Some(app_db::now());
    }
    save(state, &marketplaces)?;
    match (only, failure) {
        (Some(_), Some(error)) => Err(error),
        _ => Ok(serde_json::to_value(marketplaces)?),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Git distant
// ---------------------------------------------------------------------------------------------------------------

/// Git pour les opérations réseau (clone, fetch, push). Seuls les identifiants déjà configurés sur le poste
/// servent : aucune question au terminal, aucune fenêtre du gestionnaire d’identifiants, aucune phrase secrète
/// demandée par SSH. Une connexion qui ne répond plus est abandonnée au lieu de bloquer l’interface.
///
/// Le premier essai est git tel qu’il est réglé sur le poste. Seulement s’il échoue (`git_network`) :
/// - sur un certificat, les certificats du système (sous Windows le magasin de Windows, puis partout les racines
///   du système en PEM), sauf si l’utilisateur a réglé les siens ;
/// - sur la connexion, un nouvel essai deux secondes après (réseau intermittent, VPN), puis le proxy du système
///   si git n’en a aucun ;
/// - sur « dubious ownership », ce seul dossier déclaré sûr pour cette commande.
///
/// Ce qui a réussi après un échec sert de premier essai la fois suivante.
pub(crate) fn remote_git(dir: &Path, args: &[&str]) -> AppResult<String> {
    remote_git_with(dir, args, &[])
}

/// `remote_git` avec des variables d’environnement en plus (borne de recherche du dépôt pour un dossier du poste).
pub(crate) fn remote_git_with(dir: &Path, args: &[&str], extra_env: &[(&str, String)]) -> AppResult<String> {
    let url = remote_url(dir, args);
    let env = |name: &str| std::env::var(name).ok();
    let user_tls = git_network::user_tls(&http_settings(dir), url.as_deref().unwrap_or_default(), env);
    let attempts =
        git_network::tls_attempts(git_network::Platform::current(), user_tls, Some(&git_network::roots_bundle()));
    let host = url.as_deref().and_then(git_network::scheme_and_host).map(|(_, host)| host);
    // Proxy du système, lu seulement au premier besoin.
    let mut system_proxy: Option<Option<String>> = None;
    let mut proxy_of_system = || {
        system_proxy
            .get_or_insert_with(|| {
                let url = url.as_deref()?;
                let git_proxy = git_network::env_proxy(env) || configured_proxy(dir, url);
                if git_proxy {
                    return None;
                }
                let no_proxy = env("NO_PROXY").or_else(|| env("no_proxy"));
                git_network::proxy_for(url, false, &git_network::system_proxy(), no_proxy.as_deref())
            })
            .clone()
    };

    let (remembered_tls, remembered_proxy) = git_network::remembered();
    let mut tls = if remembered_tls < attempts.len() { remembered_tls } else { 0 };
    let mut use_proxy = remembered_proxy;
    let mut tried: Vec<(usize, bool)> = Vec::new();
    let mut waited = false;
    let mut safe_directory: Option<String> = None;
    let mut failure: Option<(String, &'static str, Option<String>)> = None;
    while tried.len() < 2 * attempts.len() + 2 {
        let proxy = if use_proxy { proxy_of_system() } else { None };
        let use_proxy_now = proxy.is_some();
        let attempt = &attempts[tls];
        tried.push((tls, use_proxy_now));
        if attempt.uses_bundle() && !git_network::write_roots(&git_network::roots_bundle()) {
            break;
        }
        match run_remote(dir, args, extra_env, attempt, proxy.as_deref(), safe_directory.as_deref()) {
            Ok(output) => {
                git_network::remember(tls, use_proxy_now);
                return Ok(output);
            }
            Err(None) => return Err(AppError::new("Git est introuvable sur ce poste.")),
            Err(Some(stderr)) => {
                let label = attempt.label;
                failure = Some((stderr.clone(), label, proxy.clone()));
                if git_network::certificate_failure(&stderr) {
                    if let Some(next) = (0..attempts.len()).find(|index| !tried.contains(&(*index, use_proxy_now))) {
                        tls = next;
                        continue;
                    }
                } else if git_network::connection_failure(&stderr) {
                    if !waited {
                        waited = true;
                        tried.pop();
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        continue;
                    }
                    let other = !use_proxy_now;
                    if !tried.contains(&(tls, other)) && (!other || proxy_of_system().is_some()) {
                        use_proxy = other;
                        continue;
                    }
                } else if let Some(repository) = git_network::dubious_repository(&stderr) {
                    if safe_directory.is_none() {
                        safe_directory = Some(repository);
                        tried.pop();
                        continue;
                    }
                }
                break;
            }
        }
    }
    let (stderr, certificates, proxy) = failure.unwrap_or_default();
    Err(AppError::with_detail(
        format!("Git a refusé l’opération « {} ».", args.first().copied().unwrap_or_default()),
        json!({
            "stderr": git_network::redact(&stderr),
            "host": host,
            "proxy": proxy.as_deref().map(git_network::redact),
            "systemProxy": proxy.is_some(),
            "certificates": crate::i18n::tr(certificates),
        }),
    ))
}

/// Un essai de git distant ; l’erreur porte sa sortie d’erreur (`None` : git introuvable).
fn run_remote(
    dir: &Path,
    args: &[&str],
    env: &[(&str, String)],
    attempt: &git_network::TlsAttempt,
    proxy: Option<&str>,
    safe_directory: Option<&str>,
) -> Result<String, Option<String>> {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("LC_ALL", "C")
        .args(["-c", "credential.interactive=false", "-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=30"])
        // Un clone garde les fins de ligne du dépôt, même avec le `core.autocrlf=true` de Git for Windows.
        .args(["-c", "core.autocrlf=false"])
        // Ni crochet (`pre-push`, `post-merge`, `post-checkout`) ni surveillance du dossier : rien d’autre que git ne
        // tourne pendant une opération distante.
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]);
    for (name, value) in env {
        command.env(name, value);
    }
    for option in &attempt.options {
        command.args(["-c", option]);
    }
    if let Some(proxy) = proxy {
        command.arg("-c").arg(format!("http.proxy={proxy}"));
    }
    if let Some(directory) = safe_directory {
        command.arg("-c").arg(format!("safe.directory={directory}"));
    }
    command.args(args);
    if let Some(ssh) = ssh_command(dir) {
        command.env("GIT_SSH_COMMAND", ssh);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().map_err(|error| {
        log::warn!("git introuvable : {error}");
        None
    })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_string())
    } else {
        Err(Some(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

/// Adresse visée : celle d’un `git clone … -- <adresse> <dossier>` ou d’un `git push … -- <adresse> <réf>`,
/// sinon celle du distant `origin` du dépôt.
fn remote_url(dir: &Path, args: &[&str]) -> Option<String> {
    // Les réglages `-c clé=valeur` placés devant la commande ne la changent pas.
    let mut args = args;
    while args.first() == Some(&"-c") && args.len() >= 2 {
        args = &args[2..];
    }
    if args.first() == Some(&"clone") {
        let after = args.iter().position(|arg| *arg == "--").map_or(1, |at| at + 1);
        return args.get(after).map(|url| url.to_string());
    }
    if args.first() == Some(&"push") {
        if let Some(at) = args.iter().position(|arg| *arg == "--") {
            return args.get(at + 1).map(|url| url.to_string());
        }
    }
    plain_git(dir, &["config", "--get", "remote.origin.url"])
}

/// Réglages `http.*` de l’utilisateur (configuration globale et du dépôt), une ligne « clé valeur » chacun.
fn http_settings(dir: &Path) -> String {
    ["--global", "--local"]
        .iter()
        .filter_map(|scope| plain_git(dir, &["config", scope, "--get-regexp", r"^http\."]))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `http.proxy` réglé pour cette adresse, dans n’importe quelle configuration git (y compris celle du système).
fn configured_proxy(dir: &Path, url: &str) -> bool {
    plain_git(dir, &["config", "--get-urlmatch", "http.proxy", url]).is_some_and(|proxy| !proxy.trim().is_empty())
}

/// Lecture de configuration : rien n’est exécuté, une absence vaut `None`.
fn plain_git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command.current_dir(dir).stdin(Stdio::null()).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok().filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string()).filter(|text| !text.is_empty())
}

/// Commande SSH du poste, complétée pour ne jamais attendre de saisie. Celle que l’utilisateur a configurée (clé
/// ou agent particulier) est conservée ; un programme tiers désigné par `GIT_SSH` n’est pas touché, ses options
/// n’étant pas celles d’OpenSSH.
fn ssh_command(dir: &Path) -> Option<String> {
    if std::env::var_os("GIT_SSH").is_some() {
        return None;
    }
    let configured = std::env::var("GIT_SSH_COMMAND")
        .ok()
        .or_else(|| git::run(dir, &["config", "--get", "core.sshCommand"]).ok())
        .filter(|command| !command.trim().is_empty())
        .unwrap_or_else(|| "ssh".to_string());
    Some(format!("{configured} -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=15 -o ServerAliveCountMax=3"))
}

pub(crate) fn stderr_of(error: &AppError) -> String {
    error.detail.as_ref().and_then(|detail| detail.get("stderr")).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Traduit l’échec d’une opération distante en une phrase qui dit quoi vérifier ; la sortie de git, sans
/// identifiants, reste en détail.
pub(crate) fn explain_remote(error: AppError, action: &str) -> AppError {
    let stderr = stderr_of(&error);
    if stderr.is_empty() {
        return error;
    }
    let detail = error.detail.clone().unwrap_or_default();
    let text = |key: &str| detail.get(key).and_then(Value::as_str).map(str::to_string);
    let context = git_network::Context {
        host: text("host"),
        proxy: text("proxy"),
        system_proxy: detail.get("systemProxy").and_then(Value::as_bool).unwrap_or(false),
    };
    let stderr = git_network::redact(&stderr);
    let message = git_network::explain(&stderr, action, &context);
    let mut detail = detail;
    if let Some(object) = detail.as_object_mut() {
        object.insert("stderr".into(), Value::String(stderr));
    } else {
        detail = json!({ "stderr": stderr });
    }
    AppError::with_detail(message, detail)
}

/// Clone dans un dossier voisin puis le renomme : un clone interrompu ne laisse jamais un marketplace à moitié là.
pub(crate) fn clone_into(url: &str, target: &Path) -> AppResult<()> {
    let parent = target.parent().ok_or_else(|| AppError::new("Dossier des marketplaces invalide."))?;
    fs::create_dir_all(parent)?;
    let staging_name = format!(".clone-{}", uuid::Uuid::new_v4().simple());
    let staging = parent.join(&staging_name);
    if let Err(error) = remote_git(parent, &["clone", "--quiet", "--", url, &staging_name]) {
        let _ = remove_tree(&staging);
        return Err(explain_remote(error, "clonage"));
    }
    rename_dir(&staging, target)?;
    Ok(())
}

/// Met le clone d’un marketplace à jour, en le refaisant à neuf s’il est illisible (verrou récent, réf ou objet
/// cassé, dossier d’un autre propriétaire…) : ce n’est qu’une copie du distant, jamais modifiée à la main, et une
/// publication interrompue se rejoue depuis l’espace. Une panne du réseau ou du serveur ne fait rien refaire.
fn sync_clone(clone: &Path, url: &str) -> AppResult<()> {
    if !clone.join(".git").exists() {
        return network(|| {
            remove_tree(clone)?;
            clone_into(url, clone)
        });
    }
    match network(|| fetch(clone)).and_then(|()| exclusive(|| align_repaired(clone))) {
        Ok(()) => Ok(()),
        Err(error) if !git_network::remote_failure(&stderr_of(&error)) => {
            log::warn!("clone de marketplace illisible, refait à neuf ({}) : {}", error.message, stderr_of(&error));
            reclone(clone, url)
        }
        Err(error) => Err(error),
    }
}

/// Clone à côté puis remplace l’ancien : un échec du nouveau clone laisse l’ancien en place.
fn reclone(clone: &Path, url: &str) -> AppResult<()> {
    let name = clone.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let fresh = clone.with_file_name(format!(".{name}-repris-{}", uuid::Uuid::new_v4().simple()));
    network(|| clone_into(url, &fresh))?;
    exclusive(|| {
        if let Err(error) = remove_tree(clone) {
            let _ = remove_tree(&fresh);
            return Err(error);
        }
        rename_dir(&fresh, clone)
    })
}

fn remote_ref_exists(clone: &Path, name: &str) -> bool {
    git::run(clone, &["rev-parse", "-q", "--verify", &format!("refs/remotes/origin/{name}^{{commit}}")]).is_ok()
}

/// Âge à partir duquel un verrou de git est tenu pour orphelin : celui d’un git tué en cours de route.
const STALE_LOCK: std::time::Duration = std::time::Duration::from_secs(120);

/// Répare ce qu’un git interrompu laisse dans un clone, d’après son message d’erreur : verrou orphelin (du clone
/// seulement) et `origin/HEAD` cassée. Rend vrai si quelque chose a été réparé et qu’il faut réessayer.
fn repair_clone(clone: &Path, stderr: &str) -> bool {
    let mut repaired = false;
    let git_dir = clone.join(".git").canonicalize().ok();
    for lock in git_network::locks_in(stderr) {
        let inside = lock.canonicalize().ok().zip(git_dir.as_ref()).is_some_and(|(lock, dir)| lock.starts_with(dir));
        let old = fs::metadata(&lock)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= STALE_LOCK);
        if inside && old && fs::remove_file(&lock).is_ok() {
            log::warn!("verrou git orphelin retiré : {}", lock.display());
            repaired = true;
        }
    }
    if stderr.to_lowercase().contains("refs/remotes/origin/head") {
        repaired |= git::run(clone, &["update-ref", "-d", "--no-deref", "refs/remotes/origin/HEAD"]).is_ok()
            || fs::remove_file(clone.join(".git").join("refs").join("remotes").join("origin").join("HEAD")).is_ok();
    }
    repaired
}

pub(crate) fn fetch_and_align(clone: &Path) -> AppResult<()> {
    fetch(clone)?;
    align_repaired(clone)
}

/// Récupère le distant (réseau) ; les fichiers du clone ne changent pas.
fn fetch(clone: &Path) -> AppResult<()> {
    let fetch = ["fetch", "--prune", "--quiet", "origin"];
    let fetched = match remote_git(clone, &fetch) {
        Err(error) if repair_clone(clone, &stderr_of(&error)) => remote_git(clone, &fetch),
        other => other,
    };
    fetched.map_err(|error| explain_remote(error, "rafraîchissement"))?;
    if !remote_ref_exists(clone, "HEAD") {
        // Dépôt cloné vide puis alimenté, ou branche par défaut supprimée : on redemande au distant laquelle suivre.
        let _ = remote_git(clone, &["remote", "set-head", "origin", "--auto"]);
    }
    Ok(())
}

fn align_repaired(clone: &Path) -> AppResult<()> {
    match align(clone) {
        Err(error) if repair_clone(clone, &stderr_of(&error)) => align(clone),
        other => other,
    }
}

/// Branche du distant que le clone suit : sa branche par défaut, sinon celle du clone si le distant l’a, sinon la
/// première qu’il propose. `None` tant que le distant n’a aucun commit.
pub(crate) fn remote_branch(clone: &Path) -> Option<String> {
    if remote_ref_exists(clone, "HEAD") {
        let target = git::run(clone, &["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]).unwrap_or_default();
        if let Some(branch) = target.strip_prefix("refs/remotes/origin/") {
            return Some(branch.to_string());
        }
    }
    if let Ok(current) = git::run(clone, &["symbolic-ref", "-q", "--short", "HEAD"]) {
        if remote_ref_exists(clone, &current) {
            return Some(current);
        }
    }
    git::run(clone, &["for-each-ref", "--format=%(refname)", "refs/remotes/origin"])
        .ok()?
        .lines()
        .filter_map(|reference| reference.strip_prefix("refs/remotes/origin/"))
        .find(|branch| *branch != "HEAD")
        .map(str::to_string)
}

/// Remet le clone exactement dans l’état du distant tel qu’il a été récupéré. Le clone n’est jamais modifié à la
/// main : tout ce qui s’y trouve en plus est le reste d’une publication qui n’a pas abouti.
fn align(clone: &Path) -> AppResult<()> {
    match remote_branch(clone) {
        Some(branch) => {
            git::run(clone, &["checkout", "-q", "-f", "-B", &branch, &format!("refs/remotes/origin/{branch}")])?;
            git::run(clone, &["clean", "-fdxq"])?;
        }
        None => {
            // Distant sans commit : rien à suivre, donc rien ne doit rester non plus dans le clone.
            if git::run(clone, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok() {
                git::run(clone, &["update-ref", "-d", "HEAD"])?;
            }
            let _ = git::run(clone, &["read-tree", "--empty"]);
            for entry in fs::read_dir(clone)?.flatten() {
                if entry.file_name() != ".git" {
                    remove_tree(&entry.path())?;
                }
            }
        }
    }
    Ok(())
}

/// Commit dans le clone d’un marketplace, sous l’identité git de l’utilisateur pour que l’équipe voie qui a
/// publié ; sous celle d’Alfred si le poste n’en a pas. La signature est désactivée : elle pourrait demander une
/// phrase secrète.
pub(crate) fn commit_clone(clone: &Path, message: &str) -> AppResult<Option<String>> {
    git::run(clone, &["add", "-A"])?;
    if !git::has_changes(clone)? {
        return Ok(None);
    }
    let mut args = git::user_identity_args(clone);
    args.extend(["commit", "-q", "--no-verify", "-m", message]);
    git::run(clone, &args)?;
    git::run(clone, &["rev-parse", "HEAD"]).map(Some)
}

/// Dernier commit du marketplace qui touche le dossier du module : c’est lui qui identifie ce qui a été installé.
fn last_commit(clone: &Path, module: &str) -> String {
    git::run(clone, &["log", "-1", "--format=%H", "--", module]).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------------------
// Fichiers
// ---------------------------------------------------------------------------------------------------------------

/// Sous Windows, un antivirus, l’indexeur ou un éditeur qui tient encore un fichier fait échouer un renommage ou
/// une suppression pendant un instant (accès refusé, violation de partage, dossier « pas vide » en attente de
/// suppression) : l’opération est retentée quelques fois avant d’abandonner.
fn windows_transient(error: &std::io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 145))
}

fn retrying<T>(
    transient: impl Fn(&std::io::Error) -> bool,
    mut operation: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut attempt = 0;
    loop {
        match operation() {
            Err(error) if attempt < 10 && transient(&error) => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

fn rename_dir(from: &Path, to: &Path) -> AppResult<()> {
    Ok(retrying(windows_transient, || fs::rename(from, to))?)
}

pub(crate) fn remove_tree(path: &Path) -> AppResult<()> {
    match retrying(windows_transient, || fs::remove_dir_all(path)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            // Sous Windows, les objets git sont en lecture seule et résistent à la suppression ; ailleurs, un dossier
            // en lecture seule garde son contenu.
            make_writable(path);
            if fs::remove_dir_all(path).is_ok() {
                return Ok(());
            }
            Err(error.into())
        }
    }
}

fn make_writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::symlink_metadata(path) {
            if metadata.is_dir() {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(metadata.permissions().mode() | 0o700));
            }
        }
    }
    let Ok(entries) = fs::read_dir(path) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            make_writable(&path);
        } else if cfg!(windows) {
            if let Ok(metadata) = fs::metadata(&path) {
                let mut permissions = metadata.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&path, permissions);
            }
        }
    }
}

/// Copie un dossier de module. Les liens symboliques sont ignorés : un module partagé ne doit pas pouvoir
/// désigner, ni faire recopier, un fichier situé hors de son dossier.
fn copy_tree(from: &Path, to: &Path) -> AppResult<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if SKIPPED.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &to.join(&name))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

fn list_files(root: &Path) -> Vec<String> {
    module_lock::list_files(root)
}

/// Contenu du dossier `module` du marketplace à `commit`, lu dans son clone ; `None` si ce commit n’y est pas (ou
/// plus). Les liens symboliques et `SKIPPED` sont laissés de côté, comme à la copie.
fn tree_files(clone: &Path, commit: &str, module: &str) -> Option<module_lock::Files> {
    if commit.is_empty() || !clone.join(".git").exists() {
        return None;
    }
    git::run(clone, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).ok()?;
    let prefix = format!("{module}/");
    let listing = git::run(clone, &["ls-tree", "-r", "-z", commit, "--", &prefix]).ok()?;
    let mut entries: Vec<(String, String)> = Vec::new();
    for record in listing.split('\0').filter(|record| !record.is_empty()) {
        let (meta, path) = record.split_once('\t')?;
        let mut fields = meta.split_whitespace();
        let (mode, kind, object) = (fields.next()?, fields.next()?, fields.next()?);
        if kind != "blob" || mode == "120000" {
            continue;
        }
        let Some(relative) = path.strip_prefix(&prefix) else { continue };
        if relative.split('/').any(|part| SKIPPED.contains(&part)) {
            continue;
        }
        entries.push((relative.to_string(), object.to_string()));
    }
    if entries.is_empty() {
        return None;
    }
    let input: String = entries.iter().map(|(_, object)| format!("{object}\n")).collect();
    let output = git::run_with_input(clone, &["cat-file", "--batch"], input.as_bytes()).ok()?;
    let mut files = module_lock::Files::new();
    let mut at = 0;
    for (path, _) in entries {
        let end = at + output[at..].iter().position(|byte| *byte == b'\n')?;
        let header = String::from_utf8_lossy(&output[at..end]).to_string();
        let size: usize = header.rsplit(' ').next()?.parse().ok()?;
        let start = end + 1;
        files.insert(path, output.get(start..start + size)?.to_vec());
        at = start + size + 1;
    }
    Some(files)
}

/// Manifeste brut d’un dossier de module. Les copies passent par lui plutôt que par `ModuleManifest` pour ne
/// perdre aucun champ qu’une version plus récente d’Alfred aurait ajouté.
fn read_manifest_map(dir: &Path) -> AppResult<Map<String, Value>> {
    let text = fs::read_to_string(dir.join(MODULE_FILE))
        .map_err(|_| AppError::new("Le manifeste du module (module.json) est introuvable."))?;
    serde_json::from_str(&text)
        .map_err(|error| AppError::new(format!("Le manifeste du module (module.json) est illisible : {error}")))
}

fn typed_manifest(map: &Map<String, Value>, id: &str) -> AppResult<ModuleManifest> {
    let mut manifest: ModuleManifest = serde_json::from_value(Value::Object(map.clone()))
        .map_err(|error| AppError::new(format!("Le manifeste du module « {id} » est illisible : {error}")))?;
    // Le dossier fait foi, comme dans l’espace.
    manifest.id = id.to_string();
    Ok(manifest)
}

fn display_name(manifest: &ModuleManifest) -> &str {
    if manifest.name.trim().is_empty() {
        &manifest.id
    } else {
        manifest.name.trim()
    }
}

fn check_module_id(id: &str) -> AppResult<()> {
    if space::valid_id(id) {
        Ok(())
    } else {
        Err(AppError::new(format!("Identifiant de module invalide : « {id} ».")))
    }
}

/// Modules proposés par un marketplace : chaque dossier de la racine du dépôt qui contient un `module.json`.
fn catalog_ids(clone: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(clone) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().join(MODULE_FILE).is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|id| space::valid_id(id))
        .collect();
    ids.sort();
    ids
}

fn catalog_manifest(clone: &Path, id: &str) -> AppResult<ModuleManifest> {
    typed_manifest(&read_manifest_map(&clone.join(id))?, id)
}

// ---------------------------------------------------------------------------------------------------------------
// Versions et notes
// ---------------------------------------------------------------------------------------------------------------

fn parse_version(text: &str) -> Option<[u64; 3]> {
    space::parse_version(text)
}

fn format_version(version: [u64; 3]) -> String {
    format!("{}.{}.{}", version[0], version[1], version[2])
}

/// Une version illisible d’un côté ne se compare pas : toute différence est alors signalée plutôt que tue.
fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => candidate.trim() != current.trim(),
    }
}

/// Entrées du journal des versions d’un module, la plus récente d’abord : `(version, notes)`.
fn changelog_entries(text: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            let version = title.split_whitespace().next().unwrap_or_default().trim_start_matches('v').to_string();
            entries.push((version, String::new()));
        } else if let Some((_, body)) = entries.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    entries.into_iter().map(|(version, body)| (version, body.trim().to_string())).collect()
}

fn with_new_entry(previous: &str, version: &str, notes: &str) -> String {
    let date = app_db::now().chars().take(10).collect::<String>();
    let notes = notes.trim();
    let mut text = format!("## {version} — {date}\n\n");
    if !notes.is_empty() {
        text.push_str(notes);
        text.push_str("\n\n");
    }
    text.push_str(previous.trim_start());
    text
}

/// Notes des versions parues après `current` ; sans version de référence, celles de la dernière version.
fn notes_since(module_dir: &Path, current: Option<&str>) -> String {
    let entries = changelog_entries(&fs::read_to_string(module_dir.join(CHANGELOG)).unwrap_or_default());
    let relevant: Vec<&(String, String)> = match current {
        Some(current) => entries.iter().filter(|(version, _)| is_newer(version, current)).collect(),
        None => entries.iter().take(1).collect(),
    };
    match relevant.as_slice() {
        [] => String::new(),
        [(_, notes)] => notes.clone(),
        several => several
            .iter()
            .map(|(version, notes)| format!("Version {version}\n{notes}").trim().to_string())
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Contenu et accès d’un module
// ---------------------------------------------------------------------------------------------------------------

/// Ce qu’un module demande au-delà de ses propres pages : l’utilisateur doit le voir avant d’installer, et de
/// nouveau quand une mise à jour en ajoute.
#[derive(Debug, Clone, Serialize, PartialEq)]
struct Access {
    /// `module` (dépendance), `client`, `tool`, `webhook`, `schedule` ou `tables` (lecture des données du module
    /// qu’un `x-ajouts` complète).
    kind: &'static str,
    id: String,
    label: String,
}

fn accesses(manifest: &ModuleManifest) -> Vec<Access> {
    let label = |text: &str, id: &str| if text.trim().is_empty() { id.to_string() } else { text.trim().to_string() };
    let mut accesses = Vec::new();
    if let Some(base) = extended_module(manifest) {
        accesses.push(Access { kind: "tables", id: base.to_string(), label: crate::i18n::fr(format!("lecture des données du module « {base} »")) });
    }
    for requirement in &manifest.requires {
        accesses.push(Access {
            kind: "module",
            id: requirement.module.clone(),
            label: crate::i18n::fr(format!("fonctions et clients du module {}", requirement.describe())),
        });
    }
    for client in &manifest.clients {
        accesses.push(Access { kind: "client", id: client.id.clone(), label: label(&client.label, &client.id) });
    }
    for function in manifest.functions.iter().filter(|function| function.tool) {
        accesses.push(Access {
            kind: "tool",
            id: function.id.clone(),
            label: label(&function.description, &function.id),
        });
    }
    for webhook in &manifest.webhooks {
        accesses.push(Access { kind: "webhook", id: webhook.id.clone(), label: label(&webhook.description, &webhook.id) });
    }
    for schedule in &manifest.schedules {
        let cadence = match (&schedule.every_minutes, &schedule.every_seconds, &schedule.at) {
            (Some(minutes), _, _) => crate::i18n::fr(format!(" (toutes les {minutes} min)")),
            (None, Some(seconds), _) => crate::i18n::fr(format!(" (toutes les {seconds} s)")),
            (None, None, Some(at)) => crate::i18n::fr(format!(" (chaque jour à {at})")),
            (None, None, None) => String::new(),
        };
        accesses.push(Access {
            kind: "schedule",
            id: schedule.id.clone(),
            label: format!("{}{cadence}", label(&schedule.description, &schedule.id)),
        });
    }
    accesses
}

/// Module dont celui-ci lit les tables : un module `x-ajouts` complète `x` et lit ses données.
fn extended_module(manifest: &ModuleManifest) -> Option<&str> {
    manifest.id.strip_suffix("-ajouts").filter(|base| !base.is_empty())
}

fn describe(manifest: &ModuleManifest) -> Value {
    json!({
        "id": manifest.id,
        "extends": extended_module(manifest),
        "name": display_name(manifest),
        "version": manifest.version,
        "description": manifest.description,
        "pages": manifest.pages.iter().map(|page| json!({
            "id": page.id, "title": page.title, "description": page.description, "agent": page.agent.is_some(),
        })).collect::<Vec<_>>(),
        "functions": manifest.functions.iter().map(|function| json!({
            "id": function.id, "description": function.description, "tool": function.tool, "effect": function.effect,
        })).collect::<Vec<_>>(),
        "requires": manifest.requires,
        // Skill sur lequel le module s’appuie, livré avec lui (`skills/<nom>/` à l’import).
        "skill": manifest.skill,
        "clients": manifest.clients,
        "webhooks": manifest.webhooks,
        "schedules": manifest.schedules,
        "tools": manifest.functions.iter().filter(|function| function.tool).map(|function| json!({
            "id": function.id, "description": function.description,
        })).collect::<Vec<_>>(),
    })
}

fn changes(installed: &ModuleManifest, available: &ModuleManifest) -> Value {
    let page_ids = |manifest: &ModuleManifest| manifest.pages.iter().map(|page| page.id.clone()).collect::<BTreeSet<_>>();
    let function_ids =
        |manifest: &ModuleManifest| manifest.functions.iter().map(|function| function.id.clone()).collect::<BTreeSet<_>>();
    let (old_pages, new_pages) = (page_ids(installed), page_ids(available));
    let (old_functions, new_functions) = (function_ids(installed), function_ids(available));
    let titles = |manifest: &ModuleManifest, other: &BTreeSet<String>| {
        manifest.pages.iter().filter(|page| !other.contains(&page.id)).map(|page| page.title.clone()).collect::<Vec<_>>()
    };
    let known = accesses(installed);
    let new_accesses: Vec<Access> = accesses(available)
        .into_iter()
        .filter(|access| !known.iter().any(|existing| existing.kind == access.kind && existing.id == access.id))
        .collect();
    json!({
        "pagesAdded": titles(available, &old_pages),
        "pagesRemoved": titles(installed, &new_pages),
        "functionsAdded": new_functions.difference(&old_functions).collect::<Vec<_>>(),
        "functionsRemoved": old_functions.difference(&new_functions).collect::<Vec<_>>(),
        "newAccesses": new_accesses,
    })
}

fn modules(state: &AppState, id: &str) -> AppResult<Value> {
    let marketplace = find(state, id)?;
    let clone = clone_dir(state, &marketplace.id);
    let space = state.try_space();
    let mut modules = Vec::new();
    for module_id in catalog_ids(&clone) {
        let manifest = match catalog_manifest(&clone, &module_id) {
            Ok(manifest) => manifest,
            Err(error) => {
                modules.push(json!({ "id": module_id, "name": module_id, "error": error.message }));
                continue;
            }
        };
        let local = space.as_ref().and_then(|space| space.module(&module_id).ok());
        let installed = local.as_ref().and_then(|local| {
            local
                .origin
                .as_ref()
                .filter(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url))
                .map(|origin| origin.version.clone())
        });
        // Module développé dans cet espace de travail et publié sur ce marketplace : c’est le sien, pas un conflit.
        let own = local.as_ref().filter(|local| local.origin.is_none() || local.origin.as_ref().is_some_and(|o| o.detached)).and_then(|local| {
            local
                .published
                .iter()
                .find(|publication| same_url(&publication.marketplace, &marketplace.url))
                .map(|publication| json!({ "version": publication.version, "local": local.version }))
        });
        let mut entry = describe(&manifest);
        entry["notes"] = json!(notes_since(&clone.join(&module_id), None));
        // Un module de même identifiant venu d’ailleurs (local, détaché, autre marketplace) bloque l’importation.
        entry["conflict"] = json!(local.is_some() && installed.is_none() && own.is_none());
        entry["own"] = own.unwrap_or(Value::Null);
        match dependency_plan(space.as_ref(), &clone, &marketplace, &manifest) {
            Ok(steps) => entry["dependencies"] = json!(steps),
            Err(error) => {
                entry["dependencies"] = json!([]);
                entry["blocked"] = json!(error.message);
            }
        }
        entry["installed"] = json!(installed);
        modules.push(entry);
    }
    Ok(Value::Array(modules))
}

// ---------------------------------------------------------------------------------------------------------------
// Installation, mises à jour, détachement, désinstallation
// ---------------------------------------------------------------------------------------------------------------

fn journal(state: &AppState, space: &Space, module: &str, summary: &str) {
    if let Ok(db) = state.app_db.lock() {
        let _ = app_db::record_journal(
            &db,
            &app_db::JournalEntry {
                space: &space.root.to_string_lossy(),
                kind: "module",
                subject: module,
                status: "ok",
                duration_ms: None,
                summary,
                detail: None,
            },
        );
    }
}

/// Un module à poser dans l’espace : son identifiant et le dossier d’où le copier (dans le clone du marketplace).
struct Placement {
    id: String,
    source: PathBuf,
}

/// Avant de remplacer ou de retirer des modules : leurs tâches de fond attendent, leurs fonctions en cours (scripts)
/// et leur noyau Python s’arrêtent. Sous Windows, un processus qui tient un fichier ou le dossier d’un module en
/// empêche le renommage. Les pages, servies fichier par fichier, ne tiennent rien ouvert : l’événement
/// `modules:replacing` les prévient, `space:changed` les recharge ensuite. La garde rendue relâche les tâches.
fn release_modules(state: &AppState, space: &Space, ids: &[String]) -> crate::jobs::Hold {
    let existing: Vec<String> = ids.iter().filter(|id| space.module_dir(id).exists()).cloned().collect();
    let hold = crate::jobs::hold(&existing);
    if existing.is_empty() {
        return hold;
    }
    state.emit("modules:replacing", json!({ "modules": existing }));
    for id in &existing {
        let dir = space.module_dir(id);
        crate::scripts::stop_under(&dir, std::time::Duration::from_secs(5));
        crate::python::kernel::kernels().stop_under(&dir, crate::i18n::fr("Module remplacé ou retiré."));
    }
    crate::jobs::wait_idle(&existing, std::time::Duration::from_secs(10));
    hold
}

/// Pose plusieurs modules d’un seul tenant : tous, ou aucun. Les copies sont préparées à côté (`.alfred/tmp`), les
/// dossiers remplacés y sont mis de côté par un renommage, les nouveaux prennent leur place, puis `record` inscrit
/// le tout dans `alfred.lock.json` (écrit en dernier, d’un seul geste) avec l’empreinte de chaque copie. Au moindre
/// échec, les anciens dossiers reviennent, les nouveaux repartent et le fichier verrouillé n’est pas touché. Les
/// anciens ne sont supprimés qu’à la fin.
///
/// Jamais en supprimant d’abord : sous Windows, un fichier encore ouvert arrête une suppression au milieu et laissait
/// un module sans `module.json`, absent du menu mais dont le dossier bloquait la réimportation ; un renommage échoue
/// en entier, ou réussit. `hide` : modules nouvellement posés à masquer du menu (dépendances). `before_place(i)`
/// n’existe que pour faire échouer la i-ème pose dans les tests.
fn replace_modules(
    state: &AppState,
    space: &Space,
    placements: &[Placement],
    hide: &[String],
    record: impl FnOnce(&mut Lock, &BTreeMap<String, String>),
    before_place: &mut dyn FnMut(usize),
) -> AppResult<()> {
    let tmp = space.local_dir().join("tmp");
    fs::create_dir_all(&tmp)?;
    let mut staged: Vec<PathBuf> = Vec::new();
    let mut fingerprints = BTreeMap::new();
    for placement in placements {
        let staging = tmp.join(format!("{}-{}", placement.id, uuid::Uuid::new_v4().simple()));
        staged.push(staging.clone());
        if let Err(error) = copy_tree(&placement.source, &staging) {
            for dir in &staged {
                let _ = remove_tree(dir);
            }
            return Err(error);
        }
        fingerprints.insert(placement.id.clone(), module_lock::dir_fingerprint(&staging));
    }
    // Le skill livré avec un module va dans `skills/<nom>/`, dans la même opération : préparé à côté lui aussi.
    let mut skills: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (placement, staging) in placements.iter().zip(staged.clone()) {
        let previous = space.module_dir(&placement.id);
        let Some((source, target)) = crate::skill_modules::pose(&space.root, &staging, Some(&previous)) else { continue };
        if skills.iter().any(|(_, planned)| *planned == target) {
            continue;
        }
        let skill_staging = tmp.join(format!("skill-{}", uuid::Uuid::new_v4().simple()));
        staged.push(skill_staging.clone());
        if let Err(error) = crate::skill_modules::copy_skill(&source, &skill_staging) {
            for dir in &staged {
                let _ = remove_tree(dir);
            }
            return Err(error);
        }
        skills.push((skill_staging, target));
    }

    let ids: Vec<String> = placements.iter().map(|placement| placement.id.clone()).collect();
    let _hold = release_modules(state, space, &ids);
    let layout_file = space.root.join(space::SPACE_FILE);
    let layout_before = if hide.is_empty() { None } else { fs::read(&layout_file).ok() };
    let mut aside: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut placed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |aside: &[(PathBuf, PathBuf)], placed: &[(PathBuf, PathBuf)]| {
        for (target, staging) in placed.iter().rev() {
            if rename_dir(target, staging).is_err() {
                let _ = remove_tree(target);
            }
        }
        for (target, kept) in aside.iter().rev() {
            if let Err(error) = rename_dir(kept, target) {
                log::error!("module non remis en place ({}) : il est dans {}", error.message, kept.display());
            }
        }
        for dir in &staged {
            let _ = remove_tree(dir);
        }
        if let Some(layout) = &layout_before {
            let _ = fs::write(&layout_file, layout);
        }
    };

    fs::create_dir_all(space.modules_dir())?;
    for placement in placements {
        let target = space.module_dir(&placement.id);
        if !target.exists() {
            continue;
        }
        let kept = tmp.join(format!("{}-ancien-{}", placement.id, uuid::Uuid::new_v4().simple()));
        if let Err(error) = rename_dir(&target, &kept) {
            undo(&aside, &placed);
            return Err(AppError::with_detail(
                format!(
                    "Le module « {} » est en cours d’utilisation : un de ses fichiers est ouvert. Rien n’a changé. Fermer ce qui l’utilise (ou relancer Alfred), puis réessayer.",
                    placement.id
                ),
                json!({ "error": error.message }),
            ));
        }
        aside.push((target, kept));
    }
    // Un skill remplacé (mise à jour d’un skill resté tel que livré) est mis de côté comme un module.
    for (_, target) in &skills {
        if !target.exists() {
            continue;
        }
        let kept = tmp.join(format!("skill-ancien-{}", uuid::Uuid::new_v4().simple()));
        if let Err(error) = rename_dir(target, &kept) {
            undo(&aside, &placed);
            return Err(AppError::with_detail(
                format!("Le skill de « {} » est en cours d’utilisation. Rien n’a changé.", target.display()),
                json!({ "error": error.message }),
            ));
        }
        aside.push((target.clone(), kept));
    }
    for (index, (placement, staging)) in placements.iter().zip(&staged).enumerate() {
        before_place(index);
        let target = space.module_dir(&placement.id);
        if let Err(error) = rename_dir(staging, &target) {
            undo(&aside, &placed);
            return Err(AppError::with_detail(
                format!("Le module « {} » n’a pas pu être mis en place. Rien n’a changé.", placement.id),
                json!({ "error": error.message }),
            ));
        }
        placed.push((target, staging.clone()));
    }
    if !skills.is_empty() {
        fs::create_dir_all(space.root.join(crate::skills::SKILLS_DIR))?;
    }
    for (index, (staging, target)) in skills.iter().enumerate() {
        before_place(placements.len() + index);
        if let Err(error) = rename_dir(staging, target) {
            undo(&aside, &placed);
            let name = target.file_name().unwrap_or_default().to_string_lossy().to_string();
            return Err(AppError::with_detail(
                format!("Le skill « {name} » n’a pas pu être mis en place. Rien n’a changé."),
                json!({ "error": error.message }),
            ));
        }
        placed.push((target.clone(), staging.clone()));
    }
    for id in hide {
        if let Err(error) = space.set_visibility(&space::module_key(id), true) {
            undo(&aside, &placed);
            return Err(error);
        }
    }
    if let Err(error) = module_lock::update(&space.root, |lock| record(lock, &fingerprints)) {
        undo(&aside, &placed);
        return Err(error);
    }
    // Les anciennes versions ne sont plus lues : si un fichier les retient encore, elles restent dans `.alfred/tmp`,
    // hors git.
    for (_, kept) in aside {
        let _ = remove_tree(&kept);
    }
    Ok(())
}

/// Origine d’un module posé depuis un marketplace ; le choix de le figer survit à la mise à jour.
fn imported_origin(marketplace: &Marketplace, clone: &Path, id: &str, version: &str, previous: Option<&Origin>, fingerprint: &str) -> Origin {
    Origin {
        marketplace: marketplace.url.clone(),
        version: version.to_string(),
        commit: last_commit(clone, id),
        detached: false,
        pinned: previous.is_some_and(|origin| origin.pinned && !origin.detached),
        edited: false,
        fingerprint: fingerprint.to_string(),
    }
}

/// Rafraîchit un marketplace avant d’y lire ce qu’on va poser : une vérification faite plus tôt peut avoir laissé un
/// clone périmé. Un échec du réseau arrête tout, sans rien changer.
fn fresh(state: &AppState, marketplace: &Marketplace, action: &str) -> AppResult<()> {
    refresh(state, Some(&marketplace.id)).map(|_| ()).map_err(|error| {
        AppError {
            message: crate::i18n::fr(format!(
                "{action} impossible : le marketplace « {} » n’a pas pu être rafraîchi. Rien n’a changé. {}",
                marketplace.name, error.message
            )),
            ..error
        }
    })
}

/// La version vue par l’utilisateur n’est plus celle du marketplace : il doit relire avant d’accepter.
fn check_seen(name: &str, seen: Option<&str>, available: &str) -> AppResult<()> {
    match seen.map(str::trim).filter(|seen| !seen.is_empty()) {
        Some(seen) if seen.trim_start_matches('v') != available.trim_start_matches('v') => Err(AppError::new(format!(
            "Le marketplace propose maintenant « {name} » en v{available} (et non plus la v{seen}). Rien n’a changé : relire ce qu’elle apporte, puis réessayer."
        ))),
        _ => Ok(()),
    }
}

fn install(state: &AppState, marketplace_id: &str, module_id: &str, seen: Option<&str>) -> AppResult<Value> {
    let space = state.space()?;
    check_module_id(module_id)?;
    let marketplace = find(state, marketplace_id)?;
    if space.module_dir(module_id).exists() {
        return Err(AppError::new(format!(
            "Un module « {module_id} » existe déjà dans l’espace de travail. Le retirer avant d’importer celui-ci."
        )));
    }
    fresh(state, &marketplace, crate::i18n::fr("Import"))?;
    let clone = clone_dir(state, &marketplace.id);
    let source = clone.join(module_id);
    if !source.join(MODULE_FILE).is_file() {
        return Err(AppError::new(format!(
            "Le module « {module_id} » n’existe pas (ou plus) dans le marketplace « {} ».",
            marketplace.name
        )));
    }
    let manifest = catalog_manifest(&clone, module_id)?;
    check_seen(display_name(&manifest), seen, &manifest.version)?;
    let steps = dependency_plan(Some(&space), &clone, &marketplace, &manifest)?;
    let mut placements: Vec<Placement> =
        steps.iter().map(|step| Placement { id: step.module.clone(), source: clone.join(&step.module) }).collect();
    placements.push(Placement { id: module_id.to_string(), source });
    let hide: Vec<String> = steps.iter().filter(|step| step.action == "install").map(|step| step.module.clone()).collect();
    let mut versions: Vec<(String, String)> = steps.iter().map(|step| (step.module.clone(), step.version.clone())).collect();
    versions.push((module_id.to_string(), manifest.version.clone()));
    replace_modules(
        state,
        &space,
        &placements,
        &hide,
        |lock, fingerprints| {
            for (id, version) in &versions {
                let entry = lock.modules.entry(id.clone()).or_default();
                let fingerprint = fingerprints.get(id).map(String::as_str).unwrap_or_default();
                entry.origin = Some(imported_origin(&marketplace, &clone, id, version, entry.origin.as_ref(), fingerprint));
            }
        },
        &mut |_| {},
    )?;
    let message =
        crate::i18n::fr(format!("Import du module {} v{}{}", display_name(&manifest), manifest.version, steps_summary(&steps)));
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "version": manifest.version, "dependencies": steps }))
}

/// Ce que l’installation ou la mise à jour d’un module fait d’une de ses dépendances.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct DependencyStep {
    module: String,
    name: String,
    /// `install` (absente : installée et masquée du menu) ou `update` (trop ancienne : mise à jour).
    action: &'static str,
    version: String,
}

/// Dépendances à installer ou à mettre à jour, depuis le même marketplace, avant `manifest` : les plus profondes
/// d’abord. Une dépendance déjà là est amenée à la dernière version du marketplace quand celle-ci reste dans sa
/// version majeure (mineure ou correctif) ; jamais au-delà, car une nouvelle majeure casserait ce qui en dépend.
/// L’erreur dit ce qui empêche l’opération (dépendance introuvable, d’une autre majeure, figée, locale…).
fn dependency_plan(
    space: Option<&Space>,
    clone: &Path,
    marketplace: &Marketplace,
    manifest: &ModuleManifest,
) -> AppResult<Vec<DependencyStep>> {
    fn visit(
        space: Option<&Space>,
        clone: &Path,
        marketplace: &Marketplace,
        manifest: &ModuleManifest,
        path: &mut Vec<String>,
        steps: &mut Vec<DependencyStep>,
    ) -> AppResult<()> {
        path.push(manifest.id.clone());
        for requirement in &manifest.requires {
            let wanted = requirement.module.as_str();
            if path.iter().any(|id| id == wanted) {
                return Err(AppError::new(format!("Dépendances en boucle : {} → {wanted}.", path.join(" → "))));
            }
            if steps.iter().any(|step| step.module == wanted) {
                continue;
            }
            let who = display_name(manifest).to_string();
            let local = space.and_then(|space| space.module(wanted).ok());
            let available = catalog_manifest(clone, wanted).ok();
            let action = match &local {
                Some(local) => {
                    let from_here = local
                        .origin
                        .as_ref()
                        .is_some_and(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url));
                    let pinned = local.origin.as_ref().is_some_and(|origin| origin.pinned);
                    let edited = local.origin.as_ref().is_some_and(|origin| origin.edited);
                    if requirement.accepts(&local.version) {
                        // Déjà compatible : mise à niveau seulement si elle reste dans la même majeure, sans casser
                        // un autre module de l’espace de travail ; sinon la dépendance reste telle quelle.
                        let refresh = available.as_ref().is_some_and(|available| {
                            from_here
                                && !pinned
                                && !edited
                                && is_newer(&available.version, &local.version)
                                && same_major(&available.version, &local.version)
                                && requirement.accepts(&available.version)
                                && breaking_dependents(space, wanted, &available.version, path).is_empty()
                        });
                        if !refresh {
                            continue;
                        }
                    } else {
                        if !from_here {
                            return Err(AppError::new(format!(
                                "« {who} » demande le module {}, mais celui de l’espace de travail est en v{} et ne vient pas de ce marketplace : le mettre à jour d’abord.",
                                requirement.describe(),
                                local.version
                            )));
                        }
                        if edited {
                            return Err(AppError::new(format!(
                                "« {who} » demande le module {}, modifié sur place en v{} : le mettre à jour d’abord, depuis sa fiche, pour choisir le sort de ses changements.",
                                requirement.describe(),
                                local.version
                            )));
                        }
                        if pinned {
                            return Err(AppError::new(format!(
                                "« {who} » demande le module {}, figé en v{} : le libérer pour qu’il soit mis à jour.",
                                requirement.describe(),
                                local.version
                            )));
                        }
                    }
                    "update"
                }
                None => "install",
            };
            let available = available.ok_or_else(|| {
                AppError::new(format!(
                    "« {who} » dépend du module {}, que le marketplace « {} » ne propose pas.",
                    requirement.describe(),
                    marketplace.name
                ))
            })?;
            if !requirement.accepts(&available.version) {
                return Err(AppError::new(format!(
                    "« {who} » dépend du module {}, mais le marketplace « {} » propose la v{}.",
                    requirement.describe(),
                    marketplace.name,
                    available.version
                )));
            }
            if action == "update" {
                let broken = breaking_dependents(space, wanted, &available.version, path);
                if let Some(message) = broken_message(space, wanted, &available.version, &broken) {
                    return Err(AppError::new(message));
                }
            }
            visit(space, clone, marketplace, &available, path, steps)?;
            steps.push(DependencyStep {
                module: wanted.to_string(),
                name: display_name(&available).to_string(),
                action,
                version: available.version.clone(),
            });
        }
        path.pop();
        Ok(())
    }
    let mut steps = Vec::new();
    visit(space, clone, marketplace, manifest, &mut Vec::new(), &mut steps)?;
    Ok(steps)
}

fn same_major(left: &str, right: &str) -> bool {
    matches!((parse_version(left), parse_version(right)), (Some(left), Some(right)) if left[0] == right[0])
}

/// Modules de l’espace de travail (hors `except`, ceux que l’opération remplace) dont la dépendance envers
/// `module` n’accepterait pas la version `version`.
fn breaking_dependents(space: Option<&Space>, module: &str, version: &str, except: &[String]) -> Vec<ModuleManifest> {
    let Some(space) = space else { return Vec::new() };
    space
        .dependents(module)
        .into_iter()
        .filter(|id| !except.contains(id))
        .filter_map(|id| space.module(&id).ok())
        .filter(|dependent| {
            dependent.requires.iter().any(|requirement| requirement.module == module && !requirement.accepts(version))
        })
        .collect()
}

/// Pourquoi `module` ne passe pas en `version` : les modules qui demandent une autre version majeure.
fn broken_message(space: Option<&Space>, module: &str, version: &str, broken: &[ModuleManifest]) -> Option<String> {
    if broken.is_empty() {
        return None;
    }
    let name = space
        .and_then(|space| space.module(module).ok())
        .map(|manifest| display_name(&manifest).to_string())
        .unwrap_or_else(|| module.to_string());
    let who: Vec<String> = broken
        .iter()
        .map(|dependent| {
            let wanted = dependent
                .requires
                .iter()
                .find(|requirement| requirement.module == module)
                .map(|requirement| requirement.describe())
                .unwrap_or_default();
            crate::i18n::fr(format!("« {} » demande {wanted}", display_name(dependent)))
        })
        .collect();
    Some(crate::i18n::fr(format!(
        "{name} v{version} est une nouvelle version majeure : {}. Mettre d’abord à jour {} vers une version qui accepte la v{version}.",
        who.join(", "),
        if broken.len() > 1 { crate::i18n::fr("ces modules") } else { crate::i18n::fr("ce module") }
    )))
}

fn steps_summary(steps: &[DependencyStep]) -> String {
    if steps.is_empty() {
        return String::new();
    }
    let items: Vec<String> = steps.iter().map(|step| format!("{} v{}", step.name, step.version)).collect();
    crate::i18n::fr(format!(" (avec {})", items.join(", ")))
}

/// Où en est la source d’un module installé.
enum Source {
    /// Son marketplace n’est plus branché, ou son clone a disparu.
    Unplugged,
    /// Le marketplace est là, mais ne propose plus ce module.
    Withdrawn(Marketplace),
    Present { marketplace: Marketplace, dir: PathBuf, manifest: Box<ModuleManifest> },
}

fn source_of(state: &AppState, marketplaces: &[Marketplace], module_id: &str, origin: &Origin) -> Source {
    let Some(marketplace) = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, &origin.marketplace))
    else {
        return Source::Unplugged;
    };
    let clone = clone_dir(state, &marketplace.id);
    if !clone.join(".git").exists() {
        return Source::Unplugged;
    }
    match catalog_manifest(&clone, module_id) {
        Ok(manifest) => {
            Source::Present { marketplace: marketplace.clone(), dir: clone.join(module_id), manifest: Box::new(manifest) }
        }
        Err(_) => Source::Withdrawn(marketplace.clone()),
    }
}

/// Module installé et toujours rattaché à son marketplace ; l’erreur dit pourquoi l’opération ne s’applique pas.
fn installed_module(space: &Space, module_id: &str) -> AppResult<(ModuleManifest, Origin)> {
    let manifest = space.module(module_id)?;
    match manifest.origin.clone() {
        Some(origin) if !origin.detached => Ok((manifest, origin)),
        Some(_) => Err(AppError::new(format!(
            "Le module « {} » est détaché : il ne suit plus son marketplace.",
            display_name(&manifest)
        ))),
        None => Err(AppError::new(format!(
            "Le module « {} » est local : il ne vient d’aucun marketplace.",
            display_name(&manifest)
        ))),
    }
}

/// Le dossier d’un module installé diffère-t-il de ce qui a été installé ? Son empreinte est comparée à celle notée
/// dans `alfred.lock.json` ; figer ou libérer le module ne la change pas. Rien n’est lu de l’historique git.
fn locally_modified(space: &Space, module_id: &str, origin: &Origin) -> bool {
    !origin.fingerprint.is_empty() && module_lock::dir_fingerprint(&space.module_dir(module_id)) != origin.fingerprint
}

/// Le dossier du module a-t-il changé depuis cette publication ?
fn changed_since_publication(space: &Space, module_id: &str, publication: &space::Publication) -> bool {
    !publication.fingerprint.is_empty()
        && module_lock::dir_fingerprint(&space.module_dir(module_id)) != publication.fingerprint
}

/// Fichiers du module qui diffèrent du dossier du marketplace `url` au commit `commit` (celui de l’import ou de la
/// dernière publication) ; `None` si ce contenu n’est pas lisible (marketplace débranché, commit disparu).
pub(crate) fn changed_files_since(state: &AppState, space: &Space, module_id: &str, url: &str, commit: &str) -> Option<Vec<String>> {
    let marketplace = load(state).ok()?.into_iter().find(|marketplace| same_url(&marketplace.url, url))?;
    let files = tree_files(&clone_dir(state, &marketplace.id), commit, module_id)?;
    let dir = space.module_dir(module_id);
    let mut changed = module_lock::changed_files(&module_lock::files_digests(&files), &module_lock::dir_digests(&dir));
    // Un manifeste publié avant `alfred.lock.json` porte en plus son identifiant, et sa mise en forme peut différer :
    // seul son contenu compte.
    let manifest = |bytes: &[u8]| {
        serde_json::from_slice::<Map<String, Value>>(bytes).ok().map(|mut map| {
            for key in ["id", "origin", "published"] {
                map.remove(key);
            }
            map
        })
    };
    let local = fs::read(dir.join(MODULE_FILE)).ok();
    let same = files.get(MODULE_FILE).and_then(|bytes| manifest(bytes)).is_some_and(|theirs| local.as_deref().and_then(manifest) == Some(theirs));
    if same {
        changed.retain(|file| file != MODULE_FILE);
    }
    Some(changed)
}

pub(crate) fn updates(state: &AppState) -> AppResult<Value> {
    // Sans espace ouvert, il n’y a simplement rien à mettre à jour.
    let Some(space) = state.try_space() else { return Ok(json!([])) };
    let marketplaces = load(state)?;
    let own_policies = update_policy::read_space(&space);
    let mut entries = Vec::new();
    for module_id in space.module_ids() {
        let Ok(manifest) = space.module(&module_id) else { continue };
        let Some(origin) = manifest.origin.clone().filter(|origin| !origin.detached) else { continue };
        let current = if origin.version.is_empty() { manifest.version.clone() } else { origin.version.clone() };
        let mut entry = json!({
            "module": module_id,
            "name": display_name(&manifest),
            "current": current,
            "available": null,
            "pinned": origin.pinned,
            "sourceMissing": false,
            "withdrawn": false,
            "marketplace": null,
            "marketplaceName": null,
            "source": origin.marketplace,
            "notes": "",
            "changes": changes(&manifest, &manifest),
            "dependencies": [],
            "blocked": null,
            "locallyModified": locally_modified(&space, &module_id, &origin),
            "edited": origin.edited,
            "policy": null,
            "approval": [],
            "major": false,
            "rollback": previous_dir(&space, &module_id).join(MODULE_FILE).is_file(),
        });
        let marketplace_id = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, &origin.marketplace)).map(|marketplace| marketplace.id.clone());
        entry["policy"] = json!(update_policy::of_module(&space, &module_id, origin.pinned, marketplace_id.as_deref()));
        // Pour la fiche : sa politique propre (figé = bloquée), et celle de son marketplace qu’il reprend sinon.
        let own = if origin.pinned { Some(update_policy::Policy::Blocked) } else { own_policies.modules.get(&module_id).copied() };
        entry["ownPolicy"] = json!(own);
        entry["inheritedPolicy"] = json!(update_policy::of_marketplace(&space, "modules", marketplace_id.as_deref()));
        match source_of(state, &marketplaces, &module_id, &origin) {
            Source::Unplugged => entry["sourceMissing"] = json!(true),
            Source::Withdrawn(marketplace) => {
                entry["withdrawn"] = json!(true);
                entry["marketplace"] = json!(marketplace.id);
                entry["marketplaceName"] = json!(marketplace.name);
            }
            Source::Present { marketplace, dir, manifest: available } => {
                entry["marketplace"] = json!(marketplace.id);
                entry["marketplaceName"] = json!(marketplace.name);
                if is_newer(&available.version, &current) {
                    let clone = clone_dir(state, &marketplace.id);
                    let broken = breaking_dependents(Some(&space), &module_id, &available.version, &[]);
                    match broken_message(Some(&space), &module_id, &available.version, &broken) {
                        Some(message) => entry["blocked"] = json!(message),
                        None => match dependency_plan(Some(&space), &clone, &marketplace, &available) {
                            Ok(steps) => {
                                entry["approval"] =
                                    json!(approval_reasons(&space.module_dir(&module_id), &manifest, &dir, &available, &steps));
                                entry["dependencies"] = json!(steps);
                            }
                            Err(error) => entry["blocked"] = json!(error.message),
                        },
                    }
                    entry["available"] = json!(available.version);
                    entry["major"] = json!(is_major_step(&available.version, &current));
                    entry["notes"] = json!(notes_since(&dir, Some(&current)));
                    entry["changes"] = changes(&manifest, &available);
                }
            }
        }
        entries.push(entry);
    }
    Ok(Value::Array(entries))
}

/// Ce que l’utilisateur a accepté pour une mise à jour.
#[derive(Debug, Clone, Default)]
struct Wanted {
    /// « Remplacer mes changements » : un module modifié sur place perd ses changements.
    replace: bool,
    /// Version vue et acceptée ; une autre version arrivée entre-temps refuse la mise à jour.
    version: Option<String>,
    /// Rafraîchir d’abord le marketplace (faux quand un plan vient de le faire).
    fetch: bool,
}

/// Remplace un module installé par la version que propose son marketplace, avec ses dépendances, d’un seul tenant
/// et sans commit. Les données du module vivent dans `.alfred/`, hors de son dossier : seul le choix de le figer est
/// à conserver. Un module modifié sur place (avec accord, ou retouché à la main) ne perd ses changements que si
/// l’utilisateur a choisi « Remplacer mes changements ».
fn update_one(state: &AppState, space: &Space, module_id: &str, wanted: &Wanted) -> AppResult<Value> {
    let (manifest, origin) = installed_module(space, module_id)?;
    let name = display_name(&manifest).to_string();
    if !wanted.replace && (origin.edited || locally_modified(space, module_id, &origin)) {
        return Err(AppError::new(format!(
            "Le module « {name} » est modifié sur place : la mise à jour remplacerait ses changements. Choisir dans sa fiche de remplacer ses changements ou de garder sa version."
        )));
    }
    let marketplaces = load(state)?;
    if wanted.fetch {
        if let Some(marketplace) = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, &origin.marketplace)) {
            fresh(state, marketplace, crate::i18n::fr("Mise à jour"))?;
        }
    }
    let (marketplace, dir, available) = match source_of(state, &marketplaces, module_id, &origin) {
        Source::Present { marketplace, dir, manifest } => (marketplace, dir, manifest),
        Source::Withdrawn(marketplace) => {
            return Err(AppError::new(format!(
                "Le module « {name} » n’est plus proposé par le marketplace « {} ».",
                marketplace.name
            )))
        }
        Source::Unplugged => {
            return Err(AppError::new(format!(
                "Le marketplace d’origine de « {name} » n’est plus branché. Le rebrancher pour recevoir les mises à jour."
            )))
        }
    };
    let current = if origin.version.is_empty() { manifest.version.clone() } else { origin.version.clone() };
    if !is_newer(&available.version, &current) {
        return Err(AppError::new(format!("Le module « {name} » est déjà à jour (v{current}).")));
    }
    check_seen(&name, wanted.version.as_deref(), &available.version)?;
    let clone = clone_dir(state, &marketplace.id);
    let broken = breaking_dependents(Some(space), module_id, &available.version, &[]);
    if let Some(message) = broken_message(Some(space), module_id, &available.version, &broken) {
        return Err(AppError::new(message));
    }
    let steps = dependency_plan(Some(space), &clone, &marketplace, &available)?;
    let mut placements: Vec<Placement> =
        steps.iter().map(|step| Placement { id: step.module.clone(), source: clone.join(&step.module) }).collect();
    placements.push(Placement { id: module_id.to_string(), source: dir });
    let hide: Vec<String> = steps.iter().filter(|step| step.action == "install").map(|step| step.module.clone()).collect();
    let mut versions: Vec<(String, String)> = steps.iter().map(|step| (step.module.clone(), step.version.clone())).collect();
    versions.push((module_id.to_string(), available.version.clone()));
    // La version installée est gardée à part : « Revenir à la version d’avant » la remet.
    let kept = keep_previous(space, module_id, &origin)?;
    let replaced = replace_modules(
        state,
        space,
        &placements,
        &hide,
        |lock, fingerprints| {
            for (id, version) in &versions {
                let entry = lock.modules.entry(id.clone()).or_default();
                let fingerprint = fingerprints.get(id).map(String::as_str).unwrap_or_default();
                entry.origin = Some(imported_origin(&marketplace, &clone, id, version, entry.origin.as_ref(), fingerprint));
            }
        },
        &mut |_| {},
    );
    if let Err(error) = replaced {
        let _ = remove_tree(&kept);
        return Err(error);
    }
    promote_previous(space, module_id, &kept)?;
    let message = crate::i18n::fr(format!(
        "Mise à jour du module {} v{current} → v{}{}",
        display_name(&available),
        available.version,
        steps_summary(&steps)
    ));
    journal(state, space, module_id, &message);
    Ok(json!({ "module": module_id, "name": display_name(&available), "from": current, "to": available.version, "dependencies": steps }))
}

/// Une mise à jour acceptée dans le plan de « Tout mettre à jour » : le module et la version vue.
#[derive(Debug, Clone, Deserialize)]
struct PlannedUpdate {
    module: String,
    version: String,
}

/// Plan de « Tout mettre à jour », après un rafraîchissement de chaque marketplace : ce qui sera mis à jour (avec
/// ses dépendances), ce qui est gardé parce que modifié sur place (avec les fichiers changés), ce qui est bloqué
/// (et pourquoi), ce qui est figé, et les marketplaces injoignables. Rien n’est changé.
fn update_plan(state: &AppState) -> AppResult<Value> {
    let space = state.space()?;
    // Un marketplace injoignable garde son erreur ; les autres sont vérifiés quand même.
    refresh(state, None)?;
    let entries = updates(state)?;
    let entries = entries.as_array().cloned().unwrap_or_default();
    let (mut update, mut kept, mut blocked, mut pinned) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for entry in &entries {
        let Some(module) = entry["module"].as_str() else { continue };
        if entry["available"].is_null() {
            continue;
        }
        let brief = json!({ "module": module, "name": entry["name"], "from": entry["current"], "to": entry["available"] });
        if entry["pinned"].as_bool().unwrap_or(false) {
            pinned.push(brief);
        } else if let Some(reason) = entry["blocked"].as_str() {
            let mut item = brief;
            item["reason"] = json!(reason);
            blocked.push(item);
        } else if entry["edited"].as_bool().unwrap_or(false) || entry["locallyModified"].as_bool().unwrap_or(false) {
            let files = space.module(module).ok().and_then(|manifest| manifest.origin).and_then(|origin| {
                changed_files_since(state, &space, module, &origin.marketplace, &origin.commit)
            });
            let mut item = brief;
            item["files"] = json!(files);
            item["edited"] = entry["edited"].clone();
            kept.push(item);
        } else {
            let mut item = brief;
            item["dependencies"] = entry["dependencies"].clone();
            item["notes"] = entry["notes"].clone();
            item["changes"] = entry["changes"].clone();
            item["marketplaceName"] = entry["marketplaceName"].clone();
            update.push(item);
        }
    }
    // Un module mis à jour avec un autre (sa dépendance) n’a pas de ligne à lui.
    let carried: BTreeSet<String> = update
        .iter()
        .flat_map(|item| item["dependencies"].as_array().cloned().unwrap_or_default())
        .filter_map(|step| step["module"].as_str().map(str::to_string))
        .collect();
    update.retain(|item| !item["module"].as_str().is_some_and(|module| carried.contains(module)));
    let used: BTreeSet<String> = entries.iter().filter_map(|entry| entry["source"].as_str().map(str::to_string)).collect();
    let unreachable: Vec<Value> = load(state)?
        .into_iter()
        .filter(|marketplace| marketplace.error.is_some() && used.iter().any(|url| same_url(url, &marketplace.url)))
        .map(|marketplace| json!({ "marketplace": marketplace.id, "name": marketplace.name, "message": marketplace.error }))
        .collect();
    Ok(json!({ "update": update, "kept": kept, "blocked": blocked, "pinned": pinned, "unreachable": unreachable }))
}

/// Applique « Tout mettre à jour » : les modules acceptés dans le plan (sinon, tout ce qu’un plan frais propose),
/// chacun avec ses dépendances, d’un seul tenant. Un module qui échoue reste tel quel ; les autres continuent.
fn update_all(state: &AppState, accepted: Option<Vec<PlannedUpdate>>) -> AppResult<Value> {
    let space = state.space()?;
    let accepted = match accepted {
        Some(accepted) => accepted,
        None => update_plan(state)?["update"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                Some(PlannedUpdate { module: item["module"].as_str()?.to_string(), version: item["to"].as_str()?.to_string() })
            })
            .collect(),
    };
    let (mut updated, mut failed) = (Vec::new(), Vec::new());
    for planned in accepted {
        let name = space.module(&planned.module).map(|manifest| display_name(&manifest).to_string()).unwrap_or_else(|_| planned.module.clone());
        // Déjà amené à cette version avec un autre module (sa dépendance) : rien à refaire.
        let current = space.module(&planned.module).ok().and_then(|manifest| manifest.origin).map(|origin| origin.version);
        if current.as_deref().is_some_and(|current| !is_newer(&planned.version, current)) {
            updated.push(json!({ "module": planned.module, "name": name, "from": current, "to": current, "already": true }));
            continue;
        }
        let wanted = Wanted { replace: false, version: Some(planned.version.clone()), fetch: false };
        match update_one(state, &space, &planned.module, &wanted) {
            Ok(result) => updated.push(result),
            Err(error) => failed.push(json!({ "module": planned.module, "name": name, "message": error.message })),
        }
    }
    if !updated.is_empty() {
        state.emit("space:changed", Value::Null);
    }
    Ok(json!({ "updated": updated, "failed": failed }))
}

/// Réécrit l’origine d’un module dans `alfred.lock.json`, sans toucher à son dossier ni commiter.
fn write_origin(space: &Space, module_id: &str, origin: &Origin) -> AppResult<()> {
    module_lock::update(&space.root, |lock| {
        lock.modules.entry(module_id.to_string()).or_default().origin = Some(origin.clone());
    })
}

fn pin(state: &AppState, module_id: &str, pinned: bool) -> AppResult<Value> {
    let space = state.space()?;
    let (_, mut origin) = installed_module(&space, module_id)?;
    if origin.pinned == pinned {
        return Ok(json!({ "module": module_id, "pinned": pinned }));
    }
    origin.pinned = pinned;
    write_origin(&space, module_id, &origin)?;
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "pinned": pinned }))
}

/// Fige ou libère un module (politique « Bloquée »), sans toucher à son dossier ni commiter.
pub(crate) fn set_pinned(state: &AppState, space: &Space, module_id: &str, pinned: bool) -> AppResult<()> {
    let _clones = if HELD.with(|held| held.borrow().is_some()) { None } else { Some(hold()) };
    let (_, mut origin) = installed_module(space, module_id)?;
    if origin.pinned != pinned {
        origin.pinned = pinned;
        write_origin(space, module_id, &origin)?;
        state.emit("space:changed", Value::Null);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Version d’avant et mises à jour automatiques
// ---------------------------------------------------------------------------------------------------------------

/// Version d’avant d’un module, gardée à la mise à jour (`.alfred/module-previous/<id>/`, hors git).
fn previous_dir(space: &Space, module_id: &str) -> PathBuf {
    space.local_dir().join("module-previous").join(module_id)
}

fn previous_origin_file(space: &Space, module_id: &str) -> PathBuf {
    space.local_dir().join("module-previous").join(format!("{module_id}.origin.json"))
}

/// Copie le module installé à côté (`<id>.next`), avec son origine ; il devient la version d’avant si la mise à
/// jour réussit.
fn keep_previous(space: &Space, module_id: &str, origin: &Origin) -> AppResult<PathBuf> {
    let next = space.local_dir().join("module-previous").join(format!("{module_id}.next"));
    if next.exists() {
        remove_tree(&next)?;
    }
    copy_tree(&space.module_dir(module_id), &next)?;
    fs::write(next.join(".origin.json"), serde_json::to_string_pretty(origin)?)?;
    Ok(next)
}

fn promote_previous(space: &Space, module_id: &str, kept: &Path) -> AppResult<()> {
    let previous = previous_dir(space, module_id);
    if previous.exists() {
        remove_tree(&previous)?;
    }
    let origin_file = previous_origin_file(space, module_id);
    fs::rename(kept.join(".origin.json"), &origin_file)?;
    rename_dir(kept, &previous)
}

/// Remet la version d’avant d’un module, d’un seul tenant, et la note au journal. Un module en Automatique passe en
/// Manuelle : la version écartée ne revient pas seule.
fn rollback(state: &AppState, module_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let (manifest, current) = installed_module(&space, module_id)?;
    let previous = previous_dir(&space, module_id);
    let saved: Origin = fs::read_to_string(previous_origin_file(&space, module_id))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|_| previous.join(MODULE_FILE).is_file())
        .ok_or_else(|| AppError::new(format!("Aucune version d’avant de « {} » à remettre.", display_name(&manifest))))?;
    let marketplace_id =
        load(state)?.into_iter().find(|marketplace| same_url(&marketplace.url, &current.marketplace)).map(|marketplace| marketplace.id);
    let policy = update_policy::of_module(&space, module_id, current.pinned, marketplace_id.as_deref());
    let placements = [Placement { id: module_id.to_string(), source: previous.clone() }];
    replace_modules(
        state,
        &space,
        &placements,
        &[],
        |lock, fingerprints| {
            let entry = lock.modules.entry(module_id.to_string()).or_default();
            let fingerprint = fingerprints.get(module_id).cloned().unwrap_or_default();
            entry.origin = Some(Origin { fingerprint, pinned: current.pinned, ..saved.clone() });
        },
        &mut |_| {},
    )?;
    let _ = remove_tree(&previous);
    let _ = fs::remove_file(previous_origin_file(&space, module_id));
    update_policy::hold_after_rollback(&space, "modules", module_id, policy)?;
    let message = crate::i18n::fr(format!("Retour du module {} à la version d’avant : v{} → v{}", display_name(&manifest), current.version, saved.version));
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "from": current.version, "to": saved.version }))
}

/// Ce qui demande l’accord avant une mise à jour automatique : une fonction ajoutée ou changée (déclaration, ou
/// fichier sous `functions/`), un nouvel accès (client, outil, webhook, tâche planifiée), un module ajouté avec lui.
fn approval_reasons(installed_dir: &Path, installed: &ModuleManifest, available_dir: &Path, available: &ModuleManifest, steps: &[DependencyStep]) -> Vec<String> {
    let declarations = |manifest: &ModuleManifest| -> BTreeMap<String, Value> {
        manifest.functions.iter().map(|function| (function.id.clone(), serde_json::to_value(function).unwrap_or(Value::Null))).collect()
    };
    let (before, after) = (declarations(installed), declarations(available));
    let mut reasons: Vec<String> = after
        .iter()
        .filter(|(id, declaration)| before.get(*id) != Some(*declaration))
        .map(|(id, _)| format!("fonction {id}"))
        .collect();
    let files = |dir: &Path| -> BTreeMap<String, Vec<u8>> {
        let root = dir.join("functions");
        list_files(&root).into_iter().filter_map(|relative| Some((relative.clone(), fs::read(root.join(&relative)).ok()?))).collect()
    };
    let (old_files, new_files) = (files(installed_dir), files(available_dir));
    for (name, bytes) in &new_files {
        if old_files.get(name) != Some(bytes) {
            reasons.push(format!("functions/{name}"));
        }
    }
    let known = accesses(installed);
    for access in accesses(available) {
        if !known.iter().any(|existing| existing.kind == access.kind && existing.id == access.id) {
            reasons.push(access.label);
        }
    }
    for step in steps.iter().filter(|step| step.action == "install") {
        reasons.push(crate::i18n::fr(format!("module ajouté : {}", step.name)));
    }
    reasons.sort();
    reasons.dedup();
    // Une nouvelle version majeure (version sémantique de `module.json`) attend toujours l’accord, même sans
    // fonction changée : elle peut casser ce qui s’appuie sur le module.
    if is_major_step(&available.version, &installed.version) {
        reasons.insert(0, crate::i18n::fr(format!("nouvelle version majeure {}", available.version)));
    }
    reasons
}

/// `candidate` passe à une version majeure plus haute que `current` (2.0.0 après 1.4.2 ; 0.5.0 après 0.4.2, comme `^`).
fn is_major_step(candidate: &str, current: &str) -> bool {
    let compatibility = |version: [u64; 3]| if version[0] == 0 { (0, version[1]) } else { (version[0], 0) };
    matches!((parse_version(candidate), parse_version(current)), (Some(candidate), Some(current)) if compatibility(candidate) > compatibility(current))
}

const AUTO_FILE: &str = "module-updates.json";

fn read_auto(space: &Space) -> Value {
    fs::read_to_string(space.local_dir().join(AUTO_FILE)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

/// Vérifie les marketplaces (un injoignable garde son erreur, les autres sont lus), puis applique les mises à jour
/// des modules en Automatique : sans fonction nouvelle ni changée, sans modification sur place. Le reste attend :
/// l’accord (`waiting`), ou la main de l’utilisateur. Chaque mise à jour appliquée est au journal, et sa version
/// d’avant est gardée. Hors du fil asynchrone : prend les verrous des opérations.
pub(crate) fn auto_update(state: &AppState) -> AppResult<Value> {
    let _operations = OPERATIONS.blocking_lock();
    let space = state.space()?;
    refresh(state, None)?;
    let guard = hold();
    HELD.with(|held| *held.borrow_mut() = Some(guard));
    let _release = FreeClones;
    let (mut applied, mut waiting, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for entry in updates(state)?.as_array().cloned().unwrap_or_default() {
        let (Some(module), Some(version)) = (entry["module"].as_str(), entry["available"].as_str()) else { continue };
        let modified = entry["locallyModified"] == json!(true) || entry["edited"] == json!(true);
        if entry["policy"] != json!(update_policy::Policy::Auto) || !entry["blocked"].is_null() || modified {
            continue;
        }
        let brief = json!({ "module": module, "name": entry["name"], "from": entry["current"], "to": version });
        if entry["approval"].as_array().is_some_and(|reasons| !reasons.is_empty()) {
            let mut item = brief;
            item["approval"] = entry["approval"].clone();
            waiting.push(item);
            continue;
        }
        let wanted = Wanted { replace: false, version: Some(version.to_string()), fetch: false };
        match update_one(state, &space, module, &wanted) {
            Ok(result) => applied.push(result),
            Err(error) => {
                journal(state, &space, module, &crate::i18n::fr(format!("Mise à jour automatique impossible : {}", error.message)));
                failed.push(json!({ "module": module, "name": entry["name"], "message": error.message }));
            }
        }
    }
    for item in &waiting {
        let module = item["module"].as_str().unwrap_or_default();
        let known = read_auto(&space)["waiting"].as_array().is_some_and(|list| list.iter().any(|old| old["module"] == module && old["to"] == item["to"]));
        if !known {
            let reasons = item["approval"].to_string();
            journal(state, &space, module, &crate::i18n::fr(format!("Mise à jour automatique en attente de votre accord : {reasons}")));
        }
    }
    let saved = json!({ "applied": applied, "waiting": waiting, "failed": failed, "checkedAt": now_seconds() });
    fs::create_dir_all(space.local_dir())?;
    fs::write(space.local_dir().join(AUTO_FILE), serde_json::to_string_pretty(&saved)?)?;
    if !applied.is_empty() {
        state.emit("space:changed", Value::Null);
    }
    Ok(saved)
}

/// À l’ouverture de l’espace, puis une fois par jour : les mises à jour automatiques des modules, en arrière-plan.
pub fn auto_update_in_background(state: &Arc<AppState>, space: &Space) {
    static WATCHED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let root = space.root.clone();
    {
        let mut watched = WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if watched.contains(&root) {
            return;
        }
        watched.push(root.clone());
    }
    let (state, space) = (state.clone(), space.clone());
    std::thread::spawn(move || loop {
        if state.space().ok().map(|open| open.root) != Some(root.clone()) {
            WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|watched| watched != &root);
            return;
        }
        let due = read_auto(&space)["checkedAt"].as_u64().is_none_or(|at| now_seconds().saturating_sub(at) >= 86_400);
        if due && update_policy::any_auto_module(&space) {
            if let Err(error) = auto_update(&state) {
                log::warn!("mises à jour automatiques des modules : {}", error.message);
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(3600));
    });
}

fn detach(state: &AppState, module_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let (manifest, mut origin) = installed_module(&space, module_id)?;
    // L’origine reste inscrite : on sait d’où vient le module, il ne reçoit simplement plus rien.
    origin.detached = true;
    origin.pinned = false;
    origin.edited = false;
    write_origin(&space, module_id, &origin)?;
    journal(state, &space, module_id, &crate::i18n::fr(format!("Détachement du module {}", display_name(&manifest))));
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id }))
}

/// Nom du marketplace branché d’adresse `url`, sinon l’adresse elle-même.
pub(crate) fn marketplace_name(state: &AppState, url: &str) -> String {
    load(state)
        .ok()
        .and_then(|marketplaces| marketplaces.into_iter().find(|marketplace| same_url(&marketplace.url, url)))
        .map(|marketplace| format!("« {} »", marketplace.name))
        .unwrap_or_else(|| format!("« {url} »"))
}

/// L’utilisateur accepte de modifier sur place un module importé (depuis sa fiche, ou en répondant à l’agent). Le
/// module reste lié à son marketplace ; la prochaine mise à jour lui demandera le sort de ses changements.
pub(crate) fn allow_edits(state: &AppState, module_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let (manifest, mut origin) = installed_module(&space, module_id)?;
    if origin.edited {
        return Ok(json!({ "module": module_id, "edited": true }));
    }
    origin.edited = true;
    write_origin(&space, module_id, &origin)?;
    let message = crate::i18n::fr(format!("Modification sur place du module {} autorisée", display_name(&manifest)));
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "module": module_id, "edited": true }))
}

fn uninstall(state: &AppState, module_id: &str, delete_data: bool) -> AppResult<Value> {
    let space = state.space()?;
    let manifest = space.module(module_id)?;
    let dependents = space.dependents(module_id);
    if !dependents.is_empty() {
        let names: Vec<String> = dependents
            .iter()
            .map(|id| space.module(id).map(|module| display_name(&module).to_string()).unwrap_or_else(|_| id.clone()))
            .map(|name| format!("« {name} »"))
            .collect();
        return Err(AppError::new(format!(
            "Le module « {} » est utilisé par {} : retirer d’abord {}.",
            display_name(&manifest),
            names.join(", "),
            if names.len() > 1 { "ces modules" } else { "ce module" }
        )));
    }
    // Mis de côté d’un renommage avant d’être supprimé : un fichier encore ouvert fait échouer le retrait en entier,
    // sans laisser un module à moitié effacé.
    let hold = release_modules(state, &space, &[module_id.to_string()]);
    let tmp = space.local_dir().join("tmp");
    fs::create_dir_all(&tmp)?;
    let kept = tmp.join(format!("{module_id}-retire-{}", uuid::Uuid::new_v4().simple()));
    rename_dir(&space.module_dir(module_id), &kept).map_err(|error| {
        AppError::with_detail(
            format!(
                "Le module « {} » est en cours d’utilisation : un de ses fichiers est ouvert. Rien n’a changé. Fermer ce qui l’utilise (ou relancer Alfred), puis réessayer.",
                display_name(&manifest)
            ),
            json!({ "error": error.message }),
        )
    })?;
    drop(hold);
    let _ = remove_tree(&kept);
    module_lock::update(&space.root, |lock| {
        lock.modules.remove(module_id);
    })?;
    crate::permissions::forget_module(state, module_id)?;
    // Ses états gardés (mémoire et disque) partent avec lui.
    crate::states::forget_module(state, &space, module_id);

    // La navigation et les liaisons de clients ne doivent plus désigner ce qui vient de disparaître.
    let prefix = format!("{module_id}/");
    let mut layout_owner = space.manifest()?;
    let layout = &mut layout_owner.layout;
    layout.sections.retain(|section| !section.starts_with(&prefix));
    layout.settings.retain(|page| !page.starts_with(&prefix));
    layout.tabs.retain(|section, _| !section.starts_with(&prefix));
    for pages in layout.tabs.values_mut() {
        pages.retain(|page| !page.starts_with(&prefix));
    }
    layout.overrides.retain(|key, _| {
        key != &space::module_key(module_id)
            && !key
                .strip_prefix("page:")
                .or_else(|| key.strip_prefix("section:"))
                .is_some_and(|target| target.starts_with(&prefix))
    });
    layout_owner.bindings.retain(|need, _| !need.starts_with(&prefix));
    crate::menu::forget_module(&mut layout_owner, module_id);
    space.write_manifest(&layout_owner)?;
    // Ses services et leurs comptes partent avec lui, sauf ceux qu’un autre module utilise encore.
    crate::clients::forget_unused(state, &space)?;

    let message = crate::i18n::fr(format!("Retrait du module {}", display_name(&manifest)));
    journal(state, &space, module_id, &message);
    // Ici et dans cet espace, pas à la réception d’un événement : perdu, il laisserait les données ; en retard, il
    // viserait l’espace ouvert entre-temps.
    let dropped = if delete_data { crate::space_db::drop_module(&space, module_id) } else { Ok(()) };
    state.emit("module:uninstalled", json!({ "module": module_id, "deleteData": delete_data }));
    state.emit("space:changed", Value::Null);
    dropped.map_err(|error| {
        AppError::with_detail(
            format!("Le module « {} » est retiré, mais ses données n’ont pas pu être supprimées.", display_name(&manifest)),
            json!({ "error": error.message }),
        )
    })?;
    Ok(json!({ "module": module_id, "deleteData": delete_data }))
}

// ---------------------------------------------------------------------------------------------------------------
// Publication
// ---------------------------------------------------------------------------------------------------------------

/// Problèmes d’un détail d’erreur : le message dans la langue de l’utilisateur (le détail n’est pas traduit seul).
fn translated_problems(problems: &[Problem]) -> Vec<Problem> {
    problems.iter().map(|problem| Problem { message: crate::i18n::translate(&problem.message), ..problem.clone() }).collect()
}

/// Ce qui empêche de publier, à l’endroit exact où le corriger. Ne porte jamais la valeur fautive elle-même.
#[derive(Debug, Clone, Serialize, PartialEq)]
struct Problem {
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    column: Option<u32>,
    message: String,
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') || byte >= 0x80
}

/// `/Users/<nom>` en début de chemin. Précédé d’un caractère d’hôte ou de chemin, c’est la suite d’une adresse web
/// (« https://api.exemple.fr/Users/12 ») ; suivi d’un nombre seul, une route d’API : ni l’un ni l’autre ne
/// désigne un dossier personnel.
fn has_user_path(line: &str) -> bool {
    let bytes = line.as_bytes();
    line.match_indices("/Users/").any(|(at, pattern)| {
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'.' | b'-' | b'_' | b'}' | b'%')) {
            return false;
        }
        let name: Vec<u8> = bytes[at + pattern.len()..].iter().copied().take_while(|byte| is_name_byte(*byte)).collect();
        !name.is_empty() && !name.iter().all(u8::is_ascii_digit)
    })
}

/// `C:\Users\…`, sous ses trois écritures : barres inverses, barres inverses doublées (JSON, chaînes), barres obliques.
fn has_windows_user_path(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    [":\\users\\", ":\\\\users\\\\", ":/users/"].iter().any(|pattern| {
        lower.match_indices(pattern).any(|(at, _)| {
            at >= 1 && bytes[at - 1].is_ascii_alphabetic() && (at < 2 || !bytes[at - 2].is_ascii_alphanumeric())
        })
    })
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
}

/// « Bearer » suivi d’un long jeton écrit en dur ; `Bearer ${jeton}` n’en est pas un.
fn has_bearer_token(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    lower.match_indices("bearer ").any(|(at, pattern)| {
        bytes[at + pattern.len()..].iter().take_while(|byte| is_token_byte(**byte)).count() >= 20
    })
}

const SECRET_WORDS: [&str; 7] = ["password", "passwd", "secret", "token", "apikey", "api_key", "api-key"];

/// Champ dont le nom se termine par « password », « secret », « token »… et qui reçoit une longue valeur écrite en
/// dur, sans espace ni interpolation. Une description en clair ou une référence à une variable ne sont pas signalées.
fn has_literal_secret(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let skip_spaces = |mut index: usize| {
        while bytes.get(index).is_some_and(|byte| *byte == b' ' || *byte == b'\t') {
            index += 1;
        }
        index
    };
    SECRET_WORDS.iter().any(|word| {
        lower.match_indices(word).any(|(at, _)| {
            let mut index = at + word.len();
            // Le mot doit terminer le nom du champ : « tokenUrl » ou « secretName » désignent autre chose.
            if bytes.get(index).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_') {
                return false;
            }
            if matches!(bytes.get(index), Some(b'"' | b'\'')) {
                index += 1;
            }
            index = skip_spaces(index);
            if !matches!(bytes.get(index), Some(b':' | b'=')) {
                return false;
            }
            index += 1;
            // « == » compare et « => » déclare une fonction : aucune valeur n’est affectée.
            if matches!(bytes.get(index), Some(b'=' | b'>')) {
                return false;
            }
            index = skip_spaces(index);
            let Some(quote @ (b'"' | b'\'' | b'`')) = bytes.get(index).copied() else { return false };
            let rest = &bytes[index + 1..];
            let Some(end) = rest.iter().position(|byte| *byte == quote) else { return false };
            let value = &rest[..end];
            value.len() >= 12
                && !value.iter().any(u8::is_ascii_whitespace)
                && !value.windows(2).any(|pair| pair == b"${")
        })
    })
}

const TOKEN_PREFIXES: [&str; 8] = ["ghp_", "gho_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "sk-", "AKIA"];

/// Jeton d’un service connu, reconnaissable à son préfixe quel que soit l’endroit où il est écrit.
fn has_known_token(line: &str) -> bool {
    let bytes = line.as_bytes();
    TOKEN_PREFIXES.iter().any(|prefix| {
        line.match_indices(prefix).any(|(at, _)| {
            if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'_' | b'-')) {
                return false;
            }
            let token: Vec<u8> = bytes[at + prefix.len()..]
                .iter()
                .copied()
                .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                .collect();
            let minimum = if *prefix == "AKIA" { 16 } else { 20 };
            // Un chiffre au moins : écarte les noms de classes et d’identifiants à tirets (« sk-… »).
            token.len() >= minimum && token.iter().any(u8::is_ascii_digit)
        })
    })
}

/// Ce qu’une ligne contient et qui ne doit pas quitter le poste.
fn scan_line(line: &str, local_paths: &[String]) -> Vec<&'static str> {
    let mut found = Vec::new();
    if local_paths.iter().any(|path| line.contains(path.as_str())) {
        found.push(crate::i18n::fr("Chemin absolu de ce poste (dossier de l’espace de travail ou dossier personnel)."));
    } else if has_user_path(line) || has_windows_user_path(line) {
        found.push(crate::i18n::fr("Chemin absolu d’un poste (/Users/… ou C:\\Users\\…)."));
    }
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
        found.push(crate::i18n::fr("Clé privée (bloc PEM)."));
    }
    if has_bearer_token(line) {
        found.push(crate::i18n::fr("Jeton écrit en clair après « Bearer »."));
    } else if has_literal_secret(line) {
        found.push(crate::i18n::fr("Valeur écrite en clair dans un champ de mot de passe, de secret ou de jeton."));
    } else if has_known_token(line) {
        found.push(crate::i18n::fr("Jeton d’accès reconnaissable à son préfixe."));
    }
    found
}

/// Chemins de ce poste à ne jamais publier, sous les écritures qu’ils prennent dans du code ou du JSON.
fn local_paths(space: &Space) -> Vec<String> {
    let mut paths = BTreeSet::new();
    let mut add = |path: &Path| {
        let text = path.to_string_lossy().to_string();
        // Une racine (« / », « C:\ ») figurerait dans n’importe quel fichier.
        if text.len() >= 4 {
            paths.insert(text.replace('\\', "\\\\"));
            paths.insert(text.replace('\\', "/"));
            paths.insert(text);
        }
    };
    add(&space.root);
    if let Ok(canonical) = space.root.canonicalize() {
        add(&canonical);
    }
    if let Some(home) = crate::dispatch::home_dir() {
        add(&home);
    }
    paths.into_iter().collect()
}

/// Vérifie le module tel qu’il partirait : chaque fichier TypeScript compile, chaque page et fonction déclarée a
/// son fichier, et rien ne contient de chemin du poste ni de secret. `published_manifest` est le manifeste qui
/// sera réellement publié (sans origine) : c’est lui qui est examiné, pas celui de l’espace.
fn verify(space: &Space, manifest: &ModuleManifest, published_manifest: &str, notes: &str) -> Vec<Problem> {
    let dir = space.module_dir(&manifest.id);
    let paths = local_paths(space);
    let mut problems = Vec::new();

    for page in &manifest.pages {
        if page.agent.is_some() {
            // Page agent : pas de TSX, sa déclaration part avec le manifeste.
            let exists = |owner: &str, name: &str| space.module(owner).is_ok_and(|other| other.functions.iter().any(|function| function.id == name));
            for message in crate::agent_pages::problems(manifest, page, &exists) {
                problems.push(Problem { file: "module.json".into(), line: None, column: None, message: format!("Page « {} » : {message}", page.title) });
            }
            continue;
        }
        let file = format!("pages/{}.tsx", page.id);
        if !dir.join(&file).is_file() {
            let message = crate::i18n::fr(format!("La page « {} » est déclarée mais son fichier n’existe pas.", page.title));
            problems.push(Problem { file, line: None, column: None, message });
        }
    }
    for function in &manifest.functions {
        // Fonction du skill : son script est dans le dossier du skill, et part avec lui.
        if let Some(path) = crate::skill_modules::function_file(manifest, &function.id) {
            if !path.is_file() {
                let message = crate::i18n::fr(format!("La fonction « {} » du skill est déclarée mais son fichier n’existe pas.", function.id));
                problems.push(Problem { file: path.to_string_lossy().to_string(), line: None, column: None, message });
            }
            continue;
        }
        let file = format!("functions/{}", function.file_name());
        if !dir.join(&file).is_file() {
            let message = crate::i18n::fr(format!("La fonction « {} » est déclarée mais son fichier n’existe pas.", function.id));
            problems.push(Problem { file, line: None, column: None, message });
        }
    }

    // Librairies (`vendor/`) : du code tiers téléchargé par Alfred, vérifié par son empreinte plutôt que ligne à ligne.
    let libraries = crate::libraries::entries(&dir);
    for file in crate::libraries::altered_files(&dir) {
        problems.push(Problem {
            file: format!("{}/{file}", crate::libraries::DIR),
            line: None,
            column: None,
            message: crate::i18n::fr("Fichier de librairie modifié ou absent : réinstaller les librairies du module.").to_string(),
        });
    }
    // Fichiers du module, puis ceux du skill qui partira avec lui (`.skill/<nom>/`) : la copie livrée qu’un module
    // installé garde encore est remplacée par celle de l’espace.
    let bundle = format!("{}/", crate::skill_modules::BUNDLE_DIR);
    let mut files: Vec<(String, PathBuf)> =
        list_files(&dir).into_iter().filter(|file| !file.starts_with(&bundle)).map(|file| (file.clone(), dir.join(file))).collect();
    if let Some(skill) = manifest.skill.as_deref().and_then(|name| crate::skill_modules::skill_dir(&space.root, name)) {
        let name = manifest.skill.clone().unwrap_or_default();
        files.extend(list_files(&skill).into_iter().map(|file| (format!("{bundle}{name}/{file}"), skill.join(file))));
    }
    for (file, path) in files {
        if file.starts_with(&format!("{}/", crate::libraries::DIR)) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            problems.push(Problem { file, line: None, column: None, message: "Fichier illisible.".to_string() });
            continue;
        };
        // Fichier binaire (image, police) : rien à lire ligne à ligne.
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if file.ends_with(".ts") || file.ends_with(".tsx") {
            for diagnostic in transpile::transpile_in(&text, &file, usize::MAX, &libraries).err().unwrap_or_default() {
                problems.push(Problem {
                    file: file.clone(),
                    line: diagnostic.line,
                    column: diagnostic.column,
                    message: crate::i18n::fr(format!("Ne compile pas : {}", diagnostic.message)),
                });
            }
        }
        let is_manifest = file == MODULE_FILE;
        let scanned = if is_manifest { published_manifest } else { &*text };
        for (index, line) in scanned.lines().enumerate() {
            for message in scan_line(line, &paths) {
                // Le manifeste publié n’a pas les mêmes lignes que celui de l’espace : on y retrouve la ligne fautive.
                let line_number = if is_manifest {
                    text.lines().position(|local| local.trim() == line.trim()).map(|position| position as u32 + 1)
                } else {
                    Some(index as u32 + 1)
                };
                problems.push(Problem { file: file.clone(), line: line_number, column: None, message: message.to_string() });
            }
        }
    }

    for (index, line) in notes.lines().enumerate() {
        for message in scan_line(line, &paths) {
            problems.push(Problem {
                file: crate::i18n::tr("Notes de version"),
                line: Some(index as u32 + 1),
                column: None,
                message: message.to_string(),
            });
        }
    }
    problems
}

/// Le distant a avancé depuis le dernier rafraîchissement : le push est refusé, mais il suffit de se réaligner.
pub(crate) fn remote_advanced(error: &AppError) -> bool {
    let stderr = stderr_of(error);
    stderr.contains("[rejected]") || stderr.contains("fetch first") || stderr.contains("non-fast-forward")
}

/// Ce qui part dans le marketplace pour une publication.
struct Release<'a> {
    /// Racine de l’espace : le skill du module y est lu.
    space_root: &'a Path,
    /// Dossier du module dans l’espace.
    source: &'a Path,
    id: &'a str,
    name: &'a str,
    version: [u64; 3],
    /// Manifeste publié : sans origine, à la nouvelle version.
    manifest: &'a str,
    notes: &'a str,
}

/// Journal des versions sans les entrées que `keep` écarte ; le texte avant la première entrée est gardé tel quel.
fn changelog_without(text: &str, keep: impl Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut kept = true;
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            kept = keep(title.split_whitespace().next().unwrap_or_default().trim_start_matches('v'));
        }
        if kept {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Journal des versions publié avec `version` : celui du marketplace (à la première publication, celui du module),
/// sans les entrées de `version` ou au-delà que le module tenait en attente (elles ont rempli les notes), et la
/// nouvelle entrée en tête.
fn release_changelog(marketplace_history: Option<String>, local_history: &str, version: &str, notes: &str) -> String {
    let history = marketplace_history.unwrap_or_else(|| local_history.to_string());
    let history = changelog_without(&history, |entry| is_newer(version, entry));
    with_new_entry(&history, version, notes)
}

/// Écrit la publication dans le clone (déjà aligné sur le distant), la commite et la pousse. Si le distant a
/// avancé entre-temps, le clone est réaligné et la publication rejouée une fois par-dessus. Rend le commit et le
/// journal des versions publié. `before_push` n’existe que pour reproduire cette course dans les tests.
fn publish_into_clone(clone: &Path, release: &Release<'_>, before_push: &mut dyn FnMut()) -> AppResult<(String, String)> {
    let version = format_version(release.version);
    for attempt in 0..2 {
        let target = clone.join(release.id);
        if let Ok(published) = catalog_manifest(clone, release.id) {
            if parse_version(&published.version).is_some_and(|published| release.version <= published) {
                return Err(AppError::new(format!(
                    "La version {version} n’est pas publiable : le marketplace propose déjà la v{}. Choisir un numéro strictement supérieur.",
                    published.version
                )));
            }
        }
        let local_history = fs::read_to_string(release.source.join(CHANGELOG)).unwrap_or_default();
        let changelog = release_changelog(fs::read_to_string(target.join(CHANGELOG)).ok(), &local_history, &version, release.notes);
        remove_tree(&target)?;
        copy_tree(release.source, &target)?;
        fs::write(target.join(MODULE_FILE), release.manifest)?;
        fs::write(target.join(CHANGELOG), &changelog)?;
        // Le skill sur lequel le module s’appuie part avec lui (`.skill/<nom>/`).
        crate::skill_modules::bundle(release.space_root, &target)?;
        let commit = commit_clone(clone, &format!("Publication du module {} v{version}", release.name))?
            .ok_or_else(|| AppError::new("Rien à publier : le marketplace contient déjà exactement ce contenu."))?;

        before_push();
        let branch = remote_branch(clone)
            .or_else(|| git::run(clone, &["symbolic-ref", "-q", "--short", "HEAD"]).ok())
            .unwrap_or_else(|| "main".to_string());
        match remote_git(clone, &["push", "--quiet", "origin", &format!("HEAD:refs/heads/{branch}")]) {
            Ok(_) => return Ok((commit, changelog)),
            Err(error) if attempt == 0 && remote_advanced(&error) => fetch_and_align(clone)?,
            Err(error) if remote_advanced(&error) => {
                return Err(AppError::with_detail(
                    "Le marketplace a reçu d’autres publications pendant l’envoi. Réessayer.",
                    json!({ "stderr": stderr_of(&error) }),
                ))
            }
            Err(error) => return Err(explain_remote(error, "publication")),
        }
    }
    Err(AppError::new("La publication n’a pas abouti."))
}

fn publish(state: &AppState, module_id: &str, marketplace_id: &str, version: &str, notes: &str) -> AppResult<Value> {
    let space = state.space()?;
    let manifest = space.module(module_id)?;
    let name = display_name(&manifest).to_string();
    if manifest.read_only() {
        return Err(AppError::new(format!(
            "Le module « {name} » est importé d’un marketplace et en lecture seule : autoriser d’abord sa modification sur place (« Modifier sur place… » dans sa fiche), puis publier une version supérieure."
        )));
    }
    let wanted = parse_version(version)
        .ok_or_else(|| AppError::new(format!("Numéro de version invalide : « {version} ». Utiliser la forme 1.2.3.")))?;
    let version = format_version(wanted);
    let marketplace = find(state, marketplace_id)?;

    let source = space.module_dir(module_id);
    let mut local_map = read_manifest_map(&source)?;
    // Une dépendance sans version minimale part avec celle présente ici : qui importe le module reçoit une version
    // de la même majeure, celle avec laquelle il a été testé.
    let pinned_requires = pin_requirements(&space, &manifest);
    if let Some(requires) = &pinned_requires {
        local_map.insert("requires".to_string(), requires.clone());
    }
    let mut published = local_map.clone();
    // Ancien format : l’origine et les publications décrivent ce poste, pas le module ; elles ne se publient pas.
    published.remove("origin");
    published.remove("published");
    published.insert("id".to_string(), json!(module_id));
    published.insert("version".to_string(), json!(version));
    let mut published_manifest = serde_json::to_string_pretty(&Value::Object(published))?;
    published_manifest.push('\n');

    let problems = verify(&space, &manifest, &published_manifest, notes);
    if !problems.is_empty() {
        let count = problems.len();
        return Err(AppError::with_detail(
            // Deux messages et pas un « s » ajouté : chaque langue a sa règle du pluriel (`i18n`).
            if count > 1 {
                format!("Publication bloquée : {count} problèmes à corriger avant de partager ce module.")
            } else {
                "Publication bloquée : un problème à corriger avant de partager ce module.".to_string()
            },
            json!({ "problems": translated_problems(&problems) }),
        ));
    }

    let clone = clone_dir(state, &marketplace.id);
    fresh(state, &marketplace, crate::i18n::fr("Publication"))?;
    // Qui installe le module doit pouvoir installer ses dépendances depuis le même marketplace.
    let requires: Vec<space::Requirement> = match &pinned_requires {
        Some(requires) => serde_json::from_value(requires.clone()).unwrap_or_else(|_| manifest.requires.clone()),
        None => manifest.requires.clone(),
    };
    let missing: Vec<Problem> = requires
        .iter()
        .filter(|requirement| {
            requirement.module != module_id
                && !catalog_manifest(&clone, &requirement.module).is_ok_and(|found| requirement.accepts(&found.version))
        })
        .map(|requirement| Problem {
            file: MODULE_FILE.to_string(),
            line: None,
            column: None,
            message: crate::i18n::fr(format!(
                "Dépendance {} absente du marketplace « {} » (ou en version trop ancienne) : la publier d’abord.",
                requirement.describe(),
                marketplace.name
            )),
        })
        .collect();
    if !missing.is_empty() {
        let count = missing.len();
        return Err(AppError::with_detail(
            if count > 1 {
                format!("Publication bloquée : {count} dépendances à publier d’abord.")
            } else {
                "Publication bloquée : une dépendance à publier d’abord.".to_string()
            },
            json!({ "problems": translated_problems(&missing) }),
        ));
    }
    let release =
        Release { space_root: &space.root, source: &source, id: module_id, name: &name, version: wanted, manifest: &published_manifest, notes };
    let (commit, changelog) = match publish_into_clone(&clone, &release, &mut || {}) {
        Ok(published) => published,
        Err(error) => {
            // Rien ne doit rester dans le clone d’une publication qui n’est pas partie.
            let _ = align(&clone);
            return Err(error);
        }
    };

    // Le module local devient exactement ce qui est parti (manifeste à la nouvelle version, journal des versions) :
    // la prochaine publication proposera la suivante, et son empreinte dit s’il a changé depuis.
    fs::write(source.join(MODULE_FILE), &published_manifest)?;
    fs::write(source.join(CHANGELOG), &changelog)?;
    let fingerprint = module_lock::dir_fingerprint(&source);
    let imported_here =
        manifest.origin.clone().filter(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url));
    module_lock::update(&space.root, |lock| {
        let entry = lock.modules.entry(module_id.to_string()).or_default();
        match imported_here {
            // Module importé, modifié sur place puis republié sur son marketplace : il en suit de nouveau la version
            // publiée, sans changement en attente, et redevient en lecture seule.
            Some(mut origin) => {
                origin.version = version.clone();
                origin.commit = commit.clone();
                origin.edited = false;
                origin.fingerprint = fingerprint.clone();
                entry.origin = Some(origin);
            }
            // L’espace de travail sait que ce module est le sien, publié.
            None => {
                entry.published.retain(|publication| !same_url(&publication.marketplace, &marketplace.url));
                entry.published.push(space::Publication {
                    marketplace: marketplace.url.clone(),
                    version: version.clone(),
                    commit: commit.clone(),
                    fingerprint: fingerprint.clone(),
                });
            }
        }
    })?;
    // Le seul commit d’Alfred dans l’espace : le fichier verrouillé, rien d’autre, pour que l’équipe sache quelle
    // version est publiée.
    let message = crate::i18n::fr(format!("Publication du module {name} v{version} sur {}", marketplace.name));
    git::commit_path(&space.root, module_lock::LOCK_FILE, &message)?;
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "version": version, "commit": commit }))
}

/// Modules développés dans l’espace de travail et publiés : sur quel marketplace, en quelle version, et s’ils ont
/// changé depuis.
pub(crate) fn publications(state: &AppState) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(json!([])) };
    let marketplaces = load(state)?;
    let mut entries = Vec::new();
    for module_id in space.module_ids() {
        let Ok(manifest) = space.module(&module_id) else { continue };
        if manifest.read_only() {
            continue;
        }
        for publication in &manifest.published {
            let marketplace = marketplaces.iter().find(|candidate| same_url(&candidate.url, &publication.marketplace));
            entries.push(json!({
                "module": module_id,
                "marketplace": marketplace.map(|marketplace| marketplace.id.clone()),
                "marketplaceName": marketplace.map(|marketplace| marketplace.name.clone()),
                "source": publication.marketplace,
                "version": publication.version,
                "modified": changed_since_publication(&space, &module_id, publication),
            }));
        }
    }
    Ok(Value::Array(entries))
}

/// `requires` du manifeste où chaque dépendance sans version minimale reçoit celle présente dans l’espace de
/// travail ; `None` quand il n’y a rien à compléter.
fn pin_requirements(space: &Space, manifest: &ModuleManifest) -> Option<Value> {
    let mut changed = false;
    let requires: Vec<space::Requirement> = manifest
        .requires
        .iter()
        .map(|requirement| {
            let mut requirement = requirement.clone();
            if requirement.min_version.as_deref().is_none_or(|min| min.trim().is_empty()) {
                if let Ok(local) = space.module(&requirement.module) {
                    if parse_version(&local.version).is_some() {
                        requirement.min_version = Some(local.version);
                        changed = true;
                    }
                }
            }
            requirement
        })
        .collect();
    if changed {
        serde_json::to_value(requires).ok()
    } else {
        None
    }
}

/// Ce qu’il faut savoir pour publier un module sur un marketplace : version proposée (la version locale pour une
/// première publication, sinon le correctif suivant la plus haute des versions locale et publiée), notes pré-remplies
/// avec les entrées de son `CHANGELOG.md` plus récentes que la version publiée, et fichiers changés depuis la
/// dernière publication (`null` si inconnus ou jamais publié).
fn publish_info(state: &AppState, space: &Space, manifest: &ModuleManifest, marketplace: &Marketplace) -> Value {
    let clone = clone_dir(state, &marketplace.id);
    let module_id = manifest.id.as_str();
    let local = parse_version(&manifest.version);
    let published = catalog_manifest(&clone, module_id).ok().map(|published| published.version);
    let version = match published.as_deref().map(parse_version) {
        None => local.unwrap_or([0, 1, 0]),
        Some(published) => {
            let highest = local.max(published).unwrap_or([0, 1, 0]);
            [highest[0], highest[1], highest[2] + 1]
        }
    };
    // Dernière publication d’ici sur ce marketplace : celle du module développé ici, ou l’origine d’un module importé
    // de ce marketplace et modifié sur place.
    let last = manifest
        .published
        .iter()
        .find(|publication| same_url(&publication.marketplace, &marketplace.url))
        .map(|publication| (publication.commit.clone(), changed_since_publication(space, module_id, publication)))
        .or_else(|| {
            manifest
                .origin
                .as_ref()
                .filter(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url))
                .map(|origin| (origin.commit.clone(), locally_modified(space, module_id, origin)))
        });
    let changed_files = last
        .as_ref()
        .and_then(|(commit, _)| changed_files_since(state, space, module_id, &marketplace.url, commit));
    let requires: Vec<&str> = manifest.requires.iter().map(|requirement| requirement.module.as_str()).collect();
    json!({
        "module": module_id,
        "name": display_name(manifest),
        "local": manifest.version,
        "published": published,
        "version": format_version(version),
        "notes": notes_since(&space.module_dir(module_id), published.as_deref()),
        "changedFiles": changed_files,
        "modified": last.as_ref().is_none_or(|(_, modified)| *modified),
        "publishedHere": last.is_some(),
        "requires": requires,
    })
}

fn suggest_version(state: &AppState, module_id: &str, marketplace_id: &str, fresh: bool) -> AppResult<Value> {
    let space = state.space()?;
    let manifest = space.module(module_id)?;
    let marketplace = find(state, marketplace_id)?;
    if fresh {
        // Sans réseau, la proposition repose sur le dernier état connu ; la publication revérifiera.
        let _ = sync_clone(&clone_dir(state, &marketplace.id), &marketplace.url);
    }
    Ok(publish_info(state, &space, &manifest, &marketplace))
}

/// Modules de l’espace de travail publiables sur un marketplace, dans l’ordre où les publier : chaque dépendance
/// avant les modules qui s’en servent. `stale` dit pourquoi le marketplace n’a pas pu être rafraîchi.
fn publish_plan(state: &AppState, marketplace_id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let marketplace = find(state, marketplace_id)?;
    let stale = refresh(state, Some(&marketplace.id)).err().map(|error| error.message);
    let manifests: Vec<ModuleManifest> = space
        .module_ids()
        .into_iter()
        .filter(|id| id != crate::kept_scripts::PERSONAL_MODULE)
        .filter_map(|id| space.module(&id).ok())
        .filter(|manifest| !manifest.read_only())
        .collect();
    let ids: BTreeSet<String> = manifests.iter().map(|manifest| manifest.id.clone()).collect();
    let mut ordered: Vec<&ModuleManifest> = Vec::new();
    fn visit<'a>(
        manifest: &'a ModuleManifest,
        all: &'a [ModuleManifest],
        ids: &BTreeSet<String>,
        ordered: &mut Vec<&'a ModuleManifest>,
        path: &mut Vec<String>,
    ) {
        if ordered.iter().any(|done| done.id == manifest.id) || path.contains(&manifest.id) {
            return;
        }
        path.push(manifest.id.clone());
        for requirement in manifest.requires.iter().filter(|requirement| ids.contains(&requirement.module)) {
            if let Some(dependency) = all.iter().find(|candidate| candidate.id == requirement.module) {
                visit(dependency, all, ids, ordered, path);
            }
        }
        path.pop();
        ordered.push(manifest);
    }
    for manifest in &manifests {
        visit(manifest, &manifests, &ids, &mut ordered, &mut Vec::new());
    }
    let modules: Vec<Value> = ordered.into_iter().map(|manifest| publish_info(state, &space, manifest, &marketplace)).collect();
    Ok(json!({ "modules": modules, "stale": stale }))
}

/// Ancien format, à l’ouverture d’un espace : l’origine et les publications quittent chaque `module.json` pour
/// `alfred.lock.json`, sans commit. L’empreinte d’un import est celle du dossier du marketplace au commit installé,
/// lue dans son clone quand il est là : une retouche faite avant la migration reste visible.
pub fn migrate_space(state: &AppState, space: &Space) -> usize {
    let marketplaces = load(state).unwrap_or_default();
    let mut migrated = 0;
    for module_id in space.module_ids() {
        let reference = |url: &str, commit: &str| {
            let marketplace = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, url))?;
            tree_files(&clone_dir(state, &marketplace.id), commit, &module_id)
        };
        match module_lock::migrate_module(&space.root, &module_id, &reference) {
            Ok(true) => migrated += 1,
            Ok(false) => {}
            Err(error) => log::error!("module « {module_id} » : origine non migrée vers alfred.lock.json ({})", error.message),
        }
    }
    migrated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::{ClientNeed, FunctionDecl, PlaceTarget};

    const PAGE: &str = "import { Page, PageSection } from \"socle-ui\";\nexport default function Vue() {\n  return <Page><PageSection title=\"Bonjour\" /></Page>;\n}\n";

    /// Un fichier encore tenu (violation de partage sous Windows) est réessayé ; une autre erreur ne l’est pas.
    #[test]
    fn a_briefly_locked_folder_is_retried() {
        let sharing_violation = |error: &std::io::Error| error.raw_os_error() == Some(32);
        let mut calls = 0;
        let result = retrying(sharing_violation, || {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from_raw_os_error(32))
            } else {
                Ok(calls)
            }
        });
        assert_eq!(result.unwrap(), 3);
        let mut calls = 0;
        let result: std::io::Result<()> = retrying(sharing_violation, || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        });
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }

    /// Skill « bonjour » dans un espace, et un module sans page qui s’appuie sur lui.
    fn skill_module(space: &Space, version: &str) {
        let dir = space.root.join(crate::skills::SKILLS_DIR).join("bonjour");
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("SKILL.md"), "---\nname: bonjour\ndescription: Salue.\n---\n# Bonjour\n").unwrap();
        fs::write(dir.join("scripts/saluer.py"), format!("print('{version}')\n")).unwrap();
        fs::write(
            dir.join(crate::skill_modules::SKILL_MANIFEST),
            "{\"functions\":[{\"id\":\"saluer\",\"runtime\":\"python\",\"effect\":\"read\"}]}",
        )
        .unwrap();
        if !space.module_dir("bonjour").exists() {
            crate::skill_modules::create_module(space, "bonjour").unwrap();
        }
        git::commit_all(&space.root, "Skill bonjour").unwrap();
    }

    fn skill_file(space: &Space) -> String {
        fs::read_to_string(space.root.join("skills/bonjour/scripts/saluer.py")).unwrap_or_default()
    }

    fn skill_warning(space: &Space) -> Option<String> {
        crate::skill_modules::bundle_warning(space, "bonjour")
    }

    /// Un module publié emporte une copie de son skill (`<module>/.skill/<nom>/`). À l’installation, Alfred la pose
    /// dans `skills/<nom>/` ; un skill de ce nom déjà là est gardé tel quel, avec un avertissement ; à la mise à
    /// jour, un skill resté tel que livré suit la nouvelle version, un skill changé sur place est gardé.
    #[tokio::test]
    async fn a_published_module_carries_its_skill() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        skill_module(&author_space, "v1");
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |version: &'static str| {
            let author = author.clone();
            async move {
                call(&author, "marketplace.publish", json!({ "module": "bonjour", "marketplace": "equipe", "version": version, "notes": "" })).await
            }
        };
        publish("1.0.0").await.unwrap();
        let clone = clone_dir(&author, "equipe");
        assert_eq!(fs::read_to_string(clone.join("bonjour/.skill/bonjour/scripts/saluer.py")).unwrap(), "print('v1')\n");
        assert!(clone.join("bonjour/.skill/bonjour/SKILL.md").is_file());
        assert!(!author_space.module_dir("bonjour").join(".skill").exists(), "le module local ne change pas");
        let source: Value = serde_json::from_str(&fs::read_to_string(clone.join("bonjour/.skill/source.json")).unwrap()).unwrap();
        assert_eq!(source["origin"], "space", "{source}");
        assert!(source["commit"].as_str().is_some_and(|commit| commit.len() >= 7), "{source}");

        // Poste B, sans ce skill : il est posé avec le module, inactif, sans avertissement.
        let (reader, reader_space) = desk(root.path(), "lecteur");
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
        call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "bonjour" })).await.unwrap();
        assert_eq!(skill_file(&reader_space), "print('v1')\n");
        assert_eq!(reader_space.module("bonjour").unwrap().functions[0].id, "saluer");
        assert_eq!(skill_warning(&reader_space), None);
        assert!(crate::skill_modules::problems(&reader_space.module("bonjour").unwrap()).is_empty());
        // Le catalogue dit le skill que livre le module, et la liste des skills, le module qui l’a livré.
        let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
        assert!(catalog.to_string().contains("\"skill\":\"bonjour\""), "{catalog}");
        let listed = crate::skills::space_skills(&reader_space).unwrap();
        assert_eq!(listed.iter().find(|skill| skill.name == "bonjour").unwrap().delivered_by.as_deref(), Some("bonjour"));
        // La fiche du module dit d’où vient le skill, tel que l’auteur l’a publié ; `source.json` ne va pas dans skills/.
        let overview = crate::modules_overview::overview(&reader).unwrap();
        let row = overview["modules"].as_array().unwrap().iter().find(|row| row["module"] == "bonjour").unwrap().clone();
        assert!(row["skill"]["source"].as_str().unwrap().starts_with("Skill de l’espace de l’auteur, commit "), "{row}");
        assert!(!reader_space.root.join("skills/bonjour/source.json").exists());

        // Poste C, avec son propre skill « bonjour » : gardé tel quel, et la fiche du module le dit.
        let (other, other_space) = desk(root.path(), "autre");
        let own = other_space.root.join("skills/bonjour");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("SKILL.md"), "---\nname: bonjour\ndescription: Le mien.\n---\n").unwrap();
        call(&other, "marketplace.add", json!({ "url": remote })).await.unwrap();
        call(&other, "marketplace.install", json!({ "marketplace": "marketplace", "module": "bonjour" })).await.unwrap();
        assert!(fs::read_to_string(own.join("SKILL.md")).unwrap().contains("Le mien"));
        assert!(!own.join("scripts").exists());
        let warning = skill_warning(&other_space).unwrap();
        assert!(warning.contains("gardé tel quel"), "{warning}");
        let listed = crate::skills::space_skills(&other_space).unwrap();
        assert_eq!(listed.iter().find(|skill| skill.name == "bonjour").unwrap().delivered_by, None, "le sien, pas celui du module");
        let overview = crate::modules_overview::overview(&other).unwrap();
        let row = overview["modules"].as_array().unwrap().iter().find(|row| row["module"] == "bonjour").unwrap().clone();
        assert_eq!(row["skill"]["name"], "bonjour");
        assert!(row["skill"]["problems"].to_string().contains("gardé tel quel"), "{row}");

        // Nouvelle version du skill, publiée avec le module.
        skill_module(&author_space, "v2");
        publish("1.1.0").await.unwrap();
        // B n’a pas touché au skill : il suit la mise à jour.
        call(&reader, "marketplace.update", json!({ "module": "bonjour" })).await.unwrap();
        assert_eq!(skill_file(&reader_space), "print('v2')\n");
        assert_eq!(skill_warning(&reader_space), None);
        // C garde le sien.
        call(&other, "marketplace.update", json!({ "module": "bonjour" })).await.unwrap();
        assert!(fs::read_to_string(own.join("SKILL.md")).unwrap().contains("Le mien"));
        assert!(skill_warning(&other_space).is_some());
        // B change son skill sur place : la version suivante ne l’écrase pas.
        fs::write(reader_space.root.join("skills/bonjour/scripts/saluer.py"), "print('à moi')\n").unwrap();
        skill_module(&author_space, "v3");
        publish("1.2.0").await.unwrap();
        call(&reader, "marketplace.update", json!({ "module": "bonjour" })).await.unwrap();
        assert_eq!(skill_file(&reader_space), "print('à moi')\n");
        assert!(skill_warning(&reader_space).is_some());

        // Sans son skill dans l’espace, le module ne part pas.
        fs::remove_dir_all(author_space.root.join("skills/bonjour")).unwrap();
        let refused = publish("1.3.0").await.unwrap_err();
        assert!(refused.message.contains("introuvable"), "{}", refused.message);
    }

    /// Le skill d’un module peut venir d’APM (lu dans `.alfred/apm/.agents/skills/`) : il part avec le module, et le
    /// collègue reçoit exactement cette copie, avec son paquet, sa version et son commit. Un skill du poste ne part
    /// pas : il s’importe d’abord dans l’espace.
    #[tokio::test]
    async fn a_module_carries_its_apm_skill_but_not_a_skill_of_the_desk() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        skill_module(&author_space, "apm-v1");
        // Le skill passe d’APM : skills/bonjour/ devient .alfred/apm/.agents/skills/bonjour/, noté au verrou d’APM.
        let apm = author_space.local_dir().join("apm");
        let apm_skill = apm.join(".agents/skills/bonjour");
        fs::create_dir_all(apm_skill.parent().unwrap()).unwrap();
        fs::rename(author_space.root.join("skills/bonjour"), &apm_skill).unwrap();
        let lock = json!({ "lockfile_version": "4", "dependencies": [{
            "repo_url": "acme/skills", "resolved_commit": "abcdef1234567890", "resolved_ref": "^1.2.0", "constraint": "^1.2.0",
            "resolved_tag": "v1.2.0", "version": "1.2.0", "deployed_files": [".agents/skills/bonjour", ".agents/skills/bonjour/SKILL.md"],
        }] });
        fs::write(apm.join("apm.lock.yaml"), lock.to_string()).unwrap();
        git::commit_all(&author_space.root, "Skill par APM").unwrap();
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |version: &'static str| {
            let author = author.clone();
            async move {
                call(&author, "marketplace.publish", json!({ "module": "bonjour", "marketplace": "equipe", "version": version, "notes": "" })).await
            }
        };
        publish("1.0.0").await.unwrap();
        let clone = clone_dir(&author, "equipe");
        assert_eq!(fs::read_to_string(clone.join("bonjour/.skill/bonjour/scripts/saluer.py")).unwrap(), "print('apm-v1')\n");
        let source: Value = serde_json::from_str(&fs::read_to_string(clone.join("bonjour/.skill/source.json")).unwrap()).unwrap();
        assert_eq!((source["origin"].as_str(), source["version"].as_str(), source["tag"].as_str()), (Some("apm"), Some("1.2.0"), Some("v1.2.0")), "{source}");
        assert_eq!(source["fingerprint"], json!(module_lock::dir_fingerprint(&apm_skill)));

        // Le collègue reçoit cette copie exacte, et la fiche du module dit son origine.
        let (reader, reader_space) = desk(root.path(), "lecteur");
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
        call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "bonjour" })).await.unwrap();
        assert_eq!(skill_file(&reader_space), "print('apm-v1')\n");
        assert_eq!(module_lock::dir_fingerprint(&reader_space.root.join("skills/bonjour")), module_lock::dir_fingerprint(&apm_skill));
        assert_eq!(reader_space.module("bonjour").unwrap().functions[0].id, "saluer");
        let overview = crate::modules_overview::overview(&reader).unwrap();
        let row = overview["modules"].as_array().unwrap().iter().find(|row| row["module"] == "bonjour").unwrap().clone();
        assert_eq!(row["skill"]["source"], "APM · acme/skills 1.2.0, commit abcdef1", "{row}");

        // Un skill du poste (dossier d’un harnais, ici celui du projet) : refusé, avec le moyen de le faire partir.
        fs::remove_dir_all(&apm).unwrap();
        let desk_skill = author_space.root.join(".claude/skills/bonjour");
        fs::create_dir_all(&desk_skill).unwrap();
        fs::write(desk_skill.join("SKILL.md"), "---\nname: bonjour\ndescription: Du poste.\n---\n").unwrap();
        let refused = publish("1.1.0").await.unwrap_err();
        assert!(refused.message.contains("sur le poste") && refused.message.contains("importez-le"), "{}", refused.message);
    }

    /// La pose du skill fait partie de l’opération tout ou rien : si elle échoue, le module n’est pas posé non plus
    /// et `skills/` n’a rien reçu.
    #[cfg(unix)]
    #[test]
    fn an_install_whose_skill_fails_leaves_nothing() {
        let root = tempfile::tempdir().unwrap();
        let (state, space) = desk(root.path(), "poste");
        let source = root.path().join("catalogue").join("bonjour");
        fs::create_dir_all(source.join(".skill/bonjour/scripts")).unwrap();
        fs::write(source.join(MODULE_FILE), "{\"name\":\"bonjour\",\"version\":\"1.0.0\",\"skill\":\"bonjour\"}\n").unwrap();
        fs::write(source.join(".skill/bonjour/SKILL.md"), "---\nname: bonjour\n---\n").unwrap();
        fs::write(source.join(".skill/bonjour/scripts/saluer.py"), "print(1)\n").unwrap();
        let placements = [Placement { id: "bonjour".into(), source: source.clone() }];
        let record = |lock: &mut Lock, fingerprints: &BTreeMap<String, String>| {
            lock.modules.entry("bonjour".into()).or_default().origin =
                Some(Origin { version: "1.0.0".into(), fingerprint: fingerprints["bonjour"].clone(), ..Origin::default() });
        };
        let skills = space.root.join(crate::skills::SKILLS_DIR);
        fs::create_dir_all(&skills).unwrap();
        // `skills/` en lecture seule tient lieu de dossier verrouillé.
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&skills, fs::Permissions::from_mode(0o555)).unwrap();
            let refused = replace_modules(&state, &space, &placements, &[], record, &mut |_| {});
            fs::set_permissions(&skills, fs::Permissions::from_mode(0o755)).unwrap();
            let error = refused.unwrap_err();
            assert!(error.message.contains("skill « bonjour »"), "{}", error.message);
            assert!(!space.module_dir("bonjour").exists(), "le module n’est pas posé");
            assert!(!skills.join("bonjour").exists());
            assert!(!space.root.join(module_lock::LOCK_FILE).exists(), "le fichier verrouillé n’est pas écrit");
            assert_eq!(fs::read_dir(space.local_dir().join("tmp")).map(|entries| entries.count()).unwrap_or(0), 0);
            // Libre, l’installation passe : module et skill.
            replace_modules(&state, &space, &placements, &[], record, &mut |_| {}).unwrap();
            assert!(skills.join("bonjour/scripts/saluer.py").is_file());
            assert!(space.module_dir("bonjour").join(".skill/bonjour/SKILL.md").is_file());
        }
    }

    /// Un module qui ne peut pas être déplacé (sous Windows : un fichier encore ouvert) reste entier : la mise à jour
    /// échoue sans rien retirer, au lieu de laisser un dossier sans `module.json`, absent du menu et impossible à
    /// réimporter. Ici, le dossier `modules` en lecture seule tient lieu de fichier verrouillé.
    #[cfg(unix)]
    #[test]
    fn a_module_that_cannot_move_is_left_whole() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let (state, space) = desk(root.path(), "poste");
        let installed = space.module_dir("jenkins");
        fs::create_dir_all(installed.join("pages")).unwrap();
        fs::write(installed.join(MODULE_FILE), "{\"name\":\"Jenkins\",\"version\":\"2.0.3\"}\n").unwrap();
        fs::write(installed.join("pages").join("echecs.tsx"), PAGE).unwrap();
        let source = root.path().join("catalogue").join("jenkins");
        fs::create_dir_all(source.join("pages")).unwrap();
        fs::write(source.join(MODULE_FILE), "{\"name\":\"Jenkins\",\"version\":\"2.2.1\"}\n").unwrap();
        fs::write(source.join("pages").join("echecs.tsx"), PAGE).unwrap();
        let placements = [Placement { id: "jenkins".into(), source: source.clone() }];
        let record = |lock: &mut Lock, fingerprints: &BTreeMap<String, String>| {
            lock.modules.entry("jenkins".into()).or_default().origin =
                Some(Origin { version: "2.2.1".into(), fingerprint: fingerprints["jenkins"].clone(), ..Origin::default() });
        };

        let modules = space.modules_dir();
        fs::set_permissions(&modules, fs::Permissions::from_mode(0o555)).unwrap();
        let refused = replace_modules(&state, &space, &placements, &[], record, &mut |_| {});
        fs::set_permissions(&modules, fs::Permissions::from_mode(0o755)).unwrap();
        let error = refused.unwrap_err();
        assert!(error.message.contains("en cours d’utilisation"), "{}", error.message);
        assert!(fs::read_to_string(installed.join(MODULE_FILE)).unwrap().contains("2.0.3"));
        assert!(installed.join("pages").join("echecs.tsx").is_file());
        let leftovers = fs::read_dir(space.local_dir().join("tmp")).map(|entries| entries.count()).unwrap_or(0);
        assert_eq!(leftovers, 0, "rien ne doit rester de la tentative");
        assert!(!space.root.join(module_lock::LOCK_FILE).exists(), "le fichier verrouillé n’est pas écrit");

        // Une fois le module libre, le remplacement passe et ne laisse pas l’ancienne version de côté.
        replace_modules(&state, &space, &placements, &[], record, &mut |_| {}).unwrap();
        assert_eq!(fs::read_to_string(installed.join(MODULE_FILE)).unwrap(), fs::read_to_string(source.join(MODULE_FILE)).unwrap());
        assert_eq!(fs::read_dir(space.local_dir().join("tmp")).unwrap().count(), 0);
        let origin = space.module("jenkins").unwrap().origin.unwrap();
        assert_eq!((origin.version.as_str(), origin.fingerprint.clone()), ("2.2.1", module_lock::dir_fingerprint(&installed)));
    }

    /// Une mise à jour avec sa dépendance réussit en entier ou ne change rien : quand la pose du second module
    /// échoue (sa copie passée en lecture seule entre les deux : un dossier en lecture seule ne se déplace pas), le
    /// premier revient à son ancienne version, le second n’a pas bougé, et `alfred.lock.json` n’est pas écrit.
    #[cfg(unix)]
    #[test]
    fn an_update_that_fails_on_its_second_module_changes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let (state, space) = desk(root.path(), "poste");
        let catalog = root.path().join("catalogue");
        for (id, version) in [("crm", "1.0.0"), ("devis", "1.0.0")] {
            let dir = space.module_dir(id);
            fs::create_dir_all(dir.join("pages")).unwrap();
            fs::write(dir.join(MODULE_FILE), format!("{{\"name\":\"{id}\",\"version\":\"{version}\"}}\n")).unwrap();
            fs::write(dir.join("pages").join("liste.tsx"), PAGE).unwrap();
            let source = catalog.join(id);
            fs::create_dir_all(source.join("pages")).unwrap();
            fs::write(source.join(MODULE_FILE), format!("{{\"name\":\"{id}\",\"version\":\"1.1.0\"}}\n")).unwrap();
            fs::write(source.join("pages").join("liste.tsx"), format!("{PAGE}// v1.1.0\n")).unwrap();
        }
        module_lock::update(&space.root, |lock| {
            for id in ["crm", "devis"] {
                lock.modules.entry(id.into()).or_default().origin = Some(Origin { version: "1.0.0".into(), ..Origin::default() });
            }
        })
        .unwrap();
        let lock_before = fs::read_to_string(space.root.join(module_lock::LOCK_FILE)).unwrap();
        let placements = [
            Placement { id: "crm".into(), source: catalog.join("crm") },
            Placement { id: "devis".into(), source: catalog.join("devis") },
        ];
        let tmp = space.local_dir().join("tmp");
        let failed = replace_modules(
            &state,
            &space,
            &placements,
            &[],
            |lock, _| {
                for id in ["crm", "devis"] {
                    lock.modules.entry(id.into()).or_default().origin = Some(Origin { version: "1.1.0".into(), ..Origin::default() });
                }
            },
            &mut |index| {
                if index == 1 {
                    let copy = fs::read_dir(&tmp)
                        .unwrap()
                        .flatten()
                        .map(|entry| entry.path())
                        .find(|path| path.file_name().unwrap().to_string_lossy().starts_with("devis-") && !path.to_string_lossy().contains("ancien"))
                        .unwrap();
                    fs::set_permissions(copy, fs::Permissions::from_mode(0o555)).unwrap();
                }
            },
        );
        assert!(failed.unwrap_err().message.contains("Rien n’a changé"));
        for id in ["crm", "devis"] {
            assert!(fs::read_to_string(space.module_dir(id).join(MODULE_FILE)).unwrap().contains("1.0.0"), "{id} remis");
            assert_eq!(fs::read_to_string(space.module_dir(id).join("pages").join("liste.tsx")).unwrap(), PAGE);
        }
        assert_eq!(fs::read_to_string(space.root.join(module_lock::LOCK_FILE)).unwrap(), lock_before);
        assert_eq!(fs::read_dir(space.local_dir().join("tmp")).unwrap().count(), 0, "ni copie ni ancien dossier laissés");
    }

    /// Un poste : ses données d’Alfred et son espace ouvert.
    fn desk(root: &Path, name: &str) -> (Arc<AppState>, Space) {
        let state = AppState::new(&root.join(format!("{name}-donnees"))).unwrap();
        let space = Space::open_or_create(&root.join(format!("{name}-espace")), Some(name)).unwrap();
        state.set_space(Some(space.clone()));
        (state, space)
    }

    fn bare_remote(root: &Path) -> String {
        let path = root.join("marketplace.git");
        fs::create_dir_all(&path).unwrap();
        git::run(&path, &["init", "--bare", "-q", "-b", "main"]).unwrap();
        path.to_string_lossy().to_string()
    }

    async fn call(state: &Arc<AppState>, command: &str, args: Value) -> AppResult<Value> {
        handle(state, command, &args).await.expect("commande du module marketplace")
    }

    /// Module local « suivi » avec une page et une fonction, comme l’agent l’aurait écrit.
    fn author_module(space: &Space) {
        let page = space
            .place_page("Tableau", None, "", &PlaceTarget::Menu { label: "Suivi".into(), icon: None, color: None, hidden_by_default: false }, None)
            .unwrap();
        fs::write(&page.file, PAGE).unwrap();
        let mut manifest = space.module("suivi").unwrap();
        manifest.description = "Suivi des dossiers".into();
        manifest.functions.push(FunctionDecl { id: "compter".into(), description: "Compte les dossiers".into(), ..FunctionDecl::default() });
        space.write_module(&manifest).unwrap();
        fs::create_dir_all(space.module_dir("suivi").join("functions")).unwrap();
        fs::write(space.function_file("suivi", "compter"), "export default async function compter() {\n  return 3;\n}\n").unwrap();
        git::commit_all(&space.root, "Module de suivi").unwrap();
    }

    fn remote_log(remote: &str) -> Vec<String> {
        git::run(Path::new(remote), &["log", "--format=%s", "main"])
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn last_message(space: &Space) -> String {
        git::run(&space.root, &["log", "-1", "--format=%s"]).unwrap()
    }

    fn published_commit(result: &Value) -> &str {
        result["commit"].as_str().unwrap()
    }

    fn commit_count(space: &Space) -> String {
        git::run(&space.root, &["rev-list", "--all", "--count"]).unwrap_or_default()
    }

    /// Fichiers du dernier commit de l’espace.
    fn last_files(space: &Space) -> String {
        git::run(&space.root, &["show", "--name-only", "--format=", "HEAD"]).unwrap()
    }

    #[tokio::test]
    async fn shares_a_module_from_publication_to_detachment() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());

        // Poste A : publie son module local.
        let (author, author_space) = desk(root.path(), "auteur");
        author_module(&author_space);
        let added = call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        assert_eq!(added["id"], "equipe");
        assert!(call(&author, "marketplace.add", json!({ "url": format!("{remote}/") })).await.is_err(), "doublon refusé");

        let suggested =
            call(&author, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
        assert_eq!(suggested["version"], "0.1.0", "première publication : la version locale");
        let published = call(
            &author,
            "marketplace.publish",
            json!({ "module": "suivi", "marketplace": "equipe", "version": "1.0.0", "notes": "Première version." }),
        )
        .await
        .unwrap();
        assert_eq!(published["version"], "1.0.0");
        assert_eq!(remote_log(&remote), ["Publication du module Suivi v1.0.0"]);
        assert_eq!(author_space.module("suivi").unwrap().version, "1.0.0");
        // Un seul commit dans l’espace de l’auteur, limité au fichier verrouillé.
        assert_eq!(last_message(&author_space), "Publication du module Suivi v1.0.0 sur Équipe");
        assert_eq!(last_files(&author_space), module_lock::LOCK_FILE);
        let lock = module_lock::read(&author_space.root).unwrap();
        let publication = &lock.modules["suivi"].published[0];
        assert_eq!((publication.version.as_str(), publication.commit.as_str()), ("1.0.0", published_commit(&published)));
        assert_eq!(publication.fingerprint, module_lock::dir_fingerprint(&author_space.module_dir("suivi")));
        assert!(!fs::read_to_string(author_space.module_dir("suivi").join(MODULE_FILE)).unwrap().contains("published"));
        assert!(git::run(&author_space.root, &["status", "--porcelain", "--", module_lock::LOCK_FILE]).unwrap().is_empty());
        let again = call(
            &author,
            "marketplace.publish",
            json!({ "module": "suivi", "marketplace": "equipe", "version": "1.0.0", "notes": "" }),
        )
        .await
        .unwrap_err();
        assert!(again.message.contains("strictement supérieur"), "{}", again.message);
        let next =
            call(&author, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
        assert_eq!(next["version"], "1.0.1");

        // Poste B : branche le marketplace, lit le catalogue, installe.
        let (reader, reader_space) = desk(root.path(), "lecteur");
        let mut events = reader.events.subscribe();
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
        let listed = call(&reader, "marketplace.list", json!({})).await.unwrap();
        assert_eq!(listed[0]["id"], "marketplace");
        assert!(listed[0].get("error").is_none());
        let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
        let offered = &catalog[0];
        assert_eq!((offered["id"].as_str(), offered["version"].as_str()), (Some("suivi"), Some("1.0.0")));
        assert_eq!(offered["installed"], Value::Null);
        assert_eq!(offered["pages"][0]["title"], "Tableau");
        assert_eq!(offered["functions"][0]["id"], "compter");
        assert_eq!(offered["notes"], "Première version.");
        let shared_manifest = fs::read_to_string(clone_dir(&reader, "marketplace").join("suivi").join(MODULE_FILE)).unwrap();
        assert!(!shared_manifest.contains("origin"), "l’origine ne se publie pas");

        let commits = commit_count(&reader_space);
        call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "suivi", "version": "1.0.0" }))
            .await
            .unwrap();
        let installed = reader_space.module("suivi").unwrap();
        let origin = installed.origin.clone().unwrap();
        assert_eq!(commit_count(&reader_space), commits, "aucun commit dans l’espace");
        assert!(!fs::read_to_string(reader_space.module_dir("suivi").join(MODULE_FILE)).unwrap().contains("origin"));
        // Le module installé est identique au dossier du marketplace.
        let shared = clone_dir(&reader, "marketplace").join("suivi");
        assert_eq!(module_lock::dir_fingerprint(&reader_space.module_dir("suivi")), module_lock::dir_fingerprint(&shared));
        assert_eq!(origin.fingerprint, module_lock::dir_fingerprint(&shared));
        assert!(installed.read_only(), "un module installé est en lecture seule");
        assert_eq!((origin.marketplace.as_str(), origin.version.as_str()), (remote.as_str(), "1.0.0"));
        assert_eq!(origin.commit, published["commit"].as_str().unwrap());
        assert!(reader_space.page_file("suivi", "tableau").is_file());
        assert!(std::iter::from_fn(|| events.try_recv().ok()).any(|event| event.name == "space:changed"));
        assert!(reader_space.delete_page("suivi/tableau").is_err(), "pas de modification sur place");
        assert!(call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "suivi" })).await.is_err());
        let refused = call(
            &reader,
            "marketplace.publish",
            json!({ "module": "suivi", "marketplace": "marketplace", "version": "2.0.0", "notes": "" }),
        )
        .await
        .unwrap_err();
        assert!(refused.message.contains("Modifier sur place"), "{}", refused.message);
        let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
        assert_eq!(catalog[0]["installed"], "1.0.0");

        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(status.as_array().unwrap().len(), 1);
        assert_eq!(status[0]["available"], Value::Null);
        assert_eq!(status[0]["locallyModified"], false);

        // Poste A : v1.1.0 avec une page, un besoin de client et un outil pour les agents en plus.
        let details = author_space
            .place_page("Détails", None, "", &PlaceTarget::Tab { section: "suivi/principal".into() }, None)
            .unwrap();
        fs::write(&details.file, PAGE).unwrap();
        let mut manifest = author_space.module("suivi").unwrap();
        manifest.clients.push(ClientNeed { id: "crm".into(), label: "CRM de l’équipe".into(), ..ClientNeed::default() });
        manifest.functions[0].tool = true;
        author_space.write_module(&manifest).unwrap();
        call(
            &author,
            "marketplace.publish",
            json!({ "module": "suivi", "marketplace": "equipe", "version": "1.1.0", "notes": "Ajout de la page Détails et du CRM." }),
        )
        .await
        .unwrap();

        // Poste B : la mise à jour est signalée, avec ce qu’elle change et ce qu’elle demande de plus.
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(status[0]["available"], Value::Null, "rien n’est vu avant le rafraîchissement");
        let status = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
        let pending = &status[0];
        assert_eq!((pending["current"].as_str(), pending["available"].as_str()), (Some("1.0.0"), Some("1.1.0")));
        assert_eq!(pending["changes"]["pagesAdded"], json!(["Détails"]));
        assert_eq!(pending["changes"]["pagesRemoved"], json!([]));
        let new_accesses: Vec<(&str, &str)> = pending["changes"]["newAccesses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|access| (access["kind"].as_str().unwrap(), access["id"].as_str().unwrap()))
            .collect();
        assert_eq!(new_accesses, [("client", "crm"), ("tool", "compter")]);
        assert_eq!(pending["notes"], "Ajout de la page Détails et du CRM.");
        assert_eq!(pending["locallyModified"], false);

        // Une retouche locale d’un module installé est signalée avant d’être écrasée.
        fs::write(reader_space.page_file("suivi", "tableau"), "export default function Vue() { return null; }\n").unwrap();
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(status[0]["locallyModified"], true);

        // Figé : signalé, mais laissé de côté par « Tout mettre à jour ».
        call(&reader, "marketplace.pin", json!({ "module": "suivi", "pinned": true })).await.unwrap();
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!((status[0]["pinned"].as_bool(), status[0]["available"].as_str()), (Some(true), Some("1.1.0")));
        let all = call(&reader, "marketplace.updateAll", json!({})).await.unwrap();
        assert_eq!(all["updated"], json!([]));
        assert_eq!(reader_space.module("suivi").unwrap().origin.unwrap().version, "1.0.0");

        // Retouché sur place : la mise à jour ne remplace ses changements que si l’utilisateur l’a choisi.
        let kept = call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.unwrap_err();
        assert!(kept.message.contains("modifié sur place"), "{}", kept.message);
        assert_ne!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), PAGE);

        // Une version vue qui n’est plus la dernière refuse la mise à jour, sans rien changer.
        let outdated = call(&reader, "marketplace.update", json!({ "module": "suivi", "replaceChanges": true, "version": "1.0.5" }))
            .await
            .unwrap_err();
        assert!(outdated.message.contains("v1.1.0"), "{}", outdated.message);

        // Appliquée sur accord : contenu remplacé, origine à jour, choix de figer conservé, sans commit.
        let commits = commit_count(&reader_space);
        let updated = call(&reader, "marketplace.update", json!({ "module": "suivi", "replaceChanges": true, "version": "1.1.0" }))
            .await
            .unwrap();
        assert_eq!((updated["from"].as_str(), updated["to"].as_str()), (Some("1.0.0"), Some("1.1.0")));
        let installed = reader_space.module("suivi").unwrap();
        let origin = installed.origin.clone().unwrap();
        assert_eq!((installed.version.as_str(), origin.version.as_str()), ("1.1.0", "1.1.0"));
        assert!(origin.pinned && installed.read_only());
        assert_eq!(installed.clients[0].id, "crm");
        assert!(reader_space.page_file("suivi", "details").is_file());
        assert_eq!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), PAGE, "retouche locale écrasée");
        assert_eq!(commit_count(&reader_space), commits, "aucun commit dans l’espace");
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(status[0]["available"], Value::Null);
        assert_eq!(status[0]["locallyModified"], false);
        assert!(call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.is_err(), "déjà à jour");
        call(&reader, "marketplace.pin", json!({ "module": "suivi", "pinned": false })).await.unwrap();
        assert_eq!(call(&reader, "marketplace.updates", json!({})).await.unwrap()[0]["locallyModified"], false);

        // Marketplace débranché : le module reste, signalé sans source.
        call(&reader, "marketplace.remove", json!({ "id": "marketplace" })).await.unwrap();
        assert!(!clone_dir(&reader, "marketplace").exists());
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(status[0]["sourceMissing"], true);
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();

        // Détaché : modifiable, origine gardée, plus aucune mise à jour.
        call(&reader, "marketplace.detach", json!({ "module": "suivi" })).await.unwrap();
        let detached = reader_space.module("suivi").unwrap();
        assert!(!detached.read_only());
        assert_eq!(detached.origin.as_ref().map(|origin| (origin.detached, origin.marketplace.as_str())), Some((true, remote.as_str())));
        assert_eq!(call(&reader, "marketplace.updates", json!({})).await.unwrap(), json!([]));
        assert!(call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.is_err());
        let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
        assert_eq!((catalog[0]["installed"].clone(), catalog[0]["conflict"].clone()), (Value::Null, json!(true)));

        // Désinstallation : le dossier part, et ses données avec lui, sans dépendre d’un abonné aux événements.
        let db = crate::space_db::open(&reader_space).unwrap();
        db.execute_batch("CREATE TABLE suivi_essai (id TEXT); CREATE TABLE autre_essai (id TEXT);").unwrap();
        let mut events = reader.events.subscribe();
        call(&reader, "marketplace.uninstall", json!({ "module": "suivi", "deleteData": true })).await.unwrap();
        assert!(!reader_space.module_dir("suivi").exists());
        let left: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master WHERE name LIKE '%_essai'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(left, ["autre_essai"]);
        let event = std::iter::from_fn(|| events.try_recv().ok()).find(|event| event.name == "module:uninstalled").unwrap();
        assert_eq!(event.payload, json!({ "module": "suivi", "deleteData": true }));
        assert!(!module_lock::read(&reader_space.root).unwrap().modules.contains_key("suivi"));
        assert_eq!(commit_count(&reader_space), commits, "ni figer, ni détacher, ni retirer ne commitent");
    }

    /// Un module importé se modifie sur place après accord : il reste lié à son marketplace, la mise à jour demande
    /// le sort de ses changements, et sa republication sur le marketplace d’origine le remet en phase.
    #[tokio::test]
    async fn edits_an_imported_module_after_consent() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        author_module(&author_space);
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |state: Arc<AppState>, marketplace: &'static str, version: &'static str| async move {
            call(&state, "marketplace.publish", json!({ "module": "suivi", "marketplace": marketplace, "version": version, "notes": "" }))
                .await
        };
        publish(author.clone(), "equipe", "1.0.0").await.unwrap();

        let (reader, reader_space) = desk(root.path(), "lecteur");
        call(&reader, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        call(&reader, "marketplace.install", json!({ "marketplace": "equipe", "module": "suivi" })).await.unwrap();
        assert!(reader_space.module("suivi").unwrap().read_only());
        assert!(reader_space.delete_page("suivi/tableau").is_err(), "lecture seule avant l’accord");

        // Accord : modifiable, toujours lié, marqué modifié sur place.
        call(&reader, "marketplace.allowEdits", json!({ "module": "suivi" })).await.unwrap();
        let edited = reader_space.module("suivi").unwrap();
        let origin = edited.origin.clone().unwrap();
        assert!(!edited.read_only() && edited.imported());
        assert!(origin.edited && !origin.detached && origin.version == "1.0.0");
        let changed = "export default function Vue() { return null; }\n";
        fs::write(reader_space.page_file("suivi", "tableau"), changed).unwrap();
        git::commit_all(&reader_space.root, "Retouche").unwrap();
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!((status[0]["edited"].clone(), status[0]["locallyModified"].clone()), (json!(true), json!(true)));

        // Nouvelle version : ni la mise à jour simple ni « Tout mettre à jour » ne remplacent ses changements.
        publish(author.clone(), "equipe", "1.1.0").await.unwrap();
        call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
        let refused = call(&reader, "marketplace.update", json!({ "module": "suivi" })).await.unwrap_err();
        assert!(refused.message.contains("remplacer ses changements"), "{}", refused.message);
        let plan = call(&reader, "marketplace.updatePlan", json!({})).await.unwrap();
        assert_eq!(plan["update"], json!([]));
        assert_eq!(plan["kept"][0]["module"], "suivi");
        assert_eq!(plan["kept"][0]["files"], json!(["pages/tableau.tsx"]), "les fichiers changés sont nommés");
        let all = call(&reader, "marketplace.updateAll", json!({})).await.unwrap();
        assert_eq!(all["updated"], json!([]));
        assert_eq!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), changed, "version gardée");

        // « Remplacer mes changements » : la v1.1.0 arrive, le module redevient en lecture seule.
        call(&reader, "marketplace.update", json!({ "module": "suivi", "replaceChanges": true })).await.unwrap();
        let updated = reader_space.module("suivi").unwrap();
        assert!(updated.read_only() && !updated.origin.as_ref().unwrap().edited);
        assert_eq!(fs::read_to_string(reader_space.page_file("suivi", "tableau")).unwrap(), PAGE);

        // Modifié de nouveau, puis republié en version supérieure sur son marketplace : de nouveau en phase.
        call(&reader, "marketplace.allowEdits", json!({ "module": "suivi" })).await.unwrap();
        fs::write(reader_space.page_file("suivi", "tableau"), PAGE.replace("Bonjour", "Salut")).unwrap();
        let too_low = publish(reader.clone(), "equipe", "1.1.0").await.unwrap_err();
        assert!(too_low.message.contains("strictement supérieur"), "{}", too_low.message);
        let suggested =
            call(&reader, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
        assert_eq!(suggested["version"], "1.1.1");
        let info =
            call(&reader, "marketplace.suggestVersion", json!({ "module": "suivi", "marketplace": "equipe" })).await.unwrap();
        assert_eq!(info["changedFiles"], json!(["pages/tableau.tsx"]));
        publish(reader.clone(), "equipe", "1.1.1").await.unwrap();
        let republished = reader_space.module("suivi").unwrap();
        let origin = republished.origin.clone().unwrap();
        assert!(republished.read_only() && !origin.edited);
        assert_eq!((origin.version.as_str(), republished.version.as_str()), ("1.1.1", "1.1.1"));
        assert!(republished.published.is_empty(), "un module importé suit son origine, pas une publication à lui");
        let status = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!((status[0]["available"].clone(), status[0]["locallyModified"].clone()), (Value::Null, json!(false)));
        let shared = fs::read_to_string(clone_dir(&author, "equipe").join("suivi").join(MODULE_FILE)).unwrap_or_default();
        assert!(!shared.contains("edited"), "l’origine ne se publie pas");
    }

    #[tokio::test]
    async fn refuses_to_publish_what_does_not_compile_or_would_leak() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (state, space) = desk(root.path(), "auteur");
        author_module(&space);
        call(&state, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |version: &str| {
            call(&state, "marketplace.publish", json!({ "module": "suivi", "marketplace": "equipe", "version": version, "notes": "" }))
        };
        let problems = |error: &AppError| -> Vec<(String, Option<u64>, String)> {
            error.detail.as_ref().unwrap()["problems"]
                .as_array()
                .unwrap()
                .iter()
                .map(|problem| {
                    (
                        problem["file"].as_str().unwrap().to_string(),
                        problem["line"].as_u64(),
                        problem["message"].as_str().unwrap().to_string(),
                    )
                })
                .collect()
        };

        // Une page qui ne compile pas.
        fs::write(space.page_file("suivi", "tableau"), "export default function Vue() {\n  return <div>;\n}\n").unwrap();
        let error = publish("1.0.0").await.unwrap_err();
        let found = problems(&error);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "pages/tableau.tsx");
        assert!(found[0].1.is_some_and(|line| line >= 2) && found[0].2.starts_with("Ne compile pas"), "{found:?}");

        // Un chemin du poste et des secrets, chacun à sa ligne ; la valeur fautive n’est jamais répétée.
        let leaking = [
            "export default async function compter() {",
            "  const source = \"/Users/camille/Documents/clients.csv\";",
            "  const headers = { Authorization: \"Bearer abcdefghijklmnopqrstuvwxyz012345\" };",
            "  const apiToken = \"a1b2c3d4e5f6g7h8\";",
            "  return fetch(\"https://api.exemple.fr/Users/12\", { headers });",
            "}",
        ]
        .join("\n");
        fs::write(space.page_file("suivi", "tableau"), PAGE).unwrap();
        fs::write(space.function_file("suivi", "compter"), leaking).unwrap();
        let error = publish("1.0.0").await.unwrap_err();
        let found = problems(&error);
        let lines: Vec<Option<u64>> = found.iter().map(|problem| problem.1).collect();
        assert_eq!(lines, [Some(2), Some(3), Some(4)], "{found:?}");
        assert!(found.iter().all(|problem| problem.0 == "functions/compter.ts"));
        assert!(found[0].2.contains("Chemin absolu"));
        assert!(!error.detail.as_ref().unwrap().to_string().contains("a1b2c3d4"));

        // Le chemin de l’espace lui-même, et une fonction déclarée sans fichier.
        fs::write(space.function_file("suivi", "compter"), format!("export const dossier = \"{}\";\n", space.root.display())).unwrap();
        let mut manifest = space.module("suivi").unwrap();
        manifest.functions.push(FunctionDecl { id: "absente".into(), ..FunctionDecl::default() });
        space.write_module(&manifest).unwrap();
        let found = problems(&publish("1.0.0").await.unwrap_err());
        assert!(found.iter().any(|problem| problem.0 == "functions/absente.ts" && problem.1.is_none()), "{found:?}");
        assert!(found.iter().any(|problem| problem.0 == "functions/compter.ts" && problem.1 == Some(1)), "{found:?}");

        assert!(publish("version-deux").await.unwrap_err().message.contains("Numéro de version invalide"));
        assert!(remote_log(&remote).is_empty(), "rien n’est parti");
        assert_eq!(space.module("suivi").unwrap().version, "0.1.0", "la version locale ne bouge pas");
    }

    #[tokio::test]
    async fn replays_the_publication_when_the_remote_moved_and_leaves_no_trace_on_failure() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (state, space) = desk(root.path(), "auteur");
        author_module(&space);
        call(&state, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let clone = clone_dir(&state, "equipe");
        let source = space.module_dir("suivi");
        let manifest = fs::read_to_string(source.join(MODULE_FILE)).unwrap();
        let release = |version: [u64; 3]| Release { space_root: &space.root, source: &source, id: "suivi", name: "Suivi", version, manifest: &manifest, notes: "Notes" };

        // Un collègue pousse entre notre rafraîchissement et notre envoi.
        let colleague = root.path().join("collegue");
        git::run(root.path(), &["clone", "-q", &remote, "collegue"]).unwrap();
        let mut pushes = 0;
        let mut colleague_pushes = || {
            pushes += 1;
            if pushes == 1 {
                fs::create_dir_all(colleague.join("autre")).unwrap();
                fs::write(colleague.join("autre").join(MODULE_FILE), "{\"name\":\"Autre\",\"version\":\"1.0.0\"}").unwrap();
                git::commit_all(&colleague, "Publication du module Autre v1.0.0").unwrap();
                git::run(&colleague, &["push", "-q", "origin", "HEAD:refs/heads/main"]).unwrap();
            }
        };
        let (commit, _) = publish_into_clone(&clone, &release([1, 0, 0]), &mut colleague_pushes).unwrap();
        assert_eq!(pushes, 2, "la publication a été rejouée une fois");
        assert_eq!(remote_log(&remote), ["Publication du module Suivi v1.0.0", "Publication du module Autre v1.0.0"]);
        assert_eq!(git::run(Path::new(&remote), &["rev-parse", "main"]).unwrap(), commit);
        assert_eq!(catalog_ids(&clone), ["autre", "suivi"]);

        // Distant devenu inaccessible : l’envoi échoue et le clone revient à l’état du distant connu.
        fs::rename(&remote, root.path().join("ailleurs.git")).unwrap();
        let error = call(
            &state,
            "marketplace.publish",
            json!({ "module": "suivi", "marketplace": "equipe", "version": "1.1.0", "notes": "" }),
        )
        .await
        .unwrap_err();
        assert!(error.message.contains("introuvable"), "{}", error.message);
        assert!(publish_into_clone(&clone, &release([1, 1, 0]), &mut || {}).is_err());
        align(&clone).unwrap();
        assert_eq!(git::run(&clone, &["rev-parse", "HEAD"]).unwrap(), commit);
        assert!(!git::has_changes(&clone).unwrap());
        let history = fs::read_to_string(clone.join("suivi").join(CHANGELOG)).unwrap();
        assert_eq!(changelog_entries(&history).len(), 1, "la version qui n’est pas partie n’a laissé aucune note");
        let listed = call(&state, "marketplace.refresh", json!({})).await.unwrap();
        assert!(listed[0]["error"].as_str().is_some_and(|message| message.contains("introuvable")));
        assert!(call(&state, "marketplace.refresh", json!({ "id": "equipe" })).await.is_err());
    }

    #[tokio::test]
    async fn explains_an_unreachable_repository_and_keeps_nothing_of_it() {
        let root = tempfile::tempdir().unwrap();
        let (state, _space) = desk(root.path(), "poste");
        let missing = root.path().join("absent.git").to_string_lossy().to_string();
        let error = call(&state, "marketplace.add", json!({ "url": missing })).await.unwrap_err();
        assert!(error.message.starts_with("Dépôt introuvable"), "{}", error.message);
        assert!(error.detail.is_some(), "la sortie de git reste consultable");
        let with_token = call(&state, "marketplace.add", json!({ "url": "https://camille:motdepasse@exemple.fr/modules.git" }));
        assert!(with_token.await.unwrap_err().message.contains("mot de passe"));
        assert_eq!(call(&state, "marketplace.list", json!({})).await.unwrap(), json!([]));
        let leftovers = fs::read_dir(state.data_dir.join("marketplaces")).map(|entries| entries.count()).unwrap_or(0);
        assert_eq!(leftovers, 0, "aucun clone partiel");
        assert!(handle(&state, "space.snapshot", &json!({})).await.is_none(), "les autres commandes ne sont pas les siennes");
    }

    /// Un marketplace servi en HTTPS sous un certificat d’autorité privée (celle d’une entreprise) : git le refuse
    /// avec ses propres certificats, Alfred dit pourquoi, puis le clone passe dès que l’autorité est parmi les
    /// racines du système. Un `http.sslCAInfo` réglé par l’utilisateur est respecté, même s’il échoue. Demande
    /// openssl et python3.
    #[cfg(unix)]
    #[test]
    fn a_marketplace_behind_a_private_authority_goes_through_the_system_roots() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let run = |program: &str, args: &[&str]| {
            Command::new(program).args(args).current_dir(d).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
        };
        fs::write(d.join("ext.cnf"), "subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid,issuer\n").unwrap();
        let made = run("openssl", &["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-days", "2", "-subj", "/CN=Autorite privee de test", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign"])
            && run("openssl", &["req", "-newkey", "rsa:2048", "-nodes", "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=127.0.0.1"])
            && run("openssl", &["x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-out", "server.pem", "-days", "2", "-extfile", "ext.cnf"])
            && run("openssl", &["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);
        if !made {
            eprintln!("openssl indisponible : test sauté");
            return;
        }
        // Le dépôt, servi en HTTP « simple » (fichiers statiques) : pas besoin de git http-backend.
        let source = d.join("source");
        fs::create_dir_all(&source).unwrap();
        git::init(&source).unwrap();
        fs::write(source.join("README.md"), "Marketplace\n").unwrap();
        commit_clone(&source, "Premier commit").unwrap();
        assert!(run("git", &["clone", "--quiet", "--bare", "source", "depot.git"]) && run("git", &["-C", "depot.git", "update-server-info"]));
        let server_script = r#"
import http.server, ssl, functools
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=".")
handler.log_message = lambda self, *a: None
httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain("server.pem", "server.key")
httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
print(httpd.server_address[1], flush=True)
httpd.serve_forever()
"#;
        let Ok(mut server) = Command::new("python3").args(["-c", server_script]).current_dir(d).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
            eprintln!("python3 indisponible : test sauté");
            return;
        };
        let mut port = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(server.stdout.take().unwrap()), &mut port).unwrap();
        let url = format!("https://127.0.0.1:{}/depot.git", port.trim());

        // Racines du système sans l’autorité : refus, dit en français, après l’essai des racines exportées.
        let refused = clone_into(&url, &d.join("refuse")).unwrap_err();
        assert!(refused.message.starts_with("Le certificat de 127.0.0.1 n’est pas reconnu (clonage)"), "{}", refused.message);
        assert!(!d.join("refuse").exists());

        // L’entreprise a installé son autorité sur le poste : les racines exportées suffisent.
        git_network::TEST_ROOTS.lock().unwrap().push(fs::read(d.join("ca.der")).unwrap());
        let clone = d.join("clone");
        let cloned = clone_into(&url, &clone);
        let fetched = cloned.as_ref().ok().map(|_| fetch_and_align(&clone));
        // Un réglage de l’utilisateur l’emporte, même faux : Alfred n’essaie pas ses racines par-dessus.
        let wrong = d.join("autre.pem");
        assert!(run("openssl", &["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "autre.key", "-out", "autre.pem", "-days", "2", "-subj", "/CN=Autre autorite"]));
        git::run(&clone, &["config", "http.sslCAInfo", &wrong.to_string_lossy()]).ok();
        let respected = fetch_and_align(&clone);
        git_network::TEST_ROOTS.lock().unwrap().clear();
        git_network::remember(0, false);
        let _ = server.kill();
        cloned.unwrap();
        fetched.unwrap().unwrap();
        assert!(clone.join("README.md").exists());
        let error = respected.unwrap_err();
        assert_eq!(error.detail.unwrap()["certificates"], "réglage git de l’utilisateur");
    }

    /// Ce qu’un git tué laisse dans un clone ne bloque plus le rafraîchissement : un verrou ancien est retiré, un
    /// clone illisible (verrou récent, `HEAD` cassée) est refait à neuf. Un serveur injoignable ne fait rien refaire
    /// et dit pourquoi, après un second essai.
    #[test]
    fn a_clone_left_broken_by_an_interrupted_git_is_repaired() {
        let root = tempfile::tempdir().unwrap();
        let d = root.path();
        let source = d.join("source");
        fs::create_dir_all(&source).unwrap();
        git::init(&source).unwrap();
        let publish = |text: &str| {
            fs::write(source.join("README.md"), text).unwrap();
            commit_clone(&source, text).unwrap();
            git::run(&source, &["push", "-q", "--force", "../remote.git", "HEAD:refs/heads/main"]).unwrap();
        };
        git::run(d, &["init", "-q", "--bare", "-b", "main", "remote.git"]).unwrap();
        publish("un");
        let url = d.join("remote.git").to_string_lossy().to_string();
        let clone = d.join("marketplaces").join("equipe");
        sync_clone(&clone, &url).unwrap();
        let readme = || fs::read_to_string(clone.join("README.md")).unwrap();

        // Verrou orphelin sur la réf suivie, vieux de dix minutes : retiré, puis le fetch passe.
        publish("deux");
        let lock = clone.join(".git").join("refs").join("remotes").join("origin").join("main.lock");
        fs::write(&lock, "").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        fs::File::options().write(true).open(&lock).unwrap().set_modified(old).unwrap();
        fetch_and_align(&clone).unwrap();
        assert_eq!(readme(), "deux");
        assert!(!lock.exists());

        // Verrou tout frais (git peut-être encore en cours) : jamais retiré, mais le clone d’un marketplace est
        // refait à côté puis remplace l’ancien.
        publish("trois");
        fs::write(&lock, "").unwrap();
        assert!(fetch_and_align(&clone).is_err(), "un verrou récent n’est pas retiré");
        sync_clone(&clone, &url).unwrap();
        assert_eq!(readme(), "trois");
        assert!(!lock.exists());

        // HEAD du clone cassée : refait à neuf.
        publish("quatre");
        fs::write(clone.join(".git").join("HEAD"), "n’importe quoi").unwrap();
        sync_clone(&clone, &url).unwrap();
        assert_eq!(readme(), "quatre");
        let leftovers: Vec<_> = fs::read_dir(clone.parent().unwrap()).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(leftovers, ["equipe"], "aucun clone intermédiaire laissé");

        // Serveur injoignable : rien n’est refait, et la cause est dite.
        git::run(&clone, &["remote", "set-url", "origin", "https://127.0.0.1:9/remote.git"]).unwrap();
        let error = sync_clone(&clone, &url).unwrap_err();
        assert!(error.message.starts_with("127.0.0.1 est injoignable (rafraîchissement)."), "{}", error.message);
        assert_eq!(readme(), "quatre", "le clone est gardé");
    }

    /// Le vrai marketplace public, par le réseau : `cargo test -- --ignored alfred_place`.
    #[test]
    #[ignore = "réseau"]
    fn alfred_place_is_cloned_and_refreshed() {
        let dir = tempfile::tempdir().unwrap();
        let clone = dir.path().join("alfred.place");
        clone_into("https://github.com/NeKeR53/alfred.place", &clone).unwrap();
        fetch_and_align(&clone).unwrap();
        assert!(remote_branch(&clone).is_some());
    }

    #[test]
    fn spots_local_paths_and_secrets_without_crying_wolf() {
        let flagged = [
            "const dossier = \"/Users/camille/Projets\";",
            "open(\"C:\\\\Users\\\\Camille\\\\export.csv\")",
            "chemin: C:\\Users\\camille\\notes.txt",
            "-----BEGIN RSA PRIVATE KEY-----",
            "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
            "\"clientSecret\": \"9f8e7d6c5b4a3210\"",
            "password = 'correct-horse-battery'",
            "const cle = \"ghp_0123456789abcdefghijABCDEFGHIJ\";",
        ];
        for line in flagged {
            assert_eq!(scan_line(line, &[]).len(), 1, "{line}");
        }
        let innocent = [
            "fetch(\"https://api.exemple.fr/Users/12\")",
            "const route = `${base}/Users/${id}`;",
            "tokenUrl: \"https://auth.exemple.fr/oauth/token\",",
            "headers.Authorization = `Bearer ${token}`;",
            "\"token\": { \"type\": \"string\", \"description\": \"Jeton du service\" }",
            "password: \"Mot de passe du compte\",",
            "if (token === \"aucun-jeton-defini\") return;",
            "<input type=\"password\" autoComplete=\"current-password\" />",
            "className=\"task-list-item-with-a-long-name\"",
        ];
        for line in innocent {
            assert_eq!(scan_line(line, &[]), Vec::<&str>::new(), "{line}");
        }
        assert_eq!(scan_line("racine = \"/srv/espaces/demo\"", &["/srv/espaces/demo".to_string()]).len(), 1);

        assert_eq!(parse_version("v1.2"), Some([1, 2, 0]));
        assert_eq!(parse_version("1.2.3-beta"), None);
        assert!(is_newer("1.10.0", "1.9.9") && !is_newer("1.0.0", "1.0.0"));
        let log = with_new_entry(&with_new_entry("", "1.0.0", "Début."), "1.1.0", "Suite.");
        let entries = changelog_entries(&log);
        assert_eq!(entries, [("1.1.0".to_string(), "Suite.".to_string()), ("1.0.0".to_string(), "Début.".to_string())]);
    }

    /// Un module `x-ajouts` lit les tables de `x` : c’est un accès, affiché avant l’installation comme les autres.
    #[test]
    fn reading_another_module_s_data_is_an_access_shown_before_install() {
        let extension = ModuleManifest { id: "banque-ajouts".into(), ..ModuleManifest::default() };
        let listed = accesses(&extension);
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].kind, listed[0].id.as_str()), ("tables", "banque"));
        assert_eq!(describe(&extension)["extends"], json!("banque"));
        assert!(accesses(&ModuleManifest { id: "banque".into(), ..ModuleManifest::default() }).is_empty());
    }

    /// Un module qui en utilise un autre l’installe avec lui (masqué), le met à jour avec lui, et le protège.
    #[tokio::test]
    async fn installs_updates_and_protects_the_modules_a_module_requires() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        for label in ["CRM", "Devis"] {
            let page = author_space
                .place_page("Liste", None, "", &PlaceTarget::Menu { label: label.into(), icon: None, color: None, hidden_by_default: false }, None)
                .unwrap();
            fs::write(&page.file, PAGE).unwrap();
        }
        let require = |min: &str| {
            let mut devis = author_space.module("devis").unwrap();
            devis.requires = vec![crate::space::Requirement { module: "crm".into(), min_version: Some(min.into()) }];
            author_space.write_module(&devis).unwrap();
            git::commit_all(&author_space.root, "Dépendance").unwrap();
        };
        require("1.0.0");
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |module: &str, version: &str| {
            let author = author.clone();
            let args = json!({ "module": module, "marketplace": "equipe", "version": version, "notes": "" });
            async move { call(&author, "marketplace.publish", args).await }
        };

        // La dépendance doit être publiée d’abord.
        let blocked = publish("devis", "1.0.0").await.unwrap_err();
        assert!(blocked.message.contains("dépendance"), "{}", blocked.message);
        publish("crm", "1.0.0").await.unwrap();
        publish("devis", "1.0.0").await.unwrap();

        // Le catalogue annonce la dépendance et ce que l’installation en fera.
        let (reader, reader_space) = desk(root.path(), "lecteur");
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
        let catalog = call(&reader, "marketplace.modules", json!({ "id": "marketplace" })).await.unwrap();
        let devis = catalog.as_array().unwrap().iter().find(|entry| entry["id"] == "devis").unwrap();
        assert_eq!(devis["dependencies"], json!([{ "module": "crm", "name": "CRM", "action": "install", "version": "1.0.0" }]));
        assert_eq!(devis["requires"][0]["module"], "crm");
        assert!(accesses(&author_space.module("devis").unwrap()).iter().any(|access| access.kind == "module"));

        // Installer « devis » installe « crm », masqué du menu, dans le même enregistrement.
        let installed =
            call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "devis" })).await.unwrap();
        assert_eq!(installed["dependencies"][0]["module"], "crm");
        let lock = module_lock::read(&reader_space.root).unwrap();
        assert_eq!((lock.modules["crm"].origin.as_ref().unwrap().version.as_str(), lock.modules["devis"].origin.as_ref().unwrap().version.as_str()), ("1.0.0", "1.0.0"));
        let snapshot = reader_space.snapshot().unwrap();
        assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
        let crm = snapshot.modules.iter().find(|module| module.id == "crm").unwrap();
        assert!(crm.hidden && crm.read_only);
        assert!(snapshot.sections.iter().find(|section| section.module == "crm").unwrap().hidden);
        assert!(!snapshot.sections.iter().find(|section| section.module == "devis").unwrap().hidden);

        // « crm » ne se désinstalle pas tant que « devis » s’en sert.
        let refused = call(&reader, "marketplace.uninstall", json!({ "module": "crm", "deleteData": false })).await.unwrap_err();
        assert!(refused.message.contains("« Devis »"), "{}", refused.message);

        // Une nouvelle version de « devis » qui demande un « crm » plus récent le met à jour avec elle.
        publish("crm", "1.1.0").await.unwrap();
        require("1.1.0");
        publish("devis", "1.1.0").await.unwrap();
        let updates = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
        let entry = updates.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
        assert_eq!(entry["dependencies"][0]["action"], "update");
        // Le plan de « Tout mettre à jour » ne montre que « devis » : « crm » vient avec lui.
        let plan = call(&reader, "marketplace.updatePlan", json!({})).await.unwrap();
        assert_eq!(plan["update"].as_array().unwrap().len(), 1, "{plan}");
        assert_eq!(plan["update"][0]["module"], "devis");
        let all = call(&reader, "marketplace.updateAll", json!({ "modules": [{ "module": "devis", "version": "1.1.0" }] }))
            .await
            .unwrap();
        assert_eq!(all["updated"][0]["dependencies"][0]["module"], "crm", "{all}");
        assert_eq!(reader_space.module("crm").unwrap().version, "1.1.0");
        assert_eq!(reader_space.module("crm").unwrap().origin.unwrap().version, "1.1.0");
        assert!(reader_space.snapshot().unwrap().modules.iter().find(|module| module.id == "crm").unwrap().hidden);

        // Une fois « devis » parti, « crm » se désinstalle et son réglage d’affichage disparaît avec lui.
        call(&reader, "marketplace.uninstall", json!({ "module": "devis", "deleteData": false })).await.unwrap();
        call(&reader, "marketplace.uninstall", json!({ "module": "crm", "deleteData": false })).await.unwrap();
        assert!(reader_space.manifest().unwrap().layout.overrides.is_empty());
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_update_policy_decides_what_applies_by_itself() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        let page = author_space
            .place_page("Liste", None, "", &PlaceTarget::Menu { label: "CRM".into(), icon: None, color: None, hidden_by_default: false }, None)
            .unwrap();
        fs::write(&page.file, PAGE).unwrap();
        git::commit_all(&author_space.root, "CRM").unwrap();
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |version: &str| {
            let author = author.clone();
            let args = json!({ "module": "crm", "marketplace": "equipe", "version": version, "notes": "" });
            async move { call(&author, "marketplace.publish", args).await.unwrap() }
        };
        publish("1.0.0").await;
        let (reader, space) = desk(root.path(), "lecteur");
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
        call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "crm" })).await.unwrap();
        let auto = |state: &Arc<AppState>| {
            let state = state.clone();
            async move { tokio::task::spawn_blocking(move || auto_update(&state)).await.unwrap().unwrap() }
        };
        let version = || space.module("crm").unwrap().origin.unwrap().version;
        let edit_page = |text: &str| {
            fs::write(&page.file, PAGE.replace("</", &format!("{text}</"))).unwrap();
            git::commit_all(&author_space.root, text).unwrap();
        };

        // Manuelle par défaut : la nouvelle version est signalée, rien ne s’applique seul.
        edit_page("v1.1");
        publish("1.1.0").await;
        let manual = auto(&reader).await;
        assert!(manual["applied"].as_array().unwrap().is_empty(), "{manual}");
        assert_eq!(version(), "1.0.0");

        // Le marketplace passe en Automatique : sans fonction changée, la mise à jour passe seule, au journal, et sa
        // version d’avant est gardée.
        crate::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "marketplace", "kind": "modules", "id": "marketplace", "policy": "auto" })).await.unwrap();
        let applied = auto(&reader).await;
        assert_eq!(applied["applied"][0]["to"], "1.1.0", "{applied}");
        assert_eq!(version(), "1.1.0");
        let journal = {
            let db = reader.app_db.lock().unwrap();
            app_db::read_journal(&db, &space.root.to_string_lossy(), Some("module"), 10).unwrap()
        };
        assert!(format!("{journal:?}").contains("v1.0.0 → v1.1.0"), "{journal:?}");

        // Une fonction ajoutée : même en Automatique, la mise à jour attend l’accord.
        let mut manifest = author_space.module("crm").unwrap();
        manifest.functions.push(FunctionDecl { id: "compter".into(), description: "Compte".into(), ..FunctionDecl::default() });
        author_space.write_module(&manifest).unwrap();
        fs::create_dir_all(author_space.module_dir("crm").join("functions")).unwrap();
        fs::write(author_space.function_file("crm", "compter"), "export default async function compter() {\n  return 3;\n}\n").unwrap();
        git::commit_all(&author_space.root, "Fonction").unwrap();
        publish("1.2.0").await;
        let waiting = auto(&reader).await;
        assert!(waiting["applied"].as_array().unwrap().is_empty(), "{waiting}");
        assert_eq!(waiting["waiting"][0]["module"], "crm");
        assert!(waiting["waiting"][0]["approval"].to_string().contains("compter"), "{waiting}");
        assert_eq!(version(), "1.1.0");
        let updates = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(updates[0]["policy"], "auto");
        assert_eq!(updates[0]["rollback"], true);

        // Retour à la version d’avant : 1.0.0 revient ; le module passe en Manuelle pour ne pas repartir seul.
        call(&reader, "marketplace.rollback", json!({ "module": "crm" })).await.unwrap();
        assert_eq!(version(), "1.0.0");
        assert!(!locally_modified(&space, "crm", &space.module("crm").unwrap().origin.unwrap()));
        let policies = crate::dispatch::dispatch(reader.clone(), "updatePolicy.get", json!({})).await.unwrap();
        assert_eq!(policies["modules"]["crm"], "manual", "{policies}");

        // Bloquée : le module est figé, rien ne s’applique, même avec un marketplace en Automatique.
        crate::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "module", "id": "crm", "policy": "blocked" })).await.unwrap();
        assert!(space.module("crm").unwrap().origin.unwrap().pinned);
        let blocked = auto(&reader).await;
        assert!(blocked["applied"].as_array().unwrap().is_empty() && blocked["waiting"].as_array().unwrap().is_empty(), "{blocked}");
        assert_eq!(version(), "1.0.0");

        // Une nouvelle version majeure (version de module.json) : même en Automatique, elle attend l’accord.
        crate::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "module", "id": "crm", "policy": "auto" })).await.unwrap();
        edit_page("v2");
        publish("2.0.0").await;
        let major = auto(&reader).await;
        assert!(major["applied"].as_array().unwrap().is_empty(), "{major}");
        assert_eq!(major["waiting"][0]["approval"][0], "nouvelle version majeure 2.0.0", "{major}");
        let listed = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!((listed[0]["available"].as_str(), listed[0]["major"].as_bool()), (Some("2.0.0"), Some(true)));
        assert!(is_major_step("0.5.0", "0.4.2") && !is_major_step("1.9.0", "1.0.0"), "comme une plage ^");

        // Un marketplace injoignable : la vérification ne casse rien, le module installé reste listé.
        crate::dispatch::dispatch(reader.clone(), "updatePolicy.set", json!({ "scope": "module", "id": "crm", "policy": null })).await.unwrap();
        fs::rename(&remote, root.path().join("parti.git")).unwrap();
        let unreachable = auto(&reader).await;
        assert!(unreachable["applied"].as_array().unwrap().is_empty(), "{unreachable}");
        let listed = call(&reader, "marketplace.updates", json!({})).await.unwrap();
        assert_eq!(listed[0]["module"], "crm");
        assert!(load(&reader).unwrap()[0].error.is_some());
    }

    /// Une dépendance suit les versions mineures et correctifs de son marketplace, jamais une nouvelle majeure tant
    /// qu’un module de l’espace de travail demande l’ancienne ; le module publié reste celui de son auteur.
    #[tokio::test]
    async fn dependencies_follow_minor_versions_but_never_cross_a_major_one() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        for label in ["CRM", "Devis"] {
            let page = author_space
                .place_page("Liste", None, "", &PlaceTarget::Menu { label: label.into(), icon: None, color: None, hidden_by_default: false }, None)
                .unwrap();
            fs::write(&page.file, PAGE).unwrap();
        }
        let mut devis = author_space.module("devis").unwrap();
        devis.requires = vec![crate::space::Requirement { module: "crm".into(), min_version: None }];
        author_space.write_module(&devis).unwrap();
        git::commit_all(&author_space.root, "Dépendance").unwrap();
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        let publish = |module: &str, version: &str| {
            let author = author.clone();
            let args = json!({ "module": module, "marketplace": "equipe", "version": version, "notes": "" });
            async move { call(&author, "marketplace.publish", args).await }
        };
        publish("crm", "1.0.0").await.unwrap();
        publish("devis", "1.0.0").await.unwrap();

        // La publication fixe la version de la dépendance testée ici, et l’espace de l’auteur s’en souvient.
        let devis = author_space.module("devis").unwrap();
        assert_eq!(devis.requires[0].min_version.as_deref(), Some("1.0.0"));
        assert_eq!(devis.published.len(), 1);
        assert_eq!((devis.published[0].marketplace.as_str(), devis.published[0].version.as_str()), (remote.as_str(), "1.0.0"));
        let shared = fs::read_to_string(clone_dir(&author, "equipe").join("devis").join(MODULE_FILE)).unwrap();
        assert!(!shared.contains("published"), "les publications ne se publient pas");
        assert!(shared.contains("\"minVersion\": \"1.0.0\""), "{shared}");
        let catalog = call(&author, "marketplace.modules", json!({ "id": "equipe" })).await.unwrap();
        let own = catalog.as_array().unwrap().iter().find(|entry| entry["id"] == "devis").unwrap();
        assert_eq!(own["conflict"], false, "son propre module n’est pas un conflit");
        assert_eq!(own["own"]["version"], "1.0.0");
        let publications = call(&author, "marketplace.publications", json!({})).await.unwrap();
        let entry = publications.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
        assert_eq!((entry["marketplace"].as_str(), entry["modified"].as_bool()), (Some("equipe"), Some(false)));
        fs::write(author_space.page_file("devis", "liste"), format!("{PAGE}// retouche\n")).unwrap();
        git::commit_all(&author_space.root, "Retouche").unwrap();
        let publications = call(&author, "marketplace.publications", json!({})).await.unwrap();
        let entry = publications.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
        assert_eq!(entry["modified"], true, "modifié depuis sa publication");
        // Le plan de publication les range dans l’ordre des dépendances et nomme ce qui a changé.
        let plan = call(&author, "marketplace.publishPlan", json!({ "marketplace": "equipe" })).await.unwrap();
        let order: Vec<&str> = plan["modules"].as_array().unwrap().iter().filter_map(|entry| entry["module"].as_str()).collect();
        assert_eq!(order, ["crm", "devis"]);
        assert_eq!(plan["modules"][1]["changedFiles"], json!(["pages/liste.tsx"]));
        assert_eq!(plan["modules"][1]["version"], "1.0.1");

        let (reader, reader_space) = desk(root.path(), "lecteur");
        call(&reader, "marketplace.add", json!({ "url": remote })).await.unwrap();
        call(&reader, "marketplace.install", json!({ "marketplace": "marketplace", "module": "devis" })).await.unwrap();

        // Un correctif de la dépendance arrive avec la mise à jour du module qui l’utilise.
        publish("crm", "1.0.1").await.unwrap();
        publish("devis", "1.0.1").await.unwrap();
        let updates = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
        let devis_update = updates.as_array().unwrap().iter().find(|entry| entry["module"] == "devis").unwrap();
        assert_eq!(devis_update["dependencies"], json!([{ "module": "crm", "name": "CRM", "action": "update", "version": "1.0.1" }]));
        call(&reader, "marketplace.update", json!({ "module": "devis" })).await.unwrap();
        assert_eq!(reader_space.module("crm").unwrap().version, "1.0.1");

        // Une nouvelle majeure de la dépendance reste signalée, mais bloquée : « devis » demande la v1.
        publish("crm", "2.0.0").await.unwrap();
        let updates = call(&reader, "marketplace.updates", json!({ "refresh": true })).await.unwrap();
        let crm_update = updates.as_array().unwrap().iter().find(|entry| entry["module"] == "crm").unwrap();
        assert_eq!(crm_update["available"], "2.0.0");
        assert!(crm_update["blocked"].as_str().unwrap().contains("« Devis » demande"), "{crm_update}");
        let refused = call(&reader, "marketplace.update", json!({ "module": "crm" })).await.unwrap_err();
        assert!(refused.message.contains("nouvelle version majeure"), "{}", refused.message);
        let all = call(&reader, "marketplace.updateAll", json!({})).await.unwrap();
        assert_eq!((all["updated"].as_array().unwrap().len(), all["failed"].as_array().unwrap().len()), (0, 0));
        let plan = call(&reader, "marketplace.updatePlan", json!({})).await.unwrap();
        assert_eq!(plan["blocked"][0]["module"], "crm", "{plan}");
        assert_eq!(reader_space.module("crm").unwrap().version, "1.0.1");

        // Le marketplace ne tient que la dernière version de chaque module : un « devis » pour la v1 ne s’y publie
        // plus, et le dit.
        let blocked = publish("devis", "1.0.2").await.unwrap_err();
        assert!(blocked.message.contains("dépendance"), "{}", blocked.message);
    }

    /// Un espace de travail ne s’ouvre pas sur un marketplace, et un marketplace ne se branche pas sur un espace.
    #[tokio::test]
    async fn a_workspace_and_a_marketplace_stay_apart() {
        let root = tempfile::tempdir().unwrap();
        let remote = bare_remote(root.path());
        let (author, author_space) = desk(root.path(), "auteur");
        author_module(&author_space);
        call(&author, "marketplace.add", json!({ "url": remote, "name": "Équipe" })).await.unwrap();
        call(&author, "marketplace.publish", json!({ "module": "suivi", "marketplace": "equipe", "version": "1.0.0" }))
            .await
            .unwrap();

        let clone = clone_dir(&author, "equipe");
        assert!(refuse_as_workspace(&author, &clone).is_err(), "le clone d’Alfred");
        let checkout = root.path().join("copie");
        git::run(root.path(), &["clone", "-q", &remote, &checkout.to_string_lossy()]).unwrap();
        let refused = refuse_as_workspace(&author, &checkout).unwrap_err();
        assert!(refused.message.contains("pas un espace de travail"), "{}", refused.message);
        assert!(refuse_as_workspace(&author, Path::new(&remote)).unwrap_err().message.contains("dépôt git nu"));
        assert!(refuse_as_workspace(&author, &author_space.root).is_ok());
        assert!(refuse_as_workspace(&author, &root.path().join("nouveau")).is_ok());

        let space_url = author_space.root.to_string_lossy().to_string();
        let refused = call(&author, "marketplace.add", json!({ "url": space_url })).await.unwrap_err();
        assert!(refused.message.contains("espace de travail"), "{}", refused.message);
        assert_eq!(call(&author, "marketplace.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    }
}
