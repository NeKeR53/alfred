//! Apparence d’un agent (D-722, maquette validée le 2026-12-22) : son icône et sa couleur. L’icône est une icône
//! Lucide de la liste (`agentIcons.json`), ou une image rangée dans son dossier (`agents/<id>/icon.svg`) : le logo
//! d’une marque, téléchargé et vérifié comme le logo d’une entrée du menu (`section_icons`), ou une image fournie.
//! La couleur est une des teintes d’identité de socle-ui. Alfred, l’agent lui-même ou l’utilisateur la changent à la
//! demande, sans carte d’accord (principe du 2026-12-22, AP-93).

use serde_json::{json, Value};

use super::{agent_dir, glyph, find, fingerprint, icon_names, lock_db, set_approval, write_files, Definition, ALFRED, BUILDER, CHANGED};
use crate::kernel::error::{AppError, AppResult};
use crate::platform::section_icons::{self, Format};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Teintes d’identité de socle-ui (`HUES`), dans son ordre.
pub const HUES: [&str; 8] = ["steel", "blue", "violet", "pink", "red", "orange", "green", "teal"];
/// Nom de l’image d’un agent dans son dossier, sans l’extension.
const IMAGE: &str = "icon";

/// Une icône image d’agent : `icon.<svg|png|webp|ico>`, rien d’autre.
pub fn is_image(icon: &str) -> bool {
    icon.strip_prefix("icon.").is_some_and(|extension| ["svg", "png", "webp", "ico"].contains(&extension))
}

/// L’icône est acceptable : un nom de la liste, ou l’image déjà rangée dans le dossier de l’agent.
pub fn checked_icon(space: &Space, id: &str, icon: &str) -> AppResult<()> {
    if icon_names().contains(&icon) || (is_image(icon) && agent_dir(space, id).join(icon).is_file()) {
        return Ok(());
    }
    Err(AppError::new(format!(
        "Icône inconnue : choisis parmi {}, ou pose tout nom Lucide, un SVG ou un logo avec `set_agent_icon` (`icon`, `svg`, `url` ou `brand`).",
        icon_names().join(", ")
    )))
}

pub fn checked_hue(hue: &str) -> AppResult<()> {
    if HUES.contains(&hue) {
        return Ok(());
    }
    Err(AppError::new(format!("Couleur inconnue : choisis parmi {}.", HUES.join(", "))))
}

/// Adresse `data:` de l’image d’un agent, pour la coquille ; `None` pour une icône de la liste ou une image illisible.
pub fn image_url(space: &Space, definition: &Definition) -> Option<String> {
    let icon = definition.icon.as_deref().filter(|icon| is_image(icon))?;
    section_icons::data_url(&agent_dir(space, &definition.id), icon).ok()
}

/// Le dessin de l’image d’un agent (AP-164) : un SVG d’une seule couleur, montré comme une icône de la liste.
pub fn glyph(space: &Space, definition: &Definition) -> Option<Value> {
    let icon = definition.icon.as_deref().filter(|icon| is_image(icon) && icon.ends_with(".svg"))?;
    let path = agent_dir(space, &definition.id).join(icon);
    if std::fs::metadata(&path).ok()?.len() > section_icons::MAX_BYTES as u64 {
        return None;
    }
    glyph::glyph_of(&std::fs::read(path).ok()?)
}

/// Ce que donnerait une image sans l’enregistrer : son adresse `data:` nettoyée et son dessin (la fiche l’aperçoit).
pub async fn preview(args: &Value, https_only: bool) -> AppResult<Value> {
    let Some((content, format)) = image_from(args, https_only).await? else {
        return Err(AppError::new("Rien à montrer : donne `svg`, `data`, `path`, `url` ou `brand`."));
    };
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(&content);
    let glyph = (format == Format::Svg).then(|| glyph::glyph_of(&content)).flatten();
    Ok(json!({ "data": format!("data:{};base64,{data}", format.mime()), "glyph": glyph }))
}

