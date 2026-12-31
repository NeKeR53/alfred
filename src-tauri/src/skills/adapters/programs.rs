//! Les programmes du poste : ceux du PATH, les Python, et l’environnement Python d’un skill.

use std::path::{Path, PathBuf};

use crate::functions::api::{interpreter_in, Interpreter, Runtime};

/// Dossiers où les tests posent leurs faux programmes, cherchés d’abord.
#[cfg(test)]
pub static TEST_DIRS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Le programme tel que le PATH de connexion le trouve.
pub(in crate::skills) fn on_path(program: &str) -> Option<PathBuf> {
    crate::platform::programs::resolve_program(program)
}

/// Le programme d’un skill : dans le PATH de connexion, puis là où uv, cargo et npm installent les outils.
pub(in crate::skills) fn installed(program: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(found) = TEST_DIRS.lock().ok()?.iter().rev().flat_map(|dir| ["", ".exe", ".cmd"].map(|end| dir.join(format!("{program}{end}")))).find(|candidate| candidate.is_file()) {
        return Some(found);
    }
    if let Some(found) = on_path(program) {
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

/// L’interpréteur de ce langage sur ce poste.
pub(in crate::skills) fn interpreter(runtime: Runtime) -> Option<Interpreter> {
    interpreter_in(runtime, crate::platform::programs::search_path())
}

/// Python du Microsoft Store : un alias que Windows lance, mais que `is_file` ne voit pas.
#[cfg(windows)]
pub(in crate::skills) fn store_python() -> Option<PathBuf> {
    crate::platform::programs::search_path().split(';').map(|dir| Path::new(dir).join("python.exe")).find(|path| path.symlink_metadata().is_ok())
}

/// Programme de l’environnement Python d’un dossier.
pub(in crate::skills) fn in_venv(home: &Path, program: &str) -> Option<PathBuf> {
    let (bin, file) = if cfg!(windows) { ("Scripts", format!("{program}.exe")) } else { ("bin", program.to_string()) };
    [".venv", "venv"].iter().map(|venv| home.join(venv).join(bin).join(&file)).find(|path| path.is_file())
}

/// Sous-dossiers d’un dossier, liens suivis, par ordre de nom.
pub(in crate::skills) fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    found.sort();
    found
}

/// APM sur ce poste : dans ce PATH, puis dans ces dossiers.
pub(in crate::skills) fn apm(path: &str, windows: bool, extra: &[PathBuf]) -> Option<PathBuf> {
    crate::platform::programs::find_program("apm", path, windows, extra)
}

pub(in crate::skills) fn uv() -> Option<PathBuf> {
    crate::platform::programs::uv()
}

/// Le PATH de connexion.
pub(in crate::skills) fn search_path() -> &'static str {
    crate::platform::programs::search_path()
}

pub(in crate::skills) fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
}
