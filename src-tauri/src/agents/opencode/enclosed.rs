//! Le serveur clos d’un agent et l’environnement de ses commandes.

use super::*;
use crate::agents::adapters::opencode_server::Failed;

/// Clôture d’une conversation et bac à sable de son serveur. `None` sous Windows pour un agent sans mode limité : les
/// règles de session bornent alors les outils d’OpenCode, pas ses commandes.
pub(super) fn enclosed(launch: &Launch, server_dir: &Path) -> AppResult<Option<Enclosed>> {
    let options = &launch.options;
    // « Seulement dans son dossier » : l’agent n’écrit que là où sa fiche le dit. « Toujours demander » : chaque écriture
    // et chaque commande a sa carte (`permissions`) ; le bac à sable, posé au lancement, la rendrait sans effet. Hors du
    // premier, il écrit comme Alfred, et le bac à sable ne garde que ses dossiers en lecture seule (AP-68) et les skills
    // non cochés (AP-102). Le jeton restreint de Windows ne sait pas faire cela : les règles de session y restent seules.
    let open = options.autonomy != Autonomy::Workspace;
    if open && cfg!(windows) {
        return Ok(None);
    }
    // Un skill coché peut écrire chez lui (son cache, son environnement) quand l’agent n’est pas borné.
    let mut granted = if open { Vec::new() } else { folders(&options.skill_dirs, false) };
    granted.extend(options.agent_folders.iter().cloned());
    granted.extend(folders(&options.work_dirs, true));
    // Sous Windows, le bac à sable ferme aussi la lecture hors de ses dossiers : sans fiche, Alfred garde celle de ses skills.
    if cfg!(windows) && options.fenced_agent.is_none() {
        granted.extend(folders(&options.skill_homes, false));
    }
    // Les dossiers d’échange des conversations : la capture d’écran d’une page y arrive, et l’agent la relit.
    granted.push(AgentFolder { path: launch.state.data_dir.join("echanges"), writable: true });
    let (agent, cwd) = (options.fenced_agent.clone(), PathBuf::from(&options.cwd));
    let closed = options.closed_dirs.iter().map(PathBuf::from).collect();
    // Liens résolus sur le disque : le fil d’exécution est cédé aux autres tâches.
    crate::kernel::blocking::run(|| {
        // Créé avant d’être résolu : un chemin absent garde ses liens, et le bac à sable le fermerait au serveur.
        disk::create_now(server_dir)?;
        let mut enclosure = Enclosure { agent: String::new(), cwd, folders: granted, denied: closed, open }.normalized();
        // Sans fiche, un nom par clôture : sous Windows, ouvrir une conversation dans un dossier retire à ce nom les accès
        // des autres dossiers.
        enclosure.agent = agent.unwrap_or_else(|| format!("alfred-{}", enclosure.key()));
        let key = enclosure.key();
        let mut writable = vec![enclosure::real(server_dir)];
        writable.extend(enclosure::opencode_dirs(&crate::kernel::layout::home_dir()).iter().map(|dir| enclosure::real(dir)));
        #[cfg(not(windows))]
        let (program, programs) = (launch.program.clone(), launch.program.parent().map(enclosure::real).into_iter().collect());
        // Windows : le vrai programme derrière le raccourci de l’installateur, et la CLI `alfred` (l’exécutable d’Alfred
        // et son script), qui tourne aussi sous le jeton de l’agent.
        #[cfg(windows)]
        let (program, programs) = {
            let target = program::target(&launch.program);
            let mut programs = program::folders(&launch.program, &target);
            programs.extend(programs::own_folder().into_iter().chain(launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().install(&launch.state).ok()));
            programs.retain(|dir| !program::open_to_all(dir));
            (target, programs)
        };
        let runtime = Runtime { writable, programs, temp: enclosure::real(server_dir).join("tmp").join(&key) };
        let sandbox = enclosure::sandbox(&enclosure, &runtime)?;
        // Windows : les accès du SID de l’agent, posés avant le serveur ; un dossier indispensable qui ne peut pas être
        // accordé arrête l’ouverture et le dit, un dossier de la fiche non.
        #[cfg(windows)]
        if let Some(enclosure::Sandbox::Restricted { agent }) = &sandbox {
            for dir in runtime.writable.iter().chain([&runtime.temp]) {
                disk::create_now(dir)?;
            }
            let noted = server_dir.join("enclos").join(format!("{}.json", enclosure::agent_sid(agent)));
            let given: Vec<PathBuf> = options.agent_folders.iter().map(|folder| enclosure::real(&folder.path)).filter(|dir| *dir != enclosure.cwd).collect();
            enclosure_windows::prepare(&noted, agent, &enclosure.acl_plan(&runtime), &given)?;
        }
        Ok(sandbox.map(|sandbox| Enclosed { key, program, sandbox, runtime }))
    })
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

/// Environnement des commandes d’une conversation : celui d’Alfred, avec la CLI `alfred` et son jeton. Il remplace
/// celui du serveur, dont le mot de passe reste ainsi hors de portée des commandes de l’agent. Dans un bac à sable,
/// `temp` remplace le dossier temporaire, seul où une commande écrit hors des dossiers accordés.
pub(super) fn session_environment(launch: &Launch, temp: Option<&Path>) -> AppResult<types::SessionEnvironmentBody> {
    let mut variables: serde_json::Map<String, Value> =
        programs::environment().into_iter().map(|(name, value)| (name, Value::from(value))).collect();
    let mut set = |name: &str, value: String| {
        // Sous Windows, les noms ignorent la casse : `Path` et `PATH` sont la même variable.
        variables.retain(|known, _| if cfg!(windows) { !known.eq_ignore_ascii_case(name) } else { known != name });
        variables.insert(name.to_owned(), Value::from(value));
    };
    set("PATH", super::super::search_path().to_owned());
    if let Some(temp) = temp {
        for name in ["TMPDIR", "TEMP", "TMP"] {
            set(name, temp.to_string_lossy().to_string());
        }
        // zsh écrit le texte d’un `<<'EOF'` à `TMPPREFIX` (`/tmp/zsh` d’office), sans regarder `TMPDIR`.
        set("TMPPREFIX", temp.join("zsh").to_string_lossy().to_string());
    }
    if let Some(token) = &launch.token {
        for (name, value) in launch.state.port::<dyn crate::kernel::contracts::app::AlfredCli>().harness_env(&launch.state, launch.port, token) {
            set(name, value);
        }
    }
    body(json!({ "variables": variables }))
}

pub(super) async fn give_environment(server: &Server, session: &str, environment: &types::SessionEnvironmentBody) -> AppResult<()> {
    server.api.session_environment(&typed(session)?, environment).await.map_err(api_error)?;
    Ok(())
}

impl From<Failed> for AppError {
    fn from(cause: Failed) -> Self {
        let not_launched = |error: String| AppError::new(format!("Impossible de lancer opencode : {error}"));
        match cause {
            Failed::NotLaunched(error) => not_launched(error),
            #[cfg(windows)]
            Failed::Refused(error) => not_launched(enclosure::launch_refused(error)),
            Failed::NoPort => AppError::new("Aucun port local n’est disponible."),
            Failed::Silent => AppError::new("Le serveur OpenCode d’Alfred ne répond pas."),
            Failed::NotStarted { code, said } => not_started(code, &said),
        }
    }
}
