//! Commandes de skill dans Code Mode (AP-88, `docs/agents-et-pastille.md`).
//!
//! Un script de Code Mode tourne sans disque ni processus. Pour qu’un agent enveloppe un skill générique de ses règles de
//! travail (`scripts/jira-fini.ts` qui passe un ticket à « Done » par `atls`), le cœur lance pour lui la commande du skill :
//! `await api.skills.atls(["jira", "issue", "transition", cle, "Done"])`. Le script ne lance rien lui-même.
//!
//! Alfred ne juge pas la commande (AP-99) : le mode de permission du harnais décide. « Ne jamais demander » n’a pas de bac à
//! sable, le script lance donc ce qu’il veut (`api.run`). Dans un autre mode, le cœur, hors du bac à sable, ne lance que ce
//! que le harnais y lance déjà : les commandes des skills cochés. La commande part sans shell, en tableau d’arguments.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::agents::api::shell::{is_granted_command, names_a_program};
use crate::agents::api::{Granted, Sessions, Shell, SkillWatch, Watch};
use crate::skills::skill_keys::Keys;
use crate::kernel::state::AppState;
pub use crate::skills::api::{absolute, Checked, Gate};
use crate::skills::api::Grants;
use crate::skills::skill_python;

/// Sortie gardée par flux, en octets.
const MAX_STREAM: usize = 1_000_000;

/// La garde d’une session. `homes` : les skills cochés ; vide, ceux que la session connaît.
pub fn gate_of(watch: &Watch, homes: Vec<PathBuf>, free: bool) -> Gate {
    let Granted { scripts, programs, homes: known } = watch.granted().clone();
    Gate::new(Grants { scripts, programs, homes: known }, watch.cwd().to_path_buf(), watch.shell() == Shell::PowerShell, homes, free)
}

/// La garde de la session ouverte ; `None` sans session surveillée.
pub(crate) fn skill_gate(state: &AppState, conversation: &str) -> Option<Gate> {
    state.port::<dyn Sessions>().skill_watch(state, conversation).map(gate_from)
}

/// La même garde pour le script gardé d’un agent, lancé sans session (AP-97).
pub(crate) fn agent_skill_gate(state: &AppState, agent: &str) -> AppResult<Gate> {
    state.port::<dyn Sessions>().agent_skill_watch(state, agent).map(gate_from)
}

fn gate_from(SkillWatch { watch, homes, free }: SkillWatch) -> Gate {
    gate_of(&watch, homes, free)
}

/// Le shell qui lira la ligne de cette garde.
fn shell_of(gate: &Gate) -> Shell {
    if gate.powershell {
        Shell::PowerShell
    } else {
        Shell::Posix
    }
}

/// Ces accords, tels que la lecture des commandes les attend.
pub(crate) fn harness_granted(granted: &Grants) -> Granted {
    Granted { scripts: granted.scripts.clone(), programs: granted.programs.clone(), homes: granted.homes.clone() }
}

/// Longueur sûre d’une ligne de `cmd` : il en refuse plus de 8 191 caractères.
const MAX_CMD_LINE: usize = 7_500;

impl Checked {
    /// La ligne telle que le script l’a écrite, quand le premier argument nommait un script.
    fn written(mut self, gate: &Gate, program: &str, args: &[String]) -> Self {
        self.line = command_line(program, args, shell_of(gate));
        self
    }

    /// Ce que ce poste abîmerait en route, pour une commande lancée sans que l’agent soit là. `body` : le fichier du corps.
    /// Sous Windows, un `.cmd` ne reçoit pas de retour à la ligne, et PowerShell lit les accents dans la page de codes du poste.
    pub fn spoils(&self, stdin: Option<&str>, body: Option<&str>, windows: bool) -> Option<&'static str> {
        if !windows {
            return None;
        }
        let path = self.path.to_string_lossy().to_lowercase();
        let words = || self.before.iter().chain(&self.args);
        if path.ends_with(".cmd") || path.ends_with(".bat") {
            if words().any(|word| word.contains(['\n', '\r', '\0'])) {
                return Some("Sous Windows, cette commande est un `.cmd` : un argument n’y garde pas ses retours à la ligne. Passe le texte par `{{bodyFile}}` ou `stdin`.");
            }
            if words().map(|word| word.encode_utf16().count() + 3).sum::<usize>() > MAX_CMD_LINE {
                return Some("Sous Windows, cette commande est un `.cmd` : ses arguments sont trop longs. Passe le texte par `{{bodyFile}}` ou `stdin`.");
            }
        }
        let program = path.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".exe");
        let accents = |text: Option<&str>| text.is_some_and(|text| !text.is_ascii());
        if ["powershell", "pwsh"].contains(&program) && (accents(stdin) || program == "powershell" && accents(body)) {
            return Some("Sous Windows, PowerShell perd les accents de ce texte : lance le programme sans passer par un script PowerShell.");
        }
        None
    }
}

