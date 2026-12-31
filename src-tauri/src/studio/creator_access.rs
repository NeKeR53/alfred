//! Droit de créer : le mode créateur et la création de modules demandent le droit d’écrire dans au moins un des
//! marketplaces branchés (règle d’Alexandre, 17 décembre 2026).
//!
//! Le droit se demande au serveur, sans rien savoir de lui (GitHub, GitLab, Bitbucket…) : un envoi à blanc
//! (`git push --dry-run`), avec les identifiants git du poste. Le serveur vérifie le droit d’écrire avant de répondre ;
//! rien n’est envoyé, aucune branche n’est créée. Une branche protégée ne se voit pas ainsi : la publication la dira.
//!
//! - La réponse n’est jamais gardée sur le disque : au lancement, le droit est inconnu jusqu’à la première réponse.
//! - Un marketplace injoignable ne donne pas le droit, même s’il le donnait avant : sans réseau, pas de mode créateur.
//! - Vérifié au lancement, quand la liste des marketplaces change, à leur rafraîchissement, et à la demande.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::marketplace::api::SharedModules;
use crate::{platform::git, platform::git_network};

pub use crate::studio::api::PROFILE_SETTING;
/// Le droit vient d’être vérifié : `Report`.
pub const CHECKED: &str = "creator:access";

/// Branche nommée par l’envoi à blanc ; elle n’est jamais créée.
const PROBE_REF: &str = "HEAD:refs/heads/alfred-droit-ecriture";
/// Au-delà, un marketplace compte comme injoignable.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 30 });
/// Marketplaces interrogés en même temps.
const PARALLEL: usize = 4;
/// Un rafraîchissement ne redemande pas un droit accordé il y a moins que ça (le lancement fait les deux).
const FRESH: Duration = Duration::from_secs(60);

/// Commandes de l’agent qui créent ou changent le code d’un module. `declare_client` n’en est une que pour un nouveau
/// service : ajouter un compte à un service installé reste permis à tous.
pub(crate) const CREATION_TOOLS: [&str; 11] = [
    "mockup",
    "layout_plan",
    "place_page",
    "delete_page",
    "declare_function",
    "declare_webhook",
    "remove_webhook",
    "declare_schedule",
    "remove_schedule",
    "set_libraries",
    "edit_module",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Right {
    Writable,
    Refused,
    /// Pas de réponse : le droit n’a pas pu être vérifié.
    Unreachable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Aucun marketplace branché.
    None,
    Refused,
    Unreachable,
}

/// Ce que l’interface affiche. `allowed` absent : pas encore vérifié.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub allowed: Option<bool>,
    pub reason: Option<Reason>,
    pub marketplaces: BTreeMap<String, Right>,
}

impl Report {
    fn of(marketplaces: BTreeMap<String, Right>) -> Self {
        let has = |right: Right| marketplaces.values().any(|found| *found == right);
        let reason = if has(Right::Writable) {
            None
        } else if has(Right::Unreachable) {
            Some(Reason::Unreachable)
        } else if marketplaces.is_empty() {
            Some(Reason::None)
        } else {
            Some(Reason::Refused)
        };
        Self { allowed: Some(reason.is_none()), reason, marketplaces }
    }
}

pub struct Access {
    known: tokio::sync::watch::Sender<Report>,
    /// Une vérification à la fois.
    turn: tokio::sync::Mutex<()>,
    started: AtomicU64,
    finished: Mutex<Option<Instant>>,
    /// Posé par les tests seulement : le droit est acquis, aucun serveur n’est interrogé.
    granted: AtomicBool,
}

impl Default for Access {
    fn default() -> Self {
        Self {
            known: tokio::sync::watch::Sender::new(Report::default()),
            turn: tokio::sync::Mutex::new(()),
            started: AtomicU64::new(0),
            finished: Mutex::new(None),
            granted: AtomicBool::new(cfg!(test)),
        }
    }
}

impl Access {
    /// Réservé aux tests (`testing::grant_creation`) : ceux qui ne portent pas sur ce droit.
    pub fn grant(&self, granted: bool) {
        self.granted.store(granted, Ordering::SeqCst);
    }

