//! Lire et écrire les manifestes de l’espace.

use super::*;

/// Manifestes déjà lus, relus dès que leur fichier change.
static MANIFESTS: crate::kept_json::Kept<ModuleManifest> = crate::kept_json::Kept::new();

enum Unread {
    Missing,
    Broken(AppError),
}

impl From<std::io::Error> for Unread {
    fn from(_: std::io::Error) -> Self {
        Self::Missing
    }
}

/// Un fichier de l’espace a changé, ou un autre espace s’ouvre : tout se relit.
pub fn forget_manifests() {
    MANIFESTS.forget();
    crate::module_lock::forget();
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    // Un lien symbolique reste un lien : c’est le fichier qu’il désigne qui est remplacé.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    crate::atomic::write(&target, text.as_bytes(), false)?;
    Ok(())
}

/// « fonction » ou « module/fonction » du module lui-même : ce qu’un déclencheur d’un module peut lancer. `foreign` : le
/// refus d’une fonction d’un autre module.
pub(crate) fn local_function(module: &str, function: &str, foreign: &str) -> AppResult<String> {
    let local = match function.split_once('/') {
        Some((owner, local)) if owner == module => local,
        Some(_) => return Err(AppError::new(foreign)),
        None => function,
    };
    if !valid_id(local) {
        return Err(AppError::new(format!("Fonction invalide : « {function} ».")));
    }
    Ok(local.to_string())
}

impl Space {
    /// La fonction est déclarée par le module et son fichier existe.
    pub(crate) fn has_function(&self, manifest: &ModuleManifest, function: &str) -> bool {
        manifest.functions.iter().any(|declared| declared.id == function) && self.function_file(&manifest.id, function).is_file()
    }

    /// Fichier d’une fonction déclarée.
    pub fn function_path(&self, module: &str, function: &FunctionDecl) -> PathBuf {
        // Fonction apportée par un skill : son script est dans le dossier du skill.
        if let Some(file) = self
            .module(module)
            .ok()
            .filter(|manifest| manifest.skill.is_some())
            .and_then(|manifest| crate::skill_modules::function_file(&manifest, &function.id))
        {
            return file;
        }
        self.module_dir(module).join("functions").join(function.file_name())
    }

    /// Fichier d’une fonction désignée par son identifiant : son langage est lu dans le manifeste du module (une
    /// fonction non déclarée est supposée en TypeScript).
    pub fn function_file(&self, module: &str, function: &str) -> PathBuf {
        let runtime = self
            .module(module)
            .ok()
            .and_then(|manifest| manifest.functions.into_iter().find(|declared| declared.id == function))
            .map(|declared| declared.runtime)
            .unwrap_or_default();
        self.module_dir(module).join("functions").join(format!("{function}.{}", runtime.extension()))
    }

    /// Crée un espace vide dans `root`, ou ouvre celui qui s’y trouve déjà.
    pub fn open_or_create(root: &Path, name: Option<&str>) -> AppResult<Self> {
        fs::create_dir_all(root.join(MODULES_DIR))?;
        fs::create_dir_all(root.join(CLIENTS_DIR))?;
        fs::create_dir_all(root.join(LOCAL_DIR))?;
        let space = Self { root: root.to_path_buf() };
        let new = !root.join(SPACE_FILE).exists();
        if new {
            let default_name = root.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            // Un espace neuf naît avec les pages de l’utilisateur : il n’a pas de menu d’avant à reprendre.
            space.write_manifest(&SpaceManifest {
                name: name.map(str::to_string).unwrap_or(default_name),
                layout: Layout { menu: Some(Vec::new()), ..Layout::default() },
                ..SpaceManifest::default()
            })?;
        }
        let ignore = root.join(".gitignore");
        if !ignore.exists() {
            fs::write(&ignore, format!("{LOCAL_DIR}/\n.DS_Store\n"))?;
        }
        // Un espace neuf naît avec son dépôt git (sans commit) ; celui d’un espace existant appartient à l’utilisateur,
        // qui peut s’en passer : l’annulation des tours de l’agent le dit alors.
        if new {
            crate::git::init(root)?;
        }
        Ok(space)
    }

