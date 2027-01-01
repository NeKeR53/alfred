//! Les versions sémantiques, telles qu’APM les lit.

/// `v1.2.3`, `1.2.3` ou `paquet-v1.2.3` → [1, 2, 3]. Une branche ou un commit (sans point) n’en est pas une.
pub fn semver(text: &str) -> Option<[u64; 3]> {
    if !text.contains('.') {
        return None;
    }
    let text = text.rsplit(['v', '-']).next().unwrap_or(text);
    let mut parts = text.split('.').map(|part| part.parse::<u64>().ok());
    let version = [parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)];
    Some(version)
}

/// Ce que garde une plage `^` : la version majeure, ou la mineure tant que la majeure vaut 0 (`^0.39.0` exclut
/// 0.40.0, comme APM le résout). Changer de compatibilité, c’est une nouvelle version majeure.
pub fn compatibility(version: &str) -> Option<(u64, u64)> {
    semver(version).map(|[major, minor, _]| if major == 0 { (0, minor) } else { (major, 0) })
}
