//! Les certificats racines du système, écrits en PEM : les programmes lancés par Alfred les reçoivent (`git_network`).

use std::path::Path;

/// Les certificats racines reconnus par le système (Trousseau sur Mac, magasin de certificats sous Windows, y
/// compris l’autorité installée par une entreprise), écrits en PEM dans `path`. Rend leur nombre.
pub fn write_system_roots(path: &Path) -> std::io::Result<usize> {
    let found = rustls_native_certs::load_native_certs();
    for error in &found.errors {
        log::warn!("certificat du système illisible : {error}");
    }
    if found.certs.is_empty() {
        return Err(std::io::Error::other(crate::kernel::i18n::fr("aucun certificat racine trouvé dans le système")));
    }
    write_pem(path, found.certs.iter().map(|cert| cert.as_ref()))
}

/// Écrit des certificats DER en PEM, d’un bloc : le fichier n’est jamais lu à moitié écrit.
pub fn write_pem<'a>(path: &Path, certs: impl Iterator<Item = &'a [u8]>) -> std::io::Result<usize> {
    use base64::Engine;
    let mut pem = String::new();
    let mut count = 0;
    for der in certs {
        let encoded = base64::engine::general_purpose::STANDARD.encode(der);
        pem.push_str("-----BEGIN CERTIFICATE-----\n");
        for line in encoded.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(line).expect("base64 est ASCII"));
            pem.push('\n');
        }
        pem.push_str("-----END CERTIFICATE-----\n");
        count += 1;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::read_to_string(path).is_ok_and(|current| current == pem) {
        return Ok(count);
    }
    let partial = path.with_extension("pem.partiel");
    std::fs::write(&partial, pem)?;
    std::fs::rename(&partial, path)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_roots_are_written_as_pem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("certificats").join("racines.pem");
        let count = write_system_roots(&path).unwrap();
        assert!(count > 10, "{count} racines");
        let pem = std::fs::read_to_string(&path).unwrap();
        assert_eq!(pem.matches("-----BEGIN CERTIFICATE-----").count(), count);
        assert!(pem.lines().all(|line| line.len() <= 64));
    }
}