/// Programme, premiers arguments et dossier de départ.
type Launch = (PathBuf, Vec<String>, PathBuf);

/// `api.skills.<commande>(args)` : la commande d’un skill coché, lancée comme son SKILL.md le dit.
pub fn check(gate: &Gate, program: &str, args: &[String]) -> AppResult<Checked> {
    if let Some(launch) = skill_launch(gate, program)? {
        return Ok(ready(gate, program, launch, args));
    }
    if let Some(launch) = script_of_skill(gate, program, args)? {
        return Ok(ready(gate, program, launch, &args[1..]).written(gate, program, args));
    }
    if gate.free {
        return Ok(ready(gate, program, raw(gate, program, &gate.cwd)?, args));
    }
    Err(unknown(gate, program))
}

/// `api.skills.<commande>(args, { secrets })` : la commande du skill `home`, à qui appartiennent les clés, et de lui seul.
/// Ses propres fichiers passent avant un programme du poste au même nom. Un lien qui sort du dossier du skill, ou un
/// programme rangé dans le dossier où l’agent travaille, n’est pas ce skill : la clé n’y va pas.
pub fn check_keyed(gate: &Gate, home: &Path, program: &str, args: &[String]) -> AppResult<Checked> {
    let only = Gate { granted: Grants::default(), cwd: gate.cwd.clone(), powershell: gate.powershell, homes: vec![home.to_path_buf()], free: false };
    let own = match own_launch(&only, program)? {
        Some(launch) => Some((launch, args)),
        None => script_of_skill(&only, program, args)?.map(|launch| (launch, &args[1..])),
    };
    let (launch, rest) = match own {
        Some(found) => found,
        None => (skill_launch(&only, program)?.ok_or_else(|| {
            let name = home.file_name().unwrap_or_default().to_string_lossy();
            AppError::new(format!("« {program} » n’est pas une commande du skill « {name} », à qui appartient la clé demandée : la clé ne part pas.{}", examples(&only)))
        })?, args),
    };
    let real = crate::platform::programs::real;
    let (inside, work) = (real(home), real(&gate.cwd));
    let strays = |path: &Path| !real(path).starts_with(&inside);
    let (path, before, start) = &launch;
    let module = before.iter().position(|word| word == "-m").and_then(|at| before.get(at + 1)).map(|name| name.split('.').fold(start.clone(), |path, part| path.join(part)));
    let code = module.into_iter().flat_map(|path| [path.join("__main__.py"), path.with_extension("py"), path]);
    let files = before.iter().map(PathBuf::from).filter(|path| path.is_absolute()).chain(code).filter(|path| path.exists());
    if let Some(file) = files.into_iter().find(|file| strays(file)) {
        return Err(AppError::new(format!("« {program} » mène hors du dossier du skill, par un lien ({}) : la clé ne part pas.", file.display())));
    }
    // Le Python d’un `.venv` est souvent un lien vers celui du poste : seul son emplacement compte.
    if !path.starts_with(home) && strays(path) && real(path).starts_with(&work) {
        return Err(AppError::new(format!("« {program} » est lancé par un programme rangé dans le dossier de travail ({}) : la clé ne part pas.", path.display())));
    }
    Ok(ready(gate, program, launch, rest).written(gate, program, args))
}

/// `api.skills.telegram(["envoyer", …])` : le nom du skill, puis celui d’un de ses scripts.
fn script_of_skill(gate: &Gate, name: &str, args: &[String]) -> AppResult<Option<Launch>> {
    let Some(script) = args.first() else { return Ok(None) };
    for home in gate.homes.iter().filter(|home| skill_python::names(home).iter().any(|known| same(known, name))) {
        let only = Gate { granted: Grants::default(), cwd: gate.cwd.clone(), powershell: gate.powershell, homes: vec![home.clone()], free: false };
        if let Some(launch) = skill_script(&only, script)? {
            return Ok(Some(launch));
        }
    }
    Ok(None)
}

