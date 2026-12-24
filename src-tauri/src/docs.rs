//! Documents de référence qu’Alfred dépose dans l’espace pour les agents. Ils appartiennent à Alfred : réécrits à
//! chaque ouverture, donc toujours à la version de l’application. La doc de socle-ui (`docs/alfred/socle/`) est celle
//! de la version installée au build (`socle_ui::DOCS`, et les captures des recettes de pages, `socle_ui::IMAGES`) :
//! un fichier qui n’en fait plus partie est retiré.

use std::fs;
use std::path::Path;

use crate::error::AppResult;
use crate::space::Space;

const DESIGN: &str = include_str!("../../DESIGN.md");
const PLACEMENT: &str = include_str!("../../docs/espace/PLACEMENT.md");
const GUIDE: &str = include_str!("../../docs/espace/AGENTS.md");
const SDK: &str = include_str!("../../docs/espace/SDK.md");
/// Parties du guide lues à la demande : `AGENTS.md`, chargé d’office par chaque harnais, reste court et y renvoie.
const GUIDES: [(&str, &str); 9] = [
    ("regles-page.md", include_str!("../../docs/espace/guides/regles-page.md")),
    ("page.md", include_str!("../../docs/espace/guides/page.md")),
    ("service.md", include_str!("../../docs/espace/guides/service.md")),
    ("fonction.md", include_str!("../../docs/espace/guides/fonction.md")),
    ("donnees.md", include_str!("../../docs/espace/guides/donnees.md")),
    ("module-json.md", include_str!("../../docs/espace/guides/module-json.md")),
    ("module-json-plus.md", include_str!("../../docs/espace/guides/module-json-plus.md")),
    ("conversations.md", include_str!("../../docs/espace/guides/conversations.md")),
    ("theme.md", include_str!("../../docs/espace/guides/theme.md")),
];

/// Marches à suivre, une par intention de l’utilisateur, rendues par `alfred guide <intention>` : les étapes exactes,
/// les commandes complètes et un exemple entier. Un petit modèle (OpenCode) ne savait pas par où commencer parmi
/// AGENTS.md, six guides et deux documents de 100 Ko : il lit d’abord la sienne, et le reste seulement si elle y
/// renvoie. Première ligne : `# Titre` ; deuxième : `Quand : …`. L’index d’AGENTS.md en est tiré (`MARCHES_INDEX`).
pub const MARCHES: [(&str, &str); 21] = [
    ("page", include_str!("../../docs/espace/marches/page.md")),
    ("page-skill", include_str!("../../docs/espace/marches/page-skill.md")),
    ("reglages", include_str!("../../docs/espace/marches/reglages.md")),
    ("deboguer", include_str!("../../docs/espace/marches/deboguer.md")),
    ("corriger", include_str!("../../docs/espace/marches/corriger.md")),
    ("lire", include_str!("../../docs/espace/marches/lire.md")),
    ("service", include_str!("../../docs/espace/marches/service.md")),
    ("fonction", include_str!("../../docs/espace/marches/fonction.md")),
    ("table", include_str!("../../docs/espace/marches/table.md")),
    ("autre-module", include_str!("../../docs/espace/marches/autre-module.md")),
    ("agent", include_str!("../../docs/espace/marches/agent.md")),
    ("script", include_str!("../../docs/espace/marches/script.md")),
    ("automatiser", include_str!("../../docs/espace/marches/automatiser.md")),
    ("module-importe", include_str!("../../docs/espace/marches/module-importe.md")),
    ("publier", include_str!("../../docs/espace/marches/publier.md")),
    ("supprimer", include_str!("../../docs/espace/marches/supprimer.md")),
    ("module-skill", include_str!("../../docs/espace/marches/module-skill.md")),
    ("theme", include_str!("../../docs/espace/marches/theme.md")),
    ("vue", include_str!("../../docs/espace/marches/vue.md")),
    ("reunion", include_str!("../../docs/espace/marches/reunion.md")),
    ("capacites", include_str!("../../docs/espace/marches/capacites.md")),
];

/// Pages d’exemple entières, une par forme (`docs/espace/exemples/`), rendues par `alfred guide exemple <nom>` : la
/// deuxième ligne dit quand la prendre. Compilées par `tests/guideExamples.test.ts`.
pub const EXAMPLES: [(&str, &str); 6] = [
    ("liste", include_str!("../../docs/espace/exemples/liste.tsx")),
    ("panneau", include_str!("../../docs/espace/exemples/panneau.tsx")),
    ("chiffres", include_str!("../../docs/espace/exemples/chiffres.tsx")),
    ("a-decider", include_str!("../../docs/espace/exemples/a-decider.tsx")),
    ("frise", include_str!("../../docs/espace/exemples/frise.tsx")),
    ("ecrire", include_str!("../../docs/espace/exemples/ecrire.tsx")),
];

/// Quand prendre un exemple : la phrase de son en-tête.
fn example_when(text: &str) -> String {
    text.lines()
        .take_while(|line| line.starts_with("// "))
        .map(|line| line.trim_start_matches("// "))
        .skip_while(|line| !line.starts_with("Quand : "))
        .collect::<Vec<_>>()
        .join(" ")
        .trim_start_matches("Quand : ")
        .to_string()
}

/// Sortie d’`alfred guide exemple [nom]`.
fn example(name: &str) -> String {
    if let Some((_, text)) = EXAMPLES.iter().find(|(known, _)| *known == name) {
        return format!("Un exemple, pas un moule : reprends ce qui sert ta page, change la composition. Options d’un composant : `alfred guide <Composant>`.\n\n```tsx\n{}\n```", text.trim_end());
    }
    let list: Vec<String> = EXAMPLES.iter().map(|(name, text)| format!("- `alfred guide exemple {name}` : {}", example_when(text))).collect();
    format!("Pages d’exemple entières, chacune d’une forme différente :\n{}", list.join("\n"))
}

/// Repère d’AGENTS.md remplacé, à l’écriture dans l’espace, par l’index des marches à suivre.
const MARCHES_INDEX: &str = "<!-- MARCHES -->";