    fn report(&self) -> Report {
        if self.granted.load(Ordering::SeqCst) {
            return Report { allowed: Some(true), ..Report::default() };
        }
        self.known.borrow().clone()
    }
}

pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    let report = match command {
        // Ce qu’on sait déjà, sans attendre le réseau.
        "creator.access" => access(state).report(),
        "creator.check" => check(state).await,
        _ => return None,
    };
    Some(serde_json::to_value(report).map_err(AppError::from))
}

/// Première vérification, au lancement.
pub fn start(state: Arc<AppState>) {
    crate::kernel::blocking::spawn(async move {
        check(&state).await;
    });
}

/// Après une commande qui a changé ou rafraîchi les marketplaces : le droit suit, en arrière-plan.
pub fn follow(state: &Arc<AppState>, command: &str, args: &Value) {
    let refreshed = command == "marketplace.refresh"
        || (command == "marketplace.updates" && args.get("refresh").and_then(Value::as_bool) == Some(true));
    let changed = matches!(command, "marketplace.add" | "marketplace.remove");
    if !(refreshed || changed) || access(state).granted.load(Ordering::SeqCst) {
        return;
    }
    let fresh = access(state).report().allowed == Some(true)
        && access(state).finished.lock().is_ok_and(|at| at.is_some_and(|at| at.elapsed() < FRESH));
    if refreshed && fresh {
        return;
    }
    start(state.clone());
}

/// Le droit de créer, demandé aux marketplaces, dans cette instance d’Alfred ; jamais gardé d’un lancement à l’autre.
fn access(state: &AppState) -> Arc<Access> {
    state.part()
}

/// Redemande le droit à chaque marketplace. Un appel qui attend derrière une vérification commencée après lui en prend
/// le résultat.
pub async fn check(state: &Arc<AppState>) -> Report {
    let access = access(state);
    if access.granted.load(Ordering::SeqCst) {
        return access.report();
    }
    let asked = access.started.load(Ordering::SeqCst);
    let _turn = access.turn.lock().await;
    if access.started.load(Ordering::SeqCst) > asked {
        return access.report();
    }
    access.started.fetch_add(1, Ordering::SeqCst);
    let report = ask_all(state).await;
    if let Ok(mut finished) = access.finished.lock() {
        *finished = Some(Instant::now());
    }
    tell(state, report.clone());
    report
}

async fn ask_all(state: &Arc<AppState>) -> Report {
    let unverified = Report { allowed: Some(false), reason: Some(Reason::Unreachable), marketplaces: BTreeMap::new() };
    let marketplaces = match state.port::<dyn SharedModules>().addresses(state) {
        Ok(marketplaces) => marketplaces,
        // Une liste illisible n’est pas une liste vide : le droit n’a pas pu être vérifié.
        Err(error) => {
            log::warn!("droit de créer non vérifié : {}", error.message);
            return unverified;
        }
    };
    let dir = state.data_dir.join("droit-ecriture");
    if !marketplaces.is_empty() {
        let prepared = dir.clone();
        if !matches!(tokio::task::spawn_blocking(move || prepare(&prepared)).await, Ok(Ok(()))) {
            log::warn!("droit de créer non vérifié : le dépôt de l’essai n’a pas pu être préparé");
            return unverified;
        }
    }
    let slots = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
    let mut asking = tokio::task::JoinSet::new();
    let mut rights = BTreeMap::new();
    for (id, url) in marketplaces {
        // Sans réponse (tâche interrompue), le droit n’est pas donné.
        rights.insert(id.clone(), Right::Unreachable);
        let (slots, dir) = (slots.clone(), dir.clone());
        asking.spawn(crate::kernel::blocking::off_workers(async move {
            let _slot = slots.acquire_owned().await;
            // L’échéance arrête git lui-même : abandonner la réponse ne l’arrêtait pas.
            let deadline = Instant::now() + PATIENCE;
            let asked = tokio::task::spawn_blocking(move || ask(&dir, &url, deadline));
            let right = match tokio::time::timeout(PATIENCE, asked).await {
                Ok(Ok(right)) => right,
                _ => Right::Unreachable,
            };
            (id, right)
        }));
    }
    while let Some(answer) = asking.join_next().await {
        let Ok((id, right)) = answer else { continue };
        rights.insert(id, right);
        // Un seul oui suffit : un marketplace lent ne retient pas celui qui a répondu.
        if right == Right::Writable && access(state).report().allowed != Some(true) {
            tell(state, Report::of(rights.clone()));
        }
    }
    Report::of(rights)
}

