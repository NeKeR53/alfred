//! Clôture du serveur OpenCode d’un agent à fiche (AP-6, `docs/agents-et-pastille.md`), ou d’une conversation sans fiche
//! en « Seulement dans son dossier » (AP-102) : ce qu’il lit et écrit est
//! imposé par le système, et plus seulement par les règles d’OpenCode, qu’une commande du shell contourne.
//!
//! - Les règles de session (`folder_rules`, `closed_rules`) refusent tout de suite, avec un message clair, ce que
//!   l’outil d’OpenCode sait borner. Vérifié avec OpenCode 2.5.1 : la ressource de `read` et `edit` est le chemin
//!   relatif au dossier de la session quand le fichier y est, absolu sinon ; `write` demande `edit` ; il n’y a pas
//!   d’outil `list` ; la ressource de `glob` et `grep` est leur motif, pas leur dossier : seul le bac à sable les borne.
//! - Le bac à sable borne le serveur et tout ce qu’il lance (shell, sous-agents, MCP) : macOS, Seatbelt
//!   (`sandbox-exec`) ; Linux, bubblewrap ; Windows, jeton restreint avec un SID propre à l’agent et des ACE
//!   (`enclosure_windows.rs`). Lecture et écriture refusées dans les dossiers refusés ; écriture seulement dans le
//!   dossier de travail, les dossiers accordés en écriture et les dossiers d’OpenCode. Aucune demande d’accord.
//! - Un serveur par clôture : la clé du pool est l’empreinte de la clôture (`Enclosure::key`). Dans les autres
//!   modes, Alfred, Builder et les pages gardent le serveur partagé, sans clôture.
//! - Sans bac à sable possible (bubblewrap absent, ACE impossible), la session ne s’ouvre pas et le dit : jamais de
//!   repli silencieux sans clôture.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::agents::adapters::folders;
use crate::agents::agent_skill_fence::AgentFolder;
#[cfg(not(windows))]
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;

/// Ce que l’agent touche, en chemins absolus.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Enclosure {
    /// Identifiant de l’agent, ou nom tiré de la clôture sans fiche : nom du SID sous Windows, stable d’une session à
    /// l’autre.
    pub agent: String,
    /// Dossier de travail des sessions de ce serveur : lu et écrit.
    pub cwd: PathBuf,
    /// Dossiers accordés : skills permis (lecture seule), dossiers de la fiche (AP-16), dossier des échanges.
    pub folders: Vec<AgentFolder>,
    /// Dossiers refusés : ni lus, ni écrits, même par une commande. Ce sont les skills non cochés sur la fiche (AP-102).
    pub denied: Vec<PathBuf>,
    /// L’agent écrit partout sauf dans ses dossiers en lecture seule et refusés, comme Alfred (AP-68).
    pub open: bool,
}

/// Ce dont le serveur a besoin pour lui-même, accordé en plus de la clôture.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Runtime {
    /// Écrits : son dossier de serveur, ses dossiers (données, réglages, état, cache) et son dossier temporaire.
    pub writable: Vec<PathBuf>,
    /// Lus et lancés (Windows seulement : ailleurs, tout se lit hors des dossiers refusés) : son programme, la CLI
    /// `alfred`.
    pub programs: Vec<PathBuf>,
    /// Dossier temporaire du serveur et de ses commandes (`TMPDIR`, `TEMP`, `TMP`).
    pub temp: PathBuf,
}

pub(in crate::agents) use crate::agents::adapters::programs::real;

/// Dossiers d’OpenCode (XDG ou leurs valeurs par défaut sous le dossier personnel), suivis de `opencode`.
pub fn opencode_dirs(home: &Option<PathBuf>) -> Vec<PathBuf> {
    [("XDG_DATA_HOME", ".local/share"), ("XDG_CONFIG_HOME", ".config"), ("XDG_STATE_HOME", ".local/state"), ("XDG_CACHE_HOME", ".cache")]
        .into_iter()
        .filter_map(|(variable, default)| {
            folders::named_by(variable).or_else(|| home.as_ref().map(|home| home.join(default)))
        })
        .map(|dir| dir.join("opencode"))
        .collect()
}

