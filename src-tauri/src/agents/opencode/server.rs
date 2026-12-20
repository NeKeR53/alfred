//! `opencode serve` privé à Alfred : 127.0.0.1, port libre, mot de passe aléatoire passé par l'environnement (jamais
//! en argument ni dans un journal), appairage dont le jeton reste dans le client Rust. Ce n'est pas le service
//! d'arrière-plan de l'utilisateur. Repris de OneApp (ADR 0022). `pool.rs` le partage entre les conversations.
use super::enclosure::Sandbox;
use super::generated::Client;
use crate::error::AppError;
use crate::process_tree::OwnedProcess;
use std::io::{BufRead, BufReader};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::{path::Path, process::Stdio, time::{Duration, Instant}};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) struct Server {
    pub base_url: String,
    /// Client des requêtes courtes, avec un délai.
    pub api: Client,
    /// Client du flux SSE, sans délai global.
    pub stream: Client,
    process: OwnedProcess,
    exited: std::sync::Arc<AtomicBool>,
    stopped: AtomicBool,
    /// Dossiers déjà ouverts sur ce serveur, avec l’heure : OpenCode charge les fournisseurs de chacun à sa première
    /// lecture (`models_on`).
    opened: Mutex<HashMap<String, Instant>>,
}

/// Processus du serveur lancé, avant l’appairage.
struct Launched {
    process: OwnedProcess,
    stdout: Box<dyn std::io::Read + Send>,
    /// Attend la fin du processus.
    wait: Box<dyn FnOnce() + Send>,
    base_url: String,
}

