//! Photos de l’espace pour annuler un tour de l’agent, sans commit ni dépôt caché.
//!
//! Le dépôt git de l’espace appartient à l’utilisateur : Alfred n’y crée ni commit, ni branche, ni référence, et ne
//! touche pas à son index. Une photo est un arbre git écrit à partir d’un index temporaire (`.alfred/tmp`) : copie de
//! l’index de l’utilisateur (pour ne pas relire chaque fichier), `git add -A` sur cette copie seulement, puis
//! `git write-tree`. Le `.gitignore` est respecté ; `.alfred/` et ce qu’Alfred réécrit à chaque ouverture
//! (`layout::GENERATED` : `AGENTS.md`, `CLAUDE.md`, `docs/alfred/`) sont exclus. L’arbre n’est référencé par rien : git le
//! nettoie un jour (`gc`), et l’annulation le dit alors au lieu d’échouer sans raison.
//!
//! Annuler un tour remet seulement les fichiers que le tour a changés, dans leur état de l’arbre de début, et refuse
//! si l’un d’eux a changé depuis la fin du tour.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use crate::kernel::error::{AppError, AppResult};
use crate::platform::git::{self, FileLines};
use crate::kernel::layout::{GENERATED, LOCAL_DIR};

/// Raison donnée quand l’espace n’a pas de dépôt git.
pub const NO_GIT: &str =
    crate::kernel::i18n::fr("L’espace de travail n’est pas un dépôt git : Alfred ne peut pas annuler ce que l’agent y modifie.");

/// Le dépôt qui contient l’espace, et le chemin de l’espace dans ce dépôt (`""` s’il en est la racine).
struct Repo<'a> {
    root: &'a Path,
    prefix: String,
}

impl<'a> Repo<'a> {
    fn open(root: &'a Path) -> AppResult<Option<Self>> {
        if !root.is_dir() {
            return Ok(None);
        }
        git::ensure_safe_config_allowing(root, &[])?;
        // Hors d’un dépôt, `rev-parse` échoue : pas de photo possible.
        match git::run_unchecked(root, &["rev-parse", "--show-prefix"], &[]) {
            Ok(prefix) => Ok(Some(Self {
                root,
                prefix: String::from_utf8_lossy(&prefix).trim().to_string(),
            })),
            Err(_) => Ok(None),
        }
    }

    fn git(&self, args: &[&str], env: &[(&str, String)]) -> AppResult<Vec<u8>> {
        git::run_unchecked(self.root, args, env)
    }

    fn text(&self, args: &[&str]) -> AppResult<String> {
        Ok(String::from_utf8_lossy(&self.git(args, &[])?)
            .trim()
            .to_string())
    }

    /// Index temporaire, retiré quand la valeur rendue est lâchée.
    fn temporary_index(&self) -> AppResult<TemporaryIndex> {
        let dir = self.root.join(LOCAL_DIR).join("tmp");
        std::fs::create_dir_all(&dir)?;
        Ok(TemporaryIndex(dir.join(format!(
            "photo-{}.index",
            uuid::Uuid::new_v4().simple()
        ))))
    }

    /// Arbre d’un commit, ramené à l’espace quand il est dans un sous-dossier du dépôt.
    fn tree_of(&self, commit: &str) -> AppResult<String> {
        let spec = match self.prefix.trim_end_matches('/') {
            "" => format!("{commit}^{{tree}}"),
            prefix => format!("{commit}:{prefix}"),
        };
        self.text(&["rev-parse", "--verify", "-q", &spec])
    }

    fn empty_tree(&self) -> AppResult<String> {
        Ok(String::from_utf8_lossy(&git::run_with_input_env(
            self.root,
            &["mktree", "-z"],
            b"",
            &[],
        )?)
        .trim()
        .to_string())
    }

    fn has_tree(&self, tree: &str) -> bool {
        self.git(&["cat-file", "-e", &format!("{tree}^{{tree}}")], &[])
            .is_ok()
    }
}

struct TemporaryIndex(PathBuf);

