//! Recettes de pages de socle-ui, telles que l’agent les reçoit : la liste (lue dans la doc de la version installée,
//! `recipes/<Nom>.md`), la recette qu’une page déclare sur sa première ligne (`// Recette : Dashboard`), et la grille
//! d’auto-revue rendue avec chaque capture.
//!
//! Pourquoi : les pages livrées sortaient plates (une carte seule dans un grand vide, un état vide plein écran) parce
//! que l’agent ne partait presque jamais d’une recette, et jugeait ses captures sur la seule mise en page. Déclarer
//! la recette rend ce choix visible et vérifiable ; la capture lui rappelle à quoi comparer et quoi juger.

use serde_json::{json, Value};

/// Une recette de la version installée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// Nom du fichier sans extension : `Dashboard`.
    pub name: &'static str,
    /// Titre de la fiche : « Tableau de bord ».
    pub title: &'static str,
    /// Première ligne de « Quand la prendre ».
    pub when: &'static str,
}

/// Les recettes de la version installée de socle-ui, par ordre alphabétique de nom.
pub fn catalog() -> Vec<Recipe> {
    let mut recipes: Vec<Recipe> = crate::socle_ui::DOCS
        .iter()
        .filter_map(|(path, text)| {
            let name = path.strip_prefix("recipes/")?.strip_suffix(".md")?;
            // Les recettes faites de cartes sont écartées (`coquille.json`, « interdits ») : l’agent ne les voit pas.
            if crate::coquille::forbidden_recipe(name).is_some() {
                return None;
            }
            Some(parse(name, text))
        })
        .collect();
    recipes.sort_by(|left, right| left.name.cmp(right.name));
    recipes
}

fn parse(name: &'static str, text: &'static str) -> Recipe {
    let title = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("# Recette :"))
        .map(str::trim)
        .unwrap_or(name);
    let when = text
        .split("## Quand la prendre")
        .nth(1)
        .and_then(|section| section.lines().find_map(|line| line.trim().strip_prefix("- ")))
        .map(str::trim)
        .unwrap_or("");
    Recipe { name, title, when }
}

/// Ce que la page déclare sur sa première ligne de commentaire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declared {
    /// Une recette connue.
    Recipe(Recipe),
    /// `// Recette : aucune (raison)` : aucune ne convient, la page suit les gabarits.
    None,
    /// Un nom que la version installée ne connaît pas.
    Unknown(String),
}

/// Lit `// Recette : <Nom>` dans les premières lignes de la page. Le nom du fichier (`Dashboard`) ou le titre de la
/// fiche (« Tableau de bord ») sont acceptés, sans casse.
pub fn declared(source: &str) -> Option<Declared> {
    let line = source
        .lines()
        .take(12)
        .map(str::trim)
        .filter(|line| line.starts_with("//"))
        .find_map(|line| {
            let rest = line.trim_start_matches('/').trim();
            let rest = rest.strip_prefix("Recette").or_else(|| rest.strip_prefix("recette"))?;
            Some(rest.trim_start().strip_prefix(':')?.trim().to_string())
        })?;
    // « Dashboard », « Dashboard (vue d’ensemble) » ou « Dashboard — … » : le nom s’arrête au premier séparateur.
    let name = line.split(['(', '—', '–', ',', ';']).next().unwrap_or("").trim().trim_end_matches(" -").trim();
    if name.is_empty() {
        return Some(Declared::Unknown(line));
    }
    let lower = name.to_lowercase();
    if lower == "aucune" || lower == "aucun" {
        return Some(Declared::None);
    }
    Some(
        catalog()
            .into_iter()
            .find(|recipe| recipe.name.to_lowercase() == lower || recipe.title.to_lowercase() == lower)
            .map_or_else(|| Declared::Unknown(name.to_string()), Declared::Recipe),
    )
}

fn names() -> String {
    catalog().iter().map(|recipe| format!("`{}` ({})", recipe.name, recipe.title)).collect::<Vec<_>>().join(", ")
}

