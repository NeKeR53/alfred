//! La commande d’un skill Python lancée comme son SKILL.md le dit (AP-99) : `python -m olk` depuis le dossier qui contient
//! le paquet, avec le Python du skill. Rien n’est installé ni écrit dans le skill.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::kernel::error::{AppError, AppResult};
use crate::functions::api::{interpreter_in, Runtime};

/// Profondeur parcourue sous le dossier d’un skill, et dossiers lus au plus.
const DEPTH: usize = 4;
const MAX_DIRS: usize = 500;

/// Dossiers d’un skill, du plus haut au plus profond, sans environnement Python ni dépendances.
fn dirs(home: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = VecDeque::from([(home.to_path_buf(), 0)]);
    while let Some((dir, depth)) = waiting.pop_front() {
        if depth < DEPTH && found.len() + waiting.len() < MAX_DIRS {
            let mut children: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
            children.sort();
            for child in children {
                let name = child.file_name().unwrap_or_default().to_string_lossy().to_string();
                if !name.starts_with('.') && !matches!(name.as_str(), "node_modules" | "__pycache__" | "venv") {
                    waiting.push_back((child, depth + 1));
                }
            }
        }
        found.push(dir);
    }
    found
}

/// `python -m <module>` marche-t-il depuis `root` ?
pub fn runs_from(root: &Path, module: &str) -> bool {
    let named = !module.is_empty() && module.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')));
    let path = module.split('.').fold(root.to_path_buf(), |path, part| path.join(part));
    named && (path.join("__main__.py").is_file() || PathBuf::from(format!("{}.py", path.display())).is_file())
}

/// Le dossier d’où `python -m <module>` marche, dans ce skill (`src/` compris).
pub fn root_of(home: &Path, module: &str) -> Option<PathBuf> {
    dirs(home).into_iter().find(|dir| runs_from(dir, module))
}

fn card(home: &Path) -> String {
    std::fs::read_to_string(home.join("SKILL.md")).unwrap_or_default()
}

/// Modules du skill : ceux que SKILL.md lance par `-m`, puis les paquets qui ont un `__main__.py`.
pub fn modules(home: &Path) -> Vec<String> {
    let text = card(home);
    let mut found: Vec<String> = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if word != "-m" {
            continue;
        }
        let named = words.next().unwrap_or_default().trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if root_of(home, named).is_some() {
            found.push(named.to_string());
        }
    }
    let packages = dirs(home).into_iter().skip(1).filter(|dir| dir.join("__main__.py").is_file());
    found.extend(packages.filter_map(|dir| Some(dir.file_name()?.to_str()?.to_string())));
    let mut seen = std::collections::BTreeSet::new();
    found.retain(|name| seen.insert(name.clone()));
    found
}

/// Noms du skill : son dossier, et le `name` de son en-tête.
pub fn names(home: &Path) -> Vec<String> {
    let text = card(home);
    let header = text.strip_prefix("---").and_then(|text| text.split("\n---").next()).unwrap_or_default().to_string();
    let named = header.lines().find_map(|line| line.trim().strip_prefix("name:")).map(|name| name.trim().trim_matches(['"', '\'']).to_string());
    home.file_name().map(|name| name.to_string_lossy().to_string()).into_iter().chain(named).collect()
}

/// `olk = "olk.cli:main"` de `[project.scripts]` : le module et sa fonction, sans installation.
pub fn entry_point(home: &Path, command: &str) -> Option<(String, String)> {
    let project = std::fs::read_to_string(home.join("pyproject.toml")).ok()?;
    let declared = project.lines().map(str::trim).skip_while(|line| *line != "[project.scripts]").skip(1).take_while(|line| !line.starts_with('['));
    let clean = |text: &str| text.trim().trim_matches(['"', '\'']).to_string();
    let target = declared.filter_map(|line| line.split('#').next()?.split_once('=')).find(|(name, _)| clean(name).eq_ignore_ascii_case(command)).map(|(_, target)| clean(target))?;
    let (module, function) = target.split_once(':')?;
    let plain = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'));
    (plain(module) && plain(function)).then(|| (module.to_string(), function.to_string()))
}