impl TemporaryIndex {
    fn env(&self) -> [(&'static str, String); 1] {
        [("GIT_INDEX_FILE", self.0.to_string_lossy().to_string())]
    }
}

impl Drop for TemporaryIndex {
    fn drop(&mut self) {
        crate::kernel::adapters::best_effort::remove_file(&self.0);
        crate::kernel::adapters::best_effort::remove_file(&self.0.with_extension("index.lock"));
    }
}

/// Photo de l’espace : l’identifiant d’un arbre git, ou `None` si l’espace n’a pas de dépôt git.
pub fn take(root: &Path) -> AppResult<Option<String>> {
    let Some(repo) = Repo::open(root)? else {
        return Ok(None);
    };
    let index = repo.temporary_index()?;
    let env = index.env();
    // La copie de l’index de l’utilisateur évite de relire tous les fichiers ; elle seule est modifiée.
    if let Ok(path) = repo.text(&["rev-parse", "--path-format=absolute", "--git-path", "index"]) {
        // Sans copie, la photo relit tous les fichiers : plus lente, mais juste.
        if let Err(error) = std::fs::copy(&path, &index.0) {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!("index git non copié ({path}) : {error}");
            }
        }
    }
    // `.alfred/` (bases, sauvegardes, cet index) n’entre jamais dans la photo, ni la doc qu’Alfred réécrit à chaque
    // ouverture (`layout::GENERATED`) : sans index de l’utilisateur qui la connaisse, elle serait relue à chaque photo,
    // et une ouverture qui vient de l’écrire passe le budget de la photo sous Windows (plus de 5 s pour ses quelque
    // 200 fichiers, mesuré en CI). Un chemin déjà ignoré ne doit pas être nommé : git refuse un chemin ignoré cité
    // dans la commande. Un seul `check-ignore` les trie tous (code 1 : aucun n’est ignoré).
    let local = format!("{LOCAL_DIR}/");
    let candidates: Vec<&str> = std::iter::once(local.as_str()).chain(GENERATED.iter().copied()).collect();
    let mut check = vec!["check-ignore", "--"];
    check.extend(&candidates);
    let ignored = repo.text(&check).unwrap_or_default();
    let ignored: BTreeSet<&str> = ignored.lines().map(str::trim).collect();
    let excludes: Vec<String> = candidates
        .iter()
        .filter(|path| !ignored.contains(**path))
        .map(|path| format!(":(exclude){}", path.trim_end_matches('/')))
        .collect();
    let mut add = vec!["add", "-A", "--ignore-errors", "--", "."];
    add.extend(excludes.iter().map(String::as_str));
    let write = |repo: &Repo| -> AppResult<String> {
        repo.git(&add, &env)?;
        let prefix = format!("--prefix={}", repo.prefix);
        let mut args = vec!["write-tree"];
        if !repo.prefix.is_empty() {
            args.push(&prefix);
        }
        Ok(String::from_utf8_lossy(&repo.git(&args, &env)?)
            .trim()
            .to_string())
    };
    match write(&repo) {
        Ok(tree) => Ok(Some(tree)),
        // Un index de l’utilisateur en pleine fusion (entrées en conflit) : la photo repart d’un index vide.
        Err(_) => {
            crate::kernel::adapters::best_effort::remove_file(&index.0);
            repo.git(&["read-tree", "--empty"], &env)?;
            write(&repo).map(Some)
        }
    }
}

/// Fichiers changés entre deux photos, avec leurs lignes ajoutées et retirées (`None` pour un fichier binaire).
pub fn changes(
    root: &Path,
    before: &str,
    after: &str,
) -> AppResult<Vec<(String, Option<FileLines>)>> {
    let repo = Repo::open(root)?.ok_or_else(|| AppError::new(NO_GIT))?;
    check_id(before)?;
    check_id(after)?;
    let output = repo.git(
        &[
            "diff-tree",
            "-r",
            "-z",
            "--numstat",
            "--no-renames",
            before,
            after,
        ],
        &[],
    )?;
    let output = String::from_utf8_lossy(&output);
    Ok(output
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let mut fields = entry.splitn(3, '\t');
            let (added, removed, path) = (fields.next()?, fields.next()?, fields.next()?);
            let lines = added
                .parse()
                .ok()
                .zip(removed.parse().ok())
                .map(|(added, removed)| FileLines { added, removed });
            Some((path.to_string(), lines))
        })
        .collect())
}

