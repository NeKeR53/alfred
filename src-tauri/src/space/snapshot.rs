//! Calculer la vue de l’espace : modules, menu, pages, fonctions et problèmes.

use super::*;

/// Empreinte du code d’un module : chemin, taille et date de chaque fichier, dossiers cachés exceptés. Un fichier
/// écrit, ajouté ou retiré la change ; les données (base, fichiers déposés) sont rangées ailleurs et n’y entrent pas.
/// Résumé de chaque module pour l’interface ; `code` donne l’empreinte du code d’un module.
fn summaries(modules: &[ModuleManifest], hidden: &dyn Fn(&str) -> bool, code: impl Fn(&str) -> String) -> Vec<ModuleSummary> {
    modules
        .iter()
        .map(|module| ModuleSummary {
            id: module.id.clone(),
            name: module.name.clone(),
            version: module.version.clone(),
            description: module.description.clone(),
            read_only: module.read_only(),
            origin: module.origin.clone(),
            published: module.published.clone(),
            hidden: hidden(&module.id),
            requires: module.requires.clone(),
            required_by: modules
                .iter()
                .filter(|other| other.requires_module(&module.id))
                .map(|other| other.id.clone())
                .collect(),
            pages: module.pages.len(),
            functions: module.functions.len(),
            clients: module.clients.clone(),
            skills: module.skill.iter().chain(&module.skills).cloned().collect(),
            webhooks: module.webhooks.clone(),
            schedules: module.schedules.clone(),
            setup: module.setup.clone(),
            sync: module.sync.tables.clone(),
            agent: (!module.agent.is_empty()).then(|| module.agent.clone()),
            memory: module.memory.clone(),
            code: code(&module.id),
        })
        .collect()
}

pub fn code_fingerprint(dir: &Path) -> String {
    code_fingerprint_without(dir, &[])
}

