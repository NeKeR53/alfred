/// Copie les DLL de transcribe.cpp dans `transcribe-libs/` : l'installeur les pose à côté de l'exécutable
/// (`tauri.windows.conf.json`). Rien à faire quand le moteur est lié statiquement (Mac, Linux).
fn stage_transcribe_libs() {
    use std::path::{Path, PathBuf};
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dest = Path::new(env!("CARGO_MANIFEST_DIR")).join("transcribe-libs");
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).expect("transcribe-libs");
    for key in ["DEP_TRANSCRIBE_CPP_RUNTIME_DIR", "DEP_TRANSCRIBE_CPP_MODULE_DIR"] {
        println!("cargo:rerun-if-env-changed={key}");
        let Some(dir) = std::env::var_os(key).map(PathBuf::from) else { continue };
        println!("cargo:rerun-if-changed={}", dir.display());
        for entry in std::fs::read_dir(&dir).expect("DLL de transcribe.cpp").flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dll")) {
                std::fs::copy(&path, dest.join(entry.file_name())).expect("copie d'une DLL de transcribe.cpp");
            }
        }
    }
    // Les bibliothèques de la voix d'Alfred (crates/qwentts-sys), dans leur dossier.
    println!("cargo:rerun-if-env-changed=DEP_QWENTTS_LIB_DIR");
    let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("qwen-libs");
    let _ = std::fs::remove_dir_all(&voice);
    std::fs::create_dir_all(&voice).expect("qwen-libs");
    if let Some(dir) = std::env::var_os("DEP_QWENTTS_LIB_DIR") {
        for entry in std::fs::read_dir(dir).expect("DLL de la voix").flatten() {
            std::fs::copy(entry.path(), voice.join(entry.file_name())).expect("copie d'une DLL de la voix");
        }
    }
    // Les bibliothèques de la compréhension des images (crates/llamavl-sys), dans leur dossier.
    println!("cargo:rerun-if-env-changed=DEP_LLAMAVL_LIB_DIR");
    let vision = Path::new(env!("CARGO_MANIFEST_DIR")).join("vl-libs");
    let _ = std::fs::remove_dir_all(&vision);
    std::fs::create_dir_all(&vision).expect("vl-libs");
    if let Some(dir) = std::env::var_os("DEP_LLAMAVL_LIB_DIR") {
        for entry in std::fs::read_dir(dir).expect("DLL de la compréhension des images").flatten() {
            std::fs::copy(entry.path(), vision.join(entry.file_name())).expect("copie d'une DLL de la compréhension des images");
        }
    }
    stage_onnxruntime(&dest);
    // Le runtime Visual C++ dont ces DLL ont besoin : sans lui, Alfred ne démarrerait pas sur un PC qui ne l'a pas.
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32");
    for name in ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"] {
        std::fs::copy(system.join(name), dest.join(name)).expect("runtime Visual C++ de la machine de build");
    }
}

/// ONNX Runtime officiel de Microsoft (OCR, séparation des voix), chargé à l’exécution sur Windows
/// (`src/onnx_runtime.rs`). Version et empreinte de `onnxruntime-win-x64-<version>.zip` des publications GitHub ;
/// la version suit la crate `ort` (2.0.0-rc.15 attend ONNX Runtime 1.31).
#[cfg(windows)]
const ONNXRUNTIME_VERSION: &str = "1.31.0";
#[cfg(windows)]
const ONNXRUNTIME_SHA256: &str = "3958d8a44984160692c1b4ffd0de3cb48f8c39f9d34bb31e433db06e30b82195";

