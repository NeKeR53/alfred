//! Vrai programme d’OpenCode derrière le raccourci d’un installateur, et dossiers que le bac à sable doit lui ouvrir.
//!
//! Sous Windows, le programme du PATH est souvent un raccourci : scoop (`shims\opencode.exe` et `opencode.shim`), bun
//! (`.bun\bin\opencode.exe`), npm et pnpm (`opencode.cmd`), WinGet (lien). Un serveur partagé s’en contente. Sous le
//! jeton restreint d’un agent, le raccourci se lance mais n’a pas le droit de lire le vrai programme, rangé dans un
//! autre dossier : le serveur meurt aussitôt. Alfred lance donc le vrai programme et ouvre son dossier.
use super::enclosure::real;
use std::path::{Path, PathBuf};

/// Vrai programme derrière `program`, liens suivis. Un raccourci inconnu reste tel quel.
pub fn target(program: &Path) -> PathBuf {
    let program = real(program);
    let Some(dir) = program.parent() else { return program };
    let extension = program.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let read = |path: &Path| std::fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let found = if extension == "exe" {
        read(&program.with_extension("shim")).and_then(|text| scoop_target(&text)).or_else(|| {
            let global = dir.parent()?.join("install").join("global").join("node_modules");
            Some(global.join("@opencode").join("cli").join("bin").join("opencode.exe"))
        })
    } else if extension == "cmd" || extension == "bat" {
        read(&program).and_then(|text| script_target(&text, dir))
    } else {
        None
    };
    found.filter(|path| path.is_file()).map(|path| real(&path)).unwrap_or(program)
}

/// `path = "C:\…\opencode.exe"` d’un fichier `.shim` de scoop.
fn scoop_target(text: &str) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim().eq_ignore_ascii_case("path")).then(|| PathBuf::from(value.trim().trim_matches('"')))
    })
}

/// Programme natif que lance un script `.cmd` de npm ou de pnpm : le chemin entre guillemets qui finit par
/// `opencode.exe`, à partir du dossier du script (`%dp0%`, `%~dp0`).
fn script_target(text: &str, dir: &Path) -> Option<PathBuf> {
    text.split('"').find(|part| part.to_ascii_lowercase().ends_with("opencode.exe")).map(|part| {
        let relative = ["%~dp0", "%dp0%"].iter().find_map(|start| part.strip_prefix(start));
        match relative {
            Some(relative) => relative.split(['\\', '/']).filter(|name| !name.is_empty()).fold(dir.to_path_buf(), |path, name| path.join(name)),
            None => PathBuf::from(part),
        }
    })
}

/// Dossiers à ouvrir en lecture pour lancer `target`, trouvé par le raccourci `program` : celui du raccourci, celui du
/// programme, et le `node_modules` qui le contient (ses dépendances y sont).
pub fn folders(program: &Path, target: &Path) -> Vec<PathBuf> {
    let modules = target.ancestors().filter(|dir| dir.file_name().is_some_and(|name| name == "node_modules")).last();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in [program.parent().map(real), target.parent().map(Path::to_path_buf), modules.map(Path::to_path_buf)].into_iter().flatten() {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Dossier que tout utilisateur de Windows lit déjà (`Program Files`, `ProgramData`, Windows) : rien à y poser, et
/// l’utilisateur n’a pas le droit d’en changer les accès.
#[cfg(windows)]
pub fn open_to_all(dir: &Path) -> bool {
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "SystemRoot"]
        .iter()
        .filter_map(std::env::var_os)
        .any(|root| !root.is_empty() && dir.starts_with(PathBuf::from(root)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: PathBuf, text: &str) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// Scoop, bun, npm : le raccourci mène au vrai programme, et son dossier est ouvert.
    #[test]
    fn a_shortcut_leads_to_the_real_program_and_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = real(dir.path());
        let cli = |modules: PathBuf| file(modules.join("@opencode/cli/bin/opencode.exe"), "");

        let scoop = file(home.join("scoop/shims/opencode.exe"), "");
        let app = file(home.join("scoop/apps/opencode/2.5.1/opencode.exe"), "");
        file(home.join("scoop/shims/opencode.shim"), &format!("path = \"{}\"\r\nargs = \r\n", app.display()));
        assert_eq!(target(&scoop), app);
        assert!(folders(&scoop, &app).contains(&home.join("scoop/apps/opencode/2.5.1")));

        let bun = file(home.join(".bun/bin/opencode.exe"), "");
        let installed = cli(home.join(".bun/install/global/node_modules"));
        assert_eq!(target(&bun), installed);
        assert!(folders(&bun, &installed).contains(&home.join(".bun/install/global/node_modules")));

        let npm = file(
            home.join("npm/opencode.cmd"),
            "@ECHO off\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\@opencode\\cli\\bin\\opencode.exe\"   %*\r\n",
        );
        let installed = cli(home.join("npm/node_modules"));
        assert_eq!(target(&npm), installed);
        assert_eq!(folders(&npm, &installed)[0], home.join("npm"));
    }

    /// Un programme sans raccourci, ou un raccourci qui ne mène à rien, reste tel quel.
    #[test]
    fn an_unknown_shortcut_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let home = real(dir.path());
        let plain = file(home.join("bin/opencode.exe"), "");
        assert_eq!(target(&plain), plain);
        assert_eq!(folders(&plain, &plain), vec![home.join("bin")]);
        let script = file(home.join("old/opencode.cmd"), "\"%~dp0\\node_modules\\opencode-ai\\bin\\opencode.exe\" %*");
        assert_eq!(target(&script), script);
    }
}