impl Enclosure {
    /// Chemins résolus, triés et sans doublon : deux clôtures égales ont la même empreinte.
    pub fn normalized(mut self) -> Self {
        self.cwd = real(&self.cwd);
        for folder in &mut self.folders {
            folder.path = real(&folder.path);
        }
        // Un dossier accordé deux fois l’est en écriture si l’une des deux le permet.
        self.folders.sort_by(|a, b| a.path.cmp(&b.path).then(b.writable.cmp(&a.writable)));
        self.folders.dedup_by(|next, kept| next.path == kept.path);
        self.denied = self.denied.iter().map(|dir| real(dir)).collect();
        self.denied.sort();
        self.denied.dedup();
        self
    }

    /// Empreinte de la clôture et des besoins du serveur : clé du pool, nom du dossier temporaire.
    pub fn key(&self) -> String {
        use sha2::Digest;
        let digest = sha2::Sha256::digest(json!(self).to_string());
        digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect()
    }

    fn writable(&self, runtime: &Runtime) -> Vec<PathBuf> {
        let mut dirs = vec![self.cwd.clone()];
        dirs.extend(self.folders.iter().filter(|folder| folder.writable).map(|folder| folder.path.clone()));
        dirs.extend(runtime.writable.iter().cloned());
        dirs.push(runtime.temp.clone());
        dirs
    }

    fn read_only(&self) -> impl Iterator<Item = &PathBuf> {
        self.folders.iter().filter(|folder| !folder.writable).map(|folder| &folder.path)
    }

    /// Dossiers d’écriture placés dans un dossier en lecture seule, et ce qu’ils contiennent de plus fermé, du plus
    /// large au plus précis : à redire après la lecture seule du dossier qui les contient.
    fn nested(&self, runtime: &Runtime) -> Vec<(PathBuf, bool)> {
        let inside = |dir: &Path, above: &Path| dir != above && dir.starts_with(above);
        let writable: Vec<PathBuf> =
            self.writable(runtime).into_iter().filter(|dir| self.read_only().any(|above| inside(dir, above))).collect();
        let closer = self.read_only().filter(|dir| writable.iter().any(|above| dir.starts_with(above)));
        let mut found: Vec<(PathBuf, bool)> = closer.map(|dir| (dir.clone(), false)).collect();
        found.extend(writable.iter().filter(|dir| !self.read_only().any(|known| known == *dir)).map(|dir| (dir.clone(), true)));
        found.sort();
        found
    }

    /// Profil Seatbelt (macOS) : tout se lit, sauf les dossiers refusés ; l’écriture est permise seulement dans les
    /// dossiers d’écriture et `/dev`. Seatbelt applique la dernière règle qui correspond : les refus viennent après.
    /// Le réseau reste ouvert : le serveur joint le fournisseur du modèle, et la CLI `alfred` le cœur.
    ///
    /// Un dossier accordé en écriture dans un dossier en lecture seule s’écrit : le chemin le plus précis gagne.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn seatbelt_profile(&self, runtime: &Runtime) -> String {
        let paths = |dirs: &mut dyn Iterator<Item = &PathBuf>| -> String {
            dirs.map(|dir| format!(" (subpath {})", sbpl_string(dir))).collect()
        };
        let mut profile = String::from("(version 1)\n(allow default)\n");
        if !self.open {
            let writable = self.writable(runtime);
            profile.push_str("(deny file-write*)\n");
            profile.push_str(&format!("(allow file-write* (subpath \"/dev\"){})\n", paths(&mut writable.iter())));
        }
        let read_only = paths(&mut self.read_only());
        if !read_only.is_empty() {
            profile.push_str(&format!("(deny file-write*{read_only})\n"));
        }
        for (dir, writable) in self.nested(runtime) {
            let effect = if writable { "allow" } else { "deny" };
            profile.push_str(&format!("({effect} file-write* (subpath {}))\n", sbpl_string(&dir)));
        }
        let denied = paths(&mut self.denied.iter());
        if !denied.is_empty() {
            profile.push_str(&format!("(deny file-read* file-write*{denied})\n"));
        }
        profile
    }

    /// Arguments de bubblewrap (Linux), avant le programme : le système en lecture seule, les dossiers d’écriture
    /// montés en écriture, puis les dossiers en lecture seule, puis un dossier vide à la place de chaque dossier
    /// refusé. Le réseau reste partagé.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn bwrap_args(&self, runtime: &Runtime) -> Vec<String> {
        let text = |path: &Path| path.to_string_lossy().to_string();
        let mut args: Vec<String> =
            ["--die-with-parent", if self.open { "--bind" } else { "--ro-bind" }, "/", "/", "--dev", "/dev", "--proc", "/proc"].map(String::from).to_vec();
        for dir in self.writable(runtime) {
            args.extend(["--bind".into(), text(&dir), text(&dir)]);
        }
        for dir in self.read_only() {
            args.extend(["--ro-bind".into(), text(dir), text(dir)]);
        }
        for (dir, writable) in self.nested(runtime) {
            args.extend([if writable { "--bind" } else { "--ro-bind" }.into(), text(&dir), text(&dir)]);
        }
        for dir in &self.denied {
            args.extend(["--tmpfs".into(), text(dir), "--remount-ro".into(), text(dir)]);
        }
        args.push("--".into());
        args
    }

    /// Accès à poser pour le conteneur de l’agent (Windows) : refus sur les dossiers refusés, modification sur les
    /// dossiers d’écriture, lecture et exécution sur les dossiers en lecture seule et les programmes, et les seuls
    /// attributs des dossiers au-dessus (OpenCode résout ses chemins dossier par dossier). Tout le reste du profil de
    /// l’utilisateur reste fermé : le conteneur n’y passe que par ces accès.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn acl_plan(&self, runtime: &Runtime) -> Vec<(PathBuf, Access)> {
        fn add(plan: &mut Vec<(PathBuf, Access)>, path: &Path, access: Access) {
            if !plan.iter().any(|(known, _)| known == path) {
                plan.push((path.to_path_buf(), access));
            }
        }
        let mut plan: Vec<(PathBuf, Access)> = Vec::new();
        // Le refus d’abord : un dossier refusé sous un dossier accordé garde son refus.
        for dir in &self.denied {
            add(&mut plan, dir, Access::Deny);
        }
        for dir in self.writable(runtime) {
            add(&mut plan, &dir, Access::Modify);
        }
        for dir in self.read_only().chain(runtime.programs.iter()) {
            add(&mut plan, dir, Access::ReadExecute);
        }
        let reached: Vec<PathBuf> = plan.iter().filter(|(_, access)| *access != Access::Deny).map(|(path, _)| path.clone()).collect();
        for path in &reached {
            // Sous un dossier accordé, l’héritage donne déjà plus.
            let open = |above: &Path| reached.iter().any(|granted| above.starts_with(granted));
            for above in path.ancestors().skip(1).filter(|above| above.parent().is_some() && !open(above)) {
                add(&mut plan, above, Access::Traverse);
            }
        }
        plan
    }
}