/// Les deux photos d’un tour enregistré par un commit, du temps où Alfred commitait chaque tour.
pub fn commit_trees(root: &Path, commit: &str) -> AppResult<(String, String)> {
    let repo = Repo::open(root)?.ok_or_else(|| AppError::new(NO_GIT))?;
    check_id(commit)?;
    let after = repo.tree_of(commit).map_err(|_| gone())?;
    let before = match repo.tree_of(&format!("{commit}~1")) {
        Ok(tree) => tree,
        Err(_) => repo.empty_tree()?,
    };
    Ok((before, after))
}

fn gone() -> AppError {
    AppError::new(
        "L’état d’avant ce tour n’est plus dans git (git l’a nettoyé) : l’annulation n’est plus possible.",
    )
}

/// Un identifiant d’arbre ou de commit, jamais une option ni une expression de git.
fn check_id(id: &str) -> AppResult<()> {
    if id.len() >= 4 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(AppError::new(format!(
            "Identifiant git invalide : « {id} »."
        )))
    }
}

/// Un chemin relatif de l’espace, sans `..` ni racine.
fn check_path(path: &str) -> AppResult<()> {
    let relative = Path::new(path);
    if path.is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(AppError::new(format!("Chemin invalide : « {path} ».")));
    }
    Ok(())
}

/// Annule un tour : remet les fichiers changés entre `before` et `after` dans leur état de `before` (création défaite,
/// contenu remis, fichier supprimé recréé). Refuse sans rien toucher si l’un d’eux a changé depuis `after`. Rend les
/// fichiers remis.
pub fn undo(root: &Path, before: &str, after: &str) -> AppResult<Vec<String>> {
    let repo = Repo::open(root)?.ok_or_else(|| AppError::new(NO_GIT))?;
    check_id(before)?;
    check_id(after)?;
    if !repo.has_tree(before) || !repo.has_tree(after) {
        return Err(gone());
    }
    // Statut de chaque fichier du tour : `A` créé (à retirer), sinon modifié ou supprimé (à remettre).
    let status = repo.git(
        &[
            "diff-tree",
            "-r",
            "-z",
            "--name-status",
            "--no-renames",
            before,
            after,
        ],
        &[],
    )?;
    let status = String::from_utf8_lossy(&status);
    let mut fields = status.split('\0').filter(|field| !field.is_empty());
    let mut created = Vec::new();
    let mut restored = Vec::new();
    while let (Some(kind), Some(path)) = (fields.next(), fields.next()) {
        check_path(path)?;
        if kind.starts_with('A') {
            created.push(path.to_string())
        } else {
            restored.push(path.to_string())
        }
    }
    if created.is_empty() && restored.is_empty() {
        return Ok(Vec::new());
    }
    // Un fichier du tour modifié depuis : l’utilisateur ou un autre tour y a travaillé, on ne l’écrase pas.
    let now = take(root)?.ok_or_else(|| AppError::new(NO_GIT))?;
    let since = repo.git(
        &[
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            after,
            &now,
        ],
        &[],
    )?;
    let since: BTreeSet<String> = String::from_utf8_lossy(&since)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect();
    let touched: Vec<&String> = created
        .iter()
        .chain(&restored)
        .filter(|path| since.contains(*path))
        .collect();
    if !touched.is_empty() {
        let list = touched
            .iter()
            .map(|path| format!("« {path} »"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(AppError::with_detail(
            format!("Ces fichiers ont changé depuis la fin du tour : {list}. Rien n’a été annulé."),
            serde_json::json!({ "changed": touched }),
        ));
    }
    for path in &created {
        remove_file(root, path)?;
    }
    checkout(&repo, before, &restored)?;
    Ok(created.into_iter().chain(restored).collect())
}

/// Remet un fichier dans son état d’avant `commit` (le contenu qu’il avait au commit parent), sans commit.
pub fn restore_before(root: &Path, commit: &str, path: &str) -> AppResult<()> {
    let repo = Repo::open(root)?.ok_or_else(|| AppError::new(NO_GIT))?;
    check_id(commit)?;
    check_path(path)?;
    let before = repo.tree_of(&format!("{commit}~1")).map_err(|_| {
        AppError::new(format!(
            "« {path} » n’existait pas avant ce commit : il n’y a pas d’ancien contenu à remettre."
        ))
    })?;
    let listed = repo.git(&["ls-tree", "-z", "--name-only", &before, "--", path], &[])?;
    if listed.is_empty() {
        return Err(AppError::new(format!(
            "« {path} » n’existait pas avant ce commit : il n’y a pas d’ancien contenu à remettre."
        )));
    }
    checkout(&repo, &before, &[path.to_string()])
}

/// Écrit ces fichiers tels qu’ils sont dans l’arbre `tree`, par un index temporaire : l’index de l’utilisateur ne bouge
/// pas.
fn checkout(repo: &Repo, tree: &str, paths: &[String]) -> AppResult<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let index = repo.temporary_index()?;
    let env = index.env();
    let prefix = format!("--prefix={}", repo.prefix);
    let mut args = vec!["read-tree"];
    if !repo.prefix.is_empty() {
        args.push(&prefix);
    }
    args.push(tree);
    repo.git(&args, &env)?;
    // Un dossier à la place d’un fichier à remettre (ou l’inverse) : il part d’abord.
    for path in paths {
        let target = repo.root.join(path);
        if target.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            std::fs::remove_dir_all(&target)?;
        }
    }
    let input: Vec<u8> = paths
        .iter()
        .flat_map(|path| path.bytes().chain([0]))
        .collect();
    git::run_with_input_env(
        repo.root,
        &["checkout-index", "-f", "-z", "--stdin"],
        &input,
        &env,
    )?;
    Ok(())
}