/// Pose `onnxruntime.dll` dans `dest` (installée à côté de l’exécutable) et dans le dossier de build (`tauri dev`).
/// Source : `ALFRED_ONNXRUNTIME_DIR` si ce dossier est donné (build hors ligne), sinon l’archive officielle, téléchargée
/// une fois puis gardée dans `target/onnxruntime-<version>`. `ALFRED_ONNXRUNTIME_URL` remplace l’adresse (miroir
/// d’entreprise) ; l’empreinte est vérifiée dans tous les cas.
///
/// Téléchargement : curl de Windows (proxy de `HTTPS_PROXY`, contrôle de révocation des certificats non bloquant,
/// courant derrière un proxy d’entreprise), puis PowerShell, qui suit le proxy du système avec le compte Windows.
/// En cas d’échec, un build de dev continue avec un avertissement : Alfred démarre, seuls l’OCR et la séparation des
/// voix disent que la DLL manque. Un build de release s’arrête : l’installeur serait incomplet.
#[cfg(windows)]
fn stage_onnxruntime(dest: &std::path::Path) {
    use std::path::PathBuf;
    for key in ["ALFRED_ONNXRUNTIME_DIR", "ALFRED_ONNXRUNTIME_URL", "HTTPS_PROXY", "https_proxy"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // OUT_DIR = target/[cible/]<profil>/build/<paquet>/out
    let profile = out.ancestors().nth(3).expect("dossier du profil de build").to_path_buf();
    let lib = match std::env::var_os("ALFRED_ONNXRUNTIME_DIR") {
        // Le dossier `lib` de l’archive, ou le dossier extrait lui-même.
        Some(dir) => {
            let dir = PathBuf::from(dir);
            if dir.join("onnxruntime.dll").is_file() { Ok(dir.clone()) } else { Ok(dir.join("lib")) }
        }
        None => download_onnxruntime(&profile.parent().expect("dossier target").join(format!("onnxruntime-{ONNXRUNTIME_VERSION}"))),
    };
    let lib = lib.and_then(|lib| {
        if lib.join("onnxruntime.dll").is_file() { Ok(lib) } else { Err(format!("onnxruntime.dll absente de {}", lib.display())) }
    });
    let lib = match lib {
        Ok(lib) => lib,
        Err(error) => {
            let help = format!(
                "ONNX Runtime {ONNXRUNTIME_VERSION} (OCR, séparation des voix) n’a pas pu être posé : {error}\n\
                 Solution : télécharger https://github.com/microsoft/onnxruntime/releases/download/v{ONNXRUNTIME_VERSION}/onnxruntime-win-x64-{ONNXRUNTIME_VERSION}.zip \
                 avec un navigateur, l’extraire, puis donner son dossier dans ALFRED_ONNXRUNTIME_DIR."
            );
            if std::env::var("PROFILE").as_deref() == Ok("release") {
                panic!("{help}");
            }
            for line in help.lines() {
                println!("cargo:warning={line}");
            }
            return;
        }
    };
    for name in ["onnxruntime.dll", "onnxruntime_providers_shared.dll"] {
        let source = lib.join(name);
        if source.is_file() {
            std::fs::copy(&source, dest.join(name)).expect("copie d’ONNX Runtime");
            // `tauri dev` lance l’exécutable du dossier de build : la DLL doit y être aussi.
            let _ = std::fs::copy(&source, profile.join(name));
        }
    }
}

/// Télécharge, vérifie et extrait l’archive officielle dans `cache` ; rend son dossier `lib`.
#[cfg(windows)]
fn download_onnxruntime(cache: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use sha2::Digest as _;
    use std::process::Command;
    let name = format!("onnxruntime-win-x64-{ONNXRUNTIME_VERSION}");
    let lib = cache.join(&name).join("lib");
    if lib.join("onnxruntime.dll").is_file() {
        return Ok(lib);
    }
    std::fs::create_dir_all(cache).map_err(|error| format!("{}: {error}", cache.display()))?;
    let zip = cache.join(format!("{name}.zip"));
    let url = std::env::var("ALFRED_ONNXRUNTIME_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| format!("https://github.com/microsoft/onnxruntime/releases/download/v{ONNXRUNTIME_VERSION}/{name}.zip"));
    let verified = |zip: &std::path::Path| -> Result<(), String> {
        let bytes = std::fs::read(zip).map_err(|error| error.to_string())?;
        let hex: String = sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
        if hex == ONNXRUNTIME_SHA256 { Ok(()) } else { Err(format!("empreinte inattendue ({hex}) : page d’un proxy ou fichier tronqué ?")) }
    };
    let run = |command: &mut Command| -> Result<(), String> {
        let output = command.output().map_err(|error| error.to_string())?;
        if output.status.success() {
            return verified(&zip);
        }
        Err(String::from_utf8_lossy(&output.stderr).trim().replace('\n', " "))
    };
    let mut errors = Vec::new();
    let _ = std::fs::remove_file(&zip);
    let curl = run(Command::new("curl.exe")
        .args(["-fsSL", "--retry", "3", "--ssl-revoke-best-effort", "-o"])
        .arg(&zip)
        .arg(&url));
    if let Err(error) = curl {
        errors.push(format!("curl : {error}"));
        let _ = std::fs::remove_file(&zip);
        let script = format!(
            "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol='Tls12'; \
             [Net.WebRequest]::DefaultWebProxy.Credentials=[Net.CredentialCache]::DefaultNetworkCredentials; \
             Invoke-WebRequest -UseBasicParsing -Uri '{url}' -OutFile '{}'",
            zip.display()
        );
        let powershell = run(Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]));
        if let Err(error) = powershell {
            errors.push(format!("PowerShell : {error}"));
            let _ = std::fs::remove_file(&zip);
            return Err(format!("téléchargement de {url} impossible ({})", errors.join(" ; ")));
        }
    }
    let output = Command::new("tar.exe").arg("-xf").arg(&zip).arg("-C").arg(cache).output().map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(&zip);
    if !output.status.success() {
        return Err(format!("extraction impossible : {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(lib)
}

#[cfg(not(windows))]
fn stage_onnxruntime(_: &std::path::Path) {}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        for source in ["src/pill/float_panel.m", "src/pill/mac_bar.m", "src/kernel/busy.m", "src/platform/links.m"] {
            println!("cargo:rerun-if-changed={source}");
        }
        cc::Build::new().file("src/pill/float_panel.m").file("src/pill/mac_bar.m").file("src/kernel/busy.m").file("src/platform/links.m").compile("alfred_float_panel");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=WebKit");
        // Les commandes de l’ordinateur (AP-175).
        println!("cargo:rerun-if-changed=src/desk/adapters/native/mac.m");
        cc::Build::new().file("src/desk/adapters/native/mac.m").flag("-fobjc-arc").compile("alfred_desk");
        for framework in ["CoreAudio", "CoreGraphics", "EventKit", "IOKit"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    // Service IA d’Alfred fourni au build (voir `ai_providers.rs`, docs/capacites-ia.md) : jamais dans le dépôt.
    for name in ["URL", "KEY", "MODELS", "NAME", "AUTH", "VOICE"] {
        println!("cargo:rerun-if-env-changed=ALFRED_AI_SERVICE_{name}");
    }
    stage_transcribe_libs();
    socle_ui::generate();
    let windows_msvc = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows_msvc {
        tauri_build::build();
        return;
    }
    // Tauri n’embarque son manifeste (Common Controls v6) que dans l’exécutable : un binaire de test qui lie Tauri
    // ne démarrerait pas (STATUS_ENTRYPOINT_NOT_FOUND). Le même manifeste est donc passé à l’éditeur de liens pour
    // toutes les cibles, application et tests compris.
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    let windows = tauri_build::WindowsAttributes::new_without_app_manifest();
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).expect("tauri-build");
}

/// Ce qu’Alfred sait de la version installée de socle-ui, lu dans `node_modules/socle-ui` au moment du build : sa
/// version, ses exports (contrôle `check` : nom inconnu), ses anciens noms (`AI.md`, « Anciens noms ») et sa doc pour
/// l’IA (`ai/` : textes, et captures des recettes de pages), recopiée dans chaque espace (`docs/alfred/socle/`). Sans
/// `node_modules`, les listes sont vides et les contrôles qui en dépendent se taisent.
mod socle_ui {
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};

    pub fn generate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../node_modules/socle-ui");
        let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("socle_ui.rs");
        let ai = root.join("ai");
        let dist = root.join("dist");
        for watched in [ai.clone(), dist.join("index.d.ts"), dist.join("entries"), root.join("package.json")] {
            println!("cargo:rerun-if-changed={}", watched.display());
        }

        let version = fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|text| {
                let start = text.find("\"version\"")?;
                let rest = &text[start + 9..];
                let open = rest.find('"')? + 1;
                let close = rest[open..].find('"')? + open;
                Some(rest[open..close].to_string())
            })
            .unwrap_or_default();
        if version.is_empty() {
            println!("cargo:warning=socle-ui introuvable dans node_modules : `check` ne contrôle ni les anciens noms ni les exports.");
        }

        let exports = |file: &Path| fs::read_to_string(file).map(|text| exported_names(&text)).unwrap_or_default();
        let main = exports(&dist.join("index.d.ts"));
        let markdown = exports(&dist.join("entries/markdown.d.ts"));
        let editor = exports(&dist.join("entries/markdown-editor.d.ts"));
        let deprecated = fs::read_to_string(ai.join("AI.md")).map(|text| deprecated_names(&text)).unwrap_or_default();

        let mut docs = Vec::new();
        let mut images = Vec::new();
        collect_docs(&ai, &ai, &mut docs, &mut images);
        docs.sort();
        images.sort();

        let mut code = String::new();
        writeln!(code, "/// Version de socle-ui installée au build.").unwrap();
        writeln!(code, "pub const VERSION: &str = {version:?};").unwrap();
        for (name, list) in [("EXPORTS", &main), ("MARKDOWN_EXPORTS", &markdown), ("MARKDOWN_EDITOR_EXPORTS", &editor)] {
            writeln!(code, "pub const {name}: &[&str] = &{list:?};").unwrap();
        }
        writeln!(code, "/// Anciens noms (dépréciés) et leur nom actuel, d’après `AI.md`.").unwrap();
        writeln!(code, "pub const DEPRECATED: &[(&str, &str)] = &{deprecated:?};").unwrap();
        writeln!(code, "/// Doc pour l’IA livrée avec socle-ui : chemin relatif à `ai/`, contenu.").unwrap();
        writeln!(code, "pub const DOCS: &[(&str, &str)] = &[").unwrap();
        for (relative, absolute) in &docs {
            writeln!(code, "    ({relative:?}, include_str!({absolute:?})),").unwrap();
        }
        writeln!(code, "];").unwrap();
        writeln!(code, "/// Captures livrées avec la doc (recettes de pages, `ai/recipes/*.png`) : chemin relatif à `ai/`, octets.").unwrap();
        writeln!(code, "pub const IMAGES: &[(&str, &[u8])] = &[").unwrap();
        for (relative, absolute) in &images {
            writeln!(code, "    ({relative:?}, include_bytes!({absolute:?})),").unwrap();
        }
        writeln!(code, "];").unwrap();
        fs::write(out, code).expect("socle_ui.rs");
    }

    /// Noms exportés d’un fichier de déclarations : `export { A, B as C } from`, `export type { … }`,
    /// `export declare const X`, `export declare function X`, `export type X =`, `export interface X`.
    fn exported_names(text: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find("export ") {
            rest = &rest[start + 7..];
            let after = rest.trim_start_matches("type ").trim_start();
            if let Some(list) = after.strip_prefix('{') {
                let Some(end) = list.find('}') else { break };
                for item in list[..end].split(',') {
                    let item = item.trim().trim_start_matches("type ").trim();
                    let name = item.rsplit(" as ").next().unwrap_or(item).trim();
                    if is_identifier(name) {
                        names.push(name.to_string());
                    }
                }
                continue;
            }
            for prefix in ["declare const ", "declare function ", "declare class ", "declare enum ", "interface ", "const ", "function "] {
                if let Some(tail) = after.strip_prefix(prefix) {
                    let name: String = tail.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
                    if is_identifier(&name) {
                        names.push(name);
                    }
                }
            }
            // `export type X = …` : `after` a perdu « type », le nom suit directement.
            if rest.starts_with("type ") && !after.starts_with('{') {
                let name: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
                if is_identifier(&name) && after[name.len()..].trim_start().starts_with(['=', '<']) {
                    names.push(name);
                }
            }
        }
        names.sort();
        names.dedup();
        names
    }

    fn is_identifier(name: &str) -> bool {
        !name.is_empty()
            && name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
            && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
    }

    /// Lignes « - `Ancien` → `Nouveau` » de la section « Anciens noms » de `AI.md`.
    fn deprecated_names(text: &str) -> Vec<(String, String)> {
        let Some(start) = text.find("## Anciens noms") else { return Vec::new() };
        let section = &text[start..];
        let section = &section[..section[3..].find("\n## ").map_or(section.len(), |end| end + 3)];
        section
            .lines()
            .filter_map(|line| {
                let (old, new) = line.strip_prefix("- `")?.split_once("` → `")?;
                let new = new.strip_suffix('`').unwrap_or(new);
                (is_identifier(old) && is_identifier(new)).then(|| (old.to_string(), new.to_string()))
            })
            .collect()
    }

    /// Textes (`.md`) et captures (`.png`) de la doc pour l’IA, chemins relatifs à `base`.
    fn collect_docs(base: &Path, dir: &Path, docs: &mut Vec<(String, String)>, images: &mut Vec<(String, String)>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_docs(base, &path, docs, images);
                continue;
            }
            let list = match path.extension().and_then(|extension| extension.to_str()) {
                Some("md") => &mut *docs,
                Some("png") => &mut *images,
                _ => continue,
            };
            let relative = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            let absolute = fs::canonicalize(&path).unwrap_or(path).to_string_lossy().into_owned();
            list.push((relative, absolute));
        }
    }
}
