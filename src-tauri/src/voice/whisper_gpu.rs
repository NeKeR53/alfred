//! Sous Windows, la dictée passe par la carte graphique : Alfred télécharge lui-même un `whisper-server` compilé
//! avec Vulkan (NVIDIA, AMD, Intel), publié par la CI de son dépôt (`.github/workflows/whisper-windows.yml`).
//!
//! whisper.cpp ne publie pour Windows que le processeur seul (`whisper-bin-x64.zip`, 4 cœurs par défaut) ou CUDA.
//! Les moteurs de cette version se chargent à l’exécution : sans pilote Vulkan, elle tourne sur le processeur, avec
//! le module adapté à la puce (AVX2, AVX-512…).

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Version de whisper.cpp, et étiquette de la release qui porte l’archive.
pub const VERSION: &str = "v1.9.6";
const URL: &str =
    "https://github.com/NeKeR53/alfred/releases/download/whisper-cpp-v1.9.6/whisper-server-vulkan-win-x64.zip";
/// Empreinte de l’archive, affichée par la CI dans la release.
const SHA256: &str = "7697fb84757ff14f7c4e16c67320b459b5258fcaa1c38b4187adf8f6e1e2e4f4";
/// Bibliothèques d’un `whisper-server` qui calcule déjà sur la carte graphique.
const GPU_BACKENDS: [&str; 2] = ["ggml-vulkan.dll", "ggml-cuda.dll"];
const PROGRAM: &str = "whisper-server.exe";

/// Dossier de cette version, dans les données d’Alfred.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("voice").join(format!("whisper-cpp-{VERSION}"))
}

/// Le `whisper-server` d’Alfred, s’il est téléchargé.
pub fn installed(data_dir: &Path) -> Option<PathBuf> {
    let program = dir(data_dir).join(PROGRAM);
    program.is_file().then_some(program)
}

/// Le serveur réglé calcule sur le processeur seul : un nom cherché dans le PATH, ou un dossier sans moteur pour la
/// carte graphique (`whisper-bin-x64.zip`). Celui d’Alfred le remplace alors.
pub fn replaces(configured: &Path) -> bool {
    if configured.components().count() <= 1 {
        return true;
    }
    let Some(folder) = configured.parent() else {
        return true;
    };
    !GPU_BACKENDS.iter().any(|backend| folder.join(backend).is_file())
}

/// Télécharge et décompresse la version d’Alfred, une seule fois même si plusieurs appels se croisent. Rend le
/// chemin du programme.
pub async fn ensure(data_dir: &Path) -> Result<PathBuf, String> {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = ONE_AT_A_TIME.lock().await;
    if let Some(program) = installed(data_dir) {
        return Ok(program);
    }
    if SHA256.is_empty() {
        return Err("whisper.cpp pour la carte graphique n’est pas encore publié pour cette version d’Alfred.".into());
    }
    let archive = download().await?;
    unpack(&archive, &dir(data_dir))?;
    installed(data_dir).ok_or_else(|| format!("{PROGRAM} est absent de l’archive de whisper.cpp."))
}

async fn download() -> Result<Vec<u8>, String> {
    let failed = |detail: String| format!("Téléchargement de whisper.cpp pour la carte graphique impossible : {detail}");
    let client = reqwest::Client::builder()
        .user_agent(format!("alfred/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| failed(error.to_string()))?;
    let response = client.get(URL).send().await.map_err(|error| failed(error.to_string()))?;
    if !response.status().is_success() {
        return Err(failed(format!("github.com répond {}", response.status())));
    }
    let bytes = response.bytes().await.map_err(|error| failed(error.to_string()))?;
    check(&bytes, SHA256)?;
    Ok(bytes.to_vec())
}

fn check(bytes: &[u8], expected: &str) -> Result<(), String> {
    let actual: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if actual == expected {
        Ok(())
    } else {
        Err(format!("l’archive de whisper.cpp n’a pas l’empreinte attendue ({actual}) : elle est refusée."))
    }
}

/// Décompresse dans un dossier voisin, puis le renomme : un téléchargement coupé ne laisse pas de version à moitié.
fn unpack(archive: &[u8], target: &Path) -> Result<(), String> {
    let failed = |detail: String| format!("Décompression de whisper.cpp impossible : {detail}");
    let parent = target.parent().ok_or_else(|| failed("dossier sans parent".into()))?;
    std::fs::create_dir_all(parent).map_err(|error| failed(error.to_string()))?;
    let staging = parent.join(format!(".whisper-cpp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|error| failed(error.to_string()))?;
    let result = zip
        .extract(&staging)
        .map_err(|error| failed(error.to_string()))
        .and_then(|()| {
            let _ = std::fs::remove_dir_all(target);
            std::fs::rename(&staging, target).map_err(|error| failed(error.to_string()))
        });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, content) in files {
            out.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(content).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn a_cpu_only_server_is_replaced_but_not_a_gpu_one() {
        let dir = tempfile::tempdir().unwrap();
        assert!(replaces(Path::new("whisper-server")));
        let cpu = dir.path().join("cpu");
        std::fs::create_dir_all(&cpu).unwrap();
        std::fs::write(cpu.join(PROGRAM), b"").unwrap();
        assert!(replaces(&cpu.join(PROGRAM)));
        let cuda = dir.path().join("cuda");
        std::fs::create_dir_all(&cuda).unwrap();
        std::fs::write(cuda.join("ggml-cuda.dll"), b"").unwrap();
        assert!(!replaces(&cuda.join(PROGRAM)));
    }

    #[test]
    fn the_archive_is_checked_then_unpacked_in_one_move() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = archive(&[(PROGRAM, b"exe"), ("ggml-vulkan.dll", b"dll")]);
        let good: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
        assert!(check(&bytes, &"0".repeat(64)).is_err());
        assert!(check(&bytes, &good).is_ok());
        assert!(installed(dir.path()).is_none());
        unpack(&bytes, &super::dir(dir.path())).unwrap();
        assert_eq!(installed(dir.path()), Some(super::dir(dir.path()).join(PROGRAM)));
        assert!(super::dir(dir.path()).join("ggml-vulkan.dll").is_file());
        // Rien ne traîne à côté.
        let left: Vec<_> = std::fs::read_dir(dir.path().join("voice")).unwrap().collect();
        assert_eq!(left.len(), 1);
    }

    /// Télécharge la vraie archive publiée et vérifie son empreinte (réseau ; ignoré par défaut).
    #[tokio::test]
    #[ignore]
    async fn the_published_archive_downloads_and_unpacks() {
        let dir = tempfile::tempdir().unwrap();
        let program = ensure(dir.path()).await.unwrap();
        assert!(program.is_file());
        assert!(program.with_file_name("ggml-vulkan.dll").is_file());
        assert!(!replaces(&program));
    }
}