/// Accès donné au conteneur de l’agent sur un dossier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Access {
    /// Lecture et exécution, héritées par le contenu.
    ReadExecute,
    /// Modification, héritée par le contenu.
    Modify,
    /// Refus du dossier et de son contenu.
    Deny,
    /// Les attributs du seul dossier (ni sa liste, ni son contenu) : un dossier au-dessus d’un dossier accordé.
    Traverse,
}

/// Ce que Windows fait d’un accès du plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Posting {
    Post,
    /// Au-dessus du profil (`C:\Users`, un dossier du système) : rien, ni à poser ni à parcourir.
    Skip,
    /// Les autorisations d’un partage appartiennent à son serveur : Alfred n’y écrit rien, et Windows décide.
    LeftToShare,
}

/// `in_profile` et `on_share` ne sont lus que si la règle en dépend.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn posting(access: Access, in_profile: impl FnOnce() -> bool, on_share: impl FnOnce() -> bool) -> Posting {
    match access {
        Access::Traverse if !in_profile() => Posting::Skip,
        Access::Deny => Posting::Post,
        _ if on_share() => Posting::LeftToShare,
        _ => Posting::Post,
    }
}

/// Ce que vaut un accès que Windows refuse de poser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Refused {
    /// Un dossier au-dessus qu’on ne peut pas marquer (`C:\Users`, à l’administrateur) : OpenCode s’en passe souvent ;
    /// l’essai de la CI le dit.
    Noted,
    /// Un dossier choisi par l’utilisateur, à un autre compte : la session s’ouvre, Windows décide de l’accès (AP-128).
    Warned,
    /// Un refus hors des dossiers accordés : le conteneur ne l’ouvre déjà pas.
    Unreached,
    /// La session ne s’ouvre pas.
    Stops,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn when_refused(path: &Path, access: Access, plan: &[(PathBuf, Access)], given: &[PathBuf]) -> Refused {
    match access {
        Access::Traverse => Refused::Noted,
        Access::Deny => {
            let exposed = plan.iter().any(|(granted, access)| matches!(access, Access::Modify | Access::ReadExecute) && path.starts_with(granted));
            if exposed { Refused::Stops } else { Refused::Unreached }
        }
        _ if given.iter().any(|known| known == path) => Refused::Warned,
        _ => Refused::Stops,
    }
}

