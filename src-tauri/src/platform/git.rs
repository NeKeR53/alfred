//! Git en ligne de commande : l’espace et les marketplaces sont des dépôts ordinaires, et l’accès distant repose sur
//! les identifiants déjà configurés sur le poste (gestionnaire d’identifiants, agent SSH).

use std::path::Path;
use std::process::{Command, Stdio};

use crate::kernel::error::{AppError, AppResult};

/// Le dossier de l’espace (et celui d’un marketplace) est écrit par l’agent : ni ses crochets ni sa configuration
/// locale ne doivent faire exécuter un programme quand Alfred enregistre ou consulte l’historique. Les fins de
/// ligne restent celles écrites : Git for Windows règle `core.autocrlf=true` par défaut, ce qui réécrirait les
/// fichiers de l’espace en CRLF à chaque annulation.
const NEUTRAL: [&str; 8] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.autocrlf=false",
    "-c",
    "core.safecrlf=false",
];

fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .stdin(Stdio::null())
        // Jamais de question interactive : une authentification manquante doit échouer tout de suite.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Ni fenêtre du Git Credential Manager sous Windows.
        .env("GCM_INTERACTIVE", "never")
        .env("LC_ALL", "C")
        .args(NEUTRAL);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Clé de configuration dont la valeur est un programme qu’une commande git lancerait (filtres, pilotes de diff ou de
/// fusion, éditeurs, aides d’identification, inclusions d’autres fichiers).
fn runs_a_program(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let ends = |prefix: &str, suffixes: &[&str]| key.starts_with(prefix) && suffixes.iter().any(|suffix| key.ends_with(suffix));
    matches!(
        key.as_str(),
        "core.fsmonitor"
            | "core.hookspath"
            | "core.sshcommand"
            | "core.pager"
            | "core.editor"
            | "core.askpass"
            | "core.gitproxy"
            | "core.worktree"
            | "sequence.editor"
            | "diff.external"
            | "include.path"
            | "uploadpack.packobjectshook"
            | "credential.helper"
    ) || key.starts_with("includeif.")
        || ends("filter.", &[".clean", ".smudge", ".process"])
        || ends("diff.", &[".textconv", ".command"])
        || ends("merge.", &[".driver"])
        || ends("credential.", &[".helper"])
        || ends("gpg.", &[".program"])
}

/// Refuse un dépôt dont la configuration locale ferait exécuter un programme. Lire la configuration n’exécute rien.
fn ensure_safe_config(dir: &Path) -> AppResult<()> {
    ensure_safe_config_allowing(dir, &[])
}

/// Comme `ensure_safe_config`, en laissant passer les clés que l’appelant neutralise lui-même (par `-c` ou par
/// l’environnement) : un dépôt du poste réglé par husky (`core.hooksPath`) reste utilisable.
pub(crate) fn ensure_safe_config_allowing(dir: &Path, allowed: &[&str]) -> AppResult<()> {
    let Ok(output) = command(dir).args(["config", "--local", "--no-includes", "--name-only", "--list"]).output() else {
        return Ok(());
    };
    // Hors d’un dépôt (avant `git init`), il n’y a pas de configuration locale.
    if !output.status.success() {
        return Ok(());
    }
    let listed = String::from_utf8_lossy(&output.stdout);
    let allowed = |key: &str| allowed.iter().any(|item| item.eq_ignore_ascii_case(key));
    if let Some(key) = listed.lines().map(str::trim).find(|key| runs_a_program(key) && !allowed(key)) {
        return Err(AppError::new(format!(
            "La configuration git de « {} » contient « {key} », qui ferait exécuter un programme : Alfred refuse de s’en servir. La retirer de .git/config.",
            dir.display()
        )));
    }
    Ok(())
}

/// Exécute git et renvoie sa sortie standard ; l’erreur porte la sortie d’erreur de git.
pub fn run(dir: &Path, args: &[&str]) -> AppResult<String> {
    ensure_safe_config(dir)?;
    run_unchecked(dir, args, &[]).map(|bytes| String::from_utf8_lossy(&bytes).trim_end().to_string())
}

/// Exécute git avec des variables d’environnement en plus et rend sa sortie standard telle quelle (octets). La
/// configuration n’est pas vérifiée ici : c’est à l’appelant de l’avoir fait (`ensure_safe_config_allowing`).
pub(crate) fn run_unchecked(dir: &Path, args: &[&str], env: &[(&str, String)]) -> AppResult<Vec<u8>> {
    let mut command = command(dir);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command
        .args(args)
        .output()
        .map_err(|error| AppError::new(format!("Git est introuvable sur ce poste : {error}")))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(AppError::with_detail(
            format!("Git a refusé l’opération « {} ».", args.first().copied().unwrap_or_default()),
            serde_json::json!({ "stderr": stderr }),
        ))
    }
}

