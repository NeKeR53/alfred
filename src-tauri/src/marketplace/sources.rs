//! Les sources branchées : leurs adresses, leurs clones et leur rafraîchissement.

use super::adapters::{clones, folders, module_files};
use std::path::Path;
use std::path::PathBuf;
use serde::Serialize;
use serde::Deserialize;
use serde_json::Value;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::space as types;
use crate::kernel::state::AppState;
use crate::kernel::app_db;
use super::manifests::catalog_ids;
use super::leaks::has_known_token;
use super::locking::{exclusive, network};

pub(super) const SETTING: &str = "marketplaces";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Marketplace {
    pub(super) id: String,
    pub(super) url: String,
    pub(super) name: String,
    pub(super) added_at: String,
    #[serde(default)]
    pub(super) last_checked: Option<String>,
    /// Dernier échec de rafraîchissement, effacé au rafraîchissement réussi suivant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
    /// Sortie de git de ce dernier échec, sans identifiants, montrée repliée sous le message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) error_detail: Option<String>,
}

pub(super) fn load(state: &AppState) -> AppResult<Vec<Marketplace>> {
    let db = state.app_db()?;
    // Une liste illisible n’est pas une liste vide : l’ajout suivant l’écraserait.
    match app_db::get_setting(&db, SETTING)? {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => serde_json::from_value(value)
            .map_err(|error| AppError::new(format!("La liste des sources est illisible : {error}"))),
    }
}

/// Identifiant et adresse de chaque marketplace branché.
pub(crate) fn addresses(state: &AppState) -> AppResult<Vec<(String, String)>> {
    Ok(load(state)?.into_iter().map(|marketplace| (marketplace.id, marketplace.url)).collect())
}

pub(super) fn save(state: &AppState, marketplaces: &[Marketplace]) -> AppResult<()> {
    let db = state.app_db()?;
    app_db::set_setting(&db, SETTING, &serde_json::to_value(marketplaces)?)
}

pub(super) fn clone_dir(state: &AppState, id: &str) -> PathBuf {
    state.data_dir.join("marketplaces").join(id)
}

pub(super) fn find(state: &AppState, id: &str) -> AppResult<Marketplace> {
    load(state)?
        .into_iter()
        .find(|marketplace| marketplace.id == id)
        .ok_or_else(|| AppError::new(format!("La source « {id} » n’est pas branchée.")))
}

/// Deux écritures de la même adresse (`…/depot`, `…/depot.git`, `…/depot/`) désignent le même dépôt.
pub(super) fn normalized_url(url: &str) -> &str {
    let url = url.trim().trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url)
}

pub(super) fn same_url(left: &str, right: &str) -> bool {
    normalized_url(left) == normalized_url(right)
}