async fn launch(program: &Path, cwd: &str, env: Vec<(&'static str, String)>, password: &str, sandbox: Option<&Sandbox>) -> Result<Launched, AppError> {
    #[cfg(windows)]
    if let Some(Sandbox::Restricted { agent }) = sandbox {
        return restricted(program, cwd, env, password, agent);
    }
    direct(program, cwd, env, password, sandbox)
}

/// Lance `opencode serve` par une commande, sous le bac à sable s’il l’enveloppe (Seatbelt, bubblewrap).
fn direct(program: &Path, cwd: &str, env: Vec<(&'static str, String)>, password: &str, sandbox: Option<&Sandbox>) -> Result<Launched, AppError> {
    let port = free_port()?;
    let mut command = match sandbox {
        Some(Sandbox::Wrapped { program: wrapper, args }) => {
            let mut command = crate::agents::command(wrapper, Some(cwd));
            command.args(args).arg(program);
            command
        }
        _ => crate::agents::command(program, Some(cwd)),
    };
    command
        .args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
        .envs(env)
        .env("OPENCODE_SERVER_PASSWORD", password)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (mut child, process) = crate::process_tree::spawn(&mut command)
        .map_err(|error| AppError::new(format!("Impossible de lancer opencode : {error}")))?;
    let stdout = child.stdout.take().ok_or_else(unavailable)?;
    Ok(Launched {
        process,
        stdout: Box::new(stdout),
        wait: Box::new(move || {
            let _ = child.wait();
        }),
        base_url: format!("http://127.0.0.1:{port}"),
    })
}

/// Windows : lance `opencode serve` avec le jeton restreint de l’agent (`enclosure_windows.rs`) ; ses commandes en
/// héritent. Alfred le joint sur la boucle locale, comme un serveur partagé.
#[cfg(windows)]
fn restricted(program: &Path, cwd: &str, env: Vec<(&'static str, String)>, password: &str, agent: &str) -> Result<Launched, AppError> {
    use super::enclosure_windows as windows;
    let port = free_port()?;
    let failed = |error: String| AppError::new(format!("Impossible de lancer opencode : {error}"));
    let sid = windows::Sid::parse(&super::enclosure::agent_sid(agent)).map_err(failed)?;
    let token = windows::restricted_token(&sid).map_err(failed)?;
    // L’environnement complet d’Alfred, puis celui du serveur. Git Bash (msys) ne démarre pas sous un jeton restreint :
    // les commandes de l’agent passent par PowerShell, qu’OpenCode sait conduire (`SHELL`).
    let powershell = format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    let mut variables: Vec<(String, String)> =
        std::env::vars().filter(|(name, _)| !name.is_empty() && !name.starts_with('=')).collect();
    let extra = [("OPENCODE_SERVER_PASSWORD".to_owned(), password.to_owned()), ("SHELL".to_owned(), powershell)];
    for (name, value) in env.into_iter().map(|(name, value)| (name.to_owned(), value)).chain(extra) {
        variables.retain(|(known, _)| !known.eq_ignore_ascii_case(&name));
        variables.push((name, value));
    }
    let args = ["serve", "--hostname", "127.0.0.1", "--port"].map(String::from).into_iter().chain([port.to_string()]).collect::<Vec<_>>();
    let launch = windows::Launch {
        container: None,
        token: Some({ use std::os::windows::io::AsRawHandle; token.as_raw_handle() as _ }),
        command_line: windows::command_line(program, &args),
        cwd: Path::new(cwd),
        env: variables,
        merge_errors: false,
    };
    let spawned = windows::spawn(launch);
    drop(token);
    let spawned = spawned.map_err(failed)?;
    let process = crate::process_tree::adopt(spawned.pid);
    let handle = spawned.process;
    Ok(Launched {
        process,
        stdout: Box::new(spawned.stdout),
        wait: Box::new(move || {
            windows::wait(&handle);
        }),
        base_url: format!("http://127.0.0.1:{port}"),
    })
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

fn random_secret() -> String {
    // Deux UUID v4 tirés du générateur du système : 244 bits aléatoires.
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn free_port() -> Result<u16, AppError> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|_| AppError::new("Aucun port local n’est disponible."))
}

pub(super) fn unavailable() -> AppError {
    AppError::new("Le serveur OpenCode d’Alfred ne répond pas.")
}

fn http(secret: &str, timeout: Option<Duration>) -> Result<reqwest013::Client, AppError> {
    use base64::Engine;
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("opencode:{secret}"));
    let mut value = reqwest013::header::HeaderValue::from_str(&format!("Basic {basic}"))
        .map_err(|_| unavailable())?;
    value.set_sensitive(true);
    let mut headers = reqwest013::header::HeaderMap::new();
    headers.insert(reqwest013::header::AUTHORIZATION, value);
    let mut builder = reqwest013::Client::builder()
        .default_headers(headers)
        .no_proxy()
        .connect_timeout(Duration::from_secs(5));
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder.build().map_err(|_| unavailable())
}

impl Server {
    /// Lance le serveur avec `env` (réglages communs à ses sessions) et l'appaire. Avec `sandbox`, le serveur et tout ce
    /// qu’il lance restent dans le bac à sable de la clôture (`enclosure.rs`).
    pub async fn start(
        program: &Path,
        cwd: &str,
        env: Vec<(&'static str, String)>,
        sandbox: Option<&Sandbox>,
    ) -> Result<Self, AppError> {
        let password = random_secret();
        let launched = launch(program, cwd, env, &password, sandbox).await?;
        let stdout = launched.stdout;
        let (ready_sender, ready) = tokio::sync::oneshot::channel::<bool>();
        // La sortie standard est lue jusqu’au bout, pour que le serveur ne se bloque jamais.
        std::thread::spawn(move || {
            let mut sender = Some(ready_sender);
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.contains("listening") {
                    if let Some(sender) = sender.take() {
                        let _ = sender.send(true);
                    }
                }
            }
        });
        let exited = std::sync::Arc::new(AtomicBool::new(false));
        let flag = exited.clone();
        let wait = launched.wait;
        std::thread::spawn(move || {
            wait();
            flag.store(true, Ordering::SeqCst);
        });
        let ready = tokio::time::timeout(STARTUP_TIMEOUT, ready).await.ok().and_then(Result::ok).unwrap_or(false);
        let base_url = launched.base_url;
        let mut server = Self {
            api: Client::new_with_client(&base_url, http(&password, None)?),
            stream: Client::new_with_client(&base_url, http(&password, None)?),
            base_url,
            process: launched.process,
            exited,
            stopped: AtomicBool::new(false),
            opened: Mutex::default(),
        };
        if !ready {
            server.stop();
            return Err(AppError::new(
                "OpenCode n’a pas démarré son serveur local. Vérifiez son installation (version 2.1 ou plus).",
            ));
        }
        if let Err(error) = server.pair(&password).await {
            server.stop();
            return Err(error);
        }
        Ok(server)
    }

    /// `POST /api/pair` (mot de passe) puis `GET /auth/connect/{code}` : le jeton de session
    /// rendu remplace le mot de passe dans les clients.
    async fn pair(&mut self, password: &str) -> Result<(), AppError> {
        let authed =
            Client::new_with_client(&self.base_url, http(password, Some(REQUEST_TIMEOUT))?);
        let code = authed
            .server_pair()
            .await
            .map_err(|_| unavailable())?
            .into_inner();
        let mut headers = reqwest013::header::HeaderMap::new();
        headers.insert(
            reqwest013::header::ACCEPT,
            reqwest013::header::HeaderValue::from_static("application/json"),
        );
        let anonymous = reqwest013::Client::builder()
            .default_headers(headers)
            .no_proxy()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| unavailable())?;
        let session = Client::new_with_client(&self.base_url, anonymous)
            .server_connect(&code.code)
            .await
            .map_err(|_| unavailable())?
            .into_inner();
        self.api =
            Client::new_with_client(&self.base_url, http(&session.token, Some(REQUEST_TIMEOUT))?);
        self.stream = Client::new_with_client(&self.base_url, http(&session.token, None)?);
        Ok(())
    }

    /// Arrête le serveur et tout ce qu'il a lancé (commandes, serveurs MCP).
    pub fn stop(&self) {
        if !self.stopped.swap(true, Ordering::SeqCst) {
            let _ = self.process.terminate();
        }
    }

    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst) || self.stopped.load(Ordering::SeqCst)
    }

    /// Première lecture de ce dossier sur ce serveur.
    pub fn opened_at(&self, cwd: &str) -> Instant {
        match self.opened.lock() {
            Ok(mut opened) => *opened.entry(cwd.to_owned()).or_insert_with(Instant::now),
            Err(_) => Instant::now(),
        }
    }
}