    pub fn manifest(&self) -> AppResult<SpaceManifest> {
        let text = fs::read_to_string(self.root.join(SPACE_FILE))?;
        serde_json::from_str(&text)
            .map_err(|error| AppError::new(format!("Le fichier {SPACE_FILE} de l’espace de travail est illisible : {error}")))
    }

    pub fn write_manifest(&self, manifest: &SpaceManifest) -> AppResult<()> {
        write_json(&self.root.join(SPACE_FILE), manifest)
    }

    pub fn module(&self, id: &str) -> AppResult<ModuleManifest> {
        check_id("module", id)?;
        let path = self.module_dir(id).join(MODULE_FILE);
        // Tel qu’écrit : ce que le dossier, le verrou et le skill y ajoutent se relit à chaque fois.
        let read = MANIFESTS.read(&path, |text| {
            serde_json::from_str::<ModuleManifest>(text)
                .map_err(|error| Unread::Broken(AppError::new(format!("Le manifeste du module « {id} » est illisible : {error}"))))
        });
        let mut manifest = match read {
            Ok(manifest) => ModuleManifest::clone(&manifest),
            Err(Unread::Missing) => return Err(AppError::new(format!("Le module « {id} » n’existe pas."))),
            Err(Unread::Broken(error)) => return Err(error),
        };
        // Le dossier fait foi : un manifeste recopié à la main ne peut pas usurper un autre module.
        manifest.id = id.to_string();
        if manifest.origin.is_some() || !manifest.published.is_empty() {
            // Ancien format : l’origine et les publications passent dans `alfred.lock.json`. L’ouverture de l’espace
            // l’a d’ordinaire déjà fait, avec le contenu du marketplace pour référence (`marketplace::migrate_space`).
            if let Err(error) = crate::module_lock::migrate_module(&self.root, id, &|_, _| None) {
                log::warn!("module « {id} » : origin et published non migrés ({})", error.message);
            }
        }
        if let Some(entry) = crate::module_lock::entry(&self.root, id) {
            manifest.origin = entry.origin.or(manifest.origin);
            if !entry.published.is_empty() {
                manifest.published = entry.published;
            }
        }
        crate::skill_modules::merge(&self.root, &mut manifest);
        Ok(manifest)
    }

    /// Écrit `module.json` (sans origine ni publications) ; une origine ou une publication portée par le manifeste et
    /// inconnue du fichier verrouillé y est inscrite.
    pub fn write_module(&self, manifest: &ModuleManifest) -> AppResult<()> {
        check_id("module", &manifest.id)?;
        let dir = self.module_dir(&manifest.id);
        fs::create_dir_all(dir.join("pages"))?;
        // Ce qu’un skill ajoute en mémoire ne s’écrit pas : il reste dans `alfred.skill.json`.
        write_json(&dir.join(MODULE_FILE), crate::skill_modules::stripped(manifest).as_ref())?;
        if manifest.origin.is_some() || !manifest.published.is_empty() {
            crate::module_lock::record(&self.root, &manifest.id, manifest.origin.as_ref(), &manifest.published)?;
        }
        Ok(())
    }

    pub(crate) fn writable_module(&self, id: &str) -> AppResult<ModuleManifest> {
        let manifest = self.module(id)?;
        if manifest.read_only() {
            return Err(AppError::new(imported_refusal(&manifest)));
        }
        Ok(manifest)
    }

    pub(crate) fn unique_module_id(&self, wanted: &str) -> String {
        let existing: BTreeSet<String> = self.module_ids().into_iter().collect();
        if !existing.contains(wanted) {
            return wanted.to_string();
        }
        (2..).map(|index| format!("{wanted}-{index}")).find(|id| !existing.contains(id)).unwrap_or_default()
    }

    /// Module local où ranger ce qu’on ajoute à un module en lecture seule.
    pub(super) fn companion_module(&self, owner: &ModuleManifest) -> AppResult<ModuleManifest> {
        let id = format!("{}-ajouts", owner.id);
        if let Ok(existing) = self.module(&id) {
            return Ok(existing);
        }
        let manifest = ModuleManifest {
            id,
            name: format!("{} (ajouts)", owner.name),
            version: "0.1.0".to_string(),
            description: format!("Pages ajoutées localement au module {}.", owner.name),
            ..ModuleManifest::default()
        };
        self.write_module(&manifest)?;
        Ok(manifest)
    }
}