/// `api.run(programme, args, { cwd })` : la commande telle que l’agent l’écrit dans son shell. En « Ne jamais demander »,
/// n’importe laquelle. Dans un autre mode, le cœur ne sait pas encore entrer dans le bac à sable du harnais : il lance les
/// commandes des skills cochés, comme le harnais, et rien d’autre.
pub fn check_run(gate: &Gate, program: &str, args: &[String], cwd: Option<&str>) -> AppResult<Checked> {
    let asked = cwd.map(|cwd| folder(&gate.cwd, cwd)).transpose()?;
    if let Some((launch, rest)) = python_module(gate, program, args, asked.as_deref())? {
        return Ok(ready(gate, program, launch, rest));
    }
    let dir = asked.unwrap_or_else(|| gate.cwd.clone());
    if gate.free {
        // Installée, elle passe d’abord, comme dans le shell ; sinon le skill qui porte ce nom.
        let launch = match raw(gate, program, &dir) {
            Ok(launch) => launch,
            Err(error) => skill_launch(gate, program)?.ok_or(error)?,
        };
        return Ok(ready(gate, program, launch, args));
    }
    if let Some((path, before, start)) = skill_launch(gate, program)? {
        // Une commande installée part du dossier choisi ; celle du skill, du sien.
        let start = if start == gate.cwd { dir } else { start };
        return Ok(ready(gate, program, (path, before, start), args));
    }
    if is_granted_command(&command_line(program, args, shell_of(gate)), shell_of(gate), &harness_granted(&gate.granted), &dir) {
        return Ok(ready(gate, program, raw(gate, program, &dir)?, args));
    }
    Err(unknown(gate, program))
}

fn ready(gate: &Gate, program: &str, (path, before, cwd): Launch, args: &[String]) -> Checked {
    Checked { program: program.to_string(), path, before, args: args.to_vec(), cwd: native(&cwd), line: command_line(program, args, shell_of(gate)) }
}

/// Un dossier de départ sans `\\?\` : `cmd` et bien des programmes ne l’acceptent pas.
fn native(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// Le dossier de départ `cwd` d’une commande de script, lu depuis `dir`.
pub fn folder(dir: &Path, cwd: &str) -> AppResult<PathBuf> {
    let path = absolute(cwd, dir);
    if path.is_dir() {
        return Ok(path);
    }
    Err(AppError::new(format!("Le dossier de départ « {cwd} » est introuvable. Dans un script, écris un chemin Windows avec des « / » : `C:/dossier`.")))
}

fn same(left: &str, right: &str) -> bool {
    left.replace('-', "_").eq_ignore_ascii_case(&right.replace('-', "_"))
}

/// `python -m <module>` d’un skill coché : son Python, depuis le dossier qui contient le module. `None` : une autre commande.
fn python_module<'a>(gate: &Gate, program: &str, args: &'a [String], asked: Option<&Path>) -> AppResult<Option<(Launch, &'a [String])>> {
    if program.contains(['/', '\\']) || !skill_python::is_python(program) {
        return Ok(None);
    }
    let Some(at) = args.iter().position(|arg| arg == "-m") else { return Ok(None) };
    let (flags, Some(module)) = (&args[..at], args.get(at + 1)) else { return Ok(None) };
    // `python script.py -m x` n’est pas un module.
    let known = |flag: &String| matches!(flag.as_str(), "-u" | "-B" | "-X" | "utf8") || flag.starts_with("-X") || flag.starts_with("-3");
    if !flags.iter().all(known) {
        return Ok(None);
    }
    let found = gate.homes.iter().find_map(|home| {
        let Some(dir) = asked else { return skill_python::root_of(home, module).map(|root| (home, root)) };
        let within = crate::platform::programs::real(dir).starts_with(crate::platform::programs::real(home));
        let root = if skill_python::runs_from(dir, module) { Some(dir.to_path_buf()) } else { skill_python::root_of(dir, module) };
        root.filter(|_| within).map(|root| (home, root))
    });
    let Some((home, root)) = found else { return Ok(None) };
    let (python, mut before) = skill_python::of_skill(home, program)?;
    // `-3` choisit une version pour `py` seulement, et `scripts::interpreter` le lui donne déjà.
    before.extend(flags.iter().filter(|flag| !flag.starts_with("-3")).cloned());
    before.extend(["-m".to_string(), module.clone()]);
    Ok(Some(((python, before, root), &args[at + 2..])))
}