/// Retire un fichier créé par le tour, puis ses dossiers devenus vides, sans remonter au-delà de l’espace.
fn remove_file(root: &Path, path: &str) -> AppResult<()> {
    let target = root.join(path);
    match target.symlink_metadata() {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&target)?,
        Ok(_) => std::fs::remove_file(&target)?,
        Err(_) => return Ok(()),
    }
    let mut parent = target.parent();
    while let Some(dir) = parent {
        if dir == root || std::fs::remove_dir(dir).is_err() {
            break;
        }
        parent = dir.parent();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git::init(dir.path()).unwrap();
        fs::write(dir.path().join(".gitignore"), ".alfred/\nignored.txt\n").unwrap();
        fs::write(dir.path().join("kept.md"), "un\n").unwrap();
        fs::write(dir.path().join("changed.md"), "avant\n").unwrap();
        fs::write(dir.path().join("deleted.md"), "supprimé\n").unwrap();
        git::commit_all(dir.path(), "départ").unwrap();
        dir
    }

    /// Ce que l’utilisateur voit de son dépôt : HEAD, ses références, son index (y compris ce qu’il a préparé).
    pub(crate) fn user_state(root: &Path) -> String {
        let run = |args: &[&str]| git::run(root, args).unwrap_or_default();
        [
            run(&["rev-parse", "HEAD"]),
            run(&["for-each-ref"]),
            run(&["ls-files", "-s"]),
            run(&["diff", "--cached", "--name-status"]),
            run(&["log", "--all", "--format=%H"]),
        ]
        .join("\n--\n")
    }

    #[test]
    fn a_turn_is_undone_without_commit_nor_touching_the_users_index() {
        let dir = repo();
        let root = dir.path();
        // L’utilisateur a préparé un fichier pour son prochain commit.
        fs::write(root.join("kept.md"), "un\npréparé\n").unwrap();
        git::run(root, &["add", "kept.md"]).unwrap();
        let user = user_state(root);

        let before = take(root).unwrap().unwrap();
        fs::create_dir_all(root.join("modules/crm/pages")).unwrap();
        fs::write(root.join("modules/crm/pages/liste.tsx"), "créé\n").unwrap();
        fs::write(root.join("changed.md"), "après\nencore\n").unwrap();
        fs::remove_file(root.join("deleted.md")).unwrap();
        fs::write(root.join("ignored.txt"), "ignoré").unwrap();
        fs::create_dir_all(root.join(".alfred")).unwrap();
        fs::write(root.join(".alfred/base.db"), "local").unwrap();
        let after = take(root).unwrap().unwrap();
        assert_eq!(
            user_state(root),
            user,
            "ni commit, ni référence, ni index de l’utilisateur touché"
        );

        let mut found = changes(root, &before, &after).unwrap();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let summary: Vec<(String, Option<(u64, u64)>)> = found
            .into_iter()
            .map(|(path, lines)| (path, lines.map(|l| (l.added, l.removed))))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("changed.md".to_string(), Some((2, 1))),
                ("deleted.md".to_string(), Some((0, 1))),
                ("modules/crm/pages/liste.tsx".to_string(), Some((1, 0))),
            ],
            "ni le fichier ignoré ni .alfred ne comptent"
        );

        let mut restored = undo(root, &before, &after).unwrap();
        restored.sort();
        assert_eq!(
            restored,
            ["changed.md", "deleted.md", "modules/crm/pages/liste.tsx"]
        );
        assert_eq!(
            fs::read_to_string(root.join("changed.md")).unwrap(),
            "avant\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("deleted.md")).unwrap(),
            "supprimé\n"
        );
        assert!(
            !root.join("modules").exists(),
            "le fichier créé et ses dossiers vides partent"
        );
        assert_eq!(
            fs::read_to_string(root.join("kept.md")).unwrap(),
            "un\npréparé\n",
            "hors du tour : intact"
        );
        assert!(root.join("ignored.txt").exists() && root.join(".alfred/base.db").exists());
        assert_eq!(user_state(root), user);
        assert!(
            fs::read_dir(root.join(".alfred/tmp"))
                .unwrap()
                .next()
                .is_none(),
            "aucun index temporaire ne reste"
        );
    }

    /// La doc qu’Alfred réécrit à chaque ouverture (`layout::GENERATED`) n’entre pas dans la photo : une mise à jour
    /// d’Alfred pendant un tour n’est pas le travail de l’agent, et la photo ne la relit pas. Si l’utilisateur ignore
    /// déjà ces chemins, la photo se prend quand même.
    #[test]
    fn the_doc_alfred_rewrites_stays_out_of_the_photos() {
        let dir = repo();
        let root = dir.path();
        let write = |relative: &str, content: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write("AGENTS.md", "guide\n");
        write("CLAUDE.md", "@AGENTS.md\n");
        write("docs/alfred/guides/page.md", "guide\n");
        write("docs/notes.md", "à moi\n");
        let before = take(root).unwrap().unwrap();
        write("docs/alfred/guides/page.md", "guide mis à jour par Alfred\n");
        write("AGENTS.md", "guide mis à jour\n");
        write("docs/notes.md", "à moi, repris par l’agent\n");
        let after = take(root).unwrap().unwrap();
        let files: Vec<String> = changes(root, &before, &after).unwrap().into_iter().map(|(path, _)| path).collect();
        assert_eq!(files, ["docs/notes.md"]);
        let listed = git::run(root, &["ls-tree", "-r", "--name-only", &after]).unwrap();
        assert!(!listed.contains("AGENTS.md") && !listed.contains("CLAUDE.md") && !listed.contains("docs/alfred"), "{listed}");
        // Chemins déjà ignorés par l’utilisateur : ni nommés (git refuserait), ni photographiés.
        fs::write(root.join(".gitignore"), ".alfred/\nignored.txt\ndocs/alfred/\nAGENTS.md\n").unwrap();
        let ignored = take(root).unwrap().unwrap();
        let listed = git::run(root, &["ls-tree", "-r", "--name-only", &ignored]).unwrap();
        assert!(listed.contains("docs/notes.md") && !listed.contains("docs/alfred") && !listed.contains("AGENTS.md"), "{listed}");
    }

    #[test]
    fn the_end_photo_of_a_turn_is_the_start_photo_of_the_next() {
        let dir = repo();
        let root = dir.path();
        // Comme T3 Code : une seule photo neuve au premier message, puis chaque fin sert de départ au tour suivant.
        let first = take(root).unwrap().unwrap();
        fs::write(root.join("changed.md"), "tour un\n").unwrap();
        let end_one = take(root).unwrap().unwrap();
        fs::write(root.join("new.md"), "tour deux\n").unwrap();
        let end_two = take(root).unwrap().unwrap();
        let files = |before: &str, after: &str| -> Vec<String> {
            changes(root, before, after).unwrap().into_iter().map(|(path, _)| path).collect()
        };
        assert_eq!(files(&first, &end_one), ["changed.md"]);
        assert_eq!(files(&end_one, &end_two), ["new.md"], "le second tour ne compte que ses fichiers");
        // Chaque tour se défait seul, du plus récent au plus ancien.
        assert_eq!(undo(root, &end_one, &end_two).unwrap(), ["new.md"]);
        assert!(!root.join("new.md").exists());
        assert_eq!(fs::read_to_string(root.join("changed.md")).unwrap(), "tour un\n");
        assert_eq!(undo(root, &first, &end_one).unwrap(), ["changed.md"]);
        assert_eq!(fs::read_to_string(root.join("changed.md")).unwrap(), "avant\n");
    }

    #[test]
    fn undo_refuses_when_a_file_of_the_turn_changed_since() {
        let dir = repo();
        let root = dir.path();
        let before = take(root).unwrap().unwrap();
        fs::write(root.join("changed.md"), "tour\n").unwrap();
        fs::write(root.join("new.md"), "tour\n").unwrap();
        let after = take(root).unwrap().unwrap();
        fs::write(root.join("new.md"), "repris à la main\n").unwrap();
        let error = undo(root, &before, &after).unwrap_err();
        assert!(
            error.message.contains("« new.md »") && !error.message.contains("changed.md"),
            "{}",
            error.message
        );
        assert_eq!(
            fs::read_to_string(root.join("changed.md")).unwrap(),
            "tour\n",
            "rien n’est annulé"
        );
        // Un fichier hors du tour peut changer : l’annulation reste possible.
        fs::write(root.join("new.md"), "tour\n").unwrap();
        fs::write(root.join("kept.md"), "ailleurs\n").unwrap();
        undo(root, &before, &after).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("changed.md")).unwrap(),
            "avant\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("kept.md")).unwrap(),
            "ailleurs\n"
        );
    }

    #[test]
    fn a_space_without_git_or_a_cleaned_tree_says_so() {
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(take(plain.path()).unwrap(), None);
        assert_eq!(
            undo(plain.path(), "abcd", "ef01").unwrap_err().message,
            NO_GIT
        );
        let dir = repo();
        let missing = "0123456789abcdef0123456789abcdef01234567";
        assert!(undo(dir.path(), missing, missing)
            .unwrap_err()
            .message
            .contains("n’est plus possible"));
        assert!(
            undo(dir.path(), "--all", "HEAD").is_err(),
            "jamais une option de git"
        );
    }

    #[test]
    fn a_space_in_a_subfolder_of_a_repository_is_photographed_alone() {
        let dir = repo();
        let space = dir.path().join("espace");
        fs::create_dir_all(&space).unwrap();
        fs::write(space.join("page.md"), "avant\n").unwrap();
        git::commit_all(dir.path(), "espace").unwrap();
        let before = take(&space).unwrap().unwrap();
        fs::write(space.join("page.md"), "après\n").unwrap();
        fs::write(dir.path().join("changed.md"), "hors de l’espace\n").unwrap();
        let after = take(&space).unwrap().unwrap();
        let found: Vec<String> = changes(&space, &before, &after)
            .unwrap()
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        assert_eq!(found, ["page.md"]);
        undo(&space, &before, &after).unwrap();
        assert_eq!(
            fs::read_to_string(space.join("page.md")).unwrap(),
            "avant\n"
        );
    }

    #[test]
    fn a_turn_recorded_as_a_commit_and_a_file_before_a_commit_are_restored_without_commit() {
        let dir = repo();
        let root = dir.path();
        fs::write(root.join("changed.md"), "commité\n").unwrap();
        fs::write(root.join("new.md"), "nouveau\n").unwrap();
        let commit = git::commit_all(root, "ancien tour").unwrap().unwrap();
        let head = git::run(root, &["rev-parse", "HEAD"]).unwrap();
        let (before, after) = commit_trees(root, &commit).unwrap();
        undo(root, &before, &after).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("changed.md")).unwrap(),
            "avant\n"
        );
        assert!(!root.join("new.md").exists());
        assert_eq!(
            git::run(root, &["rev-parse", "HEAD"]).unwrap(),
            head,
            "aucun commit"
        );

        fs::write(root.join("changed.md"), "autre\n").unwrap();
        restore_before(root, &commit, "changed.md").unwrap();
        assert_eq!(
            fs::read_to_string(root.join("changed.md")).unwrap(),
            "avant\n"
        );
        assert!(restore_before(root, &commit, "new.md")
            .unwrap_err()
            .message
            .contains("n’existait pas"));
        assert!(restore_before(root, &commit, "../dehors").is_err());
        assert_eq!(git::run(root, &["rev-parse", "HEAD"]).unwrap(), head);
    }
}
