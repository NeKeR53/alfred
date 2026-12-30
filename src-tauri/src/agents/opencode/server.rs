//! `opencode serve` privé à Alfred : 127.0.0.1, port libre, mot de passe aléatoire passé par l'environnement (jamais
//! en argument ni dans un journal), appairage dont le jeton reste dans le client Rust. Ce n'est pas le service
//! d'arrière-plan de l'utilisateur. Repris de OneApp (ADR 0022). `pool.rs` le partage entre les conversations.
use super::enclosure::Sandbox;
use super::generated::Client;
use crate::kernel::error::AppError;
use crate::platform::process_tree::OwnedProcess;
use std::io::{BufRead, BufReader};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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
    exited: Arc<AtomicBool>,
    stopped: AtomicBool,
    /// Dossiers déjà ouverts sur ce serveur, avec l’heure : OpenCode charge les fournisseurs de chacun à sa première
    /// lecture (`models_on`).
    opened: Mutex<HashMap<String, Instant>>,
}

/// Processus du serveur lancé, avant l’appairage.
struct Launched {
    process: OwnedProcess,
    /// Sortie standard, puis sortie d’erreur si elle n’est pas dans la première.
    outputs: Vec<Box<dyn std::io::Read + Send>>,
    /// Attend la fin du processus et rend son code de sortie.
    wait: Box<dyn FnOnce() -> Option<i64> + Send>,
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
        .stderr(Stdio::piped());
    let (mut child, process) = crate::platform::process_tree::spawn(&mut command)
        .map_err(|error| AppError::new(format!("Impossible de lancer opencode : {error}")))?;
    let stdout = child.stdout.take().ok_or_else(unavailable)?;
    let stderr = child.stderr.take().ok_or_else(unavailable)?;
    Ok(Launched {
        process,
        outputs: vec![Box::new(stdout), Box::new(stderr)],
        wait: Box::new(move || child.wait().ok()?.code().map(i64::from)),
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
        merge_errors: true,
    };
    let spawned = windows::spawn(launch);
    drop(token);
    let spawned = spawned.map_err(failed)?;
    let process = crate::platform::process_tree::adopt(spawned.pid);
    let handle = spawned.process;
    Ok(Launched {
        process,
        outputs: vec![Box::new(spawned.stdout)],
        wait: Box::new(move || Some(i64::from(windows::wait(&handle)))),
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

/// Garde les dernières lignes dites par le serveur, bornées.
fn keep_line(said: &Mutex<VecDeque<String>>, line: String) {
    const LINES: usize = 6;
    if let Ok(mut said) = said.lock() {
        if !line.is_empty() {
            said.push_back(line.chars().take(300).collect());
            if said.len() > LINES {
                said.pop_front();
            }
        }
    }
}

/// Le serveur n’a pas démarré : ce qui s’est passé, et ce qu’OpenCode en a dit. `code` : `None` s’il tournait encore,
/// `Some(None)` s’il a été tué.
fn not_started(code: Option<Option<i64>>, said: &str) -> AppError {
    let reason = match code {
        None => crate::kernel::i18n::fr("aucune réponse en 30 secondes").to_string(),
        Some(None) => crate::kernel::i18n::fr("arrêté par le système").to_string(),
        // Codes NTSTATUS de Windows : lisibles en hexadécimal.
        Some(Some(code)) => {
            let code = if code > 0xFFFF { format!("0x{code:08X}") } else { code.to_string() };
            crate::kernel::i18n::fr(format!("arrêté avec le code {code}"))
        }
    };
    if said.is_empty() {
        return AppError::new(format!("OpenCode n’a pas démarré son serveur local : {reason}."));
    }
    AppError::new(format!("OpenCode n’a pas démarré son serveur local : {reason}. OpenCode dit : {said}"))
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
        let (ready_sender, mut ready) = tokio::sync::mpsc::unbounded_channel::<()>();
        let said = Arc::new(Mutex::new(VecDeque::new()));
        // Les sorties sont lues jusqu’au bout, pour que le serveur ne se bloque jamais. Leurs dernières lignes disent
        // pourquoi un serveur n’a pas démarré.
        for output in launched.outputs {
            let (sender, said) = (ready_sender.clone(), said.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line).trim().to_owned();
                    if line.contains("listening") {
                        let _ = sender.send(());
                    }
                    keep_line(&said, line);
                }
            });
        }
        // Toutes les sorties fermées (serveur mort) : l’attente finit aussitôt.
        drop(ready_sender);
        let exited = Arc::new(AtomicBool::new(false));
        let flag = exited.clone();
        let wait = launched.wait;
        let (code_sender, code) = tokio::sync::oneshot::channel::<Option<i64>>();
        std::thread::spawn(move || {
            let code = wait();
            flag.store(true, Ordering::SeqCst);
            let _ = code_sender.send(code);
        });
        let ready = matches!(tokio::time::timeout(STARTUP_TIMEOUT, ready.recv()).await, Ok(Some(())));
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
            // Mort de lui-même : son code de sortie. Encore là : il n’a rien dit à temps.
            let code = tokio::time::timeout(Duration::from_secs(1), code).await.ok().and_then(Result::ok);
            server.stop();
            let said = said.lock().map(|lines| lines.iter().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default().replace(&password, "***");
            log::warn!("opencode serve non démarré ({}, bac à sable : {}) : fin {code:?}, sortie : {said}", program.display(), sandbox.is_some());
            return Err(not_started(code, &said));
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

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Un serveur qui meurt au démarrage : l’erreur dit son code et ses derniers mots, tout de suite, sans le mot de passe.
    #[tokio::test]
    async fn a_server_that_dies_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("opencode");
        std::fs::write(&program, "#!/bin/sh\necho \"EPERM $OPENCODE_SERVER_PASSWORD\" >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = Instant::now();
        let error = Server::start(&program, &dir.path().to_string_lossy(), Vec::new(), None).await.unwrap_err();
        assert!(error.message.contains("arrêté avec le code 3") && error.message.contains("EPERM ***"), "{}", error.message);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