/// Adresse du logo d’une marque chez Simple Icons, en couleur de marque : « Google Drive » → `googledrive`.
fn brand_url(brand: &str) -> AppResult<String> {
    let slug: String = brand.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if slug.is_empty() {
        return Err(AppError::new("Donnez le nom de la marque (Telegram, Gmail, Jira…)."));
    }
    Ok(format!("https://cdn.simpleicons.org/{slug}"))
}

/// Ce que demande un changement d’apparence.
#[derive(Default)]
pub struct Change {
    /// Nouvelle image, déjà vérifiée et nettoyée.
    pub image: Option<(Vec<u8>, Format)>,
    /// Icône de la liste ; `Some(None)` revient à l’icône tirée de son métier.
    pub icon: Option<Option<String>>,
    /// Couleur ; `Some(None)` revient à la couleur de l’app.
    pub hue: Option<Option<String>>,
}

/// Image d’une adresse https:// (`url`), d’une marque (`brand`), d’un fichier local (`path`) ou d’un SVG écrit
/// (`svg`), vérifiée et nettoyée.
async fn image_from(args: &Value, https_only: bool) -> AppResult<Option<(Vec<u8>, Format)>> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_string);
    let failed = |error: AppError| AppError::new(format!("Icône inchangée. {}", error.message));
    let bytes = if let Some(url) = text("url") {
        section_icons::download(&url, https_only).await.map_err(failed)?
    } else if let Some(brand) = text("brand") {
        let url = brand_url(&brand)?;
        section_icons::download(&url, https_only)
            .await
            .map_err(|_| AppError::new(format!("Icône inchangée. Pas de logo « {brand} » chez Simple Icons : donne l’adresse https:// du logo officiel (`url`).")))?
    } else if let Some(svg) = text("svg") {
        svg.into_bytes()
    } else if let Some(data) = text("data") {
        use base64::Engine;
        let data = data.split_once("base64,").map_or(data.as_str(), |(_, rest)| rest);
        base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| AppError::new("Icône inchangée. Image illisible."))?
    } else if let Some(file) = text("path") {
        let metadata = tokio::fs::metadata(&file).await.map_err(|_| AppError::new(format!("Icône inchangée. Fichier « {file} » introuvable.")))?;
        if metadata.len() > section_icons::MAX_BYTES as u64 {
            return Err(AppError::new(format!("Icône inchangée. L’image dépasse {} Ko.", section_icons::MAX_BYTES / 1024)));
        }
        tokio::fs::read(&file).await?
    } else {
        return Ok(None);
    };
    Ok(Some(section_icons::prepare(&bytes).map_err(failed)?))
}

/// Lit un changement d’apparence : `url`, `brand`, `data`, `svg` ou `path` pour une image ; `icon` pour une icône de la
/// liste ou tout nom Lucide (`null` : celle de son métier) ; `hue` pour la couleur (`null` : celle de l’app).
pub async fn change_from(args: &Value, https_only: bool) -> AppResult<Change> {
    let optional = |key: &str| -> AppResult<Option<Option<String>>> {
        Ok(match args.get(key) {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(value)) if value.trim().is_empty() || value.trim() == "default" => Some(None),
            Some(Value::String(value)) => Some(Some(value.trim().to_string())),
            Some(_) => return Err(AppError::new(format!("« {key} » doit être un texte."))),
        })
    };
    let mut change = Change { image: image_from(args, https_only).await?, icon: optional("icon")?, hue: optional("hue")? };
    // Une icône Lucide hors de la liste se range comme un dessin : la pastille la montre sans charger tout Lucide.
    if change.image.is_none() {
        if let Some(Some(name)) = &change.icon {
            if let Some(svg) = (!icon_names().contains(&name.as_str())).then(|| glyph::library_svg(name)).flatten() {
                change.image = Some((svg.into_bytes(), Format::Svg));
                change.icon = None;
            }
        }
    }
    if change.image.is_none() && change.icon.is_none() && change.hue.is_none() {
        return Err(AppError::new("Rien à changer : donne `brand`, `url` ou `path` pour un logo, `svg` pour un dessin, `icon` pour une icône, `hue` pour une couleur."));
    }
    Ok(change)
}