pub(super) fn default_name(url: &str) -> String {
    let name = normalized_url(url).rsplit(['/', ':', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() {
        "Marketplace".to_string()
    } else {
        name.to_string()
    }
}

/// L’adresse est recopiée dans les réglages et dans `alfred.lock.json`, que l’utilisateur versionne avec son espace :
/// elle ne doit porter aucun identifiant.
pub(super) fn carries_credentials(address: &str) -> bool {
    let Ok(parsed) = url::Url::parse(address) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    parsed.password().is_some() || parsed.username().len() >= 30 || has_known_token(parsed.username())
}

pub(super) fn list(state: &AppState) -> AppResult<Value> {
    let mut marketplaces = load(state)?;
    for marketplace in &mut marketplaces {
        if marketplace.error.is_none() && !clones::present(&clone_dir(state, &marketplace.id)) {
            marketplace.error = Some(crate::kernel::i18n::fr("Le clone local est absent. Rafraîchir pour le recréer.").to_string());
        }
    }
    Ok(serde_json::to_value(marketplaces)?)
}

pub(super) fn add(state: &AppState, url: &str, name: Option<String>) -> AppResult<Value> {
    let url = url.trim();
    if url.is_empty() {
        return Err(AppError::new("Indiquer l’adresse git de la source."));
    }
    if url.starts_with('-') {
        return Err(AppError::new("Adresse git invalide."));
    }
    if carries_credentials(url) {
        return Err(AppError::new(
            "L’adresse contient un mot de passe ou un jeton. Le retirer : Alfred utilise les identifiants git déjà configurés sur ce poste.",
        ));
    }
    let mut marketplaces = load(state)?;
    if marketplaces.iter().any(|marketplace| same_url(&marketplace.url, url)) {
        return Err(AppError::new("Cette source est déjà branchée."));
    }
    let name = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty()).unwrap_or_else(|| default_name(url));
    let base = types::slug(&name);
    let id = (1..)
        .map(|index| if index == 1 { base.clone() } else { format!("{base}-{index}") })
        .find(|id| !marketplaces.iter().any(|marketplace| &marketplace.id == id))
        .unwrap_or_default();

    let target = clone_dir(state, &id);
    // Reste d’un marketplace débranché dont le dossier n’a pas pu être supprimé.
    module_files::remove(&target)?;
    clones::create(url, &target)?;
    if folders::holds_workspace(&target) {
        module_files::remove(&target)?;
        return Err(AppError::new(
            "Cette adresse est celle d’un espace de travail, pas d’une source. Une source est un dépôt git qui contient un dossier par module ; publiez-y vos modules depuis leur page.",
        ));
    }

    let marketplace = Marketplace {
        id,
        url: url.to_string(),
        name,
        added_at: app_db::now(),
        last_checked: Some(app_db::now()),
        error: None,
        error_detail: None,
    };
    marketplaces.push(marketplace.clone());
    save(state, &marketplaces)?;
    Ok(serde_json::to_value(marketplace)?)
}

/// Un espace de travail n’est pas un marketplace, et inversement : chacun a sa forme (`alfred.json` et `modules/`
/// pour l’un, un dossier par module à la racine pour l’autre). Refuse d’ouvrir comme espace de travail un clone de
/// marketplace d’Alfred, ou un dossier qui a la forme d’un marketplace.
pub fn refuse_as_workspace(state: &AppState, path: &Path) -> AppResult<()> {
    let refusal = || {
        AppError::new(
            "Ce dossier est une source de modules (un catalogue partagé), pas un espace de travail. Ajoutez son adresse dans Réglages › Modules › Découvrir pour importer ses modules, et choisissez un autre dossier pour l’espace de travail.",
        )
    };
    let clones_dir = state.data_dir.join("marketplaces");
    if folders::lies_within(path, &clones_dir) {
        return Err(refusal());
    }
    if folders::holds_workspace(path) {
        return Ok(());
    }
    if module_files::has_manifest(path) || !catalog_ids(path).is_empty() {
        return Err(refusal());
    }
    // Un dépôt git nu (celui d’un marketplace sur un serveur ou un partage) n’a pas de fichiers où ranger un
    // espace de travail.
    if folders::is_bare_repository(path) {
        return Err(AppError::new(
            "Ce dossier est un dépôt git nu, comme celui d’une source de modules : il ne peut pas contenir un espace de travail. S’il s’agit d’une source, ajoutez son adresse dans Réglages › Modules › Découvrir, et choisissez un autre dossier pour l’espace de travail.",
        ));
    }
    Ok(())
}

pub(super) fn remove(state: &AppState, id: &str) -> AppResult<Value> {
    let mut marketplaces = load(state)?;
    let before = marketplaces.len();
    marketplaces.retain(|marketplace| marketplace.id != id);
    if marketplaces.len() == before {
        return Err(AppError::new(format!("La source « {id} » n’est pas branchée.")));
    }
    // Les modules déjà installés restent dans l’espace ; ils seront signalés sans source.
    save(state, &marketplaces)?;
    module_files::remove(&clone_dir(state, id))?;
    Ok(Value::Null)
}

/// Marketplaces rafraîchis en même temps.
pub(super) const PARALLEL_REFRESH: usize = 4;

/// Rafraîchit un marketplace, ou tous. Pour un seul, l’échec est renvoyé ; pour tous, il est noté sur chaque
/// marketplace fautif sans empêcher de vérifier les autres.
pub(super) fn refresh(state: &AppState, only: Option<&str>) -> AppResult<Value> {
    let mut marketplaces = load(state)?;
    if let Some(id) = only {
        if !marketplaces.iter().any(|marketplace| marketplace.id == id) {
            return Err(AppError::new(format!("La source « {id} » n’est pas branchée.")));
        }
    }
    let mut failure = None;
    let mut wanted: Vec<&mut Marketplace> =
        marketplaces.iter_mut().filter(|marketplace| only.is_none_or(|id| marketplace.id == id)).collect();
    // Quelques-uns à la fois : un marketplace qui ne répond pas ne fait pas attendre les autres.
    let outcomes: Vec<AppResult<()>> = network(|| {
        let mut outcomes = Vec::new();
        for group in wanted.chunks(PARALLEL_REFRESH) {
            outcomes.extend(std::thread::scope(|scope| {
                let running: Vec<_> = group
                    .iter()
                    .map(|marketplace| {
                        let (clone, url) = (clone_dir(state, &marketplace.id), marketplace.url.as_str());
                        scope.spawn(move || sync_clone(&clone, url))
                    })
                    .collect();
                running
                    .into_iter()
                    .map(|task| task.join().unwrap_or_else(|_| Err(AppError::new("Le rafraîchissement a été interrompu."))))
                    .collect::<Vec<_>>()
            }));
        }
        outcomes
    });
    for (marketplace, outcome) in wanted.iter_mut().zip(outcomes) {
        match outcome {
            Ok(()) => {
                marketplace.error = None;
                marketplace.error_detail = None;
            }
            Err(error) => {
                marketplace.error = Some(error.message.clone());
                marketplace.error_detail = Some(clones::shown_output_of(&error)).filter(|text| !text.is_empty());
                failure = Some(error);
            }
        }
        marketplace.last_checked = Some(app_db::now());
    }
    save(state, &marketplaces)?;
    match (only, failure) {
        (Some(_), Some(error)) => Err(error),
        _ => Ok(serde_json::to_value(marketplaces)?),
    }
}

/// Met le clone d’un marketplace à jour, en le refaisant à neuf s’il est illisible (verrou récent, réf ou objet
/// cassé, dossier d’un autre propriétaire…) : ce n’est qu’une copie du distant, jamais modifiée à la main, et une
/// publication interrompue se rejoue depuis l’espace. Une panne du réseau ou du serveur ne fait rien refaire.
pub(super) fn sync_clone(clone: &Path, url: &str) -> AppResult<()> {
    if !clones::present(clone) {
        return network(|| {
            module_files::remove(clone)?;
            clones::create(url, clone)
        });
    }
    match network(|| clones::fetch(clone)).and_then(|()| exclusive(|| clones::align_repaired(clone))) {
        Ok(()) => Ok(()),
        Err(error) if !clones::remote_is_failing(&error) => {
            log::warn!("clone de marketplace illisible, refait à neuf ({}) : {}", error.message, clones::output_of(&error));
            reclone(clone, url)
        }
        Err(error) => Err(error),
    }
}

/// Clone à côté puis remplace l’ancien : un échec du nouveau clone laisse l’ancien en place.
pub(super) fn reclone(clone: &Path, url: &str) -> AppResult<()> {
    let name = clone.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let fresh = clone.with_file_name(format!(".{name}-repris-{}", uuid::Uuid::new_v4().simple()));
    network(|| clones::create(url, &fresh))?;
    exclusive(|| {
        if let Err(error) = module_files::remove(clone) {
            module_files::discard(&fresh);
            return Err(error);
        }
        module_files::rename(&fresh, clone)
    })
}

/// Rafraîchit un marketplace avant d’y lire ce qu’on va poser : une vérification faite plus tôt peut avoir laissé un
/// clone périmé. Un échec du réseau arrête tout, sans rien changer.
pub(super) fn fresh(state: &AppState, marketplace: &Marketplace, action: &str) -> AppResult<()> {
    refresh(state, Some(&marketplace.id)).map(|_| ()).map_err(|error| {
        AppError {
            message: crate::kernel::i18n::fr(format!(
                "{action} impossible : la source « {} » n’a pas pu être rafraîchie. Rien n’a changé. {}",
                marketplace.name, error.message
            )),
            ..error
        }
    })
}

/// Nom du marketplace branché d’adresse `url`, sinon l’adresse elle-même.
pub(crate) fn marketplace_name(state: &AppState, url: &str) -> String {
    load(state)
        .ok()
        .and_then(|marketplaces| marketplaces.into_iter().find(|marketplace| same_url(&marketplace.url, url)))
        .map(|marketplace| format!("« {} »", marketplace.name))
        .unwrap_or_else(|| format!("« {url} »"))
}