/// Empreinte du code d’un module sans les fichiers `skipped` (chemins complets).
pub fn code_fingerprint_without(dir: &Path, skipped: &[PathBuf]) -> String {
    use std::hash::{Hash, Hasher};
    fn walk(dir: &Path, base: &Path, skipped: &[PathBuf], hasher: &mut std::collections::hash_map::DefaultHasher) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if skipped.contains(&path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            path.strip_prefix(base).unwrap_or(&path).hash(hasher);
            if meta.is_dir() {
                walk(&path, base, skipped, hasher);
                continue;
            }
            meta.len().hash(hasher);
            if let Ok(modified) = meta.modified() {
                modified.hash(hasher);
            }
        }
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    walk(dir, dir, skipped, &mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Clé du réglage d’affichage d’un module dans `layout.overrides`.
pub fn module_key(module: &str) -> String {
    format!("module:{module}")
}

/// Dépendances qui ne tiennent pas : module requis absent ou trop ancien, dépendance à soi-même, cycle.
fn dependency_problems(modules: &[ModuleManifest]) -> Vec<Problem> {
    let find = |id: &str| modules.iter().find(|module| module.id == id);
    let mut problems = Vec::new();
    for module in modules {
        for requirement in &module.requires {
            let message = if requirement.module == module.id {
                Some("Le module ne peut pas dépendre de lui-même.".to_string())
            } else if !valid_id(&requirement.module) {
                Some(format!("Dépendance invalide : « {} » n’est pas un identifiant de module.", requirement.module))
            } else {
                match find(&requirement.module) {
                    None => Some(format!(
                        "Le module dépend de {}, absent de l’espace de travail : l’installer ou retirer la dépendance de `requires`.",
                        requirement.describe()
                    )),
                    Some(required) if !requirement.accepts(&required.version) => Some(format!(
                        "Le module dépend de {}, mais la version présente est la v{} : le mettre à jour.",
                        requirement.describe(),
                        required.version
                    )),
                    Some(_) => None,
                }
            };
            if let Some(message) = message {
                problems.push(Problem { module: module.id.clone(), message });
            }
        }
        if let Some(path) = cycle_through(modules, &module.id) {
            problems.push(Problem {
                module: module.id.clone(),
                message: format!("Dépendances en boucle : {}. Retirer l’une d’elles de `requires`.", path.join(" → ")),
            });
        }
    }
    problems
}

/// Chemin de dépendances qui part de `start` et y revient, s’il existe (`start` exclu des dépendances directes
/// vers lui-même, signalées à part).
fn cycle_through(modules: &[ModuleManifest], start: &str) -> Option<Vec<String>> {
    fn walk(modules: &[ModuleManifest], start: &str, current: &str, path: &mut Vec<String>, seen: &mut BTreeSet<String>) -> bool {
        let Some(module) = modules.iter().find(|module| module.id == current) else { return false };
        for requirement in &module.requires {
            let next = requirement.module.as_str();
            if next == current {
                continue;
            }
            if next == start {
                path.push(next.to_string());
                return true;
            }
            if seen.insert(next.to_string()) {
                path.push(next.to_string());
                if walk(modules, start, next, path, seen) {
                    return true;
                }
                path.pop();
            }
        }
        false
    }
    let mut path = vec![start.to_string()];
    let mut seen = BTreeSet::new();
    walk(modules, start, start, &mut path, &mut seen).then_some(path)
}

/// Rend absolue une référence de section écrite sans son module.
fn qualify(placement: &Placement, module: &str) -> Placement {
    match placement {
        Placement::Tab { section } if !section.contains('/') => {
            Placement::Tab { section: format!("{module}/{section}") }
        }
        other => other.clone(),
    }
}

/// Classe `items` selon `order` ; ce qui n’y figure pas garde son ordre d’origine, à la suite.
fn order_by<T>(items: &mut [T], order: &[String], key: impl Fn(&T) -> &str) {
    items.sort_by_key(|item| order.iter().position(|id| id == key(item)).unwrap_or(usize::MAX));
}

/// Classe d’après sa propre clé, sinon d’après celle de l’élément dont il est la copie.
fn order_by_either<T>(items: &mut [T], order: &[String], key: impl Fn(&T) -> (&str, Option<&str>)) {
    let rank = |item: &T| {
        let (own, base) = key(item);
        order
            .iter()
            .position(|id| id == own)
            .or_else(|| base.and_then(|base| order.iter().position(|id| id == base)))
            .unwrap_or(usize::MAX)
    };
    items.sort_by_key(|item| rank(item));
}

/// Copie d’une page pour une instance : sa référence et celle de son panneau prennent `@instance`, et ses propres
/// réglages d’affichage s’ajoutent à ceux de la page déclarée.
fn page_for_instance(page: &ResolvedPage, instance: &str, overrides: &BTreeMap<String, Override>) -> ResolvedPage {
    let reference = format!("{}@{instance}", page.reference);
    let own = overrides.get(&format!("page:{reference}"));
    let mut copy = page.clone();
    copy.title = own.and_then(|o| o.label.clone()).unwrap_or_else(|| page.title.clone());
    copy.icon = own.and_then(|o| o.icon.clone()).or_else(|| page.icon.clone());
    copy.hidden = page.hidden || own.is_some_and(|o| o.hidden);
    copy.panel = page.panel.as_ref().map(|panel| Box::new(page_for_instance(panel, instance, overrides)));
    copy.instance = Some(instance.to_string());
    copy.reference = reference;
    copy
}

impl Space {
    /// Répète pour chaque instance d’un client les pages qui sont pour ses comptes : celles d’une section par
    /// instance, ou qui le déclarent elles-mêmes. Chaque compte a sa copie de la section, avec les seules pages que
    /// l’utilisateur lui a ajoutées ; les autres pages de la section restent dans la section d’origine. Sans
    /// instance (ou sans client), la section reste seule et dit quoi faire.
    pub(crate) fn expand_instances(
        &self,
        sections: Vec<ResolvedSection>,
        manifest: &SpaceManifest,
        problems: &mut Vec<Problem>,
    ) -> (Vec<ResolvedSection>, Vec<AccountPage>, BTreeMap<String, Vec<String>>) {
        let overrides = &manifest.layout.overrides;
        let mut expanded = Vec::new();
        let mut account_pages = Vec::new();
        let mut accounts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for mut section in sections {
            // Une section par instance rend chacune de ses pages pour chaque compte.
            if let Some(need) = &section.per_instance {
                for page in &mut section.pages {
                    page.per_instance.get_or_insert_with(|| need.clone());
                }
            }
            let Some(need) = section
                .per_instance
                .clone()
                .or_else(|| section.pages.iter().find_map(|page| page.per_instance.clone()))
            else {
                expanded.push(section);
                continue;
            };
            // Une section ne se répète que pour un seul client : une page qui en suit un autre y reste commune.
            for page in &mut section.pages {
                if page.per_instance.as_ref().is_some_and(|other| other != &need) {
                    problems.push(Problem {
                        module: page.module.clone(),
                        message: format!(
                            "La page « {} » est pour « {} », mais sa section « {} » se répète pour « {need} » : elle reste commune à tous les comptes. La ranger dans une autre section.",
                            page.reference,
                            page.per_instance.as_deref().unwrap_or_default(),
                            section.id
                        ),
                    });
                    page.per_instance = None;
                }
            }
            let declared = self
                .module(&section.module)
                .is_ok_and(|module| need.contains('/') || module.clients.iter().any(|client| client.id == need));
            if !declared {
                let what = if section.per_instance.is_some() { "La section" } else { "Une page de la section" };
                problems.push(Problem {
                    module: section.module.clone(),
                    message: format!(
                        "{what} « {} » suit les instances de « {need} », que le module ne déclare pas dans `clients`.",
                        section.id
                    ),
                });
            }
            let client = crate::clients::client_for(self, &section.module, &need);
            for page in section.pages.iter().filter(|page| page.per_instance.is_some()) {
                account_pages.push(AccountPage {
                    reference: page.reference.clone(),
                    module: page.module.clone(),
                    title: page.title.clone(),
                    section: section.label.clone(),
                    need: need.clone(),
                    client: client.as_ref().ok().map(|client| client.id.clone()),
                });
            }
            match client {
                Ok(client) if !client.instances.is_empty() && section.instances_as == InstancesAs::Tabs => {
                    // Une seule section : chaque page ajoutée à un compte y devient un onglet, nommé d’après le compte.
                    let added: Vec<Vec<&ResolvedPage>> = client
                        .instances
                        .iter()
                        .map(|instance| {
                            let key = account_key(&client.id, &instance.id);
                            let chosen: Vec<&ResolvedPage> = section
                                .pages
                                .iter()
                                .filter(|page| page.per_instance.is_some())
                                .filter(|page| match &manifest.account_pages {
                                    None => true,
                                    Some(chosen) => {
                                        chosen.get(&key).is_some_and(|pages| pages.contains(&page.reference))
                                    }
                                })
                                .collect();
                            accounts.entry(key).or_default().extend(chosen.iter().map(|page| page.reference.clone()));
                            chosen
                        })
                        .collect();
                    let mut pages = Vec::new();
                    for page in &section.pages {
                        if page.per_instance.is_none() {
                            pages.push(page.clone());
                            continue;
                        }
                        for (instance, chosen) in client.instances.iter().zip(&added) {
                            if !chosen.iter().any(|candidate| candidate.reference == page.reference) {
                                continue;
                            }
                            let mut copy = page_for_instance(page, &instance.id, overrides);
                            let renamed = overrides.get(&format!("page:{}", copy.reference)).is_some_and(|o| o.label.is_some());
                            if !renamed {
                                copy.title = if chosen.len() > 1 {
                                    format!("{} — {}", copy.title, instance.display_label())
                                } else {
                                    instance.display_label().to_string()
                                };
                            }
                            pages.push(copy);
                        }
                    }
                    // Aucun compte n’a de page ni la section de page commune : elle n’a pas d’entrée.
                    if !pages.is_empty() {
                        expanded.push(ResolvedSection { pages, per_instance: Some(need.clone()), ..section });
                    }
                }
                Ok(client) if !client.instances.is_empty() => {
                    let (own, shared): (Vec<ResolvedPage>, Vec<ResolvedPage>) =
                        section.pages.iter().cloned().partition(|page| page.per_instance.is_some());
                    // Les pages communes restent dans la section d’origine, qui ne suit plus d’instance.
                    if !shared.is_empty() {
                        expanded.push(ResolvedSection { pages: shared, per_instance: None, ..section.clone() });
                    }
                    for instance in &client.instances {
                        let key = account_key(&client.id, &instance.id);
                        // Espace d’avant le choix par compte : chaque compte montre toutes ses pages.
                        let added = |page: &ResolvedPage| match &manifest.account_pages {
                            None => true,
                            Some(chosen) => chosen.get(&key).is_some_and(|pages| pages.contains(&page.reference)),
                        };
                        let pages: Vec<ResolvedPage> = own
                            .iter()
                            .filter(|page| added(page))
                            .map(|page| page_for_instance(page, &instance.id, overrides))
                            .collect();
                        accounts
                            .entry(key.clone())
                            .or_default()
                            .extend(own.iter().filter(|page| added(page)).map(|page| page.reference.clone()));
                        // Aucune page ajoutée à ce compte : il n’a pas d’entrée dans cette section.
                        if pages.is_empty() {
                            continue;
                        }
                        let id = format!("{}@{}", section.id, instance.id);
                        let own = overrides.get(&format!("section:{id}"));
                        let mut copy = section.clone();
                        copy.label = own
                            .and_then(|o| o.label.clone())
                            .unwrap_or_else(|| format!("{} — {}", section.label, instance.display_label()));
                        if let Some(icon) = own.and_then(|o| o.icon.clone()) {
                            // L’utilisateur a choisi une icône Lucide pour cette copie : elle prend le pas sur l’image.
                            copy.icon_url = None;
                            copy.icon = Some(icon);
                        }
                        copy.color = own.and_then(|o| o.color.clone()).or_else(|| section.color.clone());
                        copy.hidden = section.hidden || own.is_some_and(|o| o.hidden);
                        copy.pages = pages;
                        copy.per_instance = Some(need.clone());
                        copy.instance = Some(instance.id.clone());
                        copy.instance_of = Some(section.id.clone());
                        copy.id = id;
                        expanded.push(copy);
                    }
                }
                Ok(client) => expanded.push(ResolvedSection {
                    waiting: Some(format!(
                        "Le service « {} » n’a encore aucun compte. En ajouter un dans Réglages › Comptes : ces pages apparaîtront pour chaque compte.",
                        client.label
                    )),
                    ..section
                }),
                Err(error) => expanded.push(ResolvedSection { waiting: Some(error.message), ..section }),
            }
        }
        // Chaque compte d’un client qui a des pages par compte figure, même sans page ajoutée.
        for page in &account_pages {
            if let Some(client) = page.client.as_deref() {
                if let Ok(Some(def)) = crate::clients::load(self, client) {
                    for instance in &def.instances {
                        accounts.entry(account_key(client, &instance.id)).or_default();
                    }
                }
            }
        }
        (expanded, account_pages, accounts)
    }

    /// Calcule la navigation affichée et l’état de compilation de chaque page et fonction.
    /// Les modules seuls, comme `snapshot().modules`, sans résoudre les pages ni lire leur code : pour la liste des
    /// modules (`modules.overview`), qui n’a besoin ni des pages ni de l’empreinte du code (`code` reste vide).
    /// Rend aussi les manifestes lus, pour ne pas relire chaque module ensuite.
    pub fn module_summaries(&self) -> AppResult<(Vec<ModuleSummary>, Vec<ModuleManifest>)> {
        let manifest = self.manifest()?;
        let modules: Vec<ModuleManifest> = self.module_ids().iter().filter_map(|id| self.module(id).ok()).collect();
        let module_hidden =
            |module: &str| manifest.layout.overrides.get(&module_key(module)).is_some_and(|o| o.hidden);
        Ok((summaries(&modules, &module_hidden, |_| String::new()), modules))
    }

    pub fn snapshot(&self) -> AppResult<Snapshot> {
        self.snapshot_with(&|_, _| Vec::new())
    }

    /// La vue, avec les problèmes que l’appelant trouve à chaque module (le partage en équipe : `team_sync::problems`).
    pub fn snapshot_with(&self, more: &dyn Fn(&Space, &ModuleManifest) -> Vec<String>) -> AppResult<Snapshot> {
        let mut manifest = self.manifest()?;
        let mut problems = Vec::new();
        let mut modules = Vec::new();
        for id in self.module_ids() {
            match self.module(&id) {
                Ok(module) => modules.push(module),
                Err(error) => problems.push(Problem { module: id, message: error.message }),
            }
        }

        problems.extend(dependency_problems(&modules));
        for module in &modules {
            for message in crate::ai_providers::manifest_problems(module) {
                problems.push(Problem { module: module.id.clone(), message });
            }
            for message in crate::python::env::problems(module) {
                problems.push(Problem { module: module.id.clone(), message });
            }
            for message in crate::skill_modules::problems(module) {
                problems.push(Problem { module: module.id.clone(), message });
            }
            let from_skill = |tool: &String| module.skill_link.as_ref().is_some_and(|link| link.cli.contains(tool));
            for (tool, decl) in module.cli.iter().filter(|(tool, _)| !from_skill(tool)) {
                for message in crate::module_cli::declaration_problems("module.json", tool, decl, &module.clients) {
                    problems.push(Problem { module: module.id.clone(), message });
                }
            }
            for message in crate::module_agent::problems(module) {
                problems.push(Problem { module: module.id.clone(), message });
            }
        }
        for module in &modules {
            for message in more(self, module) {
                problems.push(Problem { module: module.id.clone(), message });
            }
        }
        let hidden_modules: BTreeSet<String> = modules
            .iter()
            .filter(|module| manifest.layout.overrides.get(&module_key(&module.id)).is_some_and(|o| o.hidden))
            .map(|module| module.id.clone())
            .collect();
        let module_hidden = |module: &str| hidden_modules.contains(module);
        let page_override = |reference: &str| manifest.layout.overrides.get(&format!("page:{reference}"));
        let mut pages: Vec<(ResolvedPage, Placement)> = Vec::new();
        let libraries = |module: &str| crate::libraries::entries(&self.module_dir(module));
        for module in &modules {
            for page in &module.pages {
                let reference = format!("{}/{}", module.id, page.id);
                let overridden = page_override(&reference);
                let file = self.page_file(&module.id, &page.id);
                let (missing, errors) = match fs::read_to_string(&file) {
                    // Page agent : pas de TSX ; sa déclaration se vérifie à la place.
                    _ if page.agent.is_some() => {
                        let exists = |owner: &str, name: &str| {
                            modules.iter().any(|other| other.id == owner && other.functions.iter().any(|function| function.id == name))
                        };
                        let found = crate::agent_pages::problems(module, page, &exists);
                        (false, found.into_iter().map(|message| Diagnostic { message, line: None, column: None }).collect())
                    }
                    Ok(source) => (false, transpile::errors_in(&source, "page.tsx", 1, &libraries(&module.id))),
                    Err(_) => (true, Vec::new()),
                };
                let placement = overridden
                    .and_then(|overridden| overridden.placement.clone())
                    .unwrap_or_else(|| qualify(&page.placement, &module.id));
                let resolved = ResolvedPage {
                    module: module.id.clone(),
                    id: page.id.clone(),
                    title: overridden.and_then(|o| o.label.clone()).unwrap_or_else(|| page.title.clone()),
                    icon: overridden.and_then(|o| o.icon.clone()).or_else(|| page.icon.clone()),
                    description: page.description.clone(),
                    hidden: overridden.is_some_and(|o| o.hidden) || module_hidden(&module.id),
                    read_only: module.read_only(),
                    missing,
                    errors,
                    uses: page.uses.clone(),
                    panel: None,
                    panel_role: None,
                    instance: None,
                    per_instance: page.per_instance.clone().filter(|need| !need.trim().is_empty()),
                    template: reference.clone(),
                    accounts: BTreeMap::new(),
                    waiting: None,
                    agent: page.agent.clone(),
                    reference,
                };
                pages.push((resolved, placement));
            }
        }

        // Les panneaux se rattachent à leur page avant le classement des onglets.
        let panels: Vec<(String, ResolvedPage)> = pages
            .iter()
            .filter_map(|(page, placement)| match placement {
                Placement::Panel { page: host, role } => {
                    Some((host.clone(), ResolvedPage { panel_role: Some(*role), ..page.clone() }))
                }
                _ => None,
            })
            .collect();
        for (host, panel) in panels {
            match pages.iter_mut().find(|(page, _)| page.reference == host) {
                Some((page, _)) if page.panel.is_none() => page.panel = Some(Box::new(panel)),
                Some(_) => problems.push(Problem {
                    module: panel.module.clone(),
                    message: format!("La page « {host} » a plusieurs panneaux ; « {} » est ignoré.", panel.reference),
                }),
                None => problems.push(Problem {
                    module: panel.module.clone(),
                    message: format!("Le panneau « {} » vise une page absente : « {host} ».", panel.reference),
                }),
            }
        }

        let mut sections: Vec<ResolvedSection> = Vec::new();
        for module in &modules {
            for section in &module.sections {
                let id = format!("{}/{}", module.id, section.id);
                let overridden = manifest.layout.overrides.get(&format!("section:{id}"));
                let icon = overridden.and_then(|o| o.icon.clone()).or_else(|| section.icon.clone());
                let icon_url = match icon.as_deref().filter(|icon| crate::section_icons::is_image(icon)) {
                    Some(image) => match crate::section_icons::data_url(&self.module_dir(&module.id), image) {
                        Ok(url) => Some(url),
                        Err(reason) => {
                            problems.push(Problem {
                                module: module.id.clone(),
                                message: format!(
                                    "Icône de la section « {id} » : {reason}. L’icône par défaut s’affiche à sa place ; reposer le logo avec `set_section_icon`, ou mettre un nom d’icône Lucide."
                                ),
                            });
                            None
                        }
                    },
                    None => None,
                };
                sections.push(ResolvedSection {
                    module: module.id.clone(),
                    label: overridden.and_then(|o| o.label.clone()).unwrap_or_else(|| section.label.clone()),
                    icon,
                    icon_url,
                    color: overridden.and_then(|o| o.color.clone()).or_else(|| section.color.clone()),
                    hidden: overridden.is_some_and(|o| o.hidden) || module_hidden(&module.id),
                    pages: Vec::new(),
                    per_instance: section.per_instance.clone().filter(|need| !need.trim().is_empty()),
                    instances_as: section.instances_as,
                    instance: None,
                    instance_of: None,
                    waiting: None,
                    id,
                });
            }
        }

        let mut settings_pages = Vec::new();
        let mut conversation_views = Vec::new();
        for (page, placement) in &pages {
            match placement {
                Placement::Tab { section } => match sections.iter_mut().find(|candidate| &candidate.id == section) {
                    Some(target) => target.pages.push(page.clone()),
                    None => problems.push(Problem {
                        module: page.module.clone(),
                        message: format!("La page « {} » vise une section absente : « {section} ».", page.reference),
                    }),
                },
                Placement::Settings => settings_pages.push(page.clone()),
                Placement::Conversation => conversation_views.push(page.clone()),
                Placement::Panel { .. } => {}
            }
        }

        // Une section par instance donne son besoin à ses pages : ce sont des modèles qui montrent un compte.
        for section in &mut sections {
            if let Some(need) = &section.per_instance {
                for page in &mut section.pages {
                    page.per_instance.get_or_insert_with(|| need.clone());
                }
            }
        }
        let hidden_by_default: BTreeSet<String> = modules
            .iter()
            .flat_map(|module| {
                let hidden = module.sections.iter().filter(|section| section.hidden_by_default);
                hidden.map(|section| format!("{}/{}", module.id, section.id))
            })
            .collect();
        let (templates, section_templates) = crate::menu::templates(&sections, &hidden_by_default);
        let mut compatible_clients = BTreeMap::new();
        for template in &templates {
            for need in &template.needs {
                let key = if need.contains('/') { need.clone() } else { format!("{}/{need}", template.module) };
                compatible_clients.entry(key).or_insert_with(|| {
                    crate::menu::compatible_clients(self, &template.module, need).into_iter().map(|client| client.id).collect()
                });
            }
        }
        let pending = self.effective_menu(&manifest, &sections, &hidden_by_default, &mut problems);
        // Une page qui arrive hors du menu : masquée dans la vue tout de suite, dans `alfred.json` avec le menu.
        for id in &pending.hidden {
            crate::menu::hide_section(&mut manifest, id);
            if let Some(section) = sections.iter_mut().find(|section| &section.id == id) {
                section.hidden = true;
            }
        }
        let menu = pending.menu.clone();
        let pending_menu = (manifest.layout.menu.as_ref() != Some(&menu)
            || manifest.layout.menu_templates != pending.known)
            .then_some(pending);
        let template_pages: Vec<ResolvedPage> =
            sections.iter().flat_map(|section| section.pages.iter().cloned()).collect();
        let elsewhere: BTreeSet<String> = pages.iter().map(|(page, _)| page.reference.clone()).collect();
        let resolved = self.resolve_menu(&menu, &sections, &template_pages, &elsewhere, &manifest, &mut problems);
        let mut sections = resolved.sections;
        // Ordre par défaut : celui des modules (leurs dossiers), puis celui du menu ; le layout passe ensuite devant.
        let module_order = self.module_ids();
        sections.sort_by_key(|section| {
            module_order.iter().position(|module| module == &section.module).unwrap_or(usize::MAX)
        });
        // Une copie par instance prend la place de sa section tant que l’utilisateur ne l’a pas rangée elle-même.
        order_by_either(&mut sections, &manifest.layout.sections, |section| {
            (section.id.as_str(), section.instance_of.as_deref())
        });
        for section in &mut sections {
            let order = manifest
                .layout
                .tabs
                .get(&section.id)
                .or_else(|| section.instance_of.as_ref().and_then(|base| manifest.layout.tabs.get(base)));
            if let Some(order) = order {
                order_by_either(&mut section.pages, order, |page| {
                    (page.reference.as_str(), page.reference.split_once('@').map(|(base, _)| base))
                });
            }
        }
        order_by(&mut settings_pages, &manifest.layout.settings, |page| page.reference.as_str());

        let mut functions = Vec::new();
        for module in &modules {
            for function in &module.functions {
                let file = self.function_path(&module.id, function);
                let (missing, mut errors) = match fs::read_to_string(&file) {
                    Ok(_) if function.runtime.is_script() => (false, Vec::new()),
                    Ok(source) => (false, transpile::errors_in(&source, "function.ts", 1, &libraries(&module.id))),
                    Err(_) => (true, Vec::new()),
                };
                if let Some(message) = crate::scripts::availability(function.runtime) {
                    errors.push(Diagnostic { message, line: None, column: None });
                }
                functions.push(ResolvedFunction {
                    reference: format!("{}/{}", module.id, function.id),
                    module: module.id.clone(),
                    id: function.id.clone(),
                    description: function.description.clone(),
                    input: function.input.clone(),
                    output: function.output.clone(),
                    tool: function.tool,
                    missing,
                    errors,
                    uses: function.uses.clone(),
                    runtime: function.runtime,
                    effect: function.effect,
                    draft: function.makes_draft(),
                    state: function.state.clone(),
                    entity: function.entity.clone(),
                    param: function.param.clone(),
                    tests: function.tests.clone(),
                    examples: function.examples.len(),
                    kept: None,
                    skill: module
                        .skill_link
                        .as_ref()
                        .filter(|link| link.files.contains_key(&function.id))
                        .and(module.skill.clone()),
                });
            }
        }

        // Sections créées par un module encore là : celles d’un module disparu attendent qu’il revienne.
        let created_sections: Vec<crate::menu_sections::CreatedSection> = manifest
            .created_sections
            .iter()
            .filter(|section| modules.iter().any(|module| module.id == section.module))
            .cloned()
            .collect();
        Ok(Snapshot {
            created_sections,
            path: self.root.to_string_lossy().to_string(),
            name: manifest.name,
            accent: manifest.accent,
            sections,
            settings_pages,
            conversation_views,
            modules: summaries(&modules, &module_hidden, |id| code_fingerprint(&self.module_dir(id))),
            functions,
            bindings: manifest.bindings,
            problems,
            // Les pages de l’utilisateur ne passent pas par le layout de la coquille : elle les lit dans `sections`.
            layout: Layout { menu: None, menu_templates: Vec::new(), ..manifest.layout },
            examples: Vec::new(),
            templates,
            section_templates,
            account_usage: resolved.usage,
            compatible_clients,
            pending_menu,
        })
    }
}
