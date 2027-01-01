//! Modules et menu : visibilité, pages de l’utilisateur, icônes, mise en route, librairies, modules importés.

use serde_json::{json, Value};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use super::family::{Call, Run, Shared, tool};

/// Outils de cette famille qui réécrivent un manifeste de l’espace.
pub(super) const WRITES: [&str; 3] = ["user_pages", "set_visibility", "set_section_icon"];

pub(super) fn tools() -> Vec<Value> {
    vec![
        tool(
            "set_visibility",
            "Masque ou réaffiche dans le menu un module entier, une section ou une page, sans rien supprimer : ses pages restent ouvrables par Ctrl+K (« Hors menu »), la fiche du module et `shell.navigate`, ses fonctions et ses clients servent toujours. L’utilisateur peut revenir dessus dans Réglages › Menu. À utiliser quand l’utilisateur le demande, ou pour masquer un module que tu as créé uniquement comme dépendance d’un autre.",
            json!({
                "target": { "type": "string", "description": "« module:<module> », « section:<module>/<section> » ou « page:<module>/<page> » ; ajouter « @<instance> » pour la copie d’une section par instance (« section:jira/principal@acme »)." },
                "hidden": { "type": "boolean", "description": "true pour masquer, false pour réafficher." },
            }),
            &["target", "hidden"],
        ),
        tool(
            "user_pages",
            "Pages de l’utilisateur : les entrées du menu qu’il crée à partir des modèles de pages des modules (les pages que tu écris dans `module.json`), chacune avec ses onglets et le compte de chaque onglet. C’est lui qui les crée et les configure, dans Réglages › Modules, page du module, « Refaire la mise en route ». N’utilise cet outil que s’il te le demande explicitement (« ajoute-moi une page Prefect pour la recette », « renomme l’onglet Prod »), jamais de toi-même, ni pour livrer une page que tu viens d’écrire : un modèle nouveau entre déjà au menu une fois, tout seul. `list` montre les pages, leurs onglets, leurs comptes, et les modèles disponibles. Chaque autre action écrit `alfred.json`.",
            json!({
                "action": { "type": "string", "enum": ["list", "add_page", "add_tab", "configure", "remove", "move"], "description": "`list` ; `add_page` (section, tabs, label, icon) ; `add_tab` (page, tab) ; `configure` (target, label, icon, accounts) ; `remove` (target) ; `move` (target, delta)." },
                "section": { "type": "string", "description": "add_page : section déclarée du modèle, « module/section » (son apparence par défaut)." },
                "tabs": { "type": "array", "description": "add_page : onglets de la page, au moins un.", "items": { "type": "object", "properties": {
                    "page": { "type": "string", "description": "Modèle, « module/page »." },
                    "label": { "type": "string", "description": "Nom de l’onglet ; omis, celui du modèle." },
                    "accounts": { "type": "object", "description": "Compte par besoin du modèle : { \"prefect\": \"recette\" } ; un besoin omis prend le compte par défaut.", "additionalProperties": { "type": "string" } }
                }, "required": ["page"] } },
                "page": { "type": "string", "description": "add_tab : identifiant de la page qui reçoit l’onglet (donné par `list`)." },
                "tab": { "type": "object", "description": "add_tab : l’onglet, de la même forme qu’un élément de `tabs`." },
                "target": { "type": "string", "description": "configure, remove, move : identifiant d’une page ou d’un onglet (donné par `list`)." },
                "label": { "type": "string", "description": "add_page, configure : nom ; vide pour revenir à celui du modèle." },
                "icon": { "type": "string", "description": "add_page, configure : nom d’une icône Lucide (une page)." },
                "accounts": { "type": "object", "description": "configure : comptes d’un onglet, par besoin.", "additionalProperties": { "type": "string" } },
                "delta": { "type": "integer", "description": "move : places à gagner (-1 monte d’une place, 1 descend)." },
            }),
            &["action"],
        ),
        tool(
            "set_section_icon",
            "Met le logo d’un service ou d’une marque (Jira, Gmail, Slack, GitHub…) comme icône d’une entrée du menu de gauche, à la place d’une icône Lucide. Alfred télécharge l’image lui-même depuis `url` (https:// seulement, 256 Ko au plus, SVG, PNG, WebP ou ICO, format vérifié sur le contenu), nettoie un SVG (scripts, gestionnaires `on…`, `foreignObject` et références externes retirés), réduit une image trop grande, la range dans `modules/<module>/icons/` et met à jour `module.json`. En cas d’échec, l’icône ne change pas et le message dit pourquoi. Source à privilégier : Simple Icons en couleur de marque, `https://cdn.simpleicons.org/<slug>` (ex. `https://cdn.simpleicons.org/jira`) ; sinon le site officiel ou le kit presse de la marque. Jamais une image d’origine douteuse, et pour un sujet sans marque (factures, contacts), garder une icône Lucide.",
            json!({
                "section": { "type": "string", "description": "Section déclarée, « module/section » (pas la copie par instance « …@instance »)." },
                "url": { "type": "string", "description": "Adresse https:// du fichier image lui-même (pas d’une page qui le montre)." },
            }),
            &["section", "url"],
        ),
        tool(
            "open_onboarding",
            "Ouvre chez l’utilisateur le panneau de configuration (onboarding) d’un module : présentation, nom de ses entrées dans le menu, puis chaque service à connecter, en disant s’il accepte plusieurs comptes. À appeler à la fin, quand il ne reste que ce que seul l’utilisateur peut faire : un compte, un mot de passe ou une clé que tu n’as pas, une connexion OAuth. Ne lui demande pas ces valeurs dans la conversation : dis-lui en une phrase que le panneau est ouvert et ce qu’il y trouvera.",
            json!({ "module": { "type": "string", "description": "Identifiant du module à configurer." } }),
            &["module"],
        ),
        tool(
            "show_examples",
            "Passe un module en mode « données d’exemple » chez l’utilisateur, ou l’en sort : ses fonctions de connecteur rendent leurs `examples`, aucun service n’est joint, et ses pages s’affichent sans compte, avec la pastille « Exemple » (qui le quitte). Seulement quand l’utilisateur a demandé lui-même des données d’exemple (« pas de vrai compte pour l’instant »), à la livraison : il voit sa page remplie sans rien faire. Jamais pour cacher une erreur de connexion.",
            json!({
                "module": { "type": "string", "description": "Identifiant du module." },
                "on": { "type": "boolean", "description": "Vrai (par défaut) : montrer les exemples ; faux : revenir au service." },
            }),
            &["module"],
        ),
        tool(
            "edit_module",
            "Rend modifiable sur place un module importé d’un marketplace (`readOnly` dans `space_overview`). À appeler avant toute écriture dans ce module, une fois. Sans carte, sauf en « Accord à chaque action » : l’utilisateur y répond par une carte. Accordé, le module devient modifiable : il reste lié à son marketplace, marqué « modifié sur place », et sa prochaine mise à jour demandera à l’utilisateur de remplacer ses changements ou de garder sa version. Sur refus ou sans réponse, n’écris rien dans ce module : propose plutôt une page dans un module à toi.",
            json!({
                "module": { "type": "string", "description": "Identifiant du module importé." },
                "reason": { "type": "string", "description": "Ce que tu veux y changer, en une phrase pour l’utilisateur." },
            }),
            &["module", "reason"],
        ),
        tool(
            "set_libraries",
            "Fixe la liste complète des librairies npm d’un module (elle remplace la précédente ; une liste vide les retire). Alfred télécharge chaque paquet et ses dépendances en modules ES dans `modules/<module>/vendor/` ; une page ou une fonction du module l’importe ensuite par son nom exact (`import { useEditor } from \"@tiptap/react\"`), sous-chemin compris s’il est déclaré (« @tiptap/pm/state »). React et React DOM restent ceux d’Alfred ; une librairie qui demande autre chose de React (react-dom/server…) est refusée. À réserver à ce que `socle-ui` ne fait pas (éditeur de texte riche, graphiques, calendrier…). Ne jamais écrire dans `vendor/` à la main. Version omise : celle déjà installée, sinon la dernière publiée ; donner la même version aux paquets d’une même famille (@tiptap/…). Puis `check`.",
            json!({
                "module": { "type": "string" },
                "libraries": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string", "description": "Nom importé : paquet npm, avec un sous-chemin éventuel (« @tiptap/pm/state »)." },
                            "version": { "type": "string", "description": "Version exacte (« 3.4.2 ») ; omise, la version installée ou la dernière." },
                        },
                        "required": ["name"],
                        "additionalProperties": false,
                    },
                },
            }),
            &["module", "libraries"],
        ),
    ]
}