/// Exécute git en lui donnant `input` sur son entrée standard (`cat-file --batch`) ; rend sa sortie standard brute.
pub(crate) fn run_with_input(dir: &Path, args: &[&str], input: &[u8]) -> AppResult<Vec<u8>> {
    ensure_safe_config(dir)?;
    run_with_input_env(dir, args, input, &[])
}

/// Comme `run_with_input`, avec des variables d’environnement en plus ; la configuration est vérifiée par l’appelant.
pub(crate) fn run_with_input_env(dir: &Path, args: &[&str], input: &[u8], env: &[(&str, String)]) -> AppResult<Vec<u8>> {
    use std::io::Write;
    let mut command = command(dir);
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| AppError::new(format!("Git est introuvable sur ce poste : {error}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(AppError::with_detail(
            format!("Git a refusé l’opération « {} ».", args.first().copied().unwrap_or_default()),
            serde_json::json!({ "stderr": stderr }),
        ))
    }
}

/// Enregistre ce seul fichier (chemin relatif à la racine du dépôt) dans un commit, sans toucher à ce que
/// l’utilisateur a préparé : l’index de travail sert ailleurs, un index temporaire sert ici. Renvoie le commit, ou
/// `None` si le fichier n’a pas changé depuis le dernier commit.
pub fn commit_path(dir: &Path, path: &str, message: &str) -> AppResult<Option<String>> {
    let index = dir.join(".git").join(format!("alfred-index-{}", uuid::Uuid::new_v4().simple()));
    let env = [("GIT_INDEX_FILE", index.to_string_lossy().to_string())];
    let result = (|| {
        ensure_safe_config(dir)?;
        let head = run(dir, &["rev-parse", "-q", "--verify", "HEAD"]).ok();
        match &head {
            Some(_) => run_unchecked(dir, &["read-tree", "HEAD"], &env)?,
            None => run_unchecked(dir, &["read-tree", "--empty"], &env)?,
        };
        run_unchecked(dir, &["add", "--", path], &env)?;
        let tree = String::from_utf8_lossy(&run_unchecked(dir, &["write-tree"], &env)?).trim().to_string();
        if let Some(head) = &head {
            if run(dir, &["rev-parse", &format!("{head}^{{tree}}")])? == tree {
                return Ok(None);
            }
        }
        let mut args: Vec<&str> = user_identity_args(dir);
        args.extend(["commit-tree", &tree, "-m", message]);
        if let Some(head) = &head {
            args.extend(["-p", head]);
        }
        let commit = String::from_utf8_lossy(&run_unchecked(dir, &args, &[])?).trim().to_string();
        let mut update: Vec<&str> = vec!["update-ref", "-m", message, "HEAD", &commit];
        if let Some(head) = &head {
            update.push(head);
        }
        run_unchecked(dir, &update, &[])?;
        // L’index de l’utilisateur suit le commit pour ce seul fichier : il n’apparaît pas comme modifié.
        let _ = run_unchecked(dir, &["reset", "-q", "--", path], &[]);
        Ok(Some(commit))
    })();
    crate::kernel::adapters::best_effort::remove_file(&index);
    result
}

