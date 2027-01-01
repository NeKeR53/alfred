//! Les droits et les réglages donnés à Codex : bac à sable, profil des skills, configuration.

use std::path::Path;

use serde_json::{json, Value};

use crate::agents::adapters::{codex_files, folders};
use crate::agents::session::{Autonomy, Launch, StartOptions};
use crate::kernel::error::AppError;

/// Conversation de page en « Accord à chaque action », avec des dossiers accordés à son module : elle y écrit sans
/// demande, dans le bac à sable de Codex, et nulle part ailleurs (ni le dossier du module, ni `/tmp`). Une demande de
/// sortir du bac à sable reste une carte, sauf la CLI `alfred`. Sous Windows, le mode garde sa politique habituelle.
pub(super) fn page_policy(options: &StartOptions, windows: bool) -> Option<(Value, Value, Value)> {
    if options.one_shot || windows || options.autonomy != Autonomy::Strict || options.work_dirs.is_empty() {
        return None;
    }
    Some((
        json!("on-request"),
        json!("workspace-write"),
        json!({ "type": "workspaceWrite", "writableRoots": options.work_dirs, "networkAccess": false,
                "excludeSlashTmp": true, "excludeTmpdirEnvVar": true }),
    ))
}

/// Politique d’approbation, bac à sable du fil et bac à sable du tour pour une autonomie.
///
/// Le réseau reste ouvert dans le bac à sable, comme avec OpenCode : la limite d’un agent, ce sont ses dossiers. Fermé, il
/// coupait aussi la CLI `alfred`.
///
/// Sous Windows, comme dans OneApp : aucune demande d’accord et jamais `workspace-write` en mode demandé, qui y prépare
/// des droits sur les dossiers avant chaque démarrage et rend Codex très lent. Les modes « Seulement dans son dossier » et
/// « Accord à chaque action » le gardent, avec un bac à sable choisi par `windows_sandbox`.
pub(in crate::agents) fn policy(autonomy: Autonomy, roots: &[String], read_only: bool, windows: bool) -> (Value, Value, Value) {
    let read_only_policy = || (json!("never"), json!("read-only"), json!({ "type": "readOnly" }));
    let full = || (json!("never"), json!("danger-full-access"), json!({ "type": "dangerFullAccess" }));
    // `only_roots` : ni `/tmp` ni `$TMPDIR`, que Codex ajoute sinon aux dossiers accessibles en écriture.
    let workspace = |approval: &str, only_roots: bool| {
        (
            json!(approval),
            json!("workspace-write"),
            json!({ "type": "workspaceWrite", "writableRoots": roots, "networkAccess": true,
                    "excludeSlashTmp": only_roots, "excludeTmpdirEnvVar": only_roots }),
        )
    };
    if read_only {
        return read_only_policy();
    }
    match autonomy {
        Autonomy::Auto => full(),
        // Toute demande d’accord est refusée d’office, sauf celle de lancer la CLI `alfred` hors du bac à sable.
        Autonomy::Workspace => workspace("on-request", true),
        // Codex montre chaque commande et chaque modification avant de la faire : la carte acceptée, l’action aboutit.
        Autonomy::Strict => workspace("untrusted", true),
        Autonomy::Ask if windows => full(),
        Autonomy::Ask => workspace("on-request", false),
    }
}