/// Avertissement de `check` pour une page de la zone principale : recette absente ou inconnue.
pub fn problem(source: &str) -> Option<String> {
    match declared(source) {
        Some(Declared::Recipe(_)) | Some(Declared::None) => None,
        Some(Declared::Unknown(name)) if crate::coquille::forbidden_recipe(&name).is_some() => {
            let item = crate::coquille::forbidden_recipe(&name)?;
            Some(format!(
                "Recette « {} » écartée par Alfred : refusé. {}. À la place : {} (jamais de cartes, docs/alfred/guides/regles-page.md).",
                item.nom, item.raison, item.a_la_place
            ))
        }
        Some(Declared::Unknown(name)) => Some(format!(
            "Recette inconnue « {name} » : refusé. Recettes de socle-ui : {}. Ou `// Recette : aucune (ta composition, en une phrase)` si tu la composes toi-même.",
            names()
        )),
        None => Some(format!(
            "Page sans recette : refusé. Ajouter en première ligne du fichier `// Recette : <nom>` si la page part d’une recette de socle-ui, ou `// Recette : aucune (ta composition, en une phrase)` si tu la composes toi-même. Recettes : {}.",
            names()
        )),
    }
}

/// Liste rendue par `place_page` : de quoi choisir la recette sans chercher.
pub fn listing() -> Value {
    Value::Array(
        catalog()
            .into_iter()
            .map(|recipe| {
                json!({
                    "recipe": recipe.name,
                    "title": recipe.title,
                    "when": recipe.when,
                    "sheet": format!("docs/alfred/socle/recipes/{}.md", recipe.name),
                    "capture": format!("docs/alfred/socle/recipes/{}-clair.png", recipe.name),
                })
            })
            .collect(),
    )
}

/// Les critères de l’auto-revue, à passer sur chaque capture avant de rendre la main (guides/page.md, étape 7 ter).
pub const CRITERIA: [&str; 8] = [
    "Recette : la capture a les mêmes zones et la même densité que la capture de la recette déclarée (ouvre les deux).",
    "Premier coup d’œil : l’essentiel se lit en haut, sans défiler ; une page qui résume montre ses chiffres clés dans la forme qui les explique (`Chart` avec `figure`, `BarList`, `Breakdown`, `UnitGrid`, ou une ligne de tableau), jamais en cartes.",
    "Écran rempli : pas de grand vide. Des blocs courts de même rang vont côte à côte (`PageGrid`) ; une collection prend toute la page (`ListPage`).",
    "Données mises en forme : un état est un `Badge` ou une colonne `status` avec son ton, une date, un montant ou une durée suivent leur type (`FormattedValue`, `type` de colonne), une personne a son `Avatar`, un avancement sa `ProgressBar`, un identifiant son `Code`. Pas de `Text` brut pour une valeur typée.",
    "Hiérarchie : chaque bloc a un titre et une description courte ; un seul bouton plein à l’écran ; les actions sont dans l’en-tête, la barre du haut ou la section qu’elles concernent.",
    "UI d’abord : l’interface et les données déjà gardées s’affichent tout de suite ; seul le bloc qui attend montre son attente (`PageSection state=\"loading\"`), jamais tout l’écran. Une donnée qui n’a pas pu être relue le dit dans son bloc (`hasError` de `ListPage`, son âge en pied de section).",
    "États soignés : un bloc vide dit pourquoi et propose l’action qui le remplit ; une erreur reste dans son bloc avec « Réessayer ».",
    "Clair et sombre lisibles ; `designWarnings` et `review` de `check` corrigés.",
];

