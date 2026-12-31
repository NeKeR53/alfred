//! Dossier d’une page pour l’agent (`page.brief`) : ce qu’il irait chercher avant de corriger, donné d’office.
//!
//! Une conversation qui vise une page (« Corriger un élément », agent lancé par la page) reçoit ce texte en contexte
//! caché : le fichier de la page, ses imports locaux de proche en proche avec leurs chemins, la déclaration de la page
//! dans `module.json` et le résumé du module (pages, fonctions, clients, états). Sans lui, l’agent cherchait ces
//! fichiers par grep, find et ls, et relisait `module.json` (plus de 30 Ko) jusqu’à trois fois.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::studio::adapters::page_sources;

/// Au-delà, les imports suivants ne sont plus suivis : la liste dit qu’elle est tronquée.
const MAX_FILES: usize = 25;
/// Une description de fonction ou de page est coupée à cette longueur : le résumé reste court.
const MAX_DESCRIPTION: usize = 140;

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command != "page.brief" {
        return None;
    }
    Some((|| {
        let reference: String = arg(args, "page")?;
        Ok(Value::String(brief(&state.space()?, &reference)?))
    })())
}

/// Chemin relatif à l’espace, en barres obliques, comme dans les guides.
fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// Fichier local visé par un import relatif (`./x`, `../lib/x`), extension devinée comme le fait la transpilation.
fn resolve(from: &Path, specifier: &str) -> Option<PathBuf> {
    let base = from.parent()?.join(specifier);
    let candidates = [
        base.clone(),
        base.with_extension("tsx"),
        base.with_extension("ts"),
        base.with_extension("jsx"),
        base.with_extension("js"),
        base.join("index.tsx"),
        base.join("index.ts"),
    ];
    // `with_extension` remplacerait un point du nom (`etats.jobs`) : on ajoute aussi l’extension à la suite.
    let appended = ["tsx", "ts"].map(|extension| crate::studio::design_lint::with_appended_extension(&base, extension));
    candidates.into_iter().chain(appended).find(|path| page_sources::is_file(path))
}

/// Imports relatifs d’un fichier source : `from "./…"`, `import "../…"` et `import("./…")`.
fn local_imports(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for quote in ['"', '\''] {
        for (index, _) in source.match_indices(quote) {
            let rest = &source[index + 1..];
            if !(rest.starts_with("./") || rest.starts_with("../")) {
                continue;
            }
            let before = source[..index].trim_end();
            if !(before.ends_with("from") || before.ends_with("import") || before.ends_with("import(")) {
                continue;
            }
            if let Some(end) = rest.find(quote) {
                let specifier = rest[..end].to_string();
                if !found.contains(&specifier) {
                    found.push(specifier);
                }
            }
        }
    }
    found
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() <= MAX_DESCRIPTION {
        return line.to_string();
    }
    format!("{}…", line.chars().take(MAX_DESCRIPTION).collect::<String>())
}

fn ids(list: &Value, label: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["id"].as_str()?;
            Some(match item[label].as_str() {
                Some(label) => format!("{id} (« {label} »)"),
                None => id.to_string(),
            })
        })
        .collect()
}