/// Une seule image dans le dossier : celle de la fiche.
pub(super) fn keep_only_image(dir: &std::path::Path, kept: Option<&str>) {
    for extension in ["svg", "png", "webp", "ico"] {
        let name = format!("{IMAGE}.{extension}");
        if kept != Some(name.as_str()) {
            let _ = std::fs::remove_file(dir.join(&name));
        }
    }
}

/// Applique le changement à la fiche `id` : l’image est rangée, puis la fiche réécrite.
pub fn apply(state: &AppState, id: &str, change: Change) -> AppResult<Value> {
    if id == ALFRED || id == BUILDER {
        return Err(AppError::new("Alfred et Builder gardent leur icône : la clochette et le marteau."));
    }
    let Some(agent) = find(state, id)? else {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    };
    if let Some(error) = &agent.error {
        return Err(AppError::new(format!("La fiche de l’agent « {id} » est illisible : {error}")));
    }
    let space = state.space()?;
    let dir = agent_dir(&space, id);
    let before = super::undo::snapshot(state, id)?;
    let mut definition = agent.definition.clone();
    if let Some(Some(icon)) = &change.icon {
        checked_icon(&space, id, icon)?;
    }
    if let Some(Some(hue)) = &change.hue {
        checked_hue(hue)?;
    }
    if let Some(icon) = change.icon {
        definition.icon = icon;
    }
    if let Some(hue) = change.hue {
        definition.hue = hue;
    }
    let mut written = None;
    if let Some((content, format)) = &change.image {
        let name = format!("{IMAGE}.{}", format.extension());
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(&name), content)?;
        written = Some(name.clone());
        definition.icon = Some(name);
    }
    // Relues du disque avec leur dernier saut de ligne, que l’écriture remet.
    let instructions = agent.instructions.trim_end();
    {
        let db = lock_db(state)?;
        write_files(&space, &definition, instructions)?;
        set_approval(&db, &space, id, Some(&fingerprint(&definition, instructions)), &agent.created_by)?;
    }
    keep_only_image(&dir, definition.icon.as_deref());
    super::undo::record(state, id, before)?;
    state.emit(CHANGED, Value::Null);
    Ok(json!({
        "agent": id,
        "icon": definition.icon(),
        "hue": definition.hue,
        "image": written,
        "next": "L’icône s’affiche dans la pastille, le menu des agents, son panneau et sa fiche. Dis-le à l’utilisateur en une phrase.",
    }))
}

/// Outil `set_agent_icon` (Alfred, ou tout agent, pour lui-même ou un autre).
pub async fn set_agent_icon(state: &std::sync::Arc<AppState>, args: &Value, https_only: bool) -> AppResult<Value> {
    let id = args
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| AppError::new("Donne l’agent (`agent`), par son identifiant : `alfred agents` les liste."))?
        .to_string();
    let change = change_from(args, https_only).await?;
    let worker = state.clone();
    crate::kernel::blocking::blocking(move || apply(&worker, &id, change)).await
}

