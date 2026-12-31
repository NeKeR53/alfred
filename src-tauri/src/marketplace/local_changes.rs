//! Reconnaître un module modifié depuis son import ou sa publication.

use super::adapters::{clones, module_files};
use serde_json::Value;
use serde_json::Map;
use crate::marketplace::module_lock;
use crate::kernel::space as types;
use crate::kernel::space::Origin;
use crate::kernel::space::Space;
use crate::kernel::space::MODULE_FILE;
use crate::kernel::state::AppState;
use super::sources::{clone_dir, load, same_url};

/// Le dossier d’un module installé diffère-t-il de ce qui a été installé ? Son empreinte est comparée à celle notée
/// dans `alfred.lock.json` ; figer ou libérer le module ne la change pas. Rien n’est lu de l’historique git.
pub(super) fn locally_modified(space: &Space, module_id: &str, origin: &Origin) -> bool {
    !origin.fingerprint.is_empty() && module_lock::dir_fingerprint(&space.module_dir(module_id)) != origin.fingerprint
}

/// Le dossier du module a-t-il changé depuis cette publication ?
pub(super) fn changed_since_publication(space: &Space, module_id: &str, publication: &types::Publication) -> bool {
    !publication.fingerprint.is_empty()
        && module_lock::dir_fingerprint(&space.module_dir(module_id)) != publication.fingerprint
}

/// Fichiers du module qui diffèrent du dossier du marketplace `url` au commit `commit` (celui de l’import ou de la
/// dernière publication) ; `None` si ce contenu n’est pas lisible (marketplace débranché, commit disparu).
pub(crate) fn changed_files_since(state: &AppState, space: &Space, module_id: &str, url: &str, commit: &str) -> Option<Vec<String>> {
    let marketplace = load(state).ok()?.into_iter().find(|marketplace| same_url(&marketplace.url, url))?;
    let files = clones::tree_files(&clone_dir(state, &marketplace.id), commit, module_id)?;
    let dir = space.module_dir(module_id);
    let mut changed = module_lock::changed_files(&module_lock::files_digests(&files), &module_lock::dir_digests(&dir));
    // Un manifeste publié avant `alfred.lock.json` porte en plus son identifiant, et sa mise en forme peut différer :
    // seul son contenu compte.
    let manifest = |bytes: &[u8]| {
        serde_json::from_slice::<Map<String, Value>>(bytes).ok().map(|mut map| {
            for key in ["id", "origin", "published"] {
                map.remove(key);
            }
            map
        })
    };
    let local = module_files::manifest_bytes(&dir).ok();
    let same = files.get(MODULE_FILE).and_then(|bytes| manifest(bytes)).is_some_and(|theirs| local.as_deref().and_then(manifest) == Some(theirs));
    if same {
        changed.retain(|file| file != MODULE_FILE);
    }
    Some(changed)
}

/// Ancien format, à l’ouverture d’un espace : l’origine et les publications quittent chaque `module.json` pour
/// `alfred.lock.json`, sans commit. L’empreinte d’un import est celle du dossier du marketplace au commit installé,
/// lue dans son clone quand il est là : une retouche faite avant la migration reste visible.
pub fn migrate_space(state: &AppState, space: &Space) -> usize {
    let marketplaces = load(state).unwrap_or_default();
    let mut migrated = 0;
    for module_id in space.module_ids() {
        let reference = |url: &str, commit: &str| {
            let marketplace = marketplaces.iter().find(|marketplace| same_url(&marketplace.url, url))?;
            clones::tree_files(&clone_dir(state, &marketplace.id), commit, &module_id)
        };
        match module_lock::migrate_module(&space.root, &module_id, &reference) {
            Ok(true) => migrated += 1,
            Ok(false) => {}
            Err(error) => log::error!("module « {module_id} » : origine non migrée vers alfred.lock.json ({})", error.message),
        }
    }
    migrated
}