/// Ce que `page_screenshot` rend avec l’image : la grille, et la capture de la recette à comparer.
pub fn self_review(source: &str, examples: bool) -> Value {
    let compare = match declared(source) {
        Some(Declared::Recipe(recipe)) => json!(format!("docs/alfred/socle/recipes/{}-clair.png", recipe.name)),
        _ => Value::Null,
    };
    json!({
        "compareWith": compare,
        "criteria": CRITERIA,
        "examples": if examples {
            Value::Null
        } else {
            json!("Si la page est vide faute de données, recapture avec `examples: true` pour juger la page remplie.")
        },
        "next": "Regarde la capture (et `compareWith`), réponds oui ou non à chaque critère. Corrige tous les « non » d’un coup, puis lance `check` : son `review` remesure la page, sans nouvelle capture. Ne recapture que si ce `check` signale encore un défaut visible. Dans ton compte rendu, dis ce qui reste « non » et pourquoi.",
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Plan de mise en page (`alfred layout_plan`), avant d’écrire une page
// ---------------------------------------------------------------------------------------------------------------
//
// Pourquoi : un modèle faible en design posait ses composants sans décider ce que l’utilisateur regarde le plus. Une
// page « chat + slides + publier » sortait en 50/50, et un composant qui manquait au catalogue n’était jamais dit.
// Le plan force ce choix avant le code : l’objet principal (la zone dominante), le reste, la recette, et les
// composants, vérifiés contre le catalogue installé. `verify` relit l’objet principal pour l’auto-revue.

/// Composants des entrées de `@alfred/sdk` et `@alfred/kit` (lus dans leur source au build).
fn alfred_components() -> Vec<&'static str> {
    const SOURCES: [&str; 2] = [include_str!("../../src/sdk/agentSlots.ts"), include_str!("../../src/kit/index.tsx")];
    let mut names = Vec::new();
    for source in SOURCES {
        for line in source.lines() {
            let rest = line.trim_start();
            let Some(rest) = rest.strip_prefix("export function ").or_else(|| rest.strip_prefix("export const ")) else { continue };
            let name: &str = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("");
            if name.chars().next().is_some_and(char::is_uppercase) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Les composants qu’une page peut importer : socle-ui (toutes ses entrées), puis `@alfred/sdk` et `@alfred/kit`.
pub fn components() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = ["socle-ui", "socle-ui/markdown", "socle-ui/markdown-editor"]
        .iter()
        .flat_map(|entry| crate::socle_ui::exports(entry).iter().copied())
        .filter(|name| name.chars().next().is_some_and(char::is_uppercase))
        .filter(|name| !name.chars().all(|c| c.is_uppercase() || c == '_' || c.is_ascii_digit()))
        .collect();
    names.extend(alfred_components());
    names.sort_unstable();
    names.dedup();
    names
}

/// Distance d’édition, sans casse.
pub(crate) fn distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.to_lowercase().chars().collect();
    let right: Vec<char> = right.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (i, a) in left.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, b) in right.iter().enumerate() {
            let current = row[j + 1];
            row[j + 1] = if a == b { previous } else { 1 + previous.min(row[j]).min(row[j + 1]) };
            previous = current;
        }
    }
    row[right.len()]
}

/// Composants que l’on prend pour un besoin courant, quand le nom demandé n’existe pas (le plus proche par le sens).
const BY_MEANING: [(&str, &str); 12] = [
    ("slide", "ArtifactPreview"),
    ("present", "ArtifactPreview"),
    ("powerpoint", "ArtifactPreview"),
    ("html", "ArtifactPreview"),
    ("chat", "AgentConversation"),
    ("conversation", "AgentConversation"),
    ("assistant", "AgentConversation"),
    ("pdf", "DocumentViewer"),
    ("kanban", "ListPage"),
    ("grid", "PageGrid"),
    ("timeline", "EventTimeline"),
    ("editor", "MarkdownEditor"),
];

/// Le composant existant le plus proche d’un nom qui n’existe pas : par le sens d’abord, puis par l’écriture.
pub fn closest(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    let known = components();
    if let Some((_, by_meaning)) = BY_MEANING.iter().find(|(word, _)| lower.contains(word)) {
        if let Some(found) = known.iter().find(|candidate| *candidate == by_meaning) {
            return Some(found);
        }
    }
    known
        .into_iter()
        .map(|candidate| {
            let contained = candidate.to_lowercase().contains(&lower) || lower.contains(&candidate.to_lowercase());
            (if contained { 0 } else { distance(name, candidate) }, candidate)
        })
        .filter(|(score, candidate)| *score <= (candidate.len().max(name.len()) / 2).max(2))
        .min_by_key(|(score, _)| *score)
        .map(|(_, candidate)| candidate)
}

/// Le plan de mise en page d’une page, tel que l’agent l’a déclaré.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutPlan {
    /// L’objet principal : ce que l’utilisateur regarde 80 % du temps, et le composant qui le montre.
    pub main: String,
    /// Les éléments secondaires et leur place (colonne latérale, panneau, barre du haut, état vide).
    #[serde(default)]
    pub secondary: Vec<String>,
    /// La recette de départ, ou `aucune (raison)`.
    pub recipe: String,
    /// Les composants que la page va utiliser.
    #[serde(default)]
    pub components: Vec<String>,
    /// Composants demandés qui n’existent pas, avec le plus proche.
    #[serde(default)]
    pub missing: Vec<MissingComponent>,
    /// Le panneau de droite de la page : son usage et pourquoi (ou `none`, et pourquoi la page n’en a pas).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<PanelPlan>,
    /// Ce que reçoit chaque zone de la coquille : `id` de zone → `id` des éléments du catalogue (`coquille.json`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub zones: std::collections::BTreeMap<String, Vec<String>>,
}