/// Configuration propre à la session : aucun outil pour un appel unique. Alfred passe par la CLI `alfred`.
/// `env` : environnement des commandes de la conversation (adresse de la CLI `alfred` et son jeton). Le processus
/// sert d’autres conversations : il va dans la configuration du fil, jamais dans l’environnement du processus. Le
/// `PATH`, le même pour toutes, reste au processus (`shared_env`) : sous Windows, un `PATH` du fil s’ajouterait au
/// `Path` hérité, et l’un des deux l’emporterait au hasard.
pub(super) fn session_config(options: &StartOptions, env: &[(&'static str, String)]) -> Value {
    let mut config = base_config(options);
    if let Some(config) = config.as_object_mut() {
        for (name, value) in env.iter().filter(|(name, _)| *name != "PATH") {
            config.insert(format!("shell_environment_policy.set.{name}"), json!(value));
        }
        if let Some(prefix) = heredoc_prefix(options, cfg!(windows)) {
            config.insert("shell_environment_policy.set.TMPPREFIX".into(), json!(prefix));
        }
    }
    config
}

/// zsh écrit le texte d’un `<<'EOF'` dans un fichier temporaire, à `TMPPREFIX` (`/tmp/zsh` d’office), et l’efface aussitôt.
/// Un bac à sable sans `/tmp` le refuse : le fichier va dans un dossier où l’agent écrit, qui existe déjà.
pub(super) fn heredoc_prefix(options: &StartOptions, windows: bool) -> Option<String> {
    if windows || options.one_shot || !matches!(options.autonomy, Autonomy::Workspace | Autonomy::Strict) {
        return None;
    }
    let root = if page_policy(options, windows).is_some() { options.work_dirs.first()? } else { &options.cwd };
    (!root.is_empty()).then(|| Path::new(root).join(".zsh").to_string_lossy().to_string())
}

/// Environnement du processus partagé : le `PATH` avec la CLI `alfred`, le même pour toutes les conversations.
pub(super) fn shared_env(launch: &Launch) -> Vec<(&'static str, String)> {
    launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().harness_env(&launch.state, launch.port, "").into_iter().filter(|(name, _)| *name == "PATH").collect()
}

pub(super) fn base_config(options: &StartOptions) -> Value {
    if options.one_shot {
        return json!({
            "features.shell_tool": false,
            "features.unified_exec": false,
            "features.apply_patch_freeform": false,
            "features.apps": false,
            "features.plugins": false,
            "features.multi_agent": false,
            "tools.view_image": false,
            "web_search": "disabled",
            "features.hooks": false,
            "features.memories": false,
            "project_doc_max_bytes": 0,
        });
    }
    if options.without_space_guide {
        // Codex lit l’AGENTS.md du dossier et de ses parents : aucun octet pour une page bâtie sur un skill.
        return json!({ "project_doc_max_bytes": 0 });
    }
    json!({})
}

/// Nom du profil de permissions d’un agent à fiche, dans la configuration du processus.
pub(super) const FENCE_PROFILE: &str = "alfred_skills";

/// Chaîne TOML entre guillemets (chemins Windows compris).
pub(in crate::agents) fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Agent à fiche avec des dossiers accordés (AP-16) : un profil de permissions de Codex, seul à savoir garder un dossier en
/// lecture seule sous un dossier où l’agent écrit. Il reprend le bac à sable de l’autonomie : lecture de tout le disque,
/// écriture dans ses dossiers (et `/tmp` en mode demandé), réseau ouvert ; puis `write` ou `read` pour chaque dossier
/// accordé. `None` sans dossier accordé, pour un appel unique, ou quand l’autonomie donne un accès complet (« Ne jamais
/// demander », et le mode demandé sous Windows).
///
/// Les skills absents de la fiche sont désactivés par `skills.config` (AP-102). Leurs fichiers ne sont pas fermés ici : dès
/// qu’un profil refuse une lecture, Codex garde le bac à sable même pour une commande acceptée, et le script d’un skill
/// coché ne pilote plus une app du Mac (essai réel `a_checked_skill_runs_outside_the_sandbox`).
pub(in crate::agents) fn fence_profile(options: &StartOptions, windows: bool) -> Option<Vec<String>> {
    if options.one_shot || options.agent_folders.is_empty() {
        return None;
    }
    let writable: Vec<String> = match options.autonomy {
        Autonomy::Auto => return None,
        Autonomy::Ask if windows => return None,
        Autonomy::Workspace | Autonomy::Strict => options.roots(),
        Autonomy::Ask => {
            let mut roots = options.roots();
            roots.push("/tmp".into());
            roots.push(folders::temp().to_string_lossy().to_string());
            roots
        }
    };
    let folder = |writable: bool| {
        options
            .agent_folders
            .iter()
            .filter(move |folder| folder.writable == writable)
            .map(|folder| folder.path.to_string_lossy().to_string())
    };
    let entries: Vec<String> = std::iter::once(format!("{}=\"read\"", toml_string(":root")))
        .chain(writable.iter().map(|dir| format!("{}=\"write\"", toml_string(dir))))
        .chain(folder(true).map(|dir| format!("{}=\"write\"", toml_string(&dir))))
        .chain(folder(false).map(|dir| format!("{}=\"read\"", toml_string(&dir))))
        .collect();
    Some(
        [
            format!("default_permissions={}", toml_string(FENCE_PROFILE)),
            format!("permissions.{FENCE_PROFILE}.filesystem={{{}}}", entries.join(",")),
            format!("permissions.{FENCE_PROFILE}.network.enabled=true"),
        ]
        .into_iter()
        .flat_map(|value| ["-c".to_string(), value])
        .collect(),
    )
}

/// Réglages de `codex app-server` pour une conversation de page : aucun skill de Codex n’est montré au modèle (ni la
/// liste des skills personnels, de plugins ou du projet, ni les skills livrés avec Codex). Ceux du module arrivent par
/// les consignes. Passés au lancement (`-c`) : la configuration d’un fil ne touche pas à la liste des skills.
/// Un agent à fiche garde la liste de Codex, réduite à ses skills (`agent_native_skills::codex_config`, AP-102). Il y
/// ajoute son profil de permissions (`fence_profile`) : les conversations qui ont les mêmes réglages partagent leur
/// processus.
pub(super) fn process_config(options: &StartOptions) -> Vec<String> {
    // Alfred et ses workers gardent leurs skills (limite d’Alfred retirée le 2026-12-22) ; seul un profil de
    // permissions borne un agent à fiche.
    let hidden: Vec<String> = if options.fenced_agent.is_some() || !options.given_skills.is_empty() {
        crate::agents::agent_native_skills::codex_config(&options.given_skills, Path::new(&options.cwd), &crate::kernel::layout::home_dir())
    } else if options.given_skills_only {
        ["skills.include_instructions=false", "skills.bundled.enabled=false"].map(String::from).to_vec()
    } else {
        Vec::new()
    };
    let mut config: Vec<String> = hidden
        .iter()
        .flat_map(|value| ["-c".to_string(), value.clone()])
        .collect();
    config.extend(crate::agents::agent_native_tools::codex_config(&options.removed).into_iter().flat_map(|value| ["-c".to_string(), value]));
    config.extend(fence_profile(options, cfg!(windows)).unwrap_or_default());
    if cfg!(windows) && policy(options.autonomy, &[], options.one_shot, true).1 == "workspace-write" {
        config.extend(windows_sandbox(codex_files::user_config().as_ref()));
    }
    config
}

/// Bac à sable de Codex sous Windows. Sans ce réglage, Codex n’en a aucun : il demande alors un accord pour chaque commande,
/// refusé d’office en « Seulement dans son dossier ».
///
/// Sans droits d’administrateur : `prefer_mxc` prend le bac à sable de Windows (MXC) là où il existe, sinon `unelevated`,
/// un jeton restreint qui borne l’écriture. Un Codex plus ancien ignore `prefer_mxc`.
/// Le choix de l’utilisateur dans son `config.toml` passe devant.
pub(super) fn windows_sandbox(user: Option<&toml::Value>) -> Vec<String> {
    let chosen = user.and_then(|config| {
        let old = |name: &str| config.get("features").and_then(|features| features.get(name)).and_then(toml::Value::as_bool) == Some(true);
        let named = config.get("windows").and_then(|windows| windows.get("sandbox")).and_then(toml::Value::as_str);
        named.or_else(|| old("elevated_windows_sandbox").then_some("elevated"))
    });
    let values: &[&str] = match chosen {
        None => &["features.prefer_mxc=true", "suppress_unstable_features_warning=true", "windows.sandbox=\"unelevated\""],
        Some("unelevated") => &["features.prefer_mxc=true", "suppress_unstable_features_warning=true"],
        Some(_) => &[],
    };
    values.iter().flat_map(|value| ["-c".to_string(), value.to_string()]).collect()
}

/// Poste géré : ses règles (`requirements.toml`, ou celles de l’entreprise) interdisent le mode demandé. Codex le dit en
/// anglais, sans dire quoi faire. `detail` : le message entier de Codex, avant sa coupe pour l’écran.
pub(super) fn imposed(detail: &str) -> Option<AppError> {
    if !detail.contains("is not in the allowed set") && !detail.contains("requirements do not allow") {
        return None;
    }
    let rule = detail.split_once("invalid value for ").map_or(detail, |(_, rule)| rule);
    Some(AppError::new(format!(
        "Une règle de ce poste interdit ce mode à Codex. Choisissez « Seulement dans son dossier », ou demandez à l’administrateur du poste de l’autoriser. Codex dit : {}",
        crate::agents::event::redacted(rule)
    )))
}
