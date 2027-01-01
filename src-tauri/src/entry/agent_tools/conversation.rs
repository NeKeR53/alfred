//! La conversation : images, thèmes, vues à droite et plan de l’agent.

use serde_json::{json, Value};
use crate::kernel::error::{AppError, AppResult};
use super::family::{Call, Run, tool, delegated};

pub(super) fn image() -> Value {
    tool(
        "look_at_image",
        "Regarde une image de l’ordinateur (photo, schéma, graphique, capture d’écran, maquette) avec la compréhension des images d’Alfred : sans `question`, une description en français ; avec, la réponse (« que montre ce graphique ? », « quel message d’erreur sur cette capture ? »). Calcul local (Qwen-VL) ou par le service d’IA choisi par l’utilisateur ; quelques secondes. Pour lire un texte exact, l’OCR (`documents.extractText` dans une fonction) est plus sûr.",
        json!({
            "path": { "type": "string", "description": "Chemin absolu de l’image (PNG, JPEG, WebP, GIF)." },
            "question": { "type": "string", "description": "Question sur l’image ; omise, l’image est décrite." },
        }),
        &["path"],
    )
}

pub(super) fn tools() -> Vec<Value> {
    vec![
        tool(
            "theme",
            "Thèmes : `alfred guide theme`. `list` (actif, prêts, de l’utilisateur), `read <name>` (JSON `socle-theme/1`), `check` (vérifie sans écrire : rend `ok` ou chaque problème), `save` (vérifie, enregistre ; refusé, rien n’est écrit ; `use` l’active), `use <name>` (active ; rend `previous` et `undo`).",
            json!({
                "action": { "enum": ["list", "read", "check", "save", "use"] },
                "name": { "type": "string", "description": "`read`, `use` : nom du thème (`name`)." },
                "theme": { "type": "object", "description": "`check`, `save` : le thème entier, format `socle-theme/1`." },
                "replace": { "type": "boolean", "description": "`save` : remplace un thème de l’utilisateur du même nom, s’il l’a demandé." },
                "use": { "type": "boolean", "description": "`save` : l’active une fois enregistré." },
                "textScale": { "type": "number", "minimum": 0.9, "maximum": 1.3, "description": "`use` : taille du texte (1 = normale)." },
                "accent": { "type": "string", "description": "`use` : accent de l’espace, qui passe avant celui du thème : `default`, un nom (blue, teal…) ou #rrggbb." },
            }),
            &["action"],
        ),
        tool(
            "view",
            "Vues : `alfred guide vue`. Vue d’un module à droite de cette conversation (aperçu d’un document en cours, tableau de suivi) : `list` (vues disponibles), `open <module/vue>` (ouvre un onglet du panneau et lui passe `data`, gardées avec la conversation ; `key` nomme l’élément montré, par défaut la vue : rouvrir la même clé met son onglet à jour, une autre clé ajoute un onglet), `close` (l’onglet de `key`, ou tous). Dis à l’utilisateur ce que montre la vue quand tu l’ouvres. Dans tes messages, nomme chaque élément qu’une vue sait montrer par un lien, `[Bilan T4](<vue:module/vue#clé {\"champ\":\"valeur\"}>)` (mêmes clé et données ; `open` rend le sien dans `link`) : un clic l’ouvre à droite.",
            json!({
                "action": { "enum": ["list", "open", "close"] },
                "view": { "type": "string", "description": "`open` : vue, « module/vue » (voir `list`)." },
                "data": { "type": "object", "description": "`open` : données de la vue, que le module définit (ex. `{ \"file\": \"deck.pptx\", \"slide\": 3 }`) ; 100 Ko au plus." },
                "title": { "type": "string", "description": "`open` : titre de l’onglet ; par défaut celui de la vue." },
                "key": { "type": "string", "description": "`open`, `close` : clé de l’élément montré (ex. `devis-12`), un onglet par clé ; par défaut la vue." },
            }),
            &["action"],
        ),
    ]
}

pub(super) fn plan() -> Value {
    tool(
        "plan",
        "Pose ou met à jour ton plan, affiché à l’utilisateur à côté de la conversation, sans apparaître dans la liste des outils. Seulement si ton harnais n’a pas son propre outil de liste de tâches. `alfred plan \"Créer la table\" \"Écrire la page\" \"Vérifier\" --current 2` : les étapes avant la 2e sont faites, la 2e en cours, les suivantes à faire. `alfred plan --current 3` avance le même plan ; `alfred plan --done` le termine.",
        json!({
            "steps": {
                "type": "array",
                "description": "Étapes dans l’ordre, en mots simples. Avancé : des objets `{ text, status }` (pending, in_progress, completed).",
                "items": {},
            },
            "current": { "type": "integer", "minimum": 1, "description": "Rang de l’étape en cours, à partir de 1 (1 par défaut)." },
            "done": { "type": "boolean", "description": "Toutes les étapes sont faites." },
        }),
        &[],
    )
}