/// `python -m <module>` avec le Python du skill.
fn module_launch(home: &Path, module: &str) -> AppResult<Option<Launch>> {
    let Some(root) = skill_python::root_of(home, module) else { return Ok(None) };
    let (python, mut before) = skill_python::of_skill(home, "python")?;
    before.extend(["-m".to_string(), module.to_string()]);
    Ok(Some((python, before, root)))
}

/// Le module Python `name` d’un skill coché.
fn packaged<'a>(gate: &'a Gate, name: &str) -> Option<(&'a PathBuf, String)> {
    let own = |home: &PathBuf| skill_python::modules(home).into_iter().find(|known| same(known, name) || known.rsplit('.').next().is_some_and(|last| same(last, name)));
    gate.homes.iter().find_map(|home| own(home).map(|module| (home, module)))
}

/// Le nom du skill désigne son paquet : un programme du poste au même nom (Outlook) n’est pas la commande du skill.
fn named_package(gate: &Gate, name: &str) -> AppResult<Option<Launch>> {
    for home in gate.homes.iter().filter(|home| skill_python::names(home).iter().any(|known| same(known, name))) {
        if let Some(first) = skill_python::modules(home).first() {
            return module_launch(home, first);
        }
    }
    Ok(None)
}

/// La commande `name` d’un skill coché, dans les fichiers du skill : module Python, script, programme de son `.venv` ou point
/// d’entrée.
fn own_launch(gate: &Gate, name: &str) -> AppResult<Option<Launch>> {
    if let Some((home, found)) = packaged(gate, name) {
        return module_launch(home, &found);
    }
    // Un script du nom demandé, sinon le paquet que désigne le nom du skill.
    if let Some(launch) = skill_script(gate, name)? {
        return Ok(Some(launch));
    }
    for home in &gate.homes {
        let Some((module, function)) = skill_python::entry_point(home, name) else { continue };
        if let Some(path) = skill_python::in_venv(home, name) {
            return Ok(Some((path, Vec::new(), home.clone())));
        }
        let start = skill_python::root_of(home, &module).unwrap_or_else(|| home.clone());
        let (python, mut before) = skill_python::of_skill(home, "python")?;
        before.extend(skill_python::entry_args(name, &module, &function));
        return Ok(Some((python, before, start)));
    }
    named_package(gate, name)
}

/// La commande `name` d’un skill coché : installée, sinon dans ses fichiers.
fn skill_launch(gate: &Gate, name: &str) -> AppResult<Option<Launch>> {
    let packaged = packaged(gate, name);
    if packaged.is_none() {
        if let Some(launch) = named_package(gate, name)? {
            return Ok(Some(launch));
        }
    }
    let known = || gate.granted.programs.iter().cloned().chain(gate.homes.iter().flat_map(|home| crate::skills::programs_of("", home))).any(|known| known.eq_ignore_ascii_case(name));
    if names_a_program(name) && (packaged.is_some() || known()) {
        if let Some(path) = resolve(name) {
            return Ok(Some((path, Vec::new(), gate.cwd.clone())));
        }
    }
    own_launch(gate, name)
}

/// La commande telle quelle, comme le shell la trouverait depuis `dir`.
fn raw(gate: &Gate, program: &str, dir: &Path) -> AppResult<Launch> {
    let start = dir.to_path_buf();
    if program.contains(['/', '\\']) || program.starts_with('~') {
        let path = absolute(program, dir);
        let ended = ["exe", "cmd", "bat"].iter().map(|end| PathBuf::from(format!("{}.{end}", path.display())));
        let Some(file) = std::iter::once(path.clone()).chain(ended.filter(|_| cfg!(windows))).find(|path| path.is_file()) else {
            return Err(AppError::new(format!("Le programme « {program} » est introuvable. Dans un script, écris un chemin Windows avec des « / ».")));
        };
        return Ok(match script_launch(&file, None)? {
            Some((program, before)) => (program, before, start),
            None => (file, Vec::new(), start),
        });
    }
    if skill_python::is_python(program) {
        let (python, before) = skill_python::host(program)?;
        return Ok((python, before, start));
    }
    match resolve(program) {
        Some(path) => Ok((path, Vec::new(), start)),
        None => Err(absent(gate, program)),
    }
}

