//! Les reçus qu’APM range dans sa maison : ils suivent le dossier d’un projet quand Alfred le déplace.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::kernel::error::AppResult;

// Reçus d’APM (0.40.1) : pour chaque dossier de projet, `<maison>/deployment-receipts/<clé>.json` dit quels fichiers il
// y a posés. Le reçu est lié au chemin du dossier et à l’identité écrite dans `.apm-local/installation` ; s’il ne
// correspond pas, APM refuse toute installation (« Invalid local materialization evidence »). Sans reçu, il refuse une
// installation complète à côté d’un skill changé sur place. Le reçu suit donc le dossier quand Alfred le déplace.

/// Reçu rangé dans un dossier de projet, le temps qu’il change de place.
const RECEIPT: &str = "alfred-receipt.json";

/// Chemin d’un dossier comme APM l’écrit dans un reçu : résolu, avec des `/`.
fn receipt_root(dir: &Path) -> AppResult<String> {
    Ok(with_slashes(&crate::accounts::api::plain(&fs::canonicalize(dir)?).to_string_lossy()))
}

/// Sous Windows, `\` devient `/` ; ailleurs, `\` est un caractère de nom comme un autre.
fn with_slashes(path: &str) -> String {
    if cfg!(windows) { path.replace('\\', "/") } else { path.to_string() }
}

/// Fichier du reçu d’un dossier : la clé d’APM, l’empreinte du chemin (écrit comme sur le poste) et de la portée.
fn receipt_file(home: &Path, root: &str) -> PathBuf {
    let native = if cfg!(windows) { root.replace('/', "\\") } else { root.to_string() };
    home.join("deployment-receipts").join(format!("{:x}.json", Sha256::digest(format!("{native}|project"))))
}

/// Retire le reçu du projet s’il est d’un autre dossier (un échange fait par un Alfred d’avant). Rend celui qui reste.
pub(in crate::skills) fn valid_receipt(home: &Path, dir: &Path) -> AppResult<Option<PathBuf>> {
    let file = receipt_file(home, &receipt_root(dir)?);
    let Some(source) = crate::kernel::adapters::best_effort::read_if_exists(&file)? else { return Ok(None) };
    let identity = crate::kernel::adapters::best_effort::read_if_exists(&dir.join(".apm-local").join("installation"))?;
    let receipt: Value = serde_json::from_str(&source).unwrap_or_default();
    if identity.is_some_and(|identity| receipt["installation"] == identity.trim()) {
        return Ok(Some(file));
    }
    fs::remove_file(&file)?;
    Ok(None)
}

/// Range le reçu d’un dossier dans ce dossier, avant de le déplacer.
pub(in crate::skills) fn pack_receipt(home: &Path, dir: &Path) -> AppResult<()> {
    if let Some(file) = valid_receipt(home, dir)? {
        fs::copy(&file, dir.join(RECEIPT))?;
        fs::remove_file(&file)?;
    }
    Ok(())
}

/// Remet le reçu d’un dossier déplacé, à son nouveau chemin.
pub(in crate::skills) fn unpack_receipt(home: &Path, dir: &Path) -> AppResult<()> {
    let packed = dir.join(RECEIPT);
    let Some(source) = crate::kernel::adapters::best_effort::read_if_exists(&packed)? else { return Ok(()) };
    let mut receipt: Value = serde_json::from_str(&source)?;
    let root = receipt_root(dir)?;
    let before = receipt["root"].as_str().unwrap_or_default().to_string();
    for path in receipt["destinations"].as_object_mut().into_iter().flat_map(|paths| paths.values_mut()) {
        if let Some(rest) = path.as_str().map(with_slashes).and_then(|path| path.strip_prefix(&before).map(str::to_string)) {
            // Le chemin garde l’écriture qu’APM lui a donnée (séparateurs du poste).
            let native = cfg!(windows) && path.as_str().is_some_and(|path| path.contains('\\'));
            let moved = format!("{root}{rest}");
            *path = Value::String(if native { moved.replace('/', "\\") } else { moved });
        }
    }
    receipt["root"] = Value::String(root.clone());
    fs::write(receipt_file(home, &root), serde_json::to_string(&receipt)?)?;
    fs::remove_file(&packed)?;
    Ok(())
}
