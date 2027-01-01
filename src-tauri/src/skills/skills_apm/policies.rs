//! La référence suivie par chaque paquet, selon sa politique de mise à jour.

use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::api::{Policy, UpdatePolicies};
use super::manifest::set_ref;
use super::packages::{Package, packages};
use super::places::project_dir;
use super::queue::exclusive;

/// Référence à écrire dans `apm.yml` selon la politique : Bloquée, la version exacte (son tag) ; sinon la plage de
/// sa version majeure (`^1.2.0`), dont APM prend le tag le plus haut.
pub(super) fn wanted_ref(package: &Package, policy: Policy) -> Option<String> {
    let version = package.version.as_deref()?;
    Some(match policy {
        Policy::Blocked => package.tag.clone().unwrap_or_else(|| format!("v{version}")),
        _ => format!("^{version}"),
    })
}

/// Politique d’un paquet : la plus stricte de celles de ses skills.
pub(super) fn package_policy(policies: &dyn UpdatePolicies, space: &Space, package: &Package) -> Policy {
    package
        .skills
        .iter()
        .map(|skill| policies.of_skill(space, skill, package.marketplace.as_deref()))
        .min()
        .unwrap_or_else(|| policies.of_marketplace(space, "skills", package.marketplace.as_deref()))
}

/// Réécrit la référence de chaque paquet versionné selon sa politique (après un changement de politique). Le
/// verrou ne bouge pas : la version installée reste ; seule la plage suivie change.
pub fn retarget(state: &AppState, space: &Space) -> AppResult<()> {
    let policies = state.port::<dyn UpdatePolicies>();
    let _work = exclusive();
    let project = project_dir(space);
    for package in packages(&project)? {
        // Comparée à apm.yml, pas au verrou : une plage réécrite n’y apparaît qu’à la prochaine installation.
        if let Some(reference) = wanted_ref(&package, package_policy(&*policies, space, &package)) {
            set_ref(&project.join("apm.yml"), &package.key, Some(&reference))?;
        }
    }
    Ok(())
}