/// Autres mots qui désignent une intention, pour `alfred guide <mots de la demande>`.
const ALIASES: [(&str, &str); 21] = [
    ("page", "nouvelle ecran onglet panneau liste tableau bord vue"),
    ("reglages", "reglage settings parametres preference preferences"),
    ("deboguer", "debug bug erreur marche plante vide fausse logs journal console echoue"),
    ("corriger", "correction renommer modifier changer colonne bouton libelle texte"),
    ("lire", "lecture question combien donnee donnees chercher compter"),
    ("service", "connecteur client connecter relier api compte jira outlook github"),
    ("fonction", "script python bash calcul outil"),
    ("table", "migration base sql stocker enregistrer garder"),
    ("autre-module", "dependance dependre depend partir donnees module existant"),
    ("agent", "agents assistant metier confier"),
    ("script", "scripts code mode enchainer releve releves relever previens cle cles jeton secret secrets coffre"),
    ("automatiser", "automatisation planification planifier cron webhook matin chaque rappel mail mails brouillon recurrent"),
    ("module-importe", "importe marketplace lecture seule readonly"),
    ("publier", "publication partager partage"),
    ("supprimer", "suppression effacer enlever masquer"),
    ("module-skill", "skill skills securite compte comptes oauth"),
    ("page-skill", "deja agent releve"),
    ("theme", "themes couleur couleurs apparence palette sombre nuit arrondi arrondis police polices look"),
    ("vue", "vues apercu visualisation conversation droite powerpoint presentation"),
    ("reunion", "reunions ecoute ecouter enregistrer micro compte rendu locuteur participants"),
    ("capacites", "transcrire transcris transcription vocal vocaux audio memo document pdf csv ocr notification notifier prevenir tache fond recherche"),
];

fn title(text: &str) -> &str {
    text.lines().next().unwrap_or_default().trim_start_matches("# ").trim()
}

fn when(text: &str) -> &str {
    text.lines().nth(1).unwrap_or_default().trim_start_matches("Quand : ").trim()
}

/// Minuscules sans accents, mots séparés par des tirets : « Réglages » → « reglages ».
fn plain(text: &str) -> String {
    let mut out = String::new();
    for character in text.to_lowercase().chars() {
        let base = match character {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        out.push(base);
    }
    out.split_whitespace().collect::<Vec<_>>().join("-")
}

fn index_line(name: &str, text: &str) -> String {
    format!("- `alfred guide {name}` : {}. Quand : {}", title(text).trim_end_matches('.'), when(text))
}

/// Index des marches à suivre, une ligne chacune : la commande, le titre et quand la prendre.
pub fn marches_index() -> String {
    MARCHES
        .iter()
        .map(|(name, text)| index_line(name, text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Sortie d’`alfred guide [intention]` : la marche demandée, la plus proche de quelques mots, ou l’index.
pub fn guide(query: &str) -> String {
    const AFTER: &str = "\n\n---\nSuis ces étapes dans l’ordre, avec ces commandes. Une règle, une option ou un exemple qui manque : « Pour aller plus loin » ci-dessus, ou l’index d’AGENTS.md (section 2, « Index : besoin → fichier »).";
    // `alfred guide ListPage Drawer` : les fiches de ces composants, options et types exacts.
    if let Some(cards) = crate::composants::cards(query) {
        return cards;
    }
    let wanted = plain(query);
    if let Some(name) = wanted.strip_prefix("exemple") {
        return example(name.trim_start_matches('s').trim_start_matches('-'));
    }
    if let Some((_, text)) = MARCHES.iter().find(|(name, _)| *name == wanted) {
        return format!("{}{AFTER}", text.trim_end());
    }
    // Quelques mots de la demande : la marche dont le titre, le « Quand » ou les autres noms en reprennent le plus.
    // Un mot court (« pdf », « csv », « clé ») ne compte que s’il est, entier, dans ces autres noms : « les » n’y est pas.
    let words: Vec<&str> = wanted.split('-').filter(|word| !word.is_empty()).collect();
    let mut scored: Vec<(usize, &str, &str)> = MARCHES
        .iter()
        .map(|(name, text)| {
            let aliases = ALIASES.iter().find(|(alias, _)| alias == name).map(|(_, words)| *words).unwrap_or_default();
            let haystack = format!("-{}-{}-{}-{}-", plain(name), plain(title(text)), plain(when(text)), plain(aliases));
            let names = format!("-{}-{}-", plain(name), plain(aliases));
            let score = words.iter().filter(|word| if word.len() >= 4 { haystack.contains(&format!("-{word}")) } else { names.contains(&format!("-{word}-")) }).count();
            (score, *name, *text)
        })
        .collect();
    scored.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
    let best = scored.first().map_or(0, |(score, ..)| *score);
    let nearest: Vec<_> = scored.iter().filter(|(score, ..)| best > 0 && *score == best).collect();
    match nearest.as_slice() {
        [] => {}
        [(_, name, text)] => return format!("Marche la plus proche de « {} » : `alfred guide {name}`.\n\n{}{AFTER}", query.trim(), text.trim_end()),
        // À égalité, deux marches se lisent d’un coup ; au-delà, une ligne chacune.
        [_, _] => {
            let names = nearest.iter().map(|(_, name, _)| format!("`alfred guide {name}`")).collect::<Vec<_>>().join(" et ");
            let texts = nearest.iter().map(|(_, _, text)| text.trim_end()).collect::<Vec<_>>().join("\n\n---\n\n");
            return format!("Deux marches sont aussi proches de « {} » : {names}. Prends celle de la demande.\n\n{texts}{AFTER}", query.trim());
        }
        _ => {
            let lines = nearest.iter().map(|(_, name, text)| index_line(name, text)).collect::<Vec<_>>().join("\n");
            return format!("{} marches sont aussi proches de « {} ». Choisis celle de la demande et lance `alfred guide <intention>` :\n{lines}", nearest.len(), query.trim());
        }
    }
    let head = if wanted.is_empty() {
        "Marches à suivre. Choisis celle de la demande et lance `alfred guide <intention>` :".to_string()
    } else {
        format!("Aucune marche ne correspond seule à « {} ». Choisis celle de la demande et lance `alfred guide <intention>` :", query.trim())
    };
    format!("{head}\n{}\n\nHors de cette liste : `docs/alfred/guides/conversations.md` (conversation lancée par une page, attente d’un événement, délégation) ou `docs/alfred/guides/module-json.md` (où sont les fichiers, forme de `module.json`).", marches_index())
}

/// Documents longs, aussi rangés section par section dans `docs/alfred/sections/` (`SDK-3.md`, `PLACEMENT-10.md`) :
/// l’agent ne lit que les sections de sa tâche. En entier, SDK.md demande quatre lectures à OpenCode (50 Ko par
/// lecture) et deux à Claude Code ; ses sections chargées en trop poussent OpenCode à résumer la conversation, puis à
/// tout relire au message suivant.
const SPLIT: [(&str, &str); 3] = [("SDK", SDK), ("DESIGN", DESIGN), ("PLACEMENT", PLACEMENT)];

/// Sections `## N. …` d’un document, hors blocs de code ; le préambule va avec la première.
fn sections(text: &str) -> Vec<(u32, String)> {
    let mut found: Vec<(u32, String)> = Vec::new();
    let mut preamble = String::new();
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let number = (!fenced)
            .then(|| line.strip_prefix("## "))
            .flatten()
            .and_then(|title| title.split_once(". "))
            .and_then(|(number, _)| number.parse::<u32>().ok());
        match (number, found.last_mut()) {
            (Some(number), _) => {
                let start = if found.is_empty() { std::mem::take(&mut preamble) } else { String::new() };
                found.push((number, start + line));
            }
            (None, Some((_, body))) => body.push_str(line),
            (None, None) => preamble.push_str(line),
        }
    }
    found
}

/// Fichiers de `docs/alfred/sections/` : chemin relatif et contenu.
fn section_files() -> Vec<(String, String)> {
    SPLIT
        .iter()
        .flat_map(|(stem, text)| {
            sections(text).into_iter().map(move |(number, body)| {
                let head = format!("> Section {number} de `docs/alfred/{stem}.md`, seule. Une autre section : `docs/alfred/sections/{stem}-<numéro>.md`.\n\n");
                (format!("{stem}-{number}.md"), head + &body)
            })
        })
        .collect()
}

/// Sections qu’une nouvelle page lit toujours (`page.md`, étape 3), regroupées dans `PAGE-1.md`, `PAGE-2.md`… : quatre
/// lectures au lieu de douze. OpenCode ouvre un fichier par appel et coupe une lecture à 50 Ko ou 2000 lignes.
const PAGE_SECTIONS: [(&str, u32); 12] = [
    ("DESIGN", 1),
    ("DESIGN", 2),
    ("DESIGN", 3),
    ("DESIGN", 4),
    ("DESIGN", 8),
    ("DESIGN", 11),
    ("DESIGN", 12),
    ("DESIGN", 13),
    ("DESIGN", 16),
    ("SDK", 1),
    ("SDK", 2),
    ("SDK", 3),
];
const BUNDLE_BYTES: usize = 45_000;
const BUNDLE_LINES: usize = 1_800;

/// `PAGE-n.md` : les sections de `PAGE_SECTIONS` dans l’ordre, chaque fichier sous une lecture d’OpenCode.
fn page_bundles(sections: &[(String, String)]) -> Vec<(String, String)> {
    let mut parts: Vec<(Vec<String>, String)> = Vec::new();
    for (stem, number) in PAGE_SECTIONS {
        let Some((_, body)) = sections.iter().find(|(name, _)| *name == format!("{stem}-{number}.md")) else { continue };
        let fits = parts.last().is_some_and(|(_, text)| {
            text.len() + body.len() < BUNDLE_BYTES && text.lines().count() + body.lines().count() < BUNDLE_LINES
        });
        if !fits {
            parts.push((Vec::new(), String::new()));
        }
        let (names, text) = parts.last_mut().expect("partie ouverte");
        names.push(format!("{stem}-{number}"));
        text.push_str(body);
        text.push_str("\n\n");
    }
    let total = parts.len();
    parts
        .into_iter()
        .enumerate()
        .map(|(index, (names, text))| {
            let head = format!(
                "> Sections pour écrire une page, partie {} sur {total} : {}. Les parties : `PAGE-1.md` à `PAGE-{total}.md`.\n\n",
                index + 1,
                names.join(", ")
            );
            (format!("PAGE-{}.md", index + 1), head + &text)
        })
        .collect()
}

fn write_if_changed(path: &Path, content: impl AsRef<[u8]>) -> AppResult<()> {
    let content = content.as_ref();
    if fs::read(path).is_ok_and(|current| current == content) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(())
}

/// Retire de `dir` les fichiers que la version courante ne livre plus (`keep` : chemins relatifs à `base`).
fn remove_stale(base: &Path, dir: &Path, keep: &[&str]) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_stale(base, &path, keep);
            crate::best_effort::remove_empty_dir(&path);
        } else if let Ok(relative) = path.strip_prefix(base) {
            let relative = relative.to_string_lossy().replace('\\', "/");
            if !keep.contains(&relative.as_str()) {
                crate::best_effort::remove_file(&path);
            }
        }
    }
}