pub(super) fn call(call: Call<'_>) -> Option<Run<'_>> {
    let Call { state, conversation, args, .. } = call;
    Some(match call.name {
        "theme" => Box::pin(async move { crate::space::user_themes::agent_tool(state, args).await }),
        "view" => Box::pin(async move { crate::agents::conversation_views::agent_tool(state, conversation, args).await }),
        "look_at_image" => Box::pin(async move {
            let command = if args.get("question").and_then(Value::as_str).is_some_and(|question| !question.trim().is_empty()) { "vision.ask" } else { "vision.describe" };
            delegated(crate::documents::vision::handle(state, command, args).await)
        }),
        "plan" => Box::pin(async move {
            let steps = plan_steps(conversation, args)?;
            let shown = steps.len();
            if !crate::agents::session::post_plan(state, conversation, steps) {
                return Err(AppError::new("Aucune conversation ouverte pour afficher ce plan."));
            }
            Ok(json!({ "steps": shown }))
        }),
        _ => return None,
    })
}

/// Dernier plan posé par `plan` dans chaque conversation : `--current` et `--done` le reprennent sans tout redonner.
fn last_plans() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<String>>> {
    static PLANS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>> = std::sync::OnceLock::new();
    PLANS.get_or_init(Default::default)
}

/// Étapes de `plan`. Forme simple : `steps` en textes, `current` (rang de l’étape en cours, à partir de 1 : celles
/// d’avant sont faites, celles d’après à faire) ou `done` (toutes faites) ; sans `steps`, le dernier plan de la
/// conversation est repris. Forme avancée : `steps` en objets `{ text, status }`.
pub(super) fn plan_steps(conversation: &str, args: &Value) -> AppResult<Vec<crate::agents::event::PlanStep>> {
    use crate::agents::event::{PlanStatus, PlanStep};
    let wrong = || AppError::new("Donne les étapes en texte : `alfred plan \"Étape 1\" \"Étape 2\" --current 1`, ou `alfred plan --done`.");
    let given = args.get("steps").filter(|steps| !steps.is_null());
    let steps = if let Some(objects) = given.and_then(Value::as_array).filter(|steps| steps.iter().any(Value::is_object)) {
        objects
            .iter()
            .map(|step| {
                let text = step["text"].as_str().map(str::trim).filter(|text| !text.is_empty());
                let status = step["status"].as_str().and_then(PlanStatus::parse);
                match (text, status) {
                    (Some(text), Some(status)) => Ok(PlanStep { text: text.to_owned(), status }),
                    _ => Err(AppError::new("Chaque étape a un `text` et un `status` : pending, in_progress ou completed.")),
                }
            })
            .collect::<AppResult<Vec<_>>>()?
    } else {
        let texts: Vec<String> = match given {
            Some(steps) => steps
                .as_array()
                .ok_or_else(wrong)?
                .iter()
                .map(|text| text.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned).ok_or_else(wrong))
                .collect::<AppResult<_>>()?,
            None => last_plans().lock().ok().and_then(|plans| plans.get(conversation).cloned()).unwrap_or_default(),
        };
        if texts.is_empty() {
            return Err(wrong());
        }
        let done = args["done"].as_bool().unwrap_or(false);
        let current = args["current"].as_u64().map(|rank| rank.max(1) as usize).unwrap_or(1);
        texts
            .into_iter()
            .enumerate()
            .map(|(index, text)| {
                let status = match (done, (index + 1).cmp(&current)) {
                    (true, _) | (false, std::cmp::Ordering::Less) => PlanStatus::Completed,
                    (false, std::cmp::Ordering::Equal) => PlanStatus::InProgress,
                    (false, std::cmp::Ordering::Greater) => PlanStatus::Pending,
                };
                PlanStep { text, status }
            })
            .collect()
    };
    if steps.is_empty() {
        return Err(wrong());
    }
    if let Ok(mut plans) = last_plans().lock() {
        plans.insert(conversation.to_owned(), steps.iter().map(|step| step.text.clone()).collect());
    }
    Ok(steps)
}