/// Identité git de l’utilisateur pour un commit fait en son nom (on veut voir qui a publié) ; celle d’Alfred si le
/// poste n’en a pas. La signature est désactivée : elle pourrait demander une phrase secrète.
pub(crate) fn user_identity_args(dir: &Path) -> Vec<&'static str> {
    // Lire la configuration n’exécute rien : pas besoin de la vérifier pour ça.
    let configured = |key: &str| run_unchecked(dir, &["config", "--get", key], &[]).is_ok_and(|value| !value.trim_ascii().is_empty());
    let mut args = vec!["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"];
    if !(configured("user.name") && configured("user.email")) {
        args.extend(IDENTITY);
    }
    args
}

/// Identité neutre pour les commits qu’Alfred crée lui-même, sans dépendre de la configuration du poste.
const IDENTITY: [&str; 4] = ["-c", "user.name=Alfred", "-c", "user.email=alfred@localhost"];

pub fn init(dir: &Path) -> AppResult<()> {
    if dir.join(".git").exists() {
        return Ok(());
    }
    run(dir, &["init", "-q", "-b", "main"]).map(|_| ())
}

/// Commit vide, signé d’Alfred : un dépôt qui ne sert qu’à parler à un serveur a besoin d’un commit.
pub(crate) fn empty_commit(dir: &Path) -> AppResult<()> {
    let mut args: Vec<&str> = IDENTITY.to_vec();
    args.extend(["-c", "commit.gpgsign=false", "commit", "-q", "--no-verify", "--allow-empty", "-m", "Alfred"]);
    run(dir, &args).map(|_| ())
}

pub fn has_changes(dir: &Path) -> AppResult<bool> {
    Ok(!run(dir, &["status", "--porcelain"])?.is_empty())
}