/// Texte du dossier de la page `module/page` (une instance `@…` vise le même fichier).
pub fn brief(space: &Space, reference: &str) -> AppResult<String> {
    let reference = reference.split('@').next().unwrap_or_default();
    let (module, page) = reference
        .split_once('/')
        .filter(|(module, page)| !module.is_empty() && !page.is_empty() && !page.contains(['/', '\\', '.']))
        .ok_or_else(|| AppError::new(format!("Page inconnue : {reference}")))?;
    let root = &space.root;
    let module_dir = space.module_dir(module);
    let page_file = module_dir.join("pages").join(format!("{page}.tsx"));
    let mut lines = vec![
        "Dossier de la page, préparé par Alfred : chemins des fichiers, module.json résumé, erreurs et console, déjà \
         relevés."
            .to_string(),
        String::new(),
        format!("Page : {reference}"),
        format!("Espace : {}", root.to_string_lossy()),
    ];
    let agent = space.module(module).is_ok_and(|manifest| manifest.pages.iter().any(|decl| decl.id == page && decl.agent.is_some()));
    if agent {
        lines.push("Page agent : pas de fichier ; elle se change dans module.json (champ `agent`).".to_string());
    } else if !page_sources::is_file(&page_file) {
        lines.push(format!("Fichier de la page : {} (n’existe pas encore)", shown(root, &page_file)));
    } else {
        match page_sources::read(&page_file) {
            Ok(source) => lines.push(format!("Fichier de la page : {} ({} lignes)", shown(root, &page_file), source.lines().count())),
            Err(error) => lines.push(format!("Fichier de la page : {} (illisible : {error})", shown(root, &page_file))),
        }
        // Imports locaux de proche en proche, sans sortir du module.
        let mut files: Vec<PathBuf> = Vec::new();
        let mut queue = vec![page_file.clone()];
        let mut truncated = false;
        while let Some(file) = queue.pop() {
            let text = match page_sources::read(&file) {
                Ok(text) => text,
                Err(error) => {
                    // L’erreur du fichier de la page est déjà dite plus haut.
                    if file != page_file {
                        lines.push(format!("Fichier illisible : {} ({error})", shown(root, &file)));
                    }
                    continue;
                }
            };
            for specifier in local_imports(&text) {
                let Some(target) = resolve(&file, &specifier) else { continue };
                let Some(target) = page_sources::real_path(&target) else { continue };
                let inside = page_sources::real_path(&module_dir).is_some_and(|dir| target.starts_with(dir));
                if !inside || target == page_sources::real_path(&page_file).unwrap_or_default() || files.contains(&target) {
                    continue;
                }
                if files.len() >= MAX_FILES {
                    truncated = true;
                    break;
                }
                files.push(target.clone());
                queue.push(target);
            }
        }
        if !files.is_empty() {
            let root = page_sources::real_path(root).unwrap_or_else(|| root.clone());
            files.sort();
            lines.push("Fichiers locaux qu’elle importe (directement ou non) :".to_string());
            for file in &files {
                let count = page_sources::read(file).map(|text| text.lines().count()).unwrap_or(0);
                lines.push(format!("- {} ({count} lignes)", shown(&root, file)));
            }
            if truncated {
                lines.push(format!("(liste arrêtée à {MAX_FILES} fichiers)"));
            }
        }
    }
    let manifest: Value = page_sources::text(&module_dir.join("module.json"))
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    if manifest.is_object() {
        lines.push(String::new());
        lines.push(format!(
            "Module {module} (modules/{module}/module.json, résumé ; relis-le seulement pour le modifier) :"
        ));
        if let Some(declared) = manifest["pages"].as_array().and_then(|pages| pages.iter().find(|item| item["id"] == page)) {
            let mut declared = declared.clone();
            if let Some(object) = declared.as_object_mut() {
                object.remove("description");
            }
            lines.push(format!("- Déclaration de la page : {}", serde_json::to_string(&declared).unwrap_or_default()));
        }
        let pages: Vec<String> = manifest["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| Some(format!("{} (« {} »)", item["id"].as_str()?, item["title"].as_str().unwrap_or_default())))
            .collect();
        if !pages.is_empty() {
            lines.push(format!("- Pages, dans modules/{module}/pages/<id>.tsx : {}", pages.join(", ")));
        }
        let functions: Vec<String> = manifest["functions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let id = item["id"].as_str()?;
                Some(format!("  - {id} : {}", short(item["description"].as_str().unwrap_or_default())))
            })
            .collect();
        if !functions.is_empty() {
            lines.push(format!("- Fonctions, dans modules/{module}/functions/<id>.ts :"));
            lines.extend(functions);
        }
        for (key, title, label) in [
            ("clients", "Clients (services)", "label"),
            ("states", "États", ""),
            ("entities", "Entités", ""),
            ("schedules", "Planifications", ""),
        ] {
            let listed = ids(&manifest[key], label);
            if !listed.is_empty() {
                lines.push(format!("- {title} : {}", listed.join(", ")));
            }
        }
        let requires = ids(&manifest["requires"], "");
        if !requires.is_empty() {
            lines.push(format!("- Modules requis : {}", requires.join(", ")));
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_dossier_donne_la_page_ses_imports_locaux_et_le_resume_du_module() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let module = space.module_dir("ventes");
        std::fs::create_dir_all(module.join("pages")).unwrap();
        std::fs::create_dir_all(module.join("lib/outils")).unwrap();
        std::fs::write(
            module.join("pages/suivi.tsx"),
            "import { Table } from \"socle-ui\";\nimport { total } from \"../lib/calcul\";\nimport Carte from '../lib/Carte';\n",
        )
        .unwrap();
        std::fs::write(module.join("lib/calcul.ts"), "import { arrondi } from \"./outils\";\nexport const total = 1;\n").unwrap();
        std::fs::write(module.join("lib/outils/index.ts"), "export const arrondi = 1;\n").unwrap();
        std::fs::write(module.join("lib/Carte.tsx"), "import { total } from \"./calcul\";\n").unwrap();
        std::fs::write(
            module.join("module.json"),
            serde_json::json!({
                "id": "ventes",
                "pages": [
                    { "id": "suivi", "title": "Suivi", "description": "longue", "uses": { "functions": ["lire"] } },
                    { "id": "autre", "title": "Autre" },
                ],
                "functions": [{ "id": "lire", "description": "Lit les ventes.\nDeuxième ligne." }],
                "clients": [{ "id": "crm", "label": "CRM" }],
            })
            .to_string(),
        )
        .unwrap();

        let text = brief(&space, "ventes/suivi@copie").unwrap();
        // Le dossier dit ce qu’il contient, sans interdire de chercher : la consigne « ni grep, ni find » est retirée.
        assert!(text.starts_with("Dossier de la page, préparé par Alfred : chemins des fichiers") && !text.contains("grep"), "{text}");
        assert!(text.contains("Fichier de la page : modules/ventes/pages/suivi.tsx (3 lignes)"), "{text}");
        for file in ["modules/ventes/lib/calcul.ts", "modules/ventes/lib/Carte.tsx", "modules/ventes/lib/outils/index.ts"] {
            assert_eq!(text.matches(file).count(), 1, "{file} une seule fois : {text}");
        }
        assert!(!text.contains("socle-ui"), "seuls les imports locaux : {text}");
        assert!(text.contains("\"uses\":{\"functions\":[\"lire\"]}") && !text.contains("longue"), "{text}");
        assert!(text.contains("suivi (« Suivi »), autre (« Autre »)"), "{text}");
        assert!(text.contains("  - lire : Lit les ventes.") && !text.contains("Deuxième"), "{text}");
        assert!(text.contains("Clients (services) : crm (« CRM »)"), "{text}");

        // Une page à créer : son chemin, sans imports.
        assert!(brief(&space, "ventes/neuve").unwrap().contains("modules/ventes/pages/neuve.tsx (n’existe pas encore)"));
        for wrong in ["ventes", "ventes/../x", "/suivi"] {
            assert!(brief(&space, wrong).is_err(), "{wrong}");
        }
    }

    /// `MESURE_ESPACE=<espace> MESURE_PAGE=jenkins/echecs cargo test --lib page_brief -- --ignored --nocapture`
    #[test]
    #[ignore = "affiche le dossier d’une page d’un vrai espace"]
    fn affiche_le_dossier() {
        let space = Space::open_or_create(Path::new(&std::env::var("MESURE_ESPACE").unwrap()), None).unwrap();
        println!("{}", brief(&space, &std::env::var("MESURE_PAGE").unwrap()).unwrap());
    }
}