fn not_granted(path: &Path, reason: &str) -> String {
    let path = path.display();
    crate::kernel::i18n::fr(format!("Ce dossier ne peut pas être accordé à un agent limité : {path} ({reason})."))
}

/// Pourquoi Windows refuse de changer les accès d’un dossier, dit à l’utilisateur.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn refusal(path: &Path, error: u32) -> String {
    const ACCESS_DENIED: u32 = 5;
    match error {
        ACCESS_DENIED => not_granted(path, crate::kernel::i18n::fr("vous ne pouvez pas changer ses autorisations : il appartient à un autre compte")),
        2 | 3 => not_granted(path, crate::kernel::i18n::fr("introuvable")),
        other => not_granted(path, &crate::kernel::i18n::fr(format!("erreur Windows {other}"))),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn launch_refused(error: u32) -> String {
    crate::kernel::i18n::fr(format!("Windows refuse de lancer le processus (erreur {error})."))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn desktop_refused(error: &str) -> String {
    crate::kernel::i18n::fr(format!("Windows refuse d’ouvrir le bureau à l’agent ({error})."))
}

#[cfg(windows)]
impl From<crate::agents::adapters::enclosure_windows::Closed> for crate::kernel::error::AppError {
    fn from(cause: crate::agents::adapters::enclosure_windows::Closed) -> Self {
        use crate::agents::adapters::enclosure_windows::Closed;
        Self::new(match cause {
            Closed::Sid(error) => error,
            Closed::Folder { path, error } => refusal(&path, error),
            Closed::Desktop(error) => desktop_refused(&error),
        })
    }
}

/// Chaîne SBPL : guillemets et barres obliques inverses échappés.
#[cfg_attr(windows, allow(dead_code))]
fn sbpl_string(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}

/// Identifiant de sécurité propre à un agent (Windows, jeton restreint) : autorité 9 (gestionnaires de ressources),
/// quatre sous-autorités tirées de son identifiant. Stable : une ACE posée hier vaut pour la session d’aujourd’hui.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn agent_sid(agent: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(format!("alfred.agent.{agent}"));
    let parts: Vec<String> =
        digest.chunks(4).take(4).map(|chunk| u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]).to_string()).collect();
    format!("S-1-9-1446-{}", parts.join("-"))
}

/// Ressources d’une règle OpenCode pour ce dossier : son chemin absolu et son chemin depuis le dossier de la session
/// (forme que prennent `read` et `edit` dans ce dossier, et dans le dépôt git qui le contient : `../autre`), avec et
/// sans `/*`.
fn resources(dir: &Path, cwd: &Path) -> Vec<String> {
    resources_of(&dir.to_string_lossy(), &cwd.to_string_lossy(), cfg!(windows))
}

/// Le texte des ressources, sans lire le disque : `windows` dit comment les chemins s’écrivent.
fn resources_of(dir: &str, cwd: &str, windows: bool) -> Vec<String> {
    let absolute = dir.trim_end_matches(['/', '\\']);
    let mut found = vec![absolute.to_string(), format!("{absolute}/*")];
    if windows && absolute.contains('\\') {
        found.push(format!("{absolute}\\*"));
    }
    if let Some(relative) = relative(absolute, cwd, windows) {
        found.push(relative.clone());
        found.push(format!("{relative}/*"));
    }
    found
}

/// Chemin de `dir` depuis `cwd`, écrit avec `/` ; `None` pour `cwd` lui-même, un autre disque, ou deux chemins sans
/// dossier commun.
fn relative(dir: &str, cwd: &str, windows: bool) -> Option<String> {
    let parts = |path: &str| -> Vec<String> {
        let path = if windows { path.replace('\\', "/") } else { path.to_string() };
        path.split('/').filter(|part| !part.is_empty()).map(str::to_string).collect()
    };
    let same = |a: &String, b: &String| if windows { a.to_lowercase() == b.to_lowercase() } else { a == b };
    let (dir, cwd) = (parts(dir), parts(cwd));
    let shared = dir.iter().zip(&cwd).take_while(|(a, b)| same(a, b)).count();
    if shared == 0 {
        return None;
    }
    let steps: Vec<&str> = std::iter::repeat_n("..", cwd.len() - shared).chain(dir[shared..].iter().map(String::as_str)).collect();
    (!steps.is_empty()).then(|| steps.join("/"))
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": resource, "effect": effect })
}