/// Les lignes exactes à écrire pour les skills cochés.
fn examples(gate: &Gate) -> String {
    let mut lines: Vec<String> = Vec::new();
    for home in &gate.homes {
        let modules = skill_python::modules(home);
        let mut names: Vec<String> = modules.iter().filter_map(|module| module.rsplit('.').next()).map(str::to_string).collect();
        if names.is_empty() {
            names = crate::skills::programs_of("", home);
        }
        for name in names {
            let plain = name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit());
            let line = if plain { format!("`await api.skills.{name}([…])`") } else { format!("`await api.skills[\"{name}\"]([…])`") };
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    lines.truncate(12);
    if lines.is_empty() { String::new() } else { format!(" Commandes de tes skills : {}.", lines.join(", ")) }
}

fn absent(gate: &Gate, program: &str) -> AppError {
    let shell = if cfg!(windows) { "`await api.run(\"powershell\", [\"-NoProfile\", \"-Command\", \"…\"])`" } else { "`await api.run(\"sh\", [\"-c\", \"…\"])`" };
    AppError::new(format!("Le programme « {program} » est introuvable sur ce poste. Écris le programme et ses arguments à part : `await api.run(\"python\", [\"-m\", \"paquet\", \"…\"])`. Une ligne de shell : {shell}.{}", examples(gate)))
}

/// Mode limité : la commande d’un skill introuvable, ou une commande que seul le shell de l’agent sait lancer.
fn unknown(gate: &Gate, program: &str) -> AppError {
    if resolve(program).is_none() && !skill_python::is_python(program) && !program.contains(['/', '\\']) {
        return absent(gate, program);
    }
    AppError::new(format!("Un script ne sait pas encore lancer « {program} » dans le bac à sable de ce mode : lance-le dans ton shell. En « Ne jamais demander », le script le lance.{}", examples(gate)))
}

/// Un skill fait de scripts (`scripts/lire.py`) n’installe aucune commande : `lire` désigne alors ce script. Il part du
/// dossier de son skill.
fn skill_script(gate: &Gate, program: &str) -> AppResult<Option<Launch>> {
    let own = gate.homes.iter().flat_map(|home| crate::skills::scripts_of(home));
    let named: Vec<PathBuf> = own
        .chain(gate.granted.scripts.iter().map(PathBuf::from))
        .filter(|path| path.is_file() && path.file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| stem.eq_ignore_ascii_case(program)))
        // Le même skill sous deux chemins (lien) compte une fois.
        .fold(Vec::new(), |mut kept: Vec<PathBuf>, path| {
            if !kept.iter().any(|known| crate::platform::programs::real(known) == crate::platform::programs::real(&path)) {
                kept.push(path);
            }
            kept
        });
    let script = match named.as_slice() {
        [] => return Ok(None),
        [script] => script,
        several => {
            let paths = several.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ");
            return Err(AppError::new(format!("Plusieurs scripts de tes skills s’appellent « {program} » : {paths}. Lance celui que tu veux par son chemin : `await api.run(\"<chemin>\", […])`.")));
        }
    };
    let home = gate.homes.iter().find(|home| script.starts_with(home));
    if let Some((home, (root, module))) = home.and_then(|home| Some((home, skill_python::module_of(home, script)?))) {
        let (python, mut before) = skill_python::of_skill(home, "python")?;
        before.extend(["-m".to_string(), module]);
        return Ok(Some((python, before, root)));
    }
    let start = home.unwrap_or(&gate.cwd).clone();
    Ok(script_launch(script, home.map(PathBuf::as_path))?.map(|(program, before)| (program, before, start)))
}

/// L’interpréteur d’un script, puis son chemin. `None` : un programme ordinaire.
fn script_launch(script: &Path, home: Option<&Path>) -> AppResult<Option<(PathBuf, Vec<String>)>> {
    use crate::functions::api::{interpreter_in, Runtime};
    let file = native(script).to_string_lossy().to_string();
    let with = |runtime: Runtime| -> AppResult<Option<(PathBuf, Vec<String>)>> {
        let found = interpreter_in(runtime, crate::platform::programs::search_path()).ok_or_else(|| AppError::new(runtime.missing_message()))?;
        Ok(Some((found.program, found.args.iter().cloned().chain([file.clone()]).collect())))
    };
    match script.extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "py" => {
            let (python, before) = home.map_or_else(|| skill_python::host("python"), |home| skill_python::of_skill(home, "python"))?;
            Ok(Some((python, before.into_iter().chain([file]).collect())))
        }
        "sh" => with(Runtime::Bash),
        "ps1" => with(Runtime::Pwsh),
        "js" | "mjs" | "cjs" => match crate::platform::programs::resolve_program("node") {
            Some(node) => Ok(Some((node, vec![file]))),
            None => Err(AppError::new("Node.js est introuvable sur ce poste : ce script en a besoin.")),
        },
        _ => Ok(None),
    }
}