/// `AGENTS.md` tel qu’il part dans l’espace : l’index des marches à suivre à la place de son repère.
fn agents_md() -> String {
    GUIDE.replacen(MARCHES_INDEX, &marches_index(), 1)
}

/// Ce que `materialize` écrit dans l’espace, relatif à sa racine (`/` final : un dossier). Alfred le réécrit à chaque
/// ouverture : ce n’est le travail ni de l’utilisateur ni de l’agent, et les photos des tours ne le prennent pas.
pub const GENERATED: &[&str] = &["AGENTS.md", "CLAUDE.md", "docs/alfred/"];

pub fn materialize(space: &Space) -> AppResult<()> {
    write_if_changed(&space.root.join("AGENTS.md"), agents_md())?;
    // Claude Code lit CLAUDE.md : il renvoie vers le même guide.
    write_if_changed(&space.root.join("CLAUDE.md"), "@AGENTS.md\n")?;
    write_if_changed(&space.root.join("docs/alfred/PLACEMENT.md"), PLACEMENT)?;
    write_if_changed(&space.root.join("docs/alfred/DESIGN.md"), DESIGN)?;
    write_if_changed(&space.root.join("docs/alfred/SDK.md"), SDK)?;
    let guides = space.root.join("docs/alfred/guides");
    for (name, content) in GUIDES {
        write_if_changed(&guides.join(name), content)?;
    }
    let names: Vec<&str> = GUIDES.iter().map(|(name, _)| *name).collect();
    remove_stale(&guides, &guides, &names);
    let split = space.root.join("docs/alfred/sections");
    let mut files = section_files();
    files.extend(page_bundles(&files));
    for (name, content) in &files {
        write_if_changed(&split.join(name), content)?;
    }
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    remove_stale(&split, &split, &names);
    let components = space.root.join("docs/alfred/composants");
    let files = crate::composants::files();
    for (name, content) in &files {
        write_if_changed(&components.join(name), content)?;
    }
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    remove_stale(&components, &components, &names);
    let components = space.root.join("docs/alfred/composants");
    let files = crate::composants::files();
    for (name, content) in &files {
        write_if_changed(&components.join(name), content)?;
    }
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    remove_stale(&components, &components, &names);
    let socle = space.root.join("docs/alfred/socle");
    for (relative, content) in crate::socle_ui::DOCS {
        write_if_changed(&socle.join(relative), content)?;
    }
    // Les recettes de pages citent leurs captures, rangées à côté d’elles (`recipes/<Nom>-clair.png`).
    for (relative, bytes) in crate::socle_ui::IMAGES {
        write_if_changed(&socle.join(relative), bytes)?;
    }
    let keep: Vec<&str> = crate::socle_ui::DOCS
        .iter()
        .map(|(relative, _)| *relative)
        .chain(crate::socle_ui::IMAGES.iter().map(|(relative, _)| *relative))
        .collect();
    remove_stale(&socle, &socle, &keep);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_doc_de_socle_suit_la_version_installee() {
        let root = tempfile::tempdir().unwrap();
        let socle = root.path().join("docs/alfred/socle");
        fs::create_dir_all(socle.join("specs")).unwrap();
        fs::write(socle.join("specs/Ancien.md"), "retiré").unwrap();
        for (relative, content) in crate::socle_ui::DOCS {
            write_if_changed(&socle.join(relative), content).unwrap();
        }
        let keep: Vec<&str> = crate::socle_ui::DOCS.iter().map(|(relative, _)| *relative).collect();
        remove_stale(&socle, &socle, &keep);
        assert!(!socle.join("specs/Ancien.md").exists());
        assert!(socle.join("AI.md").exists());
        assert!(socle.join("specs/Drawer.md").exists());
        assert!(socle.join("docs/layout-rules.md").exists());
    }

    #[test]
    fn les_recettes_de_pages_et_leurs_captures_partent_dans_l_espace() {
        let root = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&root.path().join("espace"), Some("Essai")).unwrap();
        materialize(&space).unwrap();
        let recipes = space.root.join("docs/alfred/socle/recipes");
        let names: Vec<&str> = crate::socle_ui::DOCS
            .iter()
            .filter_map(|(relative, _)| relative.strip_prefix("recipes/")?.strip_suffix(".md"))
            .collect();
        for name in ["KnowledgeBase", "TriageQueue", "ListDetail", "Catalog"] {
            assert!(names.contains(&name), "recette {name} absente de socle-ui {}", crate::socle_ui::VERSION);
        }
        for name in names {
            let text = fs::read_to_string(recipes.join(format!("{name}.md"))).unwrap();
            // Chaque zone dit sa responsabilité, quand la prendre et pourquoi (socle-ui 1.21.1, D-417).
            assert!(text.contains("| Zone | Sa responsabilité ici | Composant | Quand, pourquoi |"), "{name}.md n’explique pas ses zones");
            for suffix in ["clair", "sombre"] {
                let capture = format!("{name}-{suffix}.png");
                assert!(text.contains(&capture), "{name}.md ne cite pas {capture}");
                let bytes = fs::read(recipes.join(&capture)).unwrap();
                assert!(bytes.starts_with(b"\x89PNG"), "{capture} n’est pas une image PNG");
            }
        }
        // Une capture qui n’est plus livrée est retirée, comme un texte.
        fs::write(recipes.join("Ancienne-clair.png"), b"retiree").unwrap();
        materialize(&space).unwrap();
        assert!(!recipes.join("Ancienne-clair.png").exists());
        // Les guides envoient l’agent vers les recettes avant d’écrire une page.
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").map(|(_, text)| *text).unwrap();
        for text in [DESIGN, page] {
            assert!(text.contains("docs/alfred/socle/recipes/"), "un guide ne cite pas les recettes");
        }
        assert!(DESIGN.contains("### Partir d’une recette"));
    }

    #[test]
    fn les_guides_demandent_une_recette_du_relief_et_une_auto_revue() {
        // Les pages livrées sortaient plates : l’agent ne partait presque jamais d’une recette et jugeait ses
        // captures sur la seule mise en page. Le guide toujours chargé, le guide d’une page et le guide de placement
        // portent désormais la recette déclarée, les composants riches, l’UI d’abord, l’auto-revue et la proposition.
        for expected in ["**Une page réussie**", "`// Recette : ListDetail`", "UI d’abord", "`selfReview`", "une seule question"] {
            assert!(GUIDE.contains(expected), "AGENTS.md n’a pas « {expected} »");
        }
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").map(|(_, text)| *text).unwrap();
        for expected in [
            "**Pars de la recette la plus proche.**",
            "`// Recette : ListDetail`",
            "**UI d’abord.**",
            "## Des pages qui ont du relief",
            "`PageSection framed`",
            "**Jamais de cartes.**",
            "7 bis. **Auto-revue visuelle, obligatoire avant de rendre la main.**",
            "`examples: true`",
            "`compareWith`",
            "**Zones strictes, refusées par `check`**",
            "**Le panneau de droite a un usage déclaré**",
            "### Le panneau de droite",
            "| `assistant` |",
            "**Pas de panneau**",
        ] {
            assert!(page.contains(expected), "page.md n’a pas « {expected} »");
        }
        for expected in [
            "## 10. Le parcours de création d’une page",
            "**questions, maquette, puis code**",
            "Demande ce qui change l’écran et que la demande ne dit pas.",
            "\"options\":[\"Valider cette maquette\",\"La retravailler\"]",
            "**Personne ne répond**",
            "**Une maquette seule.**",
            "**Une maquette ne crée rien.**",
            "jamais plus de deux",
            "**Les fonctions.**",
            "Ne recommande rien et n’active rien de toi-même.",
            "`SDK-13.md` (`memory.addFile`)",
            "\"why\":",
            "Son usage se déclare (`role`) et se choisit d’après le besoin",
            "Un panneau de détail n’existe, avec son bouton, que quand la page a publié un élément choisi",
        ] {
            assert!(PLACEMENT.contains(expected), "PLACEMENT.md n’a pas « {expected} »");
        }
        // Les composants cités existent dans la version installée.
        for name in ["Card", "PageGrid", "PageSection", "Badge", "Avatar", "ProgressBar", "FormattedValue", "LogViewer", "PropertyRow"] {
            assert!(crate::socle_ui::EXPORTS.contains(&name), "socle-ui {} n’exporte pas {name}", crate::socle_ui::VERSION);
        }
        assert!(crate::socle_ui::DOCS.iter().any(|(path, text)| *path == "specs/Page.md" && text.contains("framed")));
    }

    #[test]
    fn chaque_guide_pose_l_ordre_de_priorite_en_tete() {
        // Voulu par l’utilisateur, appliqué à chaque décision : l’interface, puis une donnée juste (ou son âge),
        // puis les appels au service les plus légers. AGENTS.md le pose avant tout le reste ; chaque guide le rappelle en tête.
        let order = ["(1) l’interface s’affiche tout de suite", "(2) la donnée affichée est juste, ou son âge est visible", "(3) les appels au service sont les plus légers possible"];
        let rules = GUIDE.find("## L’ordre de priorité").expect("AGENTS.md sans ordre de priorité");
        assert!(rules < GUIDE.find("## Ta façon de parler").unwrap(), "l’ordre de priorité vient en tête d’AGENTS.md");
        for expected in ["1. **L’interface s’affiche tout de suite.**", "2. **La donnée affichée est juste, ou son âge est visible.**", "3. **Les appels au service les plus légers possible.**"] {
            assert!(GUIDE.contains(expected), "AGENTS.md n’a pas « {expected} »");
        }
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").map(|(_, text)| *text).unwrap();
        for (name, text) in [("page.md", page), ("PLACEMENT.md", PLACEMENT), ("SDK.md", SDK), ("DESIGN.md", DESIGN)] {
            let head = &text[..text.find("(3) les appels au service").unwrap_or_else(|| panic!("{name} sans l’ordre de priorité"))];
            assert!(order[..2].iter().all(|step| head.contains(step)), "{name} : ordre incomplet");
        }
        // Ce qui contredisait l’ordre a disparu des exemples.
        for (name, text) in [("PLACEMENT.md", PLACEMENT), ("SDK.md", SDK), ("DESIGN.md", DESIGN), ("page.md", page)] {
            assert!(!text.contains("emptyMessage=\"Sélectionnez"), "{name} : texte d’attente dans un panneau");
            assert!(!text.contains("<Page state={…}"), "{name} : page entière en chargement");
            assert!(!text.contains("useAsync(() => functions.call(\""), "{name} : fonction appelée au montage");
            assert!(!text.contains("hasError={Boolean(tickets.error) && !tickets.data}"), "{name} : échec caché avec des données");
        }
    }

    #[test]
    fn les_guides_renvoient_au_guide_de_placement() {
        // AGENTS.md renvoie aux marches à suivre ; celle d’une page renvoie au guide de placement.
        assert!(MARCHES.iter().any(|(name, text)| *name == "page" && text.contains("docs/alfred/sections/PLACEMENT-10.md")));
        assert!(DESIGN.contains("PLACEMENT.md"));
        assert!(SDK.contains("PLACEMENT.md"));
        assert!(PLACEMENT.contains("alfred-question"));
    }

    #[test]
    fn les_guides_demandent_une_vue_d_ensemble_et_non_une_pile() {
        // DESIGN.md : répartir dans les zones avant de composer ; blocs côte à côte ; plus de page qui empile.
        for expected in [
            "**Une vue d’ensemble, pas une pile.**",
            "11. **Vue d’ensemble d’abord.**",
            "### Répartir avant de composer",
            "**Exemple : une base documentaire**",
            "`PageGrid` : `columns`",
            "**`ChatPage`** : un échange de questions et de réponses",
        ] {
            assert!(DESIGN.contains(expected), "DESIGN.md n’a pas « {expected} »");
        }
        assert!(!DESIGN.contains("`Page` et `PageSection` seulement quand aucun gabarit ne convient"));
        assert!(!DESIGN.contains("<Row gap="), "un exemple de DESIGN.md range encore des blocs avec `Row`");
        // Le guide d’une page : répartir dès le placement, puis juger l’écran avant de rendre compte.
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").map(|(_, text)| *text).unwrap();
        for expected in [
            "**Répartis d’abord la demande.** Une zone de l’écran porte une responsabilité, et une seule",
            "7 ter. **Juge l’écran critère par critère.**",
            "`Page` avec `PageGrid`",
        ] {
            assert!(page.contains(expected), "page.md n’a pas « {expected} »");
        }
        // PLACEMENT.md : une zone, une responsabilité ; les zones et leur catalogue, générés depuis la coquille.
        for expected in [
            "4. **Une zone, une responsabilité.**",
            "<!-- coquille:zones:début",
            "| Zone | Sa responsabilité | On y met (catalogue) | Jamais | Socle |",
            "### Le catalogue : un élément par besoin",
            "<!-- coquille:catalogue:début",
            "### 11.4 Une base documentaire",
        ] {
            assert!(PLACEMENT.contains(expected), "PLACEMENT.md n’a pas « {expected} »");
        }
        assert!(DESIGN.contains("Une zone de l’écran, une responsabilité."));
        assert!(!PLACEMENT.contains("<Row gap="), "un exemple de PLACEMENT.md range encore des blocs avec `Row`");
        // Les guides citent `PageGrid` : la version de socle-ui installée au build doit l’exporter (1.20.0 au moins).
        assert!(crate::socle_ui::EXPORTS.contains(&"PageGrid"), "socle-ui {} n’exporte pas PageGrid", crate::socle_ui::VERSION);
        assert!(crate::socle_ui::DOCS.iter().any(|(path, text)| *path == "docs/layout-rules.md" && text.contains("Vue d'ensemble d'abord")));
        // Des fichiers à ajouter : ajout par l’en-tête ou dépôt sur la page (`useFileDrop`), jamais un bloc de dépôt.
        assert!(DESIGN.contains("| Recevoir des fichiers glissés depuis le Finder | Contenu | Dépôt sur toute la page"));
        assert!(PLACEMENT.contains("Ajout par le bandeau ou dépôt sur la page"));
        assert!(PLACEMENT.contains("| `depot-fichiers` | Recevoir des fichiers glissés depuis le Finder |"));
        assert!(SDK.contains("### Fichiers déposés sur la page : `useFileDrop`"));
        for (name, text) in [("DESIGN.md", DESIGN), ("PLACEMENT.md", PLACEMENT)] {
            assert!(!text.contains("n’a pas de disque (SDK.md"), "{name} dit encore qu’une page ne reçoit pas de dépôt");
        }
        // Les gabarits cités montrent le cadre de dépôt : socle-ui 1.22.0 au moins (`Page`, D-418).
        for spec in ["specs/ListPage.md", "specs/Page.md", "specs/ChatPage.md"] {
            assert!(
                crate::socle_ui::DOCS.iter().any(|(path, text)| *path == spec && text.contains("isDraggingFiles")),
                "socle-ui {} : {spec} sans `isDraggingFiles`",
                crate::socle_ui::VERSION
            );
        }
    }

    #[test]
    fn le_guide_de_l_espace_fait_annoncer_puis_planifier() {
        let root = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&root.path().join("espace"), Some("Essai")).unwrap();
        materialize(&space).unwrap();
        let guide = fs::read_to_string(space.root.join("AGENTS.md")).unwrap();
        for expected in [
            "## Ta façon de parler",
            "**Annonce d’abord, puis travaille.**",
            "ce que tu vas faire, en 2 à 4 grandes étapes",
            "Exemple, pour « Crée une page Mémo pour mes notes »",
            "**Puis pose ton plan.**",
            "`alfred plan \"Créer la liste des notes\"",
            "**Aux étapes importantes**",
            "Ne raconte pas chaque outil",
            "ce qui reste ou n’est pas vérifié",
            "Une idée par phrase.",
            "Vouvoie l’utilisateur",
            "Alfred est une personne, pas un logiciel.",
            "Une proposition, en une ligne",
            "**Skill ou module ? Décide avant de construire.**",
            "C’est la seule raison ordinaire d’en créer un.",
            "Un seul code, un seul historique.",
        ] {
            assert!(guide.contains(expected), "le guide n’a pas « {expected} »");
        }
        for removed in ["N’annonce pas ce que tu vas faire", "Ne commente pas chaque étape", "majordome qui devance", "dis ce que tu as fait et où le trouver", "Puis dis-lui ce que tu as créé"] {
            assert!(!guide.contains(removed), "le guide a encore « {removed} »");
        }
        assert_eq!(fs::read_to_string(space.root.join("CLAUDE.md")).unwrap(), "@AGENTS.md\n");
        // Le guide chargé d’office reste court, index des marches compris ; ses parties sont lues à la demande, et
        // chacune est citée.
        assert!(guide.len() < 24_000, "AGENTS.md fait {} octets", guide.len());
        assert!(!guide.contains(MARCHES_INDEX) && guide.contains("- `alfred guide reglages` : Créer une page dans les Réglages."));
        for (name, _) in GUIDES {
            assert!(space.root.join("docs/alfred/guides").join(name).is_file(), "{name}");
            assert!(guide.contains(&format!("`{name}`")), "AGENTS.md ne cite pas {name}");
        }
        // L’index « besoin → fichier » : chaque fichier qu’il nomme existe (chemin entier, section ou guide).
        let index = &guide[guide.find("**Index : besoin → fichier.**").expect("AGENTS.md sans index")..guide.find("**Une page réussie**").unwrap()];
        for cited in index.split('`').skip(1).step_by(2).filter(|part| part.ends_with(".md") && !part.contains('<')) {
            let found = space.root.join(cited).is_file()
                || space.root.join("docs/alfred/sections").join(cited).is_file()
                || space.root.join("docs/alfred/guides").join(cited).is_file();
            assert!(found || ["SDK.md", "DESIGN.md", "PLACEMENT.md"].contains(&cited), "index : {cited} absent");
        }
        for need in ["`regles-page.md`", "`DESIGN-5.md` et la recette `Catalog`", "`DESIGN-6.md`", "`service.md`", "`donnees.md`", "`specs/<Composant>.md`", "`alfred guide deboguer`", "`page_logs`"] {
            assert!(index.contains(need), "index sans {need}");
        }
        // Le guide dit quoi lire, jamais combien d’appels ni quoi ne pas lire ; une page se vérifie par `verify`.
        for removed in ["appels au plus", "Budget", "N’ouvre un guide", "Pas de `grep`", "`check` une fois", "ni `page_logs`, ni `page_snapshot`"] {
            assert!(!guide.contains(removed), "AGENTS.md a encore « {removed} »");
        }
        assert!(guide.contains("`alfred verify <module/page>` par page touchée") && guide.contains("Obligatoire : sans « Vérifié », Alfred te relance."));
    }

    #[test]
    fn sdk_et_design_se_lisent_section_par_section() {
        // Chaque section tient en une lecture d’OpenCode (50 Ko), et les sections recomposent le document entier.
        for (stem, text) in SPLIT {
            let found = sections(text);
            let numbers: Vec<u32> = found.iter().map(|(number, _)| *number).collect();
            assert_eq!(numbers, (1..=found.len() as u32).collect::<Vec<_>>(), "{stem} : sections mal numérotées");
            assert_eq!(found.iter().map(|(_, body)| body.as_str()).collect::<String>(), text, "{stem} : texte perdu");
            for (number, body) in &found {
                assert!(body.len() < 40_000, "{stem}-{number}.md fait {} octets", body.len());
            }
        }
        // Les sections d’une nouvelle page, regroupées : peu de fichiers, chacun lisible en une fois par OpenCode.
        let bundles = page_bundles(&section_files());
        assert!((2..=5).contains(&bundles.len()), "{} parties", bundles.len());
        // page.md les nomme toutes, jusqu’à la dernière.
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").unwrap().1;
        assert!(page.contains(&format!("PAGE-1.md` à `PAGE-{}.md`", bundles.len())), "page.md : {} parties", bundles.len());
        for (name, text) in &bundles {
            assert!(text.len() < 50_000 && text.lines().count() < 2_000, "{name} : {} octets", text.len());
        }
        let joined: String = bundles.iter().map(|(_, text)| text.as_str()).collect();
        for (stem, number) in PAGE_SECTIONS {
            assert!(joined.contains(&format!("> Section {number} de `docs/alfred/{stem}.md`")), "{stem}-{number} manque");
        }
        // Un titre dans un bloc de code ne coupe pas la section.
        let text = "Intro\n## 1. Un\n```md\n## 2. Pas un titre\n```\n## 2. Deux\nfin\n";
        assert_eq!(sections(text), vec![(1, "Intro\n## 1. Un\n```md\n## 2. Pas un titre\n```\n".to_owned()), (2, "## 2. Deux\nfin\n".to_owned())]);

        let root = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&root.path().join("espace"), Some("Essai")).unwrap();
        let split = space.root.join("docs/alfred/sections");
        fs::create_dir_all(&split).unwrap();
        fs::write(split.join("SDK-99.md"), "retirée").unwrap();
        materialize(&space).unwrap();
        assert!(!split.join("SDK-99.md").exists());
        let three = fs::read_to_string(split.join("SDK-3.md")).unwrap();
        assert!(three.starts_with("> Section 3 de `docs/alfred/SDK.md`"));
        assert!(three.contains("### L’interface d’abord (règle obligatoire)"));
        // Les guides envoient vers des sections qui existent, jamais vers SDK.md ou DESIGN.md en entier.
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").map(|(_, text)| *text).unwrap();
        for text in [GUIDE, page] {
            for cited in text.split('`').filter(|part| part.starts_with("SDK-") || part.starts_with("DESIGN-")) {
                assert!(split.join(cited).is_file(), "section citée absente : {cited}");
            }
        }
        assert!(GUIDE.contains("ne les lis jamais en entier"));
        assert!(!page.contains("Lis `docs/alfred/DESIGN.md` et `docs/alfred/SDK.md`"));
    }

    #[test]
    fn les_guides_disent_ou_vivent_les_preferences_de_design() {
        // Le fichier que lisent `check` et `place_page` est celui que les guides font écrire, hors de `docs/alfred/`.
        let file = crate::agent_tools::DESIGN_PREFERENCES;
        assert!(!file.starts_with("docs/alfred/"), "Alfred réécrit docs/alfred/ : {file}");
        let page = GUIDES.iter().find(|(name, _)| *name == "page.md").map(|(_, text)| *text).unwrap();
        for expected in ["## Préférences de design", "0 bis. **Préférences de l’utilisateur.**", "`designPreferences`", "`review`"] {
            assert!(page.contains(expected), "page.md n’a pas « {expected} »");
        }
        assert!(page.contains(&format!("`{file}`")) && GUIDE.contains(&format!("`{file}`")), "les guides ne citent pas {file}");
        assert!(DESIGN.contains("`review`") && DESIGN.contains("`designPreferences`"));
    }

    /// Chaque commande `alfred` citée dans la doc existe, avec les options écrites : une commande retirée ou renommée
    /// fait échouer cet essai, pas l’agent qui suit la doc.
    #[test]
    fn chaque_commande_citee_existe_avec_ses_options() {
        use std::collections::{HashMap, HashSet};
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::AppState::new(dir.path()).unwrap();
        crate::agent_roster::bind_for_test(&state, "essai", crate::agent_roster::BUILDER);
        let plain = |name: &str| name.replace(['-', '_'], "").to_lowercase();
        let flags = |text: &str| -> Vec<String> {
            text.split("--").skip(1).map(|rest| rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>()).filter(|flag| !flag.is_empty()).collect()
        };
        let mut known: HashMap<String, HashSet<String>> = HashMap::new();
        for tool in ["essai", "fil"].iter().flat_map(|conversation| crate::agent_tools::tools(&state, conversation)).chain(crate::agents::delegation::tools()) {
            let options = known.entry(tool["name"].as_str().unwrap().to_string()).or_default();
            options.extend(tool["inputSchema"]["properties"].as_object().into_iter().flat_map(|all| all.keys()).map(|key| plain(key)));
        }
        for (name, usage, description) in crate::code_mode::COMMANDS {
            known.entry(name.to_string()).or_default().extend(flags(&format!("{usage} {description}")).iter().map(|flag| plain(flag)));
        }
        known.entry("guide".into()).or_default();
        known.entry("help".into()).or_default();
        let sources = [("AGENTS.md", GUIDE), ("SDK.md", SDK), ("PLACEMENT.md", PLACEMENT), ("DESIGN.md", DESIGN)];
        let mut wrong = Vec::new();
        for (file, text) in sources.iter().chain(GUIDES.iter()).chain(MARCHES.iter()) {
            for (index, _) in text.match_indices("alfred ") {
                // Une commande s’écrit en `code` ou en début de ligne d’un bloc ; ailleurs, c’est une phrase.
                if index > 0 && !matches!(text.as_bytes()[index - 1], b'`' | b'\n') {
                    continue;
                }
                let rest = &text[index + "alfred ".len()..];
                let line = rest.split(if index > 0 && text.as_bytes()[index - 1] == b'`' { '`' } else { '\n' }).next().unwrap_or_default();
                let command: String = line.chars().take_while(|c| c.is_ascii_lowercase() || *c == '_').collect();
                if command.is_empty() {
                    continue;
                }
                // SDK.md définit aussi une fonction bash `alfred` : `alfred db.query '{…}'`, le pont d’un script.
                if line[command.len()..].starts_with('.') {
                    continue;
                }
                let Some(options) = known.get(&command) else {
                    wrong.push(format!("{file} : commande inconnue « alfred {command} »"));
                    continue;
                };
                // Les options sont avant les textes entre guillemets, qui peuvent contenir « -- ».
                let bare: String = line.split(['"', '\'']).step_by(2).collect();
                for flag in flags(&bare) {
                    if !options.contains(&plain(&flag)) && !["json", "out", "help"].contains(&flag.as_str()) {
                        wrong.push(format!("{file} : « alfred {command} --{flag} » n’existe pas"));
                    }
                }
            }
            // La même commande dans un script : `api.alfred.<commande>`.
            for rest in text.split("api.alfred.").skip(1) {
                let command: String = rest.chars().take_while(|c| c.is_ascii_lowercase() || *c == '_').collect();
                if !command.is_empty() && !known.contains_key(&command) {
                    wrong.push(format!("{file} : commande inconnue « api.alfred.{command} »"));
                }
            }
        }
        // Les commandes utiles d’un script, avec leurs champs : `notify({ title, body })`.
        let script = MARCHES.iter().find(|(name, _)| *name == "script").unwrap().1;
        let useful = script.lines().find(|line| line.starts_with("- Commandes utiles")).unwrap();
        for call in useful.split('`').skip(1).step_by(2).filter(|code| code.contains("({ ")) {
            let (command, fields) = call.split_once("({ ").unwrap();
            for field in fields.split(": {").next().unwrap().split([',', '}']).map(|field| field.split(':').next().unwrap().trim()).filter(|field| field.chars().all(char::is_alphanumeric) && !field.is_empty()) {
                if !known.get(command).is_some_and(|options| options.contains(&plain(field))) {
                    wrong.push(format!("script : « {command} » n’a pas « {field} »"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// « Titre » dans `fichier.md` ou (`fichier.md`, « Titre ») : la partie citée est bien dans ce fichier.
    #[test]
    fn chaque_renvoi_mene_a_sa_partie() {
        let base = [("AGENTS.md", GUIDE), ("SDK.md", SDK), ("PLACEMENT.md", PLACEMENT), ("DESIGN.md", DESIGN)];
        let all: Vec<(String, &str)> = base.iter().chain(GUIDES.iter()).map(|(name, text)| (name.to_string(), *text)).chain(MARCHES.iter().map(|(name, text)| (format!("{name}.md"), *text))).collect();
        // Un guide et une marche peuvent porter le même nom : l’un des deux suffit.
        let holds = |target: &str, title: &str| all.iter().any(|(name, text)| name == target && text.to_lowercase().contains(&title.to_lowercase()));
        let mut wrong = Vec::new();
        let mut seen = 0;
        for (file, text) in &all {
            for (index, _) in text.match_indices("« ") {
                let Some((title, after)) = text[index + "« ".len()..].split_once(" »") else { continue };
                let before = text[..index].strip_suffix(", ").map(|head| head.trim_end_matches('`'));
                let named_before = before.and_then(|head| head.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.')).next());
                let named_after = after.strip_prefix(" dans ").and_then(|tail| tail.trim_start_matches('`').split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.')).next());
                for target in [named_before, named_after].into_iter().flatten().map(|name| name.trim_end_matches('.')).filter(|name| name.ends_with(".md")) {
                    // `SKILL.md` et les fichiers du socle ne sont pas de ces parties.
                    if !all.iter().any(|(name, _)| name == target) {
                        continue;
                    }
                    seen += 1;
                    if !holds(target, title) {
                        wrong.push(format!("{file} : « {title} » n’est pas dans {target}"));
                    }
                }
            }
        }
        assert!(seen > 5, "{seen} renvois lus");
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn chaque_intention_a_une_marche_courte_et_exacte() {
        let root = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&root.path().join("espace"), Some("Essai")).unwrap();
        materialize(&space).unwrap();
        let state = crate::state::AppState::new(root.path()).unwrap();
        // Les marches de construction sont celles de Builder (AP-35).
        crate::agent_roster::bind_for_test(&state, "essai", crate::agent_roster::BUILDER);
        // Les commandes des deux agents comptent.
        let mut commands: Vec<String> = ["essai", "fil"]
            .iter()
            .flat_map(|conversation| crate::agent_tools::tools(&state, conversation))
            .filter_map(|tool| tool["name"].as_str().map(str::to_string))
            .collect();
        commands.extend(["api", "call", "run", "runs", "guide"].map(str::to_string));
        let guide = fs::read_to_string(space.root.join("AGENTS.md")).unwrap();
        for (name, text) in MARCHES {
            // Un titre, quand la prendre, 3 à 7 étapes et un exemple entier ; courte, pour un petit modèle.
            assert!(text.starts_with("# ") && text.lines().nth(1).unwrap().starts_with("Quand : "), "{name} : en-tête");
            assert!(text.contains("## Étapes\n") && text.contains("## Exemple complet"), "{name} : parties");
            let steps = text.split("## Exemple complet").next().unwrap().lines().filter(|line| line.split_once(". ").is_some_and(|(n, _)| n.parse::<u32>().is_ok())).count();
            assert!((3..=7).contains(&steps), "{name} : {steps} étapes");
            assert!(text.len() < 5_000, "{name} : {} octets", text.len());
            // Une marche dit quoi lire, jamais quoi ne pas lire ni combien d’appels.
            for removed in ["Budget", "appels au plus", "Ne lis ", " ne lis ", "un seul tour", "Seulement si besoin", "tes consignes"] {
                assert!(!text.contains(removed), "{name} : « {removed} »");
            }
            // Chaque commande citée existe, chaque fichier de doc cité aussi.
            for cited in text.split("alfred ").skip(1) {
                let command: String = cited.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                assert!(command.is_empty() || commands.contains(&command), "{name} : commande inconnue « alfred {command} »");
            }
            for cited in text.split('`').filter(|part| part.starts_with("docs/alfred/") && !part.contains('<')) {
                assert!(space.root.join(cited).is_file(), "{name} : {cited} absent");
            }
            for cited in text.split("alfred guide ").skip(1) {
                let target: String = cited.chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
                assert!(target.is_empty() || ["exemples", "exemple"].contains(&target.as_str()) || MARCHES.iter().any(|(other, _)| *other == target), "{name} : marche « {target} » absente");
            }
            // L’index d’AGENTS.md la nomme, et `alfred guide <nom>` la rend.
            assert!(guide.contains(&format!("- `alfred guide {name}` : ")), "AGENTS.md ne nomme pas {name}");
            assert!(super::guide(name).starts_with(text.trim_end()), "{name}");
        }
        // Quelques mots de la demande suffisent ; sinon, l’index.
        for (words, expected) in [
            ("page de réglages", "reglages"),
            ("Réglages", "reglages"),
            ("renommer la colonne", "corriger"),
            ("le bouton ne marche pas", "deboguer"),
            ("combien de jobs en échec", "lire"),
            ("relier Jira", "service"),
            ("tous les matins", "automatiser"),
            ("un thème bleu nuit, arrondi", "theme"),
            ("change les couleurs", "theme"),
            ("écoute la réunion et transcris-la", "reunion"),
            ("transcrire un fichier audio", "capacites"),
            ("une page sur ce que fait déjà mon agent", "page-skill"),
            ("transcris ce vocal", "capacites"),
            ("fais-moi un script qui relève X et préviens-moi", "script"),
            ("ajoute une page sur ce que fait cet agent", "page-skill"),
            ("lis ce PDF", "capacites"),
            ("résume le CSV", "capacites"),
            ("il me faut une clé", "script"),
        ] {
            assert!(super::guide(words).contains(&format!("`alfred guide {expected}`")) || super::guide(words).starts_with(MARCHES.iter().find(|(n, _)| *n == expected).unwrap().1.lines().next().unwrap()), "« {words} » ne mène pas à {expected}");
        }
        // À égalité : les marches à égalité, jamais l’index entier. Deux se lisent d’un coup, plusieurs tiennent en une ligne.
        let two = super::guide("une vue");
        assert!(two.contains("`alfred guide page` et `alfred guide vue`") && two.contains("# Créer une page") && !two.contains("- `alfred guide corriger`"), "{two}");
        let several = super::guide("module");
        assert!(several.contains("- `alfred guide publier` : ") && several.contains("- `alfred guide module-skill` : ") && !several.contains("- `alfred guide theme` : "), "{several}");
        for nothing in ["", "xyz", "les de la"] {
            let index = super::guide(nothing);
            assert!(index.contains("- `alfred guide corriger` : ") && index.contains("conversations.md"), "{index}");
        }
    }
}
