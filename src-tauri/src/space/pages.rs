//! Ajouter, retirer, masquer et habiller les pages.

use super::*;

/// Emplacement demandé pour une nouvelle page.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlaceTarget {
    /// Nouvelle entrée du menu de gauche : crée un module local et sa section.
    Menu {
        label: String,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default, rename = "hiddenByDefault", skip_serializing_if = "std::ops::Not::not")]
        hidden_by_default: bool,
    },
    Tab { section: String },
    Panel {
        page: String,
        #[serde(default)]
        role: PanelRole,
    },
    Settings,
    /// Vue de conversation du module `module` de `place_page` : ouverte par l’agent à droite d’une conversation.
    Conversation,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedPage {
    pub module: String,
    pub page: String,
    pub reference: String,
    /// Chemin absolu du fichier que l’agent doit écrire.
    pub file: String,
    pub module_dir: String,
}

impl Space {
    /// Enregistre une page à l’emplacement demandé et renvoie le fichier à écrire. Le rangement par module suit
    /// l’emplacement : une entrée de menu crée un module (ou, avec `module_hint`, s’ajoute à ce module), un onglet
    /// ou un panneau rejoint le module de sa cible.
    pub fn place_page(
        &self,
        title: &str,
        icon: Option<String>,
        description: &str,
        target: &PlaceTarget,
        module_hint: Option<&str>,
    ) -> AppResult<PlacedPage> {
        let title = title.trim();
        if title.is_empty() {
            return Err(AppError::new("La page doit avoir un titre."));
        }
        let (mut module, placement) = match target {
            PlaceTarget::Menu { label, icon: section_icon, color, hidden_by_default } => {
                let label = if label.trim().is_empty() { title } else { label.trim() };
                let section = |id: String| SectionDecl {
                    id,
                    label: label.to_string(),
                    icon: section_icon.clone(),
                    color: color.clone(),
                    per_instance: None,
                    instances_as: InstancesAs::Sections,
                    hidden_by_default: *hidden_by_default,
                };
                match module_hint {
                    // Une entrée du menu dans un module donné (celui d’un skill) : une section de plus, à lui.
                    Some(id) => {
                        let mut module = self.writable_module(id)?;
                        let base = if module.sections.is_empty() { "principal".to_string() } else { slug(label) };
                        let section_id = (1..)
                            .map(|index| if index == 1 { base.clone() } else { format!("{base}-{index}") })
                            .find(|candidate| !module.sections.iter().any(|declared| &declared.id == candidate))
                            .unwrap_or_default();
                        module.sections.push(section(section_id.clone()));
                        (module, Placement::Tab { section: section_id })
                    }
                    None => {
                        let module = ModuleManifest {
                            id: self.unique_module_id(&slug(label)),
                            name: label.to_string(),
                            version: "0.1.0".to_string(),
                            sections: vec![section("principal".to_string())],
                            ..ModuleManifest::default()
                        };
                        (module, Placement::Tab { section: "principal".to_string() })
                    }
                }
            }
            PlaceTarget::Tab { section } => {
                let (owner_id, section_id) = section
                    .split_once('/')
                    .ok_or_else(|| AppError::new("La section doit être désignée par « module/section »."))?;
                let owner = self.module(owner_id)?;
                if !owner.sections.iter().any(|declared| declared.id == section_id) {
                    return Err(AppError::new(format!("La section « {section} » n’existe pas.")));
                }
                if owner.read_only() {
                    (self.companion_module(&owner)?, Placement::Tab { section: section.clone() })
                } else {
                    (owner, Placement::Tab { section: section_id.to_string() })
                }
            }
            PlaceTarget::Panel { page, role } => {
                let (owner_id, page_id) = page
                    .split_once('/')
                    .ok_or_else(|| AppError::new("La page hôte doit être désignée par « module/page »."))?;
                let owner = self.module(owner_id)?;
                if !owner.pages.iter().any(|declared| declared.id == page_id) {
                    return Err(AppError::new(format!("La page « {page} » n’existe pas.")));
                }
                if self.panel_of(page)?.is_some() {
                    return Err(AppError::new(format!(
                        "La page « {page} » a déjà un panneau de droite. Le supprimer ou le modifier plutôt que d’en créer un second."
                    )));
                }
                let module = if owner.read_only() { self.companion_module(&owner)? } else { owner };
                (module, Placement::Panel { page: page.clone(), role: *role })
            }
            PlaceTarget::Settings => {
                let module = match module_hint {
                    Some(id) => self.writable_module(id)?,
                    None => {
                        let id = self.unique_module_id(&slug(title));
                        ModuleManifest {
                            id,
                            name: title.to_string(),
                            version: "0.1.0".to_string(),
                            ..ModuleManifest::default()
                        }
                    }
                };
                (module, Placement::Settings)
            }
            PlaceTarget::Conversation => {
                let id = module_hint.ok_or_else(|| {
                    AppError::new("Une vue de conversation appartient à un module : indique `module`.")
                })?;
                (self.writable_module(id)?, Placement::Conversation)
            }
        };

        let base = slug(title);
        let page_id = (1..)
            .map(|index| if index == 1 { base.clone() } else { format!("{base}-{index}") })
            .find(|id| !module.pages.iter().any(|page| &page.id == id))
            .unwrap_or_default();
        module.pages.push(PageDecl {
            id: page_id.clone(),
            title: title.to_string(),
            icon,
            description: description.trim().to_string(),
            placement,
            uses: Uses::default(),
            per_instance: None,
            agent: None,
        });
        self.write_module(&module)?;
        Ok(PlacedPage {
            reference: format!("{}/{page_id}", module.id),
            file: self.page_file(&module.id, &page_id).to_string_lossy().to_string(),
            module_dir: self.module_dir(&module.id).to_string_lossy().to_string(),
            module: module.id,
            page: page_id,
        })
    }