/// La ligne que l’agent aurait écrite dans son shell, citée pour lui.
pub fn command_line(program: &str, args: &[String], shell: Shell) -> String {
    std::iter::once(program.to_string()).chain(args.iter().map(|arg| quoted(arg, shell))).collect::<Vec<_>>().join(" ")
}

fn quoted(word: &str, shell: Shell) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '=' | ',' | '+' | '@' | '%'));
    match (plain, shell) {
        (true, _) => word.to_string(),
        (false, Shell::Posix) => format!("'{}'", word.replace('\'', "'\\''")),
        (false, Shell::PowerShell) => format!("'{}'", word.replace('\'', "''")),
    }
}

/// Le programme du skill : dans le PATH de connexion, puis là où uv, cargo et npm installent les outils.
pub fn resolve(program: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(found) = TEST_DIRS.lock().ok()?.iter().rev().flat_map(|dir| ["", ".exe", ".cmd"].map(|end| dir.join(format!("{program}{end}")))).find(|candidate| candidate.is_file()) {
        return Some(found);
    }
    if let Some(found) = crate::platform::programs::resolve_program(program) {
        return Some(found);
    }
    let home = crate::kernel::layout::home_dir()?;
    let mut dirs = vec![home.join(".local").join("bin"), home.join(".cargo").join("bin")];
    if cfg!(windows) {
        dirs.extend(std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("npm")));
    }
    let names: Vec<String> = if cfg!(windows) { ["exe", "cmd", "bat"].iter().map(|ext| format!("{program}.{ext}")).collect() } else { vec![program.to_string()] };
    names.iter().flat_map(|name| dirs.iter().map(move |dir| dir.join(name))).find(|candidate| candidate.is_file())
}

/// Dossiers où les tests posent leurs faux programmes, cherchés d’abord.
#[cfg(test)]
pub static TEST_DIRS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Le programme d’une commande. Abandonné avant sa fin (script coupé, durée dépassée), il s’arrête avec tout ce qu’il a
/// lancé. Fini de lui-même, il laisse vivre ce qu’il a mis en arrière-plan.
struct Tree {
    pid: Option<u32>,
    program: Option<crate::kernel::listening_pass::Program>,
}

impl Drop for Tree {
    fn drop(&mut self) {
        let program = self.program.take();
        let Some(pid) = self.pid.take() else { return };
        #[cfg(unix)]
        {
            // SAFETY: kill(2) on the command’s own process group; a stale id only fails with ESRCH.
            unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
            drop(program);
        }
        // `taskkill` répond en quelques dixièmes de seconde : l’abandon ne l’attend pas.
        #[cfg(not(unix))]
        std::thread::spawn(move || {
            if let Err(error) = crate::platform::process_tree::terminate_tree(pid) {
                log::warn!("commande d’un script non arrêtée : {}", error.message);
            }
            drop(program);
        });
    }
}

/// Lance la commande, sans shell, depuis son dossier de départ : `{ code, stdout, stderr, json? }`. Un code de sortie
/// non nul n’est pas une panne : le script le lit.
pub async fn execute(checked: &Checked, stdin: Option<&str>, timeout: Duration) -> AppResult<Value> {
    execute_keyed(checked, stdin, timeout, &Keys::default()).await
}

