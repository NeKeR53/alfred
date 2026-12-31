//! Ce qui empêche de publier un module.

use super::adapters::module_files;
use serde::Serialize;
use crate::marketplace::api::PageAgents;
use crate::space::api::ModuleManifest;
use crate::kernel::space::Space;
use crate::kernel::space::MODULE_FILE;
use crate::kernel::state::AppState;
use super::leaks::{local_paths, scan_line};

/// Problèmes d’un détail d’erreur : le message dans la langue de l’utilisateur (le détail n’est pas traduit seul).
pub(super) fn translated_problems(problems: &[Problem]) -> Vec<Problem> {
    problems.iter().map(|problem| Problem { message: crate::kernel::i18n::translate(&problem.message), ..problem.clone() }).collect()
}

/// Ce qui empêche de publier, à l’endroit exact où le corriger. Ne porte jamais la valeur fautive elle-même.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(super) struct Problem {
    pub(super) file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) column: Option<u32>,
    pub(super) message: String,
}

/// Vérifie le module tel qu’il partirait : chaque fichier TypeScript compile, chaque page et fonction déclarée a
/// son fichier, et rien ne contient de chemin du poste ni de secret. `published_manifest` est le manifeste qui
/// sera réellement publié (sans origine) : c’est lui qui est examiné, pas celui de l’espace.
pub(super) fn verify(state: &AppState, space: &Space, manifest: &ModuleManifest, published_manifest: &str, notes: &str) -> Vec<Problem> {
    let dir = space.module_dir(&manifest.id);
    let paths = local_paths(space);
    let mut problems = Vec::new();

    for page in &manifest.pages {
        if page.agent.is_some() {
            // Page agent : pas de TSX, sa déclaration part avec le manifeste.
            let exists = |owner: &str, name: &str| space.module(owner).is_ok_and(|other| other.functions.iter().any(|function| function.id == name));
            let found = state.port::<dyn PageAgents>().page_problems(manifest, page, &exists);
            for message in found {
                problems.push(Problem { file: "module.json".into(), line: None, column: None, message: format!("Page « {} » : {message}", page.title) });
            }
            continue;
        }
        let file = format!("pages/{}.tsx", page.id);
        if !module_files::has_file(&dir, &file) {
            let message = crate::kernel::i18n::fr(format!("La page « {} » est déclarée mais son fichier n’existe pas.", page.title));
            problems.push(Problem { file, line: None, column: None, message });
        }
    }
    for function in &manifest.functions {
        // Fonction du skill : son script est dans le dossier du skill, et part avec lui.
        if let Some(path) = manifest.skill_link.as_ref().and_then(|link| link.function_file(&function.id)) {
            if !module_files::is_script(&path) {
                let message = crate::kernel::i18n::fr(format!("La fonction « {} » du skill est déclarée mais son fichier n’existe pas.", function.id));
                problems.push(Problem { file: path.to_string_lossy().to_string(), line: None, column: None, message });
            }
            continue;
        }
        let file = format!("functions/{}", function.file_name());
        if !module_files::has_file(&dir, &file) {
            let message = crate::kernel::i18n::fr(format!("La fonction « {} » est déclarée mais son fichier n’existe pas.", function.id));
            problems.push(Problem { file, line: None, column: None, message });
        }
    }

    // Librairies (`vendor/`) : du code tiers téléchargé par Alfred, vérifié par son empreinte plutôt que ligne à ligne.
    let code = state.port::<dyn crate::studio::api::Code>();
    let libraries = code.libraries(&dir);
    for file in code.altered_libraries(&dir) {
        problems.push(Problem {
            file: format!("{}/{file}", crate::studio::api::DIR),
            line: None,
            column: None,
            message: crate::kernel::i18n::fr("Fichier de librairie modifié ou absent : réinstaller les librairies du module.").to_string(),
        });
    }
    // Fichiers du module seulement : son skill est une dépendance, il ne part pas avec lui. Une ancienne copie
    // livrée (`.skill/`) qu’un module installé garde encore ne part pas non plus.
    let bundle = format!("{}/", crate::skills::api::BUNDLE_DIR);
    let files: Vec<String> = module_files::list(&dir).into_iter().filter(|file| !file.starts_with(&bundle)).collect();
    for file in files {
        if file.starts_with(&format!("{}/", crate::studio::api::DIR)) {
            continue;
        }
        let Some(bytes) = module_files::content(&dir, &file) else {
            problems.push(Problem { file, line: None, column: None, message: "Fichier illisible.".to_string() });
            continue;
        };
        // Fichier binaire (image, police) : rien à lire ligne à ligne.
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if file.ends_with(".ts") || file.ends_with(".tsx") {
            for diagnostic in code.compile(&text, &file, usize::MAX, &libraries).err().unwrap_or_default() {
                problems.push(Problem {
                    file: file.clone(),
                    line: diagnostic.line,
                    column: diagnostic.column,
                    message: crate::kernel::i18n::fr(format!("Ne compile pas : {}", diagnostic.message)),
                });
            }
        }
        let is_manifest = file == MODULE_FILE;
        let scanned = if is_manifest { published_manifest } else { &*text };
        for (index, line) in scanned.lines().enumerate() {
            for message in scan_line(line, &paths) {
                // Le manifeste publié n’a pas les mêmes lignes que celui de l’espace : on y retrouve la ligne fautive.
                let line_number = if is_manifest {
                    text.lines().position(|local| local.trim() == line.trim()).map(|position| position as u32 + 1)
                } else {
                    Some(index as u32 + 1)
                };
                problems.push(Problem { file: file.clone(), line: line_number, column: None, message: message.to_string() });
            }
        }
    }

    for (index, line) in notes.lines().enumerate() {
        for message in scan_line(line, &paths) {
            problems.push(Problem {
                file: crate::kernel::i18n::tr("Notes de version"),
                line: Some(index as u32 + 1),
                column: None,
                message: message.to_string(),
            });
        }
    }
    problems
}
