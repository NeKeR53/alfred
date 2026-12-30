//! Les opérations git sur le réseau (clone, fetch, push) : les essais successifs, et la phrase qui dit leur échec.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::{platform::git, platform::git_network};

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
    remote_git_until(dir, args, extra_env, None)
}

/// [`remote_git_with`] avec une échéance : passée, git et ce qu’il a lancé sont arrêtés, et rien n’est réessayé.
pub(crate) fn remote_git_until(
    dir: &Path,
    args: &[&str],
    extra_env: &[(&str, String)],
    deadline: Option<Instant>,
) -> AppResult<String> {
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
        match run_remote(dir, args, extra_env, attempt, proxy.as_deref(), safe_directory.as_deref(), deadline) {
            Ok(output) => {
                git_network::remember(tls, use_proxy_now);
                return Ok(output);
            }
            Err(None) => return Err(AppError::new("Git est introuvable sur ce poste.")),
            Err(Some(stderr)) => {
                let label = attempt.label;
                failure = Some((stderr.clone(), label, proxy.clone()));
                if deadline.is_some_and(|at| Instant::now() >= at) {
                    break;
                }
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
            "certificates": crate::kernel::i18n::tr(certificates),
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
    deadline: Option<Instant>,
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
    let output = match deadline {
        None => command.output().map(Some),
        Some(at) => output_until(&mut command, at),
    }
    .map_err(|error| {
        log::warn!("git introuvable : {error}");
        None
    })?;
    // Le texte que git écrit quand un serveur ne répond pas : l’appelant le classe de même.
    let Some(output) = output else { return Err(Some("operation timed out".to_string())) };
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_string())
    } else {
        Err(Some(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

/// `output` borné : passé `deadline`, l’arbre du processus est arrêté et il n’y a pas de sortie (`None`).
fn output_until(command: &mut Command, deadline: Instant) -> std::io::Result<Option<std::process::Output>> {
    let child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pid = child.id();
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(child.wait_with_output());
    });
    match ended.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(output) => output.map(Some),
        Err(_) => {
            if let Err(error) = crate::platform::process_tree::terminate_tree(pid) {
                log::warn!("git sans réponse non arrêté : {}", error.message);
            }
            Ok(None)
        }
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

/// Le distant a avancé depuis le dernier rafraîchissement : le push est refusé, mais il suffit de se réaligner.
pub(crate) fn remote_advanced(error: &AppError) -> bool {
    let stderr = stderr_of(error);
    stderr.contains("[rejected]") || stderr.contains("fetch first") || stderr.contains("non-fast-forward")
}