/// Arguments de Python qui appellent ce point d’entrée comme la commande installée le ferait.
pub fn entry_args(command: &str, module: &str, function: &str) -> Vec<String> {
    let name = serde_json::to_string(command).unwrap_or_default();
    let code = format!("import sys, importlib, functools; sys.argv[0] = {name}; run = functools.reduce(getattr, '{function}'.split('.'), importlib.import_module('{module}')); sys.exit(run())");
    vec!["-c".into(), code]
}

/// Un fichier de paquet se lance en module : lancé en fichier, Python perd son paquet (« attempted relative import with no
/// known parent package »). Rend le dossier de départ et le module ; `None` : un script ordinaire.
pub fn module_of(home: &Path, script: &Path) -> Option<(PathBuf, String)> {
    let text = std::fs::read_to_string(script).ok()?;
    let stem = script.file_stem()?.to_str()?;
    let package = script.parent()?;
    // Le paquet le plus haut : on remonte tant que le dossier parent en est un aussi.
    let mut top = package;
    while top != home && top.parent().is_some_and(|parent| parent.join("__init__.py").is_file()) {
        top = top.parent()?;
    }
    let name = top.file_name()?.to_str()?;
    let imports = |line: &str| {
        let line = line.trim_start();
        line.starts_with("from .") || [format!("from {name}."), format!("from {name} "), format!("import {name}.")].iter().any(|start| line.starts_with(start.as_str()))
    };
    if !text.lines().any(imports) {
        return None;
    }
    let root = top.parent()?;
    let parts: Vec<&str> = package.strip_prefix(root).ok()?.iter().filter_map(|part| part.to_str()).collect();
    let whole = parts.join(".");
    // Sans bloc `__main__`, ce fichier ne ferait rien : le paquet, lui, se lance.
    let silent = !text.contains("__main__") && package.join("__main__.py").is_file();
    Some((root.to_path_buf(), if silent || stem == "__main__" { whole } else { format!("{whole}.{stem}") }))
}

/// Nom d’un Python : `python`, `python3`, `python3.12`, `py`.
pub fn is_python(word: &str) -> bool {
    let name = crate::skills::api::shell::program_name(word);
    name == "py" || name.strip_prefix("python").is_some_and(|version| version.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// Le Python que `word` désigne dans le shell de l’agent, sinon celui du poste.
pub fn host(word: &str) -> AppResult<(PathBuf, Vec<String>)> {
    let shop = |path: &Path| path.to_string_lossy().to_lowercase().contains("\\windowsapps\\");
    if let Some(found) = crate::platform::programs::resolve_program(word).filter(|path| !shop(path)) {
        return Ok((found, Vec::new()));
    }
    if let Some(found) = interpreter_in(Runtime::Python, crate::platform::programs::search_path()) {
        return Ok((found.program, found.args));
    }
    // Python du Microsoft Store : un alias que Windows lance, mais que `is_file` ne voit pas.
    #[cfg(windows)]
    if let Some(alias) = crate::platform::programs::search_path().split(';').map(|dir| Path::new(dir).join("python.exe")).find(|path| path.symlink_metadata().is_ok()) {
        return Ok((alias, Vec::new()));
    }
    Err(AppError::new(Runtime::Python.missing_message()))
}

/// Le Python du skill : son `.venv`, `uv run` si SKILL.md le dit et que uv est là, sinon celui du shell.
pub fn of_skill(home: &Path, word: &str) -> AppResult<(PathBuf, Vec<String>)> {
    if let Some(found) = in_venv(home, "python") {
        return Ok((found, Vec::new()));
    }
    if home.join("pyproject.toml").is_file() && card(home).contains("uv run") {
        if let Some(uv) = crate::skills::code_mode_skills::resolve("uv") {
            return Ok((uv, ["run", "--project", &home.to_string_lossy(), "python"].map(str::to_string).to_vec()));
        }
    }
    host(word)
}

/// Programme de l’environnement Python du skill.
pub fn in_venv(home: &Path, program: &str) -> Option<PathBuf> {
    let (bin, file) = if cfg!(windows) { ("Scripts", format!("{program}.exe")) } else { ("bin", program.to_string()) };
    [".venv", "venv"].iter().map(|venv| home.join(venv).join(bin).join(&file)).find(|path| path.is_file())
}