/// `execute`, avec des clés dans l’environnement de ce processus seul. Ce qu’il écrit est masqué avant d’être rendu.
pub async fn execute_keyed(checked: &Checked, stdin: Option<&str>, timeout: Duration, keys: &Keys) -> AppResult<Value> {
    use tokio::io::AsyncWriteExt;
    let cwd = checked.cwd.is_dir().then(|| checked.cwd.to_string_lossy().to_string());
    let mut command = tokio::process::Command::from(crate::platform::programs::command(&checked.path, cwd.as_deref()));
    command
        // Un script Python écrit ses accents en UTF-8, sous Windows aussi.
        .env("PYTHONUTF8", "1")
        .envs(keys.env().iter().map(|(name, value)| (name, value)))
        .args(&checked.before)
        .args(&checked.args)
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(cfg!(unix));
    // Un groupe à lui : arrêté, il emporte ce qu’il a lancé.
    #[cfg(unix)]
    command.process_group(0);
    let program = crate::kernel::listening_pass::program();
    let mut child = command.spawn().map_err(|error| AppError::new(format!("« {} » ne se lance pas : {error}", checked.program)))?;
    let mut tree = Tree { pid: child.id(), program: Some(program) };
    // L’entrée s’écrit pendant que la sortie se lit : un programme qui répond avant de tout lire ne bloque pas.
    let input = child.stdin.take();
    let feed = async move {
        if let (Some(text), Some(mut input)) = (stdin, input) {
            let _ = input.write_all(text.as_bytes()).await;
        }
    };
    let output = tokio::time::timeout(timeout, async { tokio::join!(feed, child.wait_with_output()).1 })
        .await
        .map_err(|_| AppError::new(format!("« {} » n’a pas fini à temps : arrêtée.", checked.program)))??;
    tree.pid = None;
    // Masquer d’abord, couper ensuite : une clé coupée en deux ne se reconnaîtrait plus.
    let text = |bytes: &[u8]| {
        if keys.is_empty() {
            return String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_STREAM)]).to_string();
        }
        let mut text = keys.redact(&String::from_utf8_lossy(bytes));
        text.truncate((0..=MAX_STREAM.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0));
        text
    };
    let stdout = text(&output.stdout);
    // Le JSON se lit avant le masque : un masque à la place d’un nombre ne serait plus du JSON.
    let raw = &output.stdout[..output.stdout.len().min(MAX_STREAM)];
    let parsed = serde_json::from_str::<Value>(String::from_utf8_lossy(raw).trim());
    let mut shown = json!({ "code": output.status.code(), "stdout": stdout, "stderr": text(&output.stderr) });
    if let Ok(parsed) = parsed {
        shown["json"] = keys.redact_value(parsed);
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(programs: &[&str]) -> Gate {
        Gate {
            granted: Grants { programs: programs.iter().map(|name| name.to_string()).collect(), ..Default::default() },
            cwd: std::env::temp_dir(),
            powershell: cfg!(windows),
            homes: Vec::new(),
            free: false,
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| word.to_string()).collect()
    }

    /// Ce que Windows abîmerait se dit à la proposition ; ailleurs, rien ne change.
    #[test]
    fn windows_says_what_it_would_spoil() {
        let checked = |path: &str, args: &[&str]| Checked { program: "x".into(), path: path.into(), before: Vec::new(), args: words(args), cwd: PathBuf::new(), line: String::new() };
        let spoils = |path: &str, args: &[&str], stdin: Option<&str>, body: Option<&str>| checked(path, args).spoils(stdin, body, true).is_some();
        let (cmd, exe) = (r"C:\npm\gog.cmd", r"C:\Outils\gog.exe");
        assert!(spoils(cmd, &["--body", "un\ndeux"], None, None) && !spoils(exe, &["--body", "un\ndeux"], None, None));
        assert!(spoils(cmd, &[&"x".repeat(8_000)], None, None) && !spoils(cmd, &["--objet", "l’été \"prêt\""], Some("un\ndeux é"), Some("é")));
        let (old, new) = (r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", r"C:\Program Files\PowerShell\7\pwsh.exe");
        assert!(spoils(old, &[], None, Some("été")) && !spoils(old, &["été"], None, Some("ete")) && !spoils(new, &[], None, Some("été")));
        assert!(spoils(old, &[], Some("été"), None) && spoils(new, &[], Some("été"), None));
        assert!(checked(cmd, &["un\ndeux"]).spoils(None, None, false).is_none());
    }

    /// La ligne jugée est celle que l’agent aurait écrite : chaque argument reste un seul mot, quel que soit le shell.
    #[test]
    fn the_judged_line_keeps_each_argument_whole() {
        assert_eq!(command_line("atls", &words(&["jira", "issue", "get", "ABC-1"]), Shell::Posix), "atls jira issue get ABC-1");
        assert_eq!(command_line("atls", &words(&["c'est fini; rm -rf /"]), Shell::Posix), "atls 'c'\\''est fini; rm -rf /'");
        assert_eq!(command_line("atls", &words(&["c'est fini"]), Shell::PowerShell), "atls 'c''est fini'");
        for shell in [Shell::Posix, Shell::PowerShell] {
            let line = command_line("atls", &words(&["comment", "add", "ABC-1", "Fait ; `whoami` $(id) && echo"]), shell);
            let (parsed, piped) = crate::agents::harness_commands::commands_of(shell, &line, "/u/a").unwrap_or_else(|| panic!("{line}"));
            assert!(parsed.len() == 1 && piped.is_empty(), "{line}");
            assert_eq!(parsed[0].last().map(String::as_str), Some("Fait ; `whoami` $(id) && echo"), "{line}");
        }
    }

    /// Mode limité : le cœur ne lance rien hors du bac à sable, sauf les skills cochés. Le message ne parle jamais de droits.
    #[test]
    fn a_limited_mode_keeps_other_commands_inside() {
        let gate = gate(&["atlsfaux"]);
        assert!(check_run(&gate, "node", &words(&["-v"]), None).unwrap_err().message.contains("bac à sable"));
        for (program, args) in [("atlsfaux", ["get"]), ("absentfaux", ["get"])] {
            for error in [check(&gate, program, &words(&args)).unwrap_err(), check_run(&gate, program, &words(&args), None).unwrap_err()] {
                assert!(error.message.contains("introuvable") && !error.message.contains("permis"), "{}", error.message);
            }
        }
    }

    /// « Ne jamais demander » : tout programme du poste, depuis le dossier choisi.
    #[tokio::test]
    async fn the_free_mode_runs_any_command_from_any_folder() {
        let gate = Gate { free: true, ..gate(&[]) };
        let dir = tempfile::tempdir().unwrap();
        let start = dir.path().join("un dossier");
        std::fs::create_dir(&start).unwrap();
        std::fs::write(start.join("vu.js"), "console.log(JSON.stringify([process.argv[2], require('path').basename(process.cwd())]))").unwrap();
        let start = start.to_string_lossy().replace('\\', "/");
        for (program, args) in [("node", vec!["vu.js", "a b"]), ("./vu.js", vec!["a b"])] {
            let checked = check_run(&gate, program, &words(&args), Some(&start)).unwrap();
            let out = execute(&checked, None, Duration::from_secs(30)).await.unwrap();
            assert_eq!(out["json"], json!(["a b", "un dossier"]), "{program} : {out}");
        }
        assert!(check_run(&gate, "node", &[], Some("absent")).unwrap_err().message.contains("dossier de départ"));
        assert!(check_run(&gate, "absentfaux list", &[], None).unwrap_err().message.contains("arguments à part"));
    }

    /// Un vrai programme du poste, lancé sans shell : sa sortie, son code, son JSON ; l’entrée standard lui parvient.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_skill_command_runs_without_a_shell() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("atlsfaux");
        std::fs::write(&program, "#!/bin/sh\nread line\nprintf '{\"args\":\"%s\",\"stdin\":\"%s\"}' \"$*\" \"$line\"\necho erreur >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let checked = Checked {
            program: "atlsfaux".into(),
            path: program,
            before: Vec::new(),
            args: words(&["issue", "transition", "A-1", "Done ; id"]),
            cwd: dir.path().to_path_buf(),
            line: String::new(),
        };
        let out = execute(&checked, Some("bonjour\n"), Duration::from_secs(10)).await.unwrap();
        assert_eq!(out["code"], 3);
        assert_eq!(out["json"]["args"], "issue transition A-1 Done ; id");
        assert_eq!(out["json"]["stdin"], "bonjour");
        assert_eq!(out["stderr"], "erreur\n");
    }

    /// Une commande qui ne finit pas s’arrête à l’échéance de l’exécution.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_skill_command_stops_at_the_deadline() {
        let checked = Checked { program: "sleep".into(), path: "/bin/sleep".into(), before: Vec::new(), args: words(&["30"]), cwd: "/".into(), line: String::new() };
        let started = std::time::Instant::now();
        let refused = execute(&checked, None, Duration::from_millis(300)).await.unwrap_err();
        assert!(refused.message.contains("n’a pas fini à temps") && started.elapsed() < Duration::from_secs(5));
    }
}