/// Usages du panneau de droite qu’un plan peut déclarer : ceux de la coquille (`place_page`, `PanelRole`), et `none`.
pub fn panel_uses() -> Vec<&'static str> {
    let mut uses = crate::coquille::panel_roles();
    uses.push("none");
    uses
}

/// Le panneau de droite déclaré par un plan : son usage, choisi d’après le besoin, et sa raison.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanelPlan {
    pub role: String,
    pub reason: String,
}

impl PanelPlan {
    /// Vérifie l’usage et exige sa raison.
    pub fn check(role: &str, reason: Option<String>) -> Result<PanelPlan, String> {
        let role = role.trim().to_lowercase();
        if !panel_uses().contains(&role.as_str()) {
            return Err(format!(
                "Panneau « {role} » inconnu. Usages : {} (guides/page.md, « Le panneau de droite »).",
                panel_uses().join(", ")
            ));
        }
        let reason = reason.map(|reason| reason.trim().to_string()).filter(|reason| !reason.is_empty()).ok_or_else(|| {
            format!("`panelReason` manque : dis en une phrase pourquoi le panneau est « {role} », d’après ce que l’utilisateur fait à côté du contenu.")
        })?;
        Ok(PanelPlan { role, reason })
    }

    /// Ce que le panneau montre et comment l’écrire, pour la composition rendue par `layout_plan`.
    pub fn composition(&self) -> String {
        let how = match crate::coquille::panel_use(&self.role) {
            Some(usage) => format!(
                "Panneau `{}` : {}. Le `Drawer` rend : {}. S’affiche : {}. `place_page` avec `{{\"kind\":\"panel\",\"role\":\"{}\"}}`{}.",
                usage.role,
                usage.quand,
                usage.rend,
                usage.affiche.to_lowercase(),
                usage.role,
                if usage.role == "detail" { " ; la page publie sa sélection (`shell.publish`)" } else { "" }
            ),
            None => "Pas de panneau de droite : ne le place pas.".to_string(),
        };
        format!("{how} Raison : {}", self.reason)
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MissingComponent {
    pub name: String,
    pub closest: Option<String>,
}

impl LayoutPlan {
    /// Vérifie la recette et chaque composant contre le catalogue installé.
    pub fn check(main: String, secondary: Vec<String>, recipe: String, components: Vec<String>) -> Result<LayoutPlan, String> {
        if main.trim().is_empty() {
            return Err("`main` est vide : dis l’objet principal, ce que l’utilisateur regarde 80 % du temps (« la présentation, en ArtifactPreview »).".into());
        }
        if let Some(item) = crate::coquille::forbidden_recipe(recipe.trim()) {
            return Err(format!("Recette « {} » écartée par Alfred : {}. À la place : {}.", item.nom, item.raison, item.a_la_place));
        }
        let forbidden: Vec<String> = components
            .iter()
            .filter_map(|name| crate::coquille::forbidden_component(name.trim().trim_start_matches('<').trim_end_matches(['>', '/']).trim()))
            .map(|item| format!("`{}` ({} ; à la place : {})", item.nom, item.raison, item.a_la_place))
            .collect();
        if !forbidden.is_empty() {
            return Err(format!("Jamais de cartes : refusé. {}.", forbidden.join(" ; ")));
        }
        if let Some(Declared::Unknown(name)) = declared(&format!("// Recette : {recipe}")) {
            return Err(format!("Recette inconnue « {name} ». Recettes de socle-ui : {}. Ou `aucune (raison)`.", names()));
        }
        let known = crate::page_recipes::components();
        let missing = components
            .iter()
            .map(|name| name.trim().trim_start_matches('<').trim_end_matches(['>', '/']).trim().to_string())
            .filter(|name| !name.is_empty() && !known.iter().any(|candidate| candidate == name))
            .map(|name| MissingComponent { closest: closest(&name).map(str::to_string), name })
            .collect();
        Ok(LayoutPlan { main: main.trim().to_string(), secondary, recipe: recipe.trim().to_string(), components, missing, panel: None, zones: Default::default() })
    }
}

/// Fichier du plan d’une page : dans les données locales de l’espace, jamais versionnées (`.alfred/plans/`).
fn plan_file(space: &crate::space::Space, reference: &str) -> std::path::PathBuf {
    let (module, page) = reference.split_once('/').unwrap_or(("", reference));
    space.local_dir().join("plans").join(module).join(format!("{page}.json"))
}

/// Ce que garde le fichier : le plan, ou rien encore (page placée sans plan).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct StoredPlan {
    plan: Option<LayoutPlan>,
}

/// Note qu’une page vient d’être placée : sans plan, `check` le signale.
pub fn mark_placed(space: &crate::space::Space, reference: &str, plan: Option<LayoutPlan>) {
    let file = plan_file(space, reference);
    if let Some(parent) = file.parent() {
        crate::best_effort::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&StoredPlan { plan }) {
        crate::best_effort::write(&file, text);
    }
}

/// Garde le plan d’une page.
pub fn save_plan(space: &crate::space::Space, reference: &str, plan: &LayoutPlan) -> Result<(), String> {
    let file = plan_file(space, reference);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(&StoredPlan { plan: Some(plan.clone()) }).map_err(|error| error.to_string())?;
    std::fs::write(file, text).map_err(|error| error.to_string())
}

/// Le plan d’une page : `None` si la page n’a jamais été suivie (placée avant les plans), `Some(None)` si elle a été
/// placée sans plan.
pub fn plan_of(space: &crate::space::Space, reference: &str) -> Option<Option<LayoutPlan>> {
    let text = std::fs::read_to_string(plan_file(space, reference)).ok()?;
    Some(serde_json::from_str::<StoredPlan>(&text).ok()?.plan)
}

/// Avertissement de `check` pour une page placée sans plan de mise en page.
pub fn missing_plan_warning(reference: &str) -> String {
    format!(
        "Avertissement : l’objet principal de la page n’est pas dit. En une commande : `alfred layout_plan --page {reference} --main \"<ce que l’utilisateur regarde le plus, et son composant>\" --recipe \"<recette, ou aucune (ta composition)>\"`. `verify` juge ensuite la capture contre lui."
    )
}

/// Identifiants des critères de l’auto-revue, dans l’ordre de `CRITERIA`, puis le critère du plan.
pub const CRITERION_IDS: [&str; 8] = ["recette", "coup-d-oeil", "ecran-rempli", "donnees", "hierarchie", "ui-d-abord", "etats", "themes"];
/// Critère du plan : la zone principale montre l’objet principal.
pub const MAIN_OBJECT_ID: &str = "objet-principal";

/// Le critère du plan, en clair, avec l’objet principal déclaré.
pub fn main_object_criterion(plan: Option<&LayoutPlan>) -> String {
    match plan {
        Some(plan) => format!(
            "Objet principal : la zone dominante (la plus grande, en haut ou à gauche) montre bien l’objet principal du plan, « {} » ; le reste est secondaire (colonne latérale, panneau, barre du haut).",
            plan.main
        ),
        None => "Objet principal : la zone dominante montre ce que l’utilisateur regarde 80 % du temps ; le reste est secondaire (colonne latérale, panneau, barre du haut).".to_string(),
    }
}

/// Une réponse à un critère : « oui : … » ou « non : … », ou l’ancienne forme `{ ok, pourquoi }`. Rend le choix et sa
/// raison.
fn answer_of(answer: &Value) -> Option<(bool, &str)> {
    if let Some(text) = answer.as_str() {
        let text = text.trim();
        // La fin de « oui » ou « non » : « nonante lignes » n’est pas un « non ».
        let after = |word: &str| {
            let head = text.get(..word.len()).filter(|head| head.eq_ignore_ascii_case(word))?;
            let rest = &text[head.len()..];
            (!rest.starts_with(char::is_alphanumeric)).then(|| rest.trim_start_matches(|c: char| !c.is_alphanumeric()))
        };
        return after("oui").map(|why| (true, why)).or_else(|| after("non").map(|why| (false, why)));
    }
    let ok = answer.get("ok").and_then(Value::as_bool)?;
    Some((ok, answer.get("pourquoi").and_then(Value::as_str).map(str::trim).unwrap_or("")))
}

/// Les réponses de l’agent à l’auto-revue (`verify --review`) : `{ critère: "oui : ce qu’il voit" }`. Rend les critères
/// à « non », ou l’erreur qui dit ce qui manque.
pub fn read_review(review: &Value) -> Result<Vec<String>, String> {
    let Some(answers) = review.as_object() else {
        return Err("`review` doit être un objet `{ \"critère\": \"oui : ce que tu vois\" }`.".into());
    };
    let expected: Vec<&str> = CRITERION_IDS.iter().copied().chain([MAIN_OBJECT_ID]).collect();
    let mut missing = Vec::new();
    let mut no = Vec::new();
    for id in &expected {
        match answers.get(*id).and_then(answer_of) {
            Some((_, why)) if why.chars().count() < 8 => missing.push(format!("{id} (sans raison)")),
            Some((true, _)) => {}
            Some((false, why)) => no.push(format!("{id} : {why}")),
            None => missing.push((*id).to_string()),
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "Réponses incomplètes : {}. Réponds à chaque critère de `selfReview.answer` par « oui : … » ou « non : … », avec ce que tu vois, en quelques mots.",
            missing.join(", ")
        ));
    }
    Ok(no)
}