    /// Fait d’une page une page agent (`agent_pages.rs`).
    pub fn set_page_agent(&self, reference: &str, agent: crate::agent_pages::AgentPageDecl) -> AppResult<()> {
        let (module_id, page_id) =
            reference.split_once('/').ok_or_else(|| AppError::new("Page désignée par « module/page » attendue."))?;
        let mut module = self.writable_module(module_id)?;
        let page = module
            .pages
            .iter_mut()
            .find(|page| page.id == page_id)
            .ok_or_else(|| AppError::new(format!("La page « {reference} » n’existe pas.")))?;
        page.agent = Some(agent);
        self.write_module(&module)
    }

    fn panel_of(&self, page_reference: &str) -> AppResult<Option<String>> {
        for id in self.module_ids() {
            let Ok(module) = self.module(&id) else { continue };
            for page in &module.pages {
                if matches!(&page.placement, Placement::Panel { page: host, .. } if host == page_reference) {
                    return Ok(Some(format!("{id}/{}", page.id)));
                }
            }
        }
        Ok(None)
    }

    /// Supprime une page : son entrée du manifeste et son fichier. Un module resté sans page ni fonction disparaît.
    pub fn delete_page(&self, reference: &str) -> AppResult<()> {
        let (module_id, page_id) =
            reference.split_once('/').ok_or_else(|| AppError::new("Page désignée par « module/page » attendue."))?;
        let mut module = self.writable_module(module_id)?;
        let before = module.pages.len();
        module.pages.retain(|page| page.id != page_id);
        if module.pages.len() == before {
            return Err(AppError::new(format!("La page « {reference} » n’existe pas.")));
        }
        crate::best_effort::remove_file(&self.page_file(module_id, page_id));
        // Le dossier ne disparaît que s’il ne porte plus rien : ni tables, ni code partagé, ni déclarations.
        let dir = self.module_dir(module_id);
        let empty = module.pages.is_empty()
            && module.functions.is_empty()
            && module.webhooks.is_empty()
            && module.schedules.is_empty()
            && module.clients.is_empty()
            && !dir.join("migrations").exists()
            && !dir.join("lib").exists();
        if empty {
            fs::remove_dir_all(dir)?;
        } else {
            self.write_module(&module)?;
        }
        let mut manifest = self.manifest()?;
        manifest.layout.overrides.remove(&format!("page:{reference}"));
        for pages in manifest.layout.tabs.values_mut() {
            pages.retain(|page| page != reference);
        }
        manifest.layout.settings.retain(|page| page != reference);
        self.write_manifest(&manifest)
    }

    /// Modules de l’espace qui déclarent dépendre de `module`.
    pub fn dependents(&self, module: &str) -> Vec<String> {
        self.module_ids()
            .into_iter()
            .filter(|id| id != module)
            .filter(|id| self.module(id).is_ok_and(|manifest| manifest.requires_module(module)))
            .collect()
    }