/// Retient la réponse et l’annonce, même inchangée : une interface qui a perdu une annonce se remet à jour seule à la
/// vérification suivante.
fn tell(state: &AppState, report: Report) {
    access(state).known.send_replace(report.clone());
    state.emit(CHECKED, serde_json::to_value(&report).unwrap_or_default());
}

/// Dépôt d’un seul commit vide, d’où part l’essai : le clone d’un marketplace n’est ni lu ni retenu.
fn prepare(dir: &Path) -> AppResult<()> {
    if dir.join(".git").exists() && git::run(dir, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok() {
        return Ok(());
    }
    crate::kernel::adapters::atomic::remove_tree(dir)?;
    std::fs::create_dir_all(dir)?;
    git::init(dir)?;
    git::empty_commit(dir)
}

/// Variables de git pendant l’essai. Aucune dans Alfred : les identifiants du poste servent. Dans les tests, aucun
/// gestionnaire d’identifiants : sur un 401, celui de Windows prend jusqu’à 3,7 s processeur plein, contre 0,5 s sans
/// lui, et les tests mesuraient ce programme, pas Alfred. Pas dans la configuration du dépôt de l’essai : `prepare`
/// refait un dépôt dont la configuration nomme un programme, et l’effaçait.
fn probe_env() -> Vec<(&'static str, String)> {
    if !cfg!(test) {
        return Vec::new();
    }
    [("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "credential.helper"), ("GIT_CONFIG_VALUE_0", "")]
        .map(|(name, value)| (name, value.to_string()))
        .to_vec()
}

/// Demande au serveur le droit d’écrire, sans rien lui envoyer.
fn ask(dir: &Path, url: &str, deadline: Instant) -> Right {
    let push = ["push", "--dry-run", "--quiet", "--no-verify", "--", url, PROBE_REF];
    match git_network::remote_git_until(dir, &push, &probe_env(), Some(deadline)) {
        Ok(_) => Right::Writable,
        Err(error) if unanswered(&git_network::stderr_of(&error)) => Right::Unreachable,
        Err(_) => Right::Refused,
    }
}

/// Le serveur n’a pas répondu sur le droit : réseau, proxy, certificat ou panne du serveur.
fn unanswered(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    git_network::connection_failure(stderr)
        || git_network::certificate_failure(stderr)
        || ["proxy", "error: 407", "error: 5", "operation too slow", "early eof", "empty reply", "ssl connect error"]
            .iter()
            .any(|needle| lower.contains(needle))
}

/// Refuse si la personne n’a pas le droit de créer. Un droit connu suffit ; sinon il est redemandé, et la première
/// réponse favorable est la bonne.
pub async fn require(state: &Arc<AppState>) -> AppResult<()> {
    if access(state).report().allowed == Some(true) {
        return Ok(());
    }
    let mut known = access(state).known.subscribe();
    let asked = state.clone();
    let checking = crate::kernel::blocking::spawn(async move { check(&asked).await });
    let report = tokio::select! {
        answer = checking => answer.unwrap_or_default(),
        Ok(report) = known.wait_for(|report| report.allowed == Some(true)) => report.clone(),
    };
    if report.allowed == Some(true) {
        return Ok(());
    }
    Err(refusal(&report))
}

fn refusal(report: &Report) -> AppError {
    match report.reason {
        Some(Reason::None) => AppError::new(
            "Créer des modules demande une source où vous avez le droit d’écrire : aucune source n’est branchée.",
        ),
        Some(Reason::Refused) => {
            AppError::new("Créer des modules est bloqué : aucune de vos sources ne vous donne le droit d’écrire.")
        }
        _ => AppError::new(
            "Créer des modules est bloqué : vos sources n’ont pas répondu, votre droit d’écrire n’a pas pu être vérifié.",
        ),
    }
}

/// Avant une commande de l’agent : celles qui créent demandent le droit.
pub async fn require_for_tool(state: &Arc<AppState>, tool: &str, args: &Value) -> AppResult<()> {
    let creates = CREATION_TOOLS.contains(&tool) || (tool == "declare_client" && new_client(state, args));
    if creates {
        require(state).await?;
    }
    Ok(())
}

pub(crate) fn new_client(state: &AppState, args: &Value) -> bool {
    let id = args["client"]["id"].as_str().unwrap_or_default();
    let known: Option<PathBuf> = state.try_space().map(|space| crate::kernel::space::client_path(&space, id));
    !known.is_some_and(|path| path.is_file())
}

/// Ce que `space_overview` dit à l’agent quand la création est bloquée ; `None` sinon.
pub fn notice(state: &AppState) -> Option<String> {
    let report = access(state).report();
    (report.allowed == Some(false)).then(|| {
        format!(
            "{} N’écris aucun fichier de module : dis-le à l’utilisateur.",
            refusal(&report).message
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use std::io::{Read, Write};

    use super::*;
    use crate::entry::dispatch::dispatch;

    /// Serveur git qui répond toujours `status` ; `None` : il accepte la connexion et ne répond jamais.
    fn server(status: Option<&'static str>) -> String {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            for mut stream in listener.incoming().flatten() {
                let Some(status) = status else {
                    kept.push(stream);
                    continue;
                };
                let _ = stream.read(&mut [0u8; 4096]);
                let _ = stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}/equipe/modules.git")
    }

    /// Port où personne n’écoute : la prise le garde, sans `listen`, pour qu’aucun autre test ne le reprenne.
    fn closed() -> (tokio::net::TcpSocket, String) {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = socket.local_addr().unwrap().port();
        (socket, format!("http://127.0.0.1:{port}/equipe/modules.git"))
    }

    /// Serveur qui ne répond jamais, et le nombre de connexions reçues puis encore ouvertes.
    fn mute() -> (String, Arc<[AtomicU64; 2]>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let counts: Arc<[AtomicU64; 2]> = Arc::default();
        let seen = counts.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                seen[0].fetch_add(1, Ordering::SeqCst);
                seen[1].fetch_add(1, Ordering::SeqCst);
                let seen = seen.clone();
                std::thread::spawn(move || {
                    while matches!(stream.read(&mut [0u8; 4096]), Ok(read) if read > 0) {}
                    seen[1].fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        (format!("http://127.0.0.1:{port}/equipe/modules.git"), counts)
    }

    struct Desk {
        root: tempfile::TempDir,
        state: Arc<AppState>,
    }

    impl Desk {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let state = AppState::new(&root.path().join("donnees")).unwrap();
            access(&state).grant(false);
            Self { root, state }
        }

        /// Dépôt du poste, où l’on peut écrire.
        fn writable(&self) -> String {
            let remote = self.root.path().join("distant.git");
            std::fs::create_dir_all(&remote).unwrap();
            git::run(&remote, &["init", "-q", "--bare", "-b", "main"]).unwrap();
            remote.to_string_lossy().into_owned()
        }

        fn plug(&self, marketplaces: &[(&str, &str)]) {
            let list: Vec<Value> = marketplaces
                .iter()
                .map(|(id, url)| json!({ "id": id, "url": url, "name": id, "addedAt": "2026-12-17T00:00:00Z" }))
                .collect();
            let db = self.state.app_db.lock().unwrap();
            crate::kernel::app_db::set_setting(&db, "marketplaces", &json!(list)).unwrap();
        }

        async fn choose_creator(&self) -> AppResult<Value> {
            dispatch(self.state.clone(), "settings.set", json!({ "key": PROFILE_SETTING, "value": "creator" })).await
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn un_seul_marketplace_avec_ecriture_suffit_et_les_autres_restent_fermes() {
        let desk = Desk::new();
        let (writable, refused) = (desk.writable(), server(Some("403 Forbidden")));
        desk.plug(&[("a", &refused), ("b", &writable), ("c", &refused)]);
        desk.choose_creator().await.unwrap();
        let report = check(&desk.state).await;
        assert_eq!(report.allowed, Some(true));
        assert_eq!(report.marketplaces["a"], Right::Refused);
        assert_eq!(report.marketplaces["b"], Right::Writable);
        assert_eq!(report.marketplaces["c"], Right::Refused);
        // L’essai n’a rien écrit chez le serveur.
        assert_eq!(git::run(Path::new(&writable), &["for-each-ref"]).unwrap(), "");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sans_marketplace_ou_sans_ecriture_le_mode_createur_est_refuse() {
        let desk = Desk::new();
        assert!(desk.choose_creator().await.unwrap_err().message.contains("aucune source n’est branchée"));
        // Dépôt public : lecture sans compte, écriture refusée faute d’identifiants (401) ; puis un vrai refus (403).
        for status in ["401 Unauthorized", "403 Forbidden", "404 Not Found"] {
            desk.plug(&[("a", &server(Some(status)))]);
            let refused = desk.choose_creator().await.unwrap_err().message;
            assert!(refused.contains("ne vous donne le droit d’écrire"), "{status} : {refused}");
        }
        // Le profil utilisateur, lui, se choisit toujours.
        dispatch(desk.state.clone(), "settings.set", json!({ "key": PROFILE_SETTING, "value": "user" })).await.unwrap();
    }

    /// Un gestionnaire d’identifiants du poste laisse une trace quand git l’appelle : l’essai des tests n’en laisse pas.
    #[tokio::test(flavor = "multi_thread")]
    async fn l_essai_n_appelle_pas_le_gestionnaire_d_identifiants_du_poste() {
        let desk = Desk::new();
        let url = server(Some("401 Unauthorized"));
        desk.plug(&[("a", &url)]);
        // Le dépôt de l’essai tel que la vérification le laisse.
        assert_eq!(check(&desk.state).await.marketplaces["a"], Right::Refused);
        let probe = desk.state.data_dir.join("droit-ecriture");
        let settings = desk.root.path().join("gitconfig");
        std::fs::write(&settings, "[credential]\n\thelper = \"!echo appel >> appels; :\"\n").unwrap();
        let system = [("GIT_CONFIG_SYSTEM", settings.to_string_lossy().into_owned())];
        let push = ["push", "--dry-run", "--quiet", "--no-verify", "--", url.as_str(), PROBE_REF];
        let called = |env: &[(&str, String)]| {
            crate::platform::git_network::remote_git_with(&probe, &push, env).unwrap_err();
            probe.join("appels").exists()
        };
        assert!(!called(&[probe_env().as_slice(), &system].concat()));
        // Contre-épreuve : sans ces variables, git l’appelle.
        assert!(called(&system));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn un_marketplace_injoignable_retire_le_droit_et_le_rend_a_son_retour() {
        let desk = Desk::new();
        let writable = desk.writable();
        desk.plug(&[("a", &writable)]);
        assert_eq!(check(&desk.state).await.allowed, Some(true));
        let mut events = desk.state.events.subscribe();
        let (_held, nobody) = closed();
        for url in [nobody, server(Some("503 Service Unavailable"))] {
            desk.plug(&[("a", &url)]);
            let report = check(&desk.state).await;
            assert_eq!((report.allowed, report.reason), (Some(false), Some(Reason::Unreachable)), "{url}");
            assert!(desk.choose_creator().await.unwrap_err().message.contains("n’ont pas répondu"));
        }
        assert_eq!(events.try_recv().unwrap().name, CHECKED);
        desk.plug(&[("a", &writable)]);
        desk.choose_creator().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn un_marketplace_muet_ne_retient_ni_l_ecran_ni_celui_qui_a_repondu() {
        let desk = Desk::new();
        let (writable, (mute, connections)) = (desk.writable(), mute());
        desk.plug(&[("a", &mute), ("b", &writable)]);
        let started = Instant::now();
        start(desk.state.clone());
        let known = dispatch(desk.state.clone(), "creator.access", json!({})).await.unwrap();
        assert_eq!(known["allowed"], Value::Null);
        assert!(started.elapsed() < Duration::from_secs(1));
        // Le oui de `b` suffit, sans attendre `a`.
        desk.choose_creator().await.unwrap();
        assert!(started.elapsed() < PATIENCE, "{:?}", started.elapsed());
        // Seul, le muet est abandonné.
        desk.plug(&[("a", &mute)]);
        let report = check(&desk.state).await;
        assert_eq!((report.allowed, report.reason), (Some(false), Some(Reason::Unreachable)));
        // Abandonné veut dire arrêté : plus aucun git ne tient sa connexion.
        let abandoned = Instant::now();
        while connections[1].load(Ordering::SeqCst) > 0 {
            assert!(abandoned.elapsed() < Duration::from_secs(5), "git tourne encore");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(connections[0].load(Ordering::SeqCst) > 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sans_le_droit_l_agent_ne_cree_rien_mais_garde_le_reste() {
        let desk = Desk::new();
        let space = desk.root.path().join("espace");
        dispatch(desk.state.clone(), "space.open", json!({ "path": space, "name": "Maison" })).await.unwrap();
        check(&desk.state).await;
        for (tool, args) in [
            ("place_page", json!({ "title": "Factures" })),
            ("mockup", json!({ "title": "Factures" })),
            ("declare_client", json!({ "client": { "id": "jira", "label": "Jira" } })),
        ] {
            let refused = crate::entry::agent_tools::run_tool(&desk.state, "c1", tool, &args).await.unwrap_err().message;
            assert!(refused.contains("aucune source n’est branchée"), "{tool} : {refused}");
        }
        let overview = crate::entry::agent_tools::run_tool(&desk.state, "c1", "space_overview", &json!({})).await.unwrap();
        assert_eq!(overview["creation"]["allowed"], json!(false));
        assert_eq!(overview["modules"].as_array().map(Vec::len), Some(0));
        let skill = dispatch(desk.state.clone(), "skills.createModule", json!({ "name": "pptx" })).await.unwrap_err();
        assert!(skill.message.contains("aucune source n’est branchée"), "{}", skill.message);
        // Un compte de plus pour un service déjà là reste permis.
        std::fs::create_dir_all(space.join("clients")).unwrap();
        std::fs::write(space.join("clients/jira.json"), "{}").unwrap();
        let args = json!({ "client": { "id": "jira", "label": "Jira" } });
        assert!(require_for_tool(&desk.state, "declare_client", &args).await.is_ok());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn le_droit_suit_la_liste_des_marketplaces() {
        let desk = Desk::new();
        let writable = desk.writable();
        let mut known = access(&desk.state).known.subscribe();
        let added = dispatch(desk.state.clone(), "marketplace.add", json!({ "url": writable })).await.unwrap();
        let wait = Duration::from_secs(20);
        tokio::time::timeout(wait, known.wait_for(|report| report.allowed == Some(true))).await.unwrap().unwrap();
        dispatch(desk.state.clone(), "marketplace.remove", json!({ "id": added["id"] })).await.unwrap();
        let gone = tokio::time::timeout(wait, known.wait_for(|report| report.allowed == Some(false))).await.unwrap();
        assert_eq!(gone.unwrap().reason, Some(Reason::None));
    }

    #[test]
    fn un_refus_ne_se_confond_pas_avec_une_panne() {
        for stderr in [
            "fatal: unable to access 'https://h/x.git/': Could not resolve host: h",
            "ssh: Could not resolve hostname h: nodename nor servname provided",
            "ssh: connect to host h port 22: Operation timed out",
            "fatal: unable to access 'https://h/': The requested URL returned error: 502",
            "fatal: unable to access 'https://h/': SSL certificate problem: unable to get local issuer certificate",
        ] {
            assert!(unanswered(stderr), "{stderr}");
        }
        for stderr in [
            "remote: Permission to a/b.git denied to c.\nfatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 403",
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            // Git for Windows, gestionnaire d’identifiants sans compte pour cette adresse.
            "fatal: Cannot prompt because user interactivity has been disabled.\nfatal: unable to get password from user",
            "ERROR: Permission to a/b.git denied to c.\nfatal: Could not read from remote repository.",
            "git@h: Permission denied (publickey).\nfatal: Could not read from remote repository.",
        ] {
            assert!(!unanswered(stderr), "{stderr}");
        }
    }
}