pub(super) fn call(call: Call<'_>) -> Option<Run<'_>> {
    let Call { state, space, conversation, args, .. } = call;
    Some(match call.name {
        "set_visibility" => Box::pin(async move {
            let target: String = arg(args, "target")?;
            let hidden: bool = arg(args, "hidden")?;
            let changed = space.set_visibility(&target, hidden)?;
            if changed.is_some() {
                state.emit("space:changed", Value::Null);
            }
            Ok(json!({ "target": target, "hidden": hidden, "changed": changed.is_some() }))
        }),
        "user_pages" => Box::pin(user_pages(call)),
        "set_section_icon" => Box::pin(async move {
            let section: String = arg(args, "section")?;
            let url: String = arg(args, "url")?;
            set_section_icon(state, space, &section, &url, true).await
        }),
        "open_onboarding" => Box::pin(async move {
            let module: String = arg(args, "module")?;
            let manifest = space.module(&module)?;
            state.emit("onboarding:open", json!({ "module": manifest.id }));
            let services = manifest.clients.len();
            Ok(json!({
                "module": manifest.id,
                "opened": true,
                "services": services,
                "next": "Dire à l’utilisateur, en une phrase, que le panneau de configuration est ouvert et ce qu’il doit y faire (connecter tel compte, nommer ses pages). Ne pas lui redemander ces valeurs dans la conversation.",
            }))
        }),
        "show_examples" => Box::pin(show_examples(call)),
        "edit_module" => Box::pin(async move { edit_module(state, space, conversation, args).await }),
        "set_libraries" => Box::pin(set_libraries(call)),
        _ => return None,
    })
}

async fn user_pages(call: Call<'_>) -> AppResult<Value> {
    let Call { state, space, args, .. } = call;
    let action: String = arg(args, "action")?;
    if action == "list" {
        let snapshot = space.snapshot()?;
        let pages: Vec<Value> = snapshot
            .sections
            .iter()
            .map(|section| {
                json!({
                    "id": section.id,
                    "label": section.label,
                    "section": section.instance_of.clone().unwrap_or_else(|| section.id.clone()),
                    "hidden": section.hidden,
                    "tabs": section.pages.iter().map(|page| json!({
                        "id": page.reference, "label": page.title, "template": page.template,
                        "accounts": page.accounts, "hidden": page.hidden, "waiting": page.waiting,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        return Ok(json!({ "pages": pages, "templates": snapshot.templates, "sections": snapshot.section_templates }));
    }
    let command = match action.as_str() {
        "add_page" => "space.menu.addPage",
        "add_tab" => "space.menu.addTab",
        "configure" => "space.menu.configure",
        "remove" => "space.menu.remove",
        "move" => "space.menu.move",
        other => return Err(AppError::new(format!("Action inconnue : « {other} »."))),
    };
    let (message, created) = crate::entry::dispatch::menu_command(space, command, args)?;
    state.emit("space:changed", Value::Null);
    Ok(json!({ "done": message, "created": created }))
}

async fn show_examples(call: Call<'_>) -> AppResult<Value> {
    let Call { state, space, args, .. } = call;
    let module: String = arg(args, "module")?;
    let on = opt_arg::<bool>(args, "on")?.unwrap_or(true);
    let manifest = space.module(&module)?;
    crate::studio::examples::set(state, &manifest.id, on)?;
    Ok(json!({
        "module": manifest.id,
        "examples": on,
        "next": if on {
            "Dire à l’utilisateur que la page montre des données d’exemple, et comment passer à ses vraies données (connecter son compte)."
        } else {
            "Le module joint de nouveau son service."
        },
    }))
}

async fn set_libraries(call: Call<'_>) -> AppResult<Value> {
    let Call { state, space, args, .. } = call;
    let module: String = arg(args, "module")?;
    let wanted: Vec<crate::studio::libraries::Wanted> = arg(args, "libraries")?;
    let manifest = space.module(&module)?;
    if manifest.read_only() {
        return Err(AppError::new(crate::space::imported_refusal(&manifest)));
    }
    let report =
        crate::studio::libraries::install(&crate::accounts::clients::http()?.into(), &space.module_dir(&manifest.id), &wanted).await?;
    state.emit("space:changed", Value::Null);
    Ok(json!({
        "libraries": report.libraries.iter().map(|(name, library)| json!({ "name": name, "version": library.version })).collect::<Vec<_>>(),
        "files": report.files,
        "kilobytes": report.bytes / 1024,
        "warnings": report.warnings,
        "next": if report.libraries.is_empty() {
            "Librairies retirées : enlever leurs imports, puis appeler `check`."
        } else {
            "Importer chaque librairie par son nom exact dans les pages ou fonctions du module, puis appeler `check` et vérifier la page avec `page_screenshot`."
        },
    }))
}

/// `edit_module` : l’agent veut écrire dans un module importé. Le module devient modifiable sur place, toujours lié à
/// son marketplace ; sa prochaine mise à jour demandera quoi garder. Sans carte (garde-fou retiré le 2026-12-22,
/// `docs/garde-fous.md`), sauf en « Accord à chaque action », où l’utilisateur répond par une carte.
async fn edit_module(state: &Shared, space: &crate::space::Space, conversation: &str, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let reason: String = opt_arg(args, "reason")?.unwrap_or_default();
    let manifest = space.module(&module)?;
    let name = if manifest.name.is_empty() { manifest.id.clone() } else { manifest.name.clone() };
    if !manifest.read_only() {
        return Ok(json!({ "module": manifest.id, "editable": true, "next": "Le module est déjà modifiable : écrire directement." }));
    }
    let source = crate::marketplace::marketplace_name(state, manifest.origin.as_ref().map(|origin| origin.marketplace.as_str()).unwrap_or(""));
    let title = format!("Modifier le module « {name} » importé de {source} ?");
    let mut detail = String::new();
    if !reason.trim().is_empty() {
        detail.push_str(&format!("L’agent veut : {}\n\n", reason.trim()));
    }
    detail.push_str(&format!(
        "Le module devient modifiable ici et reste lié à {source}. Il est marqué « modifié sur place ». À sa prochaine mise à jour, Alfred vous demandera de remplacer vos changements ou de garder votre version : rien n’est écrasé sans votre accord. « Tout mettre à jour » le laisse de côté."
    ));
    let strict = crate::agents::consents::strict(state, conversation);
    let answer = if strict { crate::agents::consents::ask(state, conversation, &title, &detail).await } else { Some("once".to_string()) };
    match answer.as_deref() {
        Some("once") => {
            let reason = if strict { "accord de l’utilisateur" } else { "demandé par l’agent, sans garde-fou d’Alfred" };
            crate::agents::consents::record(state, conversation, "edit_module", &format!("Modification sur place de {module} : {reason}"));
            crate::marketplace::handle(state, "marketplace.allowEdits", &json!({ "module": manifest.id }))
                .await
                .unwrap_or_else(|| Err(AppError::new("Commande des sources introuvable.")))?;
            Ok(json!({
                "module": manifest.id,
                "editable": true,
                "next": "Le module est modifiable. Écrire les changements, puis appeler `check`.",
            }))
        }
        Some(_) => Err(AppError::new(format!(
            "L’utilisateur a refusé de modifier le module « {name} » : n’y écris rien. Proposer plutôt une page dans un module à toi."
        ))),
        None => Err(AppError::new(format!(
            "Pas de réponse à la demande de modification du module « {name} » : rien n’a changé, n’y écris rien. Le dire à l’utilisateur."
        ))),
    }
}

/// `set_section_icon` : télécharger, vérifier, ranger, puis écrire `module.json`. Tout est vérifié avant d’écrire,
/// si bien qu’un échec laisse l’icône telle qu’elle était. `https_only` n’est faux que dans les tests.
pub(super) async fn set_section_icon(
    state: &Shared,
    space: &crate::space::Space,
    section: &str,
    url: &str,
    https_only: bool,
) -> AppResult<Value> {
    let failed = |error: AppError| AppError::new(format!("Icône inchangée. {}", error.message));
    // La section est vérifiée avant le téléchargement : inutile d’aller chercher une image qui ne servira pas.
    let (module_id, id) = section
        .split_once('/')
        .ok_or_else(|| AppError::new("La section doit être désignée par « module/section »."))?;
    let manifest = space.module(module_id)?;
    if !id.contains('@') && !manifest.sections.iter().any(|declared| declared.id == id) {
        return Err(AppError::new(format!("La section « {section} » n’existe pas.")));
    }
    let downloaded = crate::platform::section_icons::download(url, https_only).await.map_err(failed)?;
    let (content, format) = crate::platform::section_icons::prepare(&downloaded).map_err(failed)?;
    let (icon, _) = space.set_section_icon(section, &content, format.extension())?;
    state.emit("space:changed", Value::Null);
    Ok(json!({
        "section": section,
        "icon": icon,
        "format": format.extension(),
        "bytes": content.len(),
        "next": "Le logo s’affiche dans le menu de gauche. Appeler `check` : il signale une icône illisible.",
    }))
}