pub fn tool() -> Value {
    super::tool(
        "set_agent_icon",
        "Change l’icône ou la couleur d’un agent, à la demande (« mets le logo de Telegram sur l’agent Telegram ») : sans carte. Logo d’une marque : `brand` (« Telegram », « Gmail », « Jira » : Alfred prend le logo officiel chez Simple Icons, en couleur de marque) ; sinon `url`, l’adresse https:// du logo officiel (site ou kit presse de la marque, jamais une image d’origine douteuse) ; ou `path`, une image donnée par l’utilisateur (SVG, PNG, WebP ou ICO, 256 Ko au plus). `svg` : le texte d’un SVG que tu dessines (24×24, trait 2, bouts ronds, `currentColor`, sans texte) ; un SVG d’une seule couleur prend la couleur du texte, en clair comme en sombre. Alfred vérifie le format, nettoie un SVG et range l’image dans le dossier de l’agent ; en cas d’échec, rien ne change. `icon` : à la place, une icône de la liste ou tout autre nom Lucide (« bike », « shuttlecock ») (vide : celle de son métier). `hue` : sa couleur (vide : celle de l’app) ; un logo garde ses couleurs. Alfred et Builder gardent la leur.",
        json!({
            "agent": { "type": "string", "description": "Identifiant de l’agent (`alfred agents`)." },
            "brand": { "type": "string", "description": "Nom de la marque dont poser le logo." },
            "url": { "type": "string", "description": "Adresse https:// du fichier image du logo lui-même." },
            "path": { "type": "string", "description": "Chemin absolu d’une image sur le poste." },
            "svg": { "type": "string", "description": "Texte d’un SVG à poser comme icône." },
            "icon": { "type": "string", "description": format!("Nom d’une icône Lucide (en anglais), par exemple : {}.", icon_names().join(", ")) },
            "hue": { "enum": HUES, "description": "Couleur de l’agent, montrée derrière son icône." },
        }),
        &["agent"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_names_become_simple_icons_slugs() {
        assert_eq!(brand_url("Telegram").unwrap(), "https://cdn.simpleicons.org/telegram");
        assert_eq!(brand_url("Google Drive").unwrap(), "https://cdn.simpleicons.org/googledrive");
        assert_eq!(brand_url("Monday.com").unwrap(), "https://cdn.simpleicons.org/mondaycom");
        assert!(brand_url(" .. ").is_err());
    }

    const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" onload="alert(1)"><script>alert(2)</script><path fill="#26A5E4" d="M0 0h24v24H0z"/></svg>"##;

    /// D-722 : à la demande, un agent reçoit le logo d’une marque et une couleur, sans carte.
    /// Un logo refusé ne change rien ; revenir à une icône de la liste retire l’image.
    #[tokio::test]
    async fn an_agent_gets_a_brand_logo_and_a_color_on_request() {
        use axum::{http::header, routing::get, Router};
        let dir = tempfile::tempdir().unwrap();
        let state = std::sync::Arc::new(AppState::new(&dir.path().join("data")).unwrap());
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space.clone()));
        let card = json!({ "name": "Telegram", "mission": "Suit le chat Telegram.", "instructions": "Réponds.", "skills": [] });
        super::super::save_by_user(&state, &card).unwrap();
        let router = Router::new()
            .route("/telegram.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], LOGO) }))
            .route("/page", get(|| async { ([(header::CONTENT_TYPE, "text/html")], "<!doctype html><html></html>") }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let telegram = || find(&state, "telegram").unwrap().unwrap();

        // L’outil n’accepte que https:// ; une page HTML n’est pas une image.
        let refused = set_agent_icon(&state, &json!({ "agent": "telegram", "url": format!("{base}/telegram.svg") }), true).await.unwrap_err();
        assert!(refused.message.contains("https://"), "{}", refused.message);
        assert!(set_agent_icon(&state, &json!({ "agent": "telegram", "url": format!("{base}/page") }), false).await.is_err());
        assert_eq!(telegram().definition.icon, None, "rien n’a changé");

        let placed = set_agent_icon(&state, &json!({ "agent": "telegram", "url": format!("{base}/telegram.svg"), "hue": "blue" }), false).await.unwrap();
        assert_eq!(placed["image"], "icon.svg");
        let agent = telegram();
        assert_eq!((agent.definition.icon.as_deref(), agent.definition.hue.as_deref()), (Some("icon.svg"), Some("blue")));
        let saved = std::fs::read_to_string(agent_dir(&space, "telegram").join("icon.svg")).unwrap();
        assert!(!saved.contains("script") && !saved.contains("onload") && saved.contains("#26A5E4"), "{saved}");
        assert!(image_url(&space, &agent.definition).unwrap().starts_with("data:image/svg+xml;base64,"));
        let listed = crate::agents::agent_roster::handle(&state, "roster.list", &Value::Null).await.unwrap().unwrap();
        let shown = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "telegram").unwrap().clone();
        assert_eq!(shown["hue"], "blue");
        assert_eq!(shown["icon"], "message-square", "l’icône du métier reste, si l’image manque");
        assert!(shown["iconUrl"].as_str().unwrap().starts_with("data:image/svg+xml;base64,"));

        // La fiche enregistrée par l’utilisateur garde le logo ; une couleur inconnue est refusée.
        super::super::save_by_user(&state, &json!({ "id": "telegram", "existing": true, "mission": "Répond dans Telegram." })).unwrap();
        assert_eq!(telegram().definition.icon.as_deref(), Some("icon.svg"));
        assert!(set_agent_icon(&state, &json!({ "agent": "telegram", "hue": "fuchsia" }), false).await.is_err());

        // Retour à une icône de la liste : l’image disparaît.
        set_agent_icon(&state, &json!({ "agent": "telegram", "icon": "plane" }), false).await.unwrap();
        assert_eq!(telegram().definition.icon.as_deref(), Some("plane"));
        assert!(!agent_dir(&space, "telegram").join("icon.svg").exists());
        assert!(set_agent_icon(&state, &json!({ "agent": "alfred", "icon": "plane" }), false).await.is_err(), "Alfred garde sa clochette");
        assert!(set_agent_icon(&state, &json!({ "agent": "telegram" }), false).await.is_err(), "rien à changer");
    }

    /// AP-164 : un nom Lucide hors de la liste ou un SVG écrit deviennent le dessin de l’agent ; `roster.list` le
    /// donne avec l’image, et le fichier reste tel qu’il a été posé.
    #[tokio::test]
    async fn an_agent_gets_any_lucide_icon_or_a_written_drawing() {
        let dir = tempfile::tempdir().unwrap();
        let state = std::sync::Arc::new(AppState::new(&dir.path().join("data")).unwrap());
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space.clone()));
        let card = json!({ "name": "Badminton", "mission": "Suit l’équipe.", "instructions": "Réponds.", "skills": [] });
        super::super::save_by_user(&state, &card).unwrap();
        let shown = || async {
            let listed = crate::agents::agent_roster::handle(&state, "roster.list", &Value::Null).await.unwrap().unwrap();
            listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "badminton").unwrap().clone()
        };

        set_agent_icon(&state, &json!({ "agent": "badminton", "icon": "shuttlecock" }), true).await.unwrap();
        assert_eq!(shown().await["glyph"]["nodes"].as_array().unwrap().len(), 2);

        let drawing = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M0 0h24v24z"/></svg>"##;
        set_agent_icon(&state, &json!({ "agent": "badminton", "svg": drawing }), true).await.unwrap();
        let file = agent_dir(&space, "badminton").join("icon.svg");
        let written = std::fs::read(&file).unwrap();
        assert_eq!(shown().await["glyph"]["nodes"][0][1]["fill"], "currentColor");
        assert_eq!(std::fs::read(&file).unwrap(), written, "la lecture ne récrit rien");

        // La fiche l’aperçoit sans rien enregistrer.
        let preview = preview(&json!({ "svg": drawing.replace("#000000", "#26A5E4") }), true).await.unwrap();
        assert!(preview["data"].as_str().unwrap().starts_with("data:image/svg+xml;base64,"));
        assert_eq!(preview["glyph"], Value::Null);
        assert_eq!(std::fs::read(&file).unwrap(), written);
        assert!(set_agent_icon(&state, &json!({ "agent": "badminton", "icon": "licorne-absente" }), true).await.is_err());
    }

    /// Le vrai service : `cargo test --lib -- --ignored real_brand_logo` (réseau).
    #[tokio::test]
    #[ignore = "réseau : cdn.simpleicons.org"]
    async fn real_brand_logo_is_downloaded_and_checked() {
        let change = change_from(&json!({ "brand": "Telegram" }), true).await.unwrap();
        let (content, format) = change.image.unwrap();
        assert_eq!(format.extension(), "svg");
        assert!(String::from_utf8(content).unwrap().to_uppercase().contains("#26A5E4"), "la couleur de la marque");
        let unknown = change_from(&json!({ "brand": "marque qui n’existe pas" }), true).await.err().unwrap();
        assert!(unknown.message.starts_with("Icône inchangée."), "{}", unknown.message);
    }

    #[test]
    fn only_the_agent_image_is_an_image_icon() {
        assert!(is_image("icon.svg") && is_image("icon.png"));
        assert!(!is_image("mail") && !is_image("../icon.svg") && !is_image("icon.gif") && !is_image("logo.svg"));
    }
}