/// Enregistre tout l’état du dossier ; renvoie l’identifiant du commit, ou `None` si rien n’a changé. Réservé aux
/// tests, qui jouent l’utilisateur : Alfred ne commite rien dans l’espace, sauf la publication (`commit_path`).
#[cfg(test)]
pub fn commit_all(dir: &Path, message: &str) -> AppResult<Option<String>> {
    run(dir, &["add", "-A"])?;
    if !has_changes(dir)? {
        return Ok(None);
    }
    let mut args: Vec<&str> = IDENTITY.to_vec();
    args.extend(["commit", "-q", "--no-verify", "-m", message]);
    run(dir, &args)?;
    Ok(Some(run(dir, &["rev-parse", "HEAD"])?))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub id: String,
    pub message: String,
    pub date: String,
    /// Nom de l’auteur.
    pub author: String,
    pub files: Vec<String>,
    /// Lignes ajoutées et retirées par fichier, dans l’ordre de `files` ; `None` pour un fichier binaire.
    pub lines: Vec<Option<FileLines>>,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FileLines {
    pub added: u64,
    pub removed: u64,
}

pub fn log(dir: &Path, limit: usize, path: Option<&str>) -> AppResult<Vec<Commit>> {
    let limit = format!("-{limit}");
    let mut args = vec!["log", limit.as_str(), "--numstat", "--no-renames", LOG_FORMAT];
    if let Some(path) = path {
        args.extend(["--", path]);
    }
    match run(dir, &args) {
        Ok(output) => Ok(parse_log(&output)),
        // Dépôt sans commit.
        Err(_) => Ok(Vec::new()),
    }
}

/// Format d’une entrée de `git log` lue par `parse_log` : identifiant, sujet, date, auteur.
pub(crate) const LOG_FORMAT: &str = "--format=%x1e%H%x1f%s%x1f%cI%x1f%an";

/// Commits désignés par leur identifiant, dans l’ordre demandé ; un identifiant inconnu ou invalide est ignoré.
pub fn commits(dir: &Path, ids: &[String]) -> AppResult<Vec<Commit>> {
    let mut found = Vec::new();
    for id in ids {
        // Un identifiant n’est jamais pris pour une option ou une plage de Git.
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let args = ["log", "-1", "--no-walk", "--numstat", "--no-renames", LOG_FORMAT, id.as_str()];
        if let Ok(output) = run(dir, &args) {
            found.extend(parse_log(&output));
        }
    }
    Ok(found)
}

pub(crate) fn parse_log(output: &str) -> Vec<Commit> {
    output
        .split('\u{1e}')
        .filter(|entry| !entry.trim().is_empty())
        .filter_map(|entry| {
            let mut lines = entry.lines();
            let mut header = lines.next()?.split('\u{1f}');
            let (id, message, date) = (header.next()?, header.next()?, header.next()?);
            let author = header.next().unwrap_or_default().to_string();
            // Chaque ligne de `--numstat` : ajoutées, retirées, chemin ; `-` à la place des nombres pour un binaire.
            let (files, lines) = lines
                .filter(|line| !line.trim().is_empty())
                .filter_map(|line| {
                    let mut fields = line.splitn(3, '\t');
                    let (added, removed, path) = (fields.next()?, fields.next()?, fields.next()?);
                    let counts = added.parse().ok().zip(removed.parse().ok());
                    Some((path.to_string(), counts.map(|(added, removed)| FileLines { added, removed })))
                })
                .unzip();
            Some(Commit { id: id.to_string(), message: message.to_string(), date: date.to_string(), author, files, lines })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L’historique compte, fichier par fichier, les lignes ajoutées et retirées ; un binaire n’a pas de compte.
    #[test]
    fn log_counts_added_and_removed_lines_per_file() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        init(repo).unwrap();
        std::fs::write(repo.join("page.md"), "un\ndeux\ntrois\n").unwrap();
        commit_all(repo, "création").unwrap();
        std::fs::write(repo.join("page.md"), "un\nDEUX\n").unwrap();
        std::fs::write(repo.join("image.bin"), [0u8, 1, 2, 0]).unwrap();
        commit_all(repo, "modification").unwrap();
        let [latest, first] = &log(repo, 2, None).unwrap()[..] else { panic!("deux commits attendus") };
        let lines = |commit: &Commit, file: &str| {
            let index = commit.files.iter().position(|path| path == file).unwrap();
            commit.lines[index].map(|lines| (lines.added, lines.removed))
        };
        assert_eq!(lines(first, "page.md"), Some((3, 0)));
        assert_eq!(lines(latest, "page.md"), Some((1, 2)));
        assert_eq!(lines(latest, "image.bin"), None);
        let ids = [first.id.clone(), "--all".to_string(), "abc123".to_string()];
        let found = commits(repo, &ids).unwrap();
        assert_eq!(found.len(), 1, "seul le commit existant est trouvé, l’option et l’inconnu sont ignorés");
        assert_eq!(lines(&found[0], "page.md"), Some((3, 0)));
    }

    /// Ni un crochet ni une configuration locale écrits dans l’espace ne font exécuter de programme à Alfred.
    #[cfg(unix)]
    #[test]
    fn hooks_and_local_configuration_of_the_space_never_run() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("espace");
        std::fs::create_dir_all(&repo).unwrap();
        init(&repo).unwrap();
        let marker = dir.path().join("execute");
        let hook = repo.join(".git/hooks/post-commit");
        std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        assert!(commit_all(&repo, "premier").unwrap().is_some());
        assert!(!marker.exists(), "le crochet post-commit ne doit pas tourner");

        let set = |key: &str, value: &str| {
            Command::new("git").current_dir(&repo).args(["config", "--local", key, value]).status().unwrap()
        };
        set("core.fsmonitor", &format!("touch '{}'; false", marker.display()));
        std::fs::write(repo.join("b.txt"), "b").unwrap();
        let error = commit_all(&repo, "second").unwrap_err();
        assert!(error.message.contains("core.fsmonitor"), "{}", error.message);
        assert!(!marker.exists(), "fsmonitor ne doit pas tourner");
        Command::new("git").current_dir(&repo).args(["config", "--local", "--unset", "core.fsmonitor"]).status().unwrap();

        set("filter.x.clean", &format!("touch '{}'", marker.display()));
        assert!(commit_all(&repo, "second").is_err());
        assert!(!marker.exists());
    }
}