/// Un dossier tel qu’il est écrit, puis son vrai chemin : l’agent, un lien ou une jonction donnent l’un ou l’autre.
fn spelled(dir: &Path) -> Vec<PathBuf> {
    let target = real(dir);
    if target == dir { vec![target] } else { vec![dir.to_path_buf(), target] }
}

/// Dossiers accordés (AP-16 : liste `{chemin, lecture seule ou lecture-écriture}` de la fiche) : lus sans demande,
/// même hors du dossier de travail (`external_directory`) ; écrits sans demande s’ils sont en lecture-écriture,
/// jamais sinon (`edit`, qui vaut aussi pour `write`).
pub fn folder_rules(folders: &[AgentFolder], cwd: &Path) -> Vec<Value> {
    let cwds = spelled(cwd);
    folders
        .iter()
        .flat_map(|folder| {
            let mut resources: Vec<String> =
                spelled(&folder.path).iter().flat_map(|dir| cwds.iter().flat_map(|cwd| resources(dir, cwd))).collect();
            let mut seen = std::collections::HashSet::new();
            resources.retain(|resource| seen.insert(resource.clone()));
            let edit = if folder.writable { "allow" } else { "deny" };
            let mut rules: Vec<Value> = resources.iter().map(|resource| rule("external_directory", resource, "allow")).collect();
            rules.extend(resources.iter().map(|resource| rule("edit", resource, edit)));
            rules
        })
        .collect()
}

/// Dossiers où la session travaille chez elle, le dossier principal et l’espace : en sortir vers eux ne demande rien.
/// Leurs écritures gardent la règle du mode.
pub fn home_rules(homes: &[PathBuf], cwd: &Path) -> Vec<Value> {
    let homes = homes.iter().map(|path| AgentFolder { path: path.clone(), writable: true }).collect::<Vec<_>>();
    folder_rules(&homes, cwd).into_iter().filter(|rule| rule["action"] == "external_directory").collect()
}

/// Ce chemin est-il dans un de ces dossiers, liens suivis ? Pour une écriture, le dossier le plus précis doit la permettre.
pub fn covers(folders: &[AgentFolder], path: &Path, write: bool) -> bool {
    let target = folders::real_of_any(path);
    folders
        .iter()
        .map(|folder| (real(&folder.path), folder.writable))
        .filter(|(dir, _)| target.starts_with(dir))
        // À chemin égal, la lecture seule l’emporte, comme dans le bac à sable.
        .max_by_key(|(dir, writable)| (dir.components().count(), !writable))
        .is_some_and(|(_, writable)| writable || !write)
}

/// Skills non cochés : `read` et `edit` refusés (chemin relatif et absolu), et la sortie vers eux (`external_directory`).
/// À placer en dernier : OpenCode applique la dernière règle qui correspond.
pub fn closed_rules(closed: &[PathBuf], cwd: &Path) -> Vec<Value> {
    closed
        .iter()
        .flat_map(|dir| {
            let resources = resources(dir, cwd);
            ["external_directory", "read", "edit"]
                .into_iter()
                .flat_map(move |action| resources.clone().into_iter().map(move |resource| rule(action, &resource, "deny")))
        })
        .collect()
}

/// Comment lancer le serveur d’une clôture sur ce poste.
#[derive(Debug, Clone)]
pub enum Sandbox {
    /// Le serveur est lancé par ce programme, avec ces arguments avant le sien (Seatbelt, bubblewrap).
    #[cfg_attr(windows, allow(dead_code))]
    Wrapped { program: PathBuf, args: Vec<String> },
    /// Windows : le serveur tourne avec le jeton restreint de l’agent `agent` (`enclosure_windows.rs`).
    #[cfg(windows)]
    Restricted { agent: String },
}

