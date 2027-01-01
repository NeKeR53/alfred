//! L’état d’APM montré dans la page.

use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::adapters::programs;
use serde_json::{Value, json};
use super::program::{APM_MINIMUM, HOSTS, configured_path, located, program, secret_id, version_of};
use super::updates::read_updates;
use super::versions::semver;

pub(super) fn status(state: &AppState, space: &Space) -> Value {
    let installed = program(state).is_some();
    let (path, origin) = match located(state) {
        Some((path, origin)) => (Some(path.to_string_lossy().into_owned()), Some(origin.key())),
        None => (None, None),
    };
    let version = program(state).and_then(|(bin, _)| version_of(state, &bin));
    let secrets = state.port::<dyn crate::accounts::api::Secrets>();
    let tokens: serde_json::Map<String, Value> = HOSTS
        .iter()
        .map(|(host, _, label, url)| {
            let saved = secrets.read(&secret_id(host)).ok().flatten().is_some();
            (host.to_string(), json!({ "label": label, "saved": saved, "createUrl": url }))
        })
        .collect();
    let too_old = version.as_deref().and_then(semver).zip(semver(APM_MINIMUM)).is_some_and(|(have, need)| have < need);
    json!({
        "installed": installed,
        "version": version,
        "path": path,
        "origin": origin,
        "configured": configured_path(state).map(|path| path.to_string_lossy().into_owned()),
        "minimum": APM_MINIMUM,
        "tooOld": too_old,
        "uv": programs::uv().is_some(),
        "tokens": tokens,
        "updates": read_updates(space),
    })
}