    /// Masque ou réaffiche un module (`module:<id>`), une section (`section:<module>/<section>`) ou une page
    /// (`page:<module>/<page>`) dans le menu, sans rien supprimer. Renvoie la phrase qui décrit le changement, ou
    /// `None` s’il n’y avait rien à changer.
    pub fn set_visibility(&self, target: &str, hidden: bool) -> AppResult<Option<String>> {
        let (kind, reference) = target.split_once(':').ok_or_else(|| {
            AppError::new("Cible attendue : « module:<module> », « section:<module>/<section> » ou « page:<module>/<page> ».")
        })?;
        let what = match kind {
            "module" => {
                let module = self.module(reference)?;
                format!("du module {}", if module.name.is_empty() { &module.id } else { &module.name })
            }
            "section" | "page" => {
                let (module_id, id) = reference
                    .split_once('/')
                    .ok_or_else(|| AppError::new(format!("La {kind} doit être désignée par « module/{kind} ».")))?;
                let module = self.module(module_id)?;
                // `@instance` désigne la copie d’une section par instance (ou de l’une de ses pages).
                let (id, instance) = match id.split_once('@') {
                    Some((id, instance)) if valid_id(instance) => (id, Some(instance)),
                    _ => (id, None),
                };
                let label = if kind == "section" {
                    module.sections.iter().find(|section| section.id == id).map(|section| section.label.clone())
                } else {
                    module.pages.iter().find(|page| page.id == id).map(|page| page.title.clone())
                };
                let label =
                    label.ok_or_else(|| AppError::new(format!("La {kind} « {reference} » n’existe pas.")))?;
                match instance {
                    Some(instance) => format!("de la {kind} {label} pour l’instance {instance}"),
                    None => format!("de la {kind} {label}"),
                }
            }
            _ => return Err(AppError::new(format!("Type de cible inconnu : « {kind} ». Attendu : module, section ou page."))),
        };
        // Une section arrivée hors du menu (`hiddenByDefault`) peut n’être masquée que dans la vue : on l’écrit d’abord.
        if kind != "module" {
            self.persist_menu()?;
        }
        let mut manifest = self.manifest()?;
        let entry = manifest.layout.overrides.entry(target.to_string()).or_default();
        if entry.hidden == hidden {
            return Ok(None);
        }
        entry.hidden = hidden;
        if *entry == Override::default() {
            manifest.layout.overrides.remove(target);
        }
        self.write_manifest(&manifest)?;
        Ok(Some(format!("{} {what}", if hidden { "Masquage" } else { "Réaffichage" })))
    }

    /// Pose une icône image (déjà vérifiée par `section_icons::prepare`) sur une section déclarée
    /// (`module/section`) : le fichier va dans `icons/<section>.<ext>` du module, le manifeste pointe dessus,
    /// l’ancienne image de la section disparaît si plus rien ne s’en sert, et l’icône que l’utilisateur avait
    /// choisie pour cette entrée (et ses copies par instance) s’efface, pour que le logo se voie. Renvoie le
    /// chemin de l’icône dans le module et le libellé de la section.
    pub fn set_section_icon(
        &self,
        reference: &str,
        content: &[u8],
        format: crate::section_icons::Format,
    ) -> AppResult<(String, String)> {
        let (module_id, id) = reference
            .split_once('/')
            .ok_or_else(|| AppError::new("La section doit être désignée par « module/section »."))?;
        if id.contains('@') {
            return Err(AppError::new(format!(
                "« {reference} » est la copie d’une section pour une instance : poser l’icône sur la section déclarée, « {module_id}/{} ».",
                id.split('@').next().unwrap_or_default()
            )));
        }
        let mut module = self.writable_module(module_id)?;
        let section = module
            .sections
            .iter_mut()
            .find(|section| section.id == id)
            .ok_or_else(|| AppError::new(format!("La section « {reference} » n’existe pas.")))?;
        let label = section.label.clone();
        let icon = format!("{}/{id}.{}", crate::section_icons::ICONS_DIR, format.extension());
        let previous = section.icon.replace(icon.clone());
        let dir = self.module_dir(module_id);
        fs::create_dir_all(dir.join(crate::section_icons::ICONS_DIR))?;
        fs::write(dir.join(&icon), content)?;
        if let Some(previous) = previous.filter(|previous| {
            previous != &icon
                && previous.starts_with(&format!("{}/", crate::section_icons::ICONS_DIR))
                && !previous.contains("..")
        }) {
            if !module.sections.iter().any(|section| section.icon.as_deref() == Some(previous.as_str())) {
                crate::best_effort::remove_file(&dir.join(&previous));
            }
        }
        self.write_module(&module)?;
        let mut manifest = self.manifest()?;
        let key = format!("section:{reference}");
        let copies = format!("{key}@");
        let mut changed = false;
        manifest.layout.overrides.retain(|target, entry| {
            if target == &key || target.starts_with(&copies) {
                changed |= entry.icon.take().is_some();
                *entry != Override::default()
            } else {
                true
            }
        });
        if changed {
            self.write_manifest(&manifest)?;
        }
        Ok((icon, label))
    }
}
