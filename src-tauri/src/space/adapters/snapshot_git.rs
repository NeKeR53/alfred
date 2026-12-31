//! Les commandes git des photos de l’espace. L’index de l’utilisateur n’est jamais modifié.

use std::path::{Path, PathBuf};

use crate::kernel::error::AppResult;
use crate::kernel::layout::LOCAL_DIR;
use crate::platform::git;

/// Le dépôt qui contient l’espace, et le chemin de l’espace dans ce dépôt (`""` s’il en est la racine).
pub(in crate::space) struct Repo<'a> {
    root: &'a Path,
    prefix: String,
}

impl<'a> Repo<'a> {
    pub(in crate::space) fn open(root: &'a Path) -> AppResult<Option<Self>> {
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
        Ok(String::from_utf8_lossy(&self.git(args, &[])?).trim().to_string())
    }

    /// Index temporaire, retiré quand la valeur rendue est lâchée.
    pub(in crate::space) fn temporary_index(&self) -> AppResult<TemporaryIndex> {
        let dir = self.root.join(LOCAL_DIR).join("tmp");
        std::fs::create_dir_all(&dir)?;
        Ok(TemporaryIndex(dir.join(format!("photo-{}.index", uuid::Uuid::new_v4().simple()))))
    }

    /// Part de l’index de l’utilisateur, pour ne pas relire chaque fichier. Sans index chez lui, rien à copier.
    pub(in crate::space) fn copy_user_index(&self, index: &TemporaryIndex) -> Result<(), (String, std::io::Error)> {
        let Ok(path) = self.text(&["rev-parse", "--path-format=absolute", "--git-path", "index"]) else { return Ok(()) };
        match std::fs::copy(&path, &index.0) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err((path, error)),
            _ => Ok(()),
        }
    }

    /// Ceux de ces chemins que `.gitignore` écarte déjà (code 1 : aucun).
    pub(in crate::space) fn ignored(&self, paths: &[&str]) -> String {
        let mut check = vec!["check-ignore", "--"];
        check.extend(paths);
        self.text(&check).unwrap_or_default()
    }

    /// `git add -A` sur `index`, sans `excludes`, puis l’arbre de l’espace.
    pub(in crate::space) fn write_tree(&self, index: &TemporaryIndex, excludes: &[String]) -> AppResult<String> {
        let env = index.env();
        let mut add = vec!["add", "-A", "--ignore-errors", "--", "."];
        add.extend(excludes.iter().map(String::as_str));
        self.git(&add, &env)?;
        let prefix = format!("--prefix={}", self.prefix);
        let mut args = vec!["write-tree"];
        if !self.prefix.is_empty() {
            args.push(&prefix);
        }
        Ok(String::from_utf8_lossy(&self.git(&args, &env)?).trim().to_string())
    }

    /// Vide `index`.
    pub(in crate::space) fn empty_index(&self, index: &TemporaryIndex) -> AppResult<()> {
        crate::kernel::adapters::best_effort::remove_file(&index.0);
        self.git(&["read-tree", "--empty"], &index.env())?;
        Ok(())
    }

    /// Arbre d’un commit, ramené à l’espace quand il est dans un sous-dossier du dépôt.
    pub(in crate::space) fn tree_of(&self, commit: &str) -> AppResult<String> {
        let spec = match self.prefix.trim_end_matches('/') {
            "" => format!("{commit}^{{tree}}"),
            prefix => format!("{commit}:{prefix}"),
        };
        self.text(&["rev-parse", "--verify", "-q", &spec])
    }

    pub(in crate::space) fn empty_tree(&self) -> AppResult<String> {
        Ok(String::from_utf8_lossy(&git::run_with_input_env(self.root, &["mktree", "-z"], b"", &[])?).trim().to_string())
    }

    pub(in crate::space) fn has_tree(&self, tree: &str) -> bool {
        self.git(&["cat-file", "-e", &format!("{tree}^{{tree}}")], &[]).is_ok()
    }

    /// `diff-tree` entre deux arbres, au format `-z` demandé par `format`.
    pub(in crate::space) fn diff(&self, format: &str, before: &str, after: &str) -> AppResult<String> {
        let output = self.git(&["diff-tree", "-r", "-z", format, "--no-renames", before, after], &[])?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    /// L’arbre `tree` contient-il ce chemin ?
    pub(in crate::space) fn lists(&self, tree: &str, path: &str) -> AppResult<bool> {
        Ok(!self.git(&["ls-tree", "-z", "--name-only", tree, "--", path], &[])?.is_empty())
    }

    /// Écrit ces fichiers tels qu’ils sont dans l’arbre `tree`, par un index temporaire : l’index de l’utilisateur ne bouge
    /// pas.
    pub(in crate::space) fn checkout(&self, tree: &str, paths: &[String]) -> AppResult<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let index = self.temporary_index()?;
        let env = index.env();
        let prefix = format!("--prefix={}", self.prefix);
        let mut args = vec!["read-tree"];
        if !self.prefix.is_empty() {
            args.push(&prefix);
        }
        args.push(tree);
        self.git(&args, &env)?;
        // Un dossier à la place d’un fichier à remettre (ou l’inverse) : il part d’abord.
        for path in paths {
            let target = self.root.join(path);
            if target.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                std::fs::remove_dir_all(&target)?;
            }
        }
        let input: Vec<u8> = paths
            .iter()
            .flat_map(|path| path.bytes().chain([0]))
            .collect();
        git::run_with_input_env(
            self.root,
            &["checkout-index", "-f", "-z", "--stdin"],
            &input,
            &env,
        )?;
        Ok(())
    }

    /// Retire un fichier créé par le tour, puis ses dossiers devenus vides, sans remonter au-delà de l’espace.
    pub(in crate::space) fn remove_created(&self, path: &str) -> AppResult<()> {
        let target = self.root.join(path);
        match target.symlink_metadata() {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&target)?,
            Ok(_) => std::fs::remove_file(&target)?,
            Err(_) => return Ok(()),
        }
        let mut parent = target.parent();
        while let Some(dir) = parent {
            if dir == self.root || std::fs::remove_dir(dir).is_err() {
                break;
            }
            parent = dir.parent();
        }
        Ok(())
    }
}

pub(in crate::space) struct TemporaryIndex(PathBuf);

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