/// Le gabarit de réponse rendu avec la capture : chaque critère, à remplir.
pub fn answer_template() -> Value {
    let mut template = serde_json::Map::new();
    for id in CRITERION_IDS.iter().copied().chain([MAIN_OBJECT_ID]) {
        template.insert(id.to_string(), json!("oui ou non : ce que tu vois, en huit mots"));
    }
    Value::Object(template)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_plan_trouve_le_composant_le_plus_proche() {
        assert!(components().contains(&"ArtifactPreview"), "socle-ui 1.85 : ArtifactPreview au catalogue");
        assert!(components().contains(&"AgentConversation"), "composant d’Alfred lu dans le kit");
        assert_eq!(closest("SlideDeck"), Some("ArtifactPreview"));
        assert_eq!(closest("ChatPanel"), Some("AgentConversation"));
        assert_eq!(closest("Buton"), Some("Button"), "faute de frappe");
        let plan = LayoutPlan::check("x".into(), vec![], "Atelier".into(), vec!["<Page>".into(), "PdfViewer".into()]).unwrap();
        assert_eq!(plan.missing, vec![MissingComponent { name: "PdfViewer".into(), closest: Some("DocumentViewer".into()) }]);
        assert!(LayoutPlan::check(" ".into(), vec![], "Atelier".into(), vec![]).is_err(), "objet principal vide");
        // Le panneau de droite déclare son usage et sa raison.
        assert!(PanelPlan::check("assistant", Some("on parle de la présentation affichée".into())).is_ok());
        assert!(PanelPlan::check("assistant", None).is_err(), "raison manquante");
        assert!(PanelPlan::check("details", Some("x".into())).is_err(), "usage inconnu");
        let outils = PanelPlan::check("Tools", Some("calques du plan".into())).unwrap();
        assert_eq!(outils.role, "tools");
        assert!(outils.composition().contains("sans sélection") && outils.composition().contains("calques du plan"));
    }

    #[test]
    fn l_auto_revue_veut_chaque_critere_avec_sa_raison() {
        let mut answers = serde_json::Map::new();
        for id in CRITERION_IDS.iter().copied().chain([MAIN_OBJECT_ID]) {
            answers.insert(id.into(), json!({ "ok": true, "pourquoi": "vu sur la capture" }));
        }
        assert_eq!(read_review(&Value::Object(answers.clone())), Ok(vec![]));
        answers.insert(MAIN_OBJECT_ID.into(), json!({ "ok": false, "pourquoi": "le chat prend la moitié" }));
        assert_eq!(read_review(&Value::Object(answers.clone())).unwrap().len(), 1);
        answers.insert("etats".into(), json!({ "ok": true, "pourquoi": "oui" }));
        assert!(read_review(&Value::Object(answers.clone())).unwrap_err().contains("etats (sans raison)"));
        // La forme courte : une phrase par critère.
        answers.insert("etats".into(), json!("Oui : la liste vide propose « Ajouter »"));
        answers.insert(MAIN_OBJECT_ID.into(), json!("oui, la liste prend toute la page"));
        assert_eq!(read_review(&Value::Object(answers.clone())), Ok(vec![]));
        answers.insert("etats".into(), json!("non : rien ne dit pourquoi c’est vide"));
        assert_eq!(read_review(&Value::Object(answers.clone())), Ok(vec!["etats : rien ne dit pourquoi c’est vide".to_string()]));
        for sans_choix in ["nonante lignes affichées", "la liste est là", "oui"] {
            answers.insert("etats".into(), json!(sans_choix));
            assert!(read_review(&Value::Object(answers.clone())).is_err(), "{sans_choix}");
        }
        answers.remove("themes");
        assert!(read_review(&Value::Object(answers)).unwrap_err().contains("themes"));
        assert!(read_review(&json!("oui")).is_err());
    }

    #[test]
    fn lit_les_recettes_de_la_version_installee() {
        let recipes = catalog();
        for name in ["Catalog", "KnowledgeBase", "ListDetail", "TriageQueue"] {
            let recipe = recipes.iter().find(|recipe| recipe.name == name).unwrap_or_else(|| panic!("{name} manque"));
            assert!(!recipe.when.is_empty(), "{name} n’a pas de « Quand la prendre »");
            assert_ne!(recipe.title, name, "{name} : titre de la fiche non lu");
        }
        // Jamais de cartes : les recettes faites de cartes ne sont plus proposées.
        for name in ["Dashboard", "TrackingBoard"] {
            assert!(!recipes.iter().any(|recipe| recipe.name == name), "{name} proposée");
        }
        let listing = listing();
        let first = &listing[0];
        assert!(first["sheet"].as_str().unwrap().starts_with("docs/alfred/socle/recipes/"));
        assert!(first["capture"].as_str().unwrap().ends_with("-clair.png"));
    }

    #[test]
    fn lit_la_recette_declaree() {
        let list = |source: &str| matches!(declared(source), Some(Declared::Recipe(r)) if r.name == "ListDetail");
        assert!(list("// Recette : ListDetail\nimport x from \"y\";"));
        assert!(list("import a from \"b\";\n// Recette : ListDetail (vue des ventes)\n"));
        assert!(list("// Recette: ListDetail — factures"));
        assert_eq!(declared("// Recette : aucune (éditeur de règles)"), Some(Declared::None));
        assert_eq!(declared("// Recette : Kanban"), Some(Declared::Unknown("Kanban".into())));
        assert_eq!(declared("import a from \"b\";\nexport default function P() {}"), None);
        // Seules les premières lignes comptent : un commentaire au milieu du code n’est pas une déclaration.
        let late = format!("{}// Recette : ListDetail\n", "const a = 1;\n".repeat(20));
        assert_eq!(declared(&late), None);
    }

    #[test]
    fn refuse_une_page_sans_recette_ou_avec_une_inconnue() {
        assert!(problem("// Recette : ListDetail\n").is_none());
        assert!(problem("// Recette : aucune (conversation)\n").is_none());
        let missing = problem("export default function P() {}").unwrap();
        assert!(missing.starts_with("Page sans recette : refusé"), "{missing}");
        assert!(!crate::design_lint::is_warning(&missing), "{missing}");
        assert!(missing.contains("`ListDetail`") && missing.contains("// Recette :"), "{missing}");
        let unknown = problem("// Recette : Kanban\n").unwrap();
        assert!(unknown.contains("« Kanban »"), "{unknown}");
        let carded = problem("// Recette : Dashboard\n").unwrap();
        assert!(carded.contains("écartée") && !crate::design_lint::is_warning(&carded), "{carded}");
    }

    #[test]
    fn la_revue_donne_la_capture_a_comparer_et_les_criteres() {
        let review = self_review("// Recette : TriageQueue\n", false);
        assert_eq!(review["compareWith"], "docs/alfred/socle/recipes/TriageQueue-clair.png");
        assert_eq!(review["criteria"].as_array().unwrap().len(), CRITERIA.len());
        assert!(review["examples"].as_str().unwrap().contains("examples: true"));
        let without = self_review("export default function P() {}", true);
        assert!(without["compareWith"].is_null() && without["examples"].is_null());
        assert!(CRITERIA.iter().any(|criterion| criterion.starts_with("UI d’abord")));
    }
}
