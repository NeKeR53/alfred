//! ONNX Runtime, moteur de la lecture des images (OCR) et de la séparation des voix (Réunions).
//!
//! Mac et Linux : la bibliothèque est liée dans l’exécutable, il n’y a rien à charger.
//!
//! Windows : `onnxruntime.dll` est chargée à l’exécution (fonction `load-dynamic` de la crate `ort`). Le build ne lie
//! donc aucune bibliothèque C++ d’ONNX Runtime : il marche avec Visual Studio 2019, alors que les bibliothèques
//! statiques précompilées exigent l’outillage de Visual Studio 2022. `build.rs` pose la DLL à côté de l’exécutable
//! (`transcribe-libs`, installée avec Alfred, et dossier de build pour `tauri dev`).

/// Charge ONNX Runtime avant tout usage. Sans cet appel, `ort` chercherait la DLL seul et arrêterait le processus si
/// elle manque ; ici, son absence devient une erreur lisible.
#[cfg(windows)]
pub fn ready() -> Result<(), String> {
    static LOADED: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    LOADED
        .get_or_init(|| {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            let dir = exe.parent().ok_or("dossier de l’exécutable introuvable")?;
            // À côté de l’exécutable ; un binaire de test est un cran plus bas (`target/<profil>/deps`).
            let candidates = [Some(dir), dir.parent()];
            let path = candidates
                .into_iter()
                .flatten()
                .map(|dir| dir.join("onnxruntime.dll"))
                .find(|path| path.is_file())
                .ok_or_else(|| {
                    format!(
                        "onnxruntime.dll introuvable à côté de {}. Le build n’a pas pu la télécharger : voir ses avertissements, ou donner ALFRED_ONNXRUNTIME_DIR et relancer le build.",
                        exe.display()
                    )
                })?;
            ort::init_from(&path).map(drop).map_err(|error| error.to_string())
        })
        .clone()
}

#[cfg(not(windows))]
pub fn ready() -> Result<(), String> {
    Ok(())
}