/// Bac à sable de ce système pour la clôture, ou l’erreur qui dit pourquoi il manque.
pub fn sandbox(enclosure: &Enclosure, runtime: &Runtime) -> AppResult<Option<Sandbox>> {
    #[cfg(windows)]
    {
        let _ = runtime;
        Ok(Some(Sandbox::Restricted { agent: enclosure.agent.clone() }))
    }
    #[cfg(not(windows))]
    {
        if cfg!(target_os = "macos") {
            return Ok(Some(Sandbox::Wrapped {
                program: PathBuf::from("/usr/bin/sandbox-exec"),
                args: vec!["-p".into(), enclosure.seatbelt_profile(runtime)],
            }));
        }
        if cfg!(target_os = "linux") {
            let bwrap = crate::agents::program::resolve_program("bwrap").ok_or_else(|| {
                AppError::new(
                    "OpenCode ne peut pas être clos sur ce poste : bubblewrap (bwrap) est introuvable. Installez-le, ou \
                     choisissez Claude Code ou Codex pour cet agent.",
                )
            })?;
            return Ok(Some(Sandbox::Wrapped { program: bwrap, args: enclosure.bwrap_args(runtime) }));
        }
        Err(AppError::new("OpenCode ne peut pas être clos sur ce système. Choisissez Claude Code ou Codex pour cet agent."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enclosure() -> (Enclosure, Runtime) {
        let enclosure = Enclosure {
            agent: "veille".into(),
            cwd: "/espace".into(),
            folders: vec![
                AgentFolder { path: "/espace/skills/meteo".into(), writable: false },
                AgentFolder { path: "/Users/a/Rapports".into(), writable: true },
            ],
            denied: vec!["/espace/skills/secret".into(), "/Users/a/.claude/skills".into()],
            open: false,
        };
        let runtime = Runtime {
            writable: vec!["/Users/a/.local/share/opencode".into()],
            programs: vec!["/opt/opencode".into()],
            temp: "/data/opencode/tmp/x".into(),
        };
        (enclosure, runtime)
    }

    /// Relatif dans le dossier de la session, absolu ailleurs, `edit` pour toute écriture.
    #[test]
    fn closed_folders_become_rules_on_relative_and_absolute_paths() {
        let (enclosure, _) = enclosure();
        let rules = closed_rules(&enclosure.denied, &enclosure.cwd);
        for resource in ["skills/secret", "skills/secret/*", "/espace/skills/secret/*", "/Users/a/.claude/skills/*"] {
            for action in ["read", "edit", "external_directory"] {
                assert!(rules.contains(&rule(action, resource, "deny")), "{action} {resource} : {rules:?}");
            }
        }
        assert!(!rules.iter().any(|rule| rule["resource"].as_str().unwrap().starts_with("Users")));
    }

    /// Dossiers de la fiche (AP-16) : lus sans demande, écrits seulement en lecture-écriture.
    #[test]
    fn granted_folders_are_read_and_written_by_their_mode() {
        let (enclosure, _) = enclosure();
        let rules = folder_rules(&enclosure.folders, &enclosure.cwd);
        assert!(rules.contains(&rule("external_directory", "/Users/a/Rapports/*", "allow")));
        assert!(rules.contains(&rule("edit", "/Users/a/Rapports/*", "allow")));
        assert!(rules.contains(&rule("external_directory", "/espace/skills/meteo/*", "allow")));
        assert!(rules.contains(&rule("edit", "skills/meteo/*", "deny")));
        assert!(rules.contains(&rule("edit", "/espace/skills/meteo/*", "deny")));
        assert!(!rules.contains(&rule("edit", "/espace/skills/meteo/*", "allow")));
    }

    /// Les chemins tels que Windows les écrit : OpenCode compare avec `/`, sans tenir compte de la casse.
    #[test]
    fn a_windows_folder_has_every_spelling_opencode_asks_for() {
        let given = resources_of(r"C:\Users\a\Rapports\", r"C:\Users\a\Espace", true);
        for resource in [r"C:\Users\a\Rapports", r"C:\Users\a\Rapports/*", r"C:\Users\a\Rapports\*", "../Rapports/*"] {
            assert!(given.contains(&resource.to_string()), "{resource} : {given:?}");
        }
        let inside = resources_of(r"C:\Users\a\Espace\skills\meteo", r"c:\users\A\espace", true);
        assert!(inside.contains(&"skills/meteo/*".to_string()), "{inside:?}");
        // Un autre disque n’a pas de chemin relatif ; le dossier de travail non plus.
        assert_eq!(resources_of(r"D:\Rapports", r"C:\Espace", true).len(), 3);
        assert_eq!(resources_of(r"C:\Espace", r"C:\Espace", true).len(), 3);
        assert!(resources_of("/x/a", "/x/b/c", false).contains(&"../../a/*".to_string()));
    }

    /// Le dossier le plus précis décide ; un lien vaut son vrai dossier ; un fichier à créer compte comme son dossier.
    #[test]
    fn a_path_is_judged_by_its_closest_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("lecture/ecriture")).unwrap();
        std::fs::create_dir_all(root.join("ailleurs")).unwrap();
        let folders =
            [AgentFolder { path: root.join("lecture"), writable: false }, AgentFolder { path: root.join("lecture/ecriture"), writable: true }];
        assert!(covers(&folders, &root.join("lecture/a.txt"), false) && !covers(&folders, &root.join("lecture/a.txt"), true));
        assert!(covers(&folders, &root.join("lecture/ecriture/neuf/a.txt"), true));
        assert!(!covers(&folders, &root.join("ailleurs/a.txt"), false) && !covers(&folders, &root.join("lecture2"), false));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("lecture"), root.join("lien")).unwrap();
            std::os::unix::fs::symlink(root.join("ailleurs"), root.join("lecture/sortie")).unwrap();
            assert!(covers(&folders, &root.join("lien/a.txt"), false));
            assert!(!covers(&folders, &root.join("lecture/sortie/a.txt"), false), "un lien qui sort du dossier n’y est pas");
        }
    }

    /// Un dossier d’écriture rangé dans un dossier en lecture seule s’écrit.
    #[test]
    fn a_writable_folder_inside_a_read_only_one_is_written() {
        let enclosure = Enclosure {
            cwd: "/projet".into(),
            folders: vec![
                AgentFolder { path: "/docs".into(), writable: false },
                AgentFolder { path: "/docs/notes".into(), writable: true },
                AgentFolder { path: "/docs/notes/archives".into(), writable: false },
            ],
            ..Enclosure::default()
        };
        let runtime = Runtime { temp: "/tmp/x".into(), ..Runtime::default() };
        let profile = enclosure.seatbelt_profile(&runtime);
        assert!(
            profile.ends_with("(allow file-write* (subpath \"/docs/notes\"))\n(deny file-write* (subpath \"/docs/notes/archives\"))\n"),
            "{profile}"
        );
        let args = enclosure.bwrap_args(&runtime).join(" ");
        assert!(args.ends_with("--bind /docs/notes /docs/notes --ro-bind /docs/notes/archives /docs/notes/archives --"), "{args}");
    }

    /// Seatbelt : écriture fermée sauf les dossiers d’écriture ; lecture seule puis refus, dans cet ordre (la dernière
    /// règle gagne).
    #[test]
    fn the_seatbelt_profile_denies_after_it_allows() {
        let (enclosure, runtime) = enclosure();
        let profile = enclosure.seatbelt_profile(&runtime);
        let at = |text: &str| profile.find(text).unwrap_or_else(|| panic!("{text} absent :\n{profile}"));
        assert!(profile.starts_with("(version 1)\n(allow default)\n(deny file-write*)\n"), "{profile}");
        let allow = at("(allow file-write* (subpath \"/dev\") (subpath \"/espace\") (subpath \"/Users/a/Rapports\") (subpath \"/Users/a/.local/share/opencode\") (subpath \"/data/opencode/tmp/x\"))");
        let read_only = at("(deny file-write* (subpath \"/espace/skills/meteo\"))");
        let denied = at("(deny file-read* file-write* (subpath \"/espace/skills/secret\") (subpath \"/Users/a/.claude/skills\"))");
        assert!(allow < read_only && read_only < denied);
        // Un guillemet dans un chemin ne sort pas de la chaîne.
        assert_eq!(sbpl_string(Path::new("/a\"b\\c")), "\"/a\\\"b\\\\c\"");
        // Le programme n’est pas dans le profil : il se lit déjà.
        assert!(!profile.contains("/opt/opencode"));
    }

    #[test]
    fn bubblewrap_mounts_denied_folders_empty_after_the_others() {
        let (enclosure, runtime) = enclosure();
        let args = enclosure.normalized().bwrap_args(&runtime).join(" ");
        let at = |text: &str| args.find(text).unwrap_or_else(|| panic!("{text} absent : {args}"));
        assert!(args.starts_with("--die-with-parent --ro-bind / / --dev /dev --proc /proc"));
        let writable = at("--bind /espace /espace");
        let read_only = at("--ro-bind /espace/skills/meteo /espace/skills/meteo");
        let denied = at("--tmpfs /espace/skills/secret --remount-ro /espace/skills/secret");
        assert!(writable < read_only && read_only < denied);
        assert!(args.ends_with(" --"));
        assert!(!args.contains("--unshare-net"), "le serveur joint le modèle");
    }

    /// Windows : refus d’abord, puis écriture, puis lecture ; le SID est stable et propre à l’agent.
    #[test]
    fn windows_aces_deny_first_and_the_sid_is_stable() {
        let (enclosure, runtime) = enclosure();
        let plan = enclosure.acl_plan(&runtime);
        let access = |path: &str| plan.iter().find(|(known, _)| known == Path::new(path)).map(|(_, access)| *access);
        assert_eq!(plan[0], (PathBuf::from("/espace/skills/secret"), Access::Deny));
        assert_eq!(access("/Users/a/.claude/skills"), Some(Access::Deny));
        assert_eq!(access("/espace"), Some(Access::Modify));
        assert_eq!(access("/Users/a/Rapports"), Some(Access::Modify));
        assert_eq!(access("/data/opencode/tmp/x"), Some(Access::Modify));
        assert_eq!(access("/espace/skills/meteo"), Some(Access::ReadExecute));
        assert_eq!(access("/opt/opencode"), Some(Access::ReadExecute));
        // Au-dessus : les attributs seulement ; un dossier accordé garde son accès ; jamais la racine.
        assert_eq!(access("/Users/a"), Some(Access::Traverse));
        assert_eq!(access("/opt"), Some(Access::Traverse));
        assert_eq!(access("/espace/skills"), None);
        assert_eq!(access("/"), None);
        assert!(!plan.iter().any(|(path, access)| *access == Access::Traverse && path.starts_with("/espace/skills/secret")));
        assert_eq!(agent_sid("veille"), agent_sid("veille"));
        assert_ne!(agent_sid("veille"), agent_sid("autre"));
        assert!(agent_sid("veille").starts_with("S-1-9-1446-") && agent_sid("veille").split('-').count() == 8);
    }

    /// Un refus de Windows n’arrête que l’indispensable ; un partage ne reçoit aucune ACE.
    #[test]
    fn a_refused_access_stops_only_what_the_session_needs() {
        let plan: Vec<(PathBuf, Access)> = vec![("/travail".into(), Access::Modify), ("/travail/skill".into(), Access::Deny)];
        let given = [PathBuf::from("/donne")];
        let judged = |path: &str, access| when_refused(Path::new(path), access, &plan, &given);
        assert_eq!(judged("/Users", Access::Traverse), Refused::Noted);
        assert_eq!(judged("/donne", Access::Modify), Refused::Warned);
        assert_eq!(judged("/travail", Access::Modify), Refused::Stops);
        assert_eq!(judged("/travail/skill", Access::Deny), Refused::Stops);
        assert_eq!(judged("/ailleurs/skill", Access::Deny), Refused::Unreached);
        assert_eq!(posting(Access::Traverse, || false, || true), Posting::Skip);
        assert_eq!(posting(Access::Traverse, || true, || true), Posting::LeftToShare);
        assert_eq!(posting(Access::Modify, || true, || false), Posting::Post);
        assert_eq!(posting(Access::Deny, || true, || true), Posting::Post);
    }

    /// Un serveur par clôture : même clôture, même clé ; un skill refusé de plus, une autre clé.
    #[test]
    fn one_server_per_enclosure() {
        let (enclosure, _) = enclosure();
        let mut shuffled = enclosure.clone();
        shuffled.denied.reverse();
        shuffled.folders.reverse();
        assert_eq!(enclosure.clone().normalized().key(), shuffled.normalized().key());
        let mut more = enclosure.clone();
        more.denied.push("/espace/skills/autre".into());
        assert_ne!(enclosure.clone().normalized().key(), more.normalized().key());
        let mut other = enclosure.clone();
        other.agent = "autre".into();
        assert_ne!(enclosure.normalized().key(), other.normalized().key());
    }

    #[test]
    fn each_system_has_its_sandbox() {
        let (enclosure, runtime) = enclosure();
        match sandbox(&enclosure, &runtime) {
            Ok(Some(Sandbox::Wrapped { program, args })) if cfg!(target_os = "macos") => {
                assert_eq!(program, Path::new("/usr/bin/sandbox-exec"));
                assert_eq!(args, ["-p".to_string(), enclosure.seatbelt_profile(&runtime)]);
            }
            #[cfg(windows)]
            Ok(Some(Sandbox::Restricted { agent })) => assert_eq!(agent, "veille"),
            Ok(Some(Sandbox::Wrapped { args, .. })) if cfg!(target_os = "linux") => assert_eq!(args[0], "--die-with-parent"),
            Err(error) if cfg!(target_os = "linux") => assert!(error.message.contains("bubblewrap")),
            other => panic!("bac à sable inattendu : {other:?}"),
        }
    }
}
