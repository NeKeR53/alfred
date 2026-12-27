//! Conversations d’agents et fichiers échangés avec eux. Alfred garde un relevé compact de chaque conversation dans
//! sa propre base ; le détail complet reste dans l’historique du harnais.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use crate::app_db;
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

mod archives;

/// Taille maximale d’une conversation enregistrée. Un refus perd ce qui suit : il reste loin de ce qu’on atteint en vrai.
/// À 8 Mo, un fil de 2 400 échanges n’était plus gardé ; en écrire 17 prend 70 ms. Le fil d’un agent est rangé bien avant
/// (`archives.rs`).
const MAX_CONVERSATION_BYTES: usize = 64 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

#[track_caller]

fn db(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// En-tête d’une conversation : elle sans ses tours, ce que la liste montre.
fn header_of(conversation: &Value) -> String {
    match conversation.as_object() {
        Some(fields) => Value::Object(
            fields.iter().filter(|(key, _)| key.as_str() != "turns").map(|(key, value)| (key.clone(), value.clone())).collect(),
        )
        .to_string(),
        None => conversation.to_string(),
    }
}

/// Enregistre une conversation et son en-tête.
fn save(db: &rusqlite::Connection, id: &str, space: &str, text: &str, header: &str) -> AppResult<()> {
    db.execute(
        "INSERT INTO conversations (id, space, updated_at, data, header) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET updated_at = excluded.updated_at, data = excluded.data, header = excluded.header",
        params![id, space, app_db::now(), text, header],
    )?;
    Ok(())
}

/// En-têtes des conversations de l’espace, la plus récente d’abord. Ils sont lus seuls : avant, la liste relisait et
/// découpait le texte entier de chaque conversation (jusqu’à 8 Mo chacune), et la base restait prise d’autant, ce qui
/// faisait attendre l’ouverture d’une conversation de page. Une ligne sans en-tête (d’avant, ou écrite ailleurs) a le
/// sien calculé une fois.
fn list(db: &rusqlite::Connection, space: &str) -> AppResult<Vec<Value>> {
    db.execute(
        "UPDATE conversations SET header = json_remove(data, '$.turns') WHERE space = ?1 AND header IS NULL",
        params![space],
    )?;
    let mut statement =
        db.prepare("SELECT header FROM conversations WHERE space = ?1 AND header IS NOT NULL ORDER BY updated_at DESC")?;
    let rows = statement.query_map(params![space], |row| row.get::<_, String>(0))?;
    Ok(rows.filter_map(Result::ok).filter_map(|text| serde_json::from_str(&text).ok()).collect())
}

/// Limite « Écrire dans son dossier » posée d’office, avant AP-68, par la case « Écrire dans son dossier » d’une fiche, un
/// passage d’automatisation ou une délégation : ces conversations prennent une fois le mode d’Alfred, sans recréer
/// l’agent. Rien ne distingue, sur une fiche avec cette case, le mode posé d’office de celui choisi à la main : il compte
/// comme posé d’office. Sans la case, ou sur une fiche d’après AP-95 qui ne la connaît plus, seul l’utilisateur a pu le choisir : il reste, comme celui d’une page. Ensuite,
/// tout « Écrire dans son dossier » est un choix de l’utilisateur.
fn lift_imposed_limits(state: &AppState, space: &str) -> AppResult<()> {
    let marker = format!("agents.modeOfAlfred:{space}");
    if app_db::get_setting(&*db(state)?, &marker)?.is_some() {
        return Ok(());
    }
    // Fiches illisibles : rien n’est marqué, l’essai suivant reprend.
    let free: Vec<String> = crate::agent_roster::all(state)?
        .into_iter()
        .filter(|agent| !agent.built_in && agent.definition.without_asking.as_ref().is_some_and(|free| free.iter().any(|item| item == "espace")))
        .map(|agent| agent.definition.id)
        .collect();
    let delegates = crate::agents::delegation::delegate_conversations(state)?;
    let mode = crate::agent_roster::default_autonomy(state);
    let mut db = db(state)?;
    let write = db.transaction()?;
    write.execute(
        "UPDATE conversations
         SET data = json_set(data, '$.autonomy', ?2), header = CASE WHEN header IS NULL THEN NULL ELSE json_set(header, '$.autonomy', ?2) END
         WHERE space = ?1 AND json_extract(data, '$.autonomy') = 'workspace' AND COALESCE(json_extract(data, '$.origin.agent'), 0) = 0
           AND json_extract(data, '$.module') IS NULL
           AND (json_extract(data, '$.agent') IN (SELECT value FROM json_each(?3)) OR id IN (SELECT value FROM json_each(?4)) OR id LIKE 'auto-%')",
        params![space, mode, json!(free).to_string(), json!(delegates).to_string()],
    )?;
    app_db::set_setting(&write, &marker, &json!(true))?;
    write.commit()?;
    Ok(())
}

fn space_key(state: &AppState) -> AppResult<String> {
    Ok(state.space()?.root.to_string_lossy().to_string())
}

/// Dossier d’échange d’une conversation : collages longs, images collées, fichiers déposés sans chemin.
pub(crate) fn exchange_dir(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    let dir = exchange_path(state, conversation)?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Le dossier des échanges d’une conversation, sans le créer (pour le supprimer).
fn exchange_path(state: &AppState, conversation: &str) -> AppResult<PathBuf> {
    if !conversation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || conversation.is_empty() {
        return Err(AppError::new("Identifiant de conversation invalide."));
    }
    Ok(state.data_dir.join("echanges").join(conversation))
}

/// Capture d’écran prise par l’agent (`page_screenshot`) : un fichier PNG par capture dans le dossier d’échange de
/// la conversation, pour que le relevé la montre sans garder l’image en base. Supprimée avec la conversation.
pub(crate) fn save_capture(state: &AppState, conversation: &str, encoded: &str) -> AppResult<PathBuf> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .map_err(|_| AppError::new("Capture illisible."))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(AppError::new("Cette capture dépasse 20 Mo."));
    }
    let dir = exchange_dir(state, conversation)?.join("captures");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let path = (0..)
        .map(|index| dir.join(if index == 0 { format!("capture-{stamp}.png") } else { format!("capture-{stamp}-{index}.png") }))
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| dir.join(format!("capture-{stamp}.png")));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

pub(crate) fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if cleaned.is_empty() {
        "fichier".to_string()
    } else if crate::space::windows_reserved(&cleaned) {
        // `CON.txt`, `nul.png`… ne peuvent pas être créés sous Windows.
        format!("_{}", cleaned.chars().take(119).collect::<String>())
    } else {
        cleaned.chars().take(120).collect()
    }
}

fn mime_of(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Extensions qu’ouvrir revient à exécuter : programmes, scripts, paquets d’installation, raccourcis.
const RUNNABLE: [&str; 44] = [
    "app", "command", "tool", "terminal", "sh", "bash", "zsh", "csh", "ksh", "fish", "py", "pl", "rb", "php",
    "scpt", "scptd", "applescript", "workflow", "action", "pkg", "mpkg", "dmg", "jar", "exe", "bat", "cmd", "com",
    "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "lnk", "scr", "url", "webloc", "inetloc", "fileloc",
    "desktop", "appimage", "mobileconfig",
];

/// Ouvrir ce chemin lancerait du code : un lien cité par un agent ne doit pas pouvoir le faire d’un clic.
pub(crate) fn runs_when_opened(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
    if extension.as_deref().is_some_and(|extension| {
        RUNNABLE.contains(&extension)
            || matches!(extension, "bundle" | "framework" | "plugin" | "prefpane" | "kext" | "osax" | "qlgenerator")
    }) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(path) {
            return metadata.is_file() && metadata.permissions().mode() & 0o111 != 0;
        }
    }
    false
}

pub(crate) fn open_with_system(path: &Path, reveal: bool) -> AppResult<()> {
    if !path.exists() {
        return Err(AppError::new(format!("Fichier introuvable : {}", path.display())));
    }
    // Un fichier qui s’exécuterait est montré dans le Finder (ou l’Explorateur) au lieu d’être ouvert.
    let reveal = reveal || runs_when_opened(path);
    // Sous Windows, `explorer "/select,C:\dossier avec espace\a.pdf"` ouvre « Documents » au lieu du fichier, et un
    // chemin à barres obliques échoue : le Shell est appelé directement (SHOpenFolderAndSelectItems, ShellExecuteW).
    #[cfg(target_os = "windows")]
    {
        let opened = if reveal {
            tauri_plugin_opener::reveal_item_in_dir(path)
        } else {
            tauri_plugin_opener::open_path(path, None::<&str>)
        };
        opened.map_err(|error| AppError::new(format!("Impossible d’ouvrir le fichier : {error}")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut command;
        #[cfg(target_os = "macos")]
        {
            command = std::process::Command::new("open");
            if reveal {
                command.arg("-R");
            }
            command.arg(path);
        }
        #[cfg(not(target_os = "macos"))]
        {
            command = std::process::Command::new("xdg-open");
            command.arg(if reveal { path.parent().unwrap_or(path) } else { path });
        }
        command.spawn().map_err(|error| AppError::new(format!("Impossible d’ouvrir le fichier : {error}")))?;
        Ok(())
    }
}

/// Résout un chemin cité par un agent : absolu, `~/…`, `file://…`, ou relatif au dossier de la conversation.
fn resolve_path(reference: &str, base: Option<&str>) -> PathBuf {
    let from_url = file_url_path(reference);
    let reference = from_url.as_deref().unwrap_or(reference);
    // Ancre de ligne (`fichier.rs:12`, `#L12`) retirée pour retrouver le fichier.
    let reference = reference.split("#L").next().unwrap_or(reference);
    let trimmed = match reference.rsplit_once(':') {
        Some((head, tail)) if !head.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) && head.len() > 2 => {
            match head.rsplit_once(':') {
                Some((first, line)) if line.chars().all(|c| c.is_ascii_digit()) && first.len() > 2 => first,
                _ => head,
            }
        }
        _ => reference,
    };
    // `/C:/…`, écrit par certains agents sous Windows, y serait relatif.
    let trimmed = trimmed.strip_prefix('/').filter(|rest| starts_with_drive(rest)).unwrap_or(trimmed);
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Some(home) = crate::dispatch::home_dir() {
            return home.join(rest);
        }
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.map(|base| Path::new(base).join(path)).unwrap_or_else(|| path.to_path_buf())
    }
}

/// Le texte commence par un lecteur Windows et un séparateur : `C:/` ou `C:\`.
fn starts_with_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

/// Chemin local d’une adresse `file://` : les `%20` sont décodés, `file:///C:/…` devient `C:/…` (sans quoi Windows
/// y voit un chemin relatif), `file://C:/…` aussi, et `file://serveur/partage/…` devient le chemin UNC
/// `//serveur/partage/…`.
fn file_url_path(reference: &str) -> Option<String> {
    let rest = reference.get(..7).filter(|scheme| scheme.eq_ignore_ascii_case("file://")).map(|_| &reference[7..])?;
    let rest = rest.strip_prefix("localhost").filter(|rest| rest.starts_with('/')).unwrap_or(rest);
    let path = percent_decode(rest);
    Some(if let Some(drive) = path.strip_prefix('/').filter(|rest| starts_with_drive(rest)) {
        drive.to_string()
    } else if starts_with_drive(&path) {
        path
    } else if !path.starts_with('/') {
        format!("//{path}")
    } else {
        path
    })
}

/// Décode les `%XX` ; une séquence invalide est gardée telle quelle.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| text.to_string())
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    Some(match command {
        "conversations.list" => crate::blocking::run(|| {
            let space = space_key(state)?;
            if let Err(error) = lift_imposed_limits(state, &space) {
                log::warn!("mode des conversations d’agents non repris : {}", error.message);
            }
            Ok(Value::Array(list(&*db(state)?, &space)?))
        }),
        "conversations.get" => crate::blocking::run(|| {
            let id: String = arg(args, "id")?;
            let text: Option<String> = db(state)?
                .query_row("SELECT data FROM conversations WHERE id = ?1", params![id], |row| row.get(0))
                .optional()?;
            // Absente : `null`. Illisible : une erreur, sinon la coquille la croirait vide et l’écraserait.
            match text {
                Some(text) => {
                    let mut conversation: Value = serde_json::from_str(&text)
                        .map_err(|error| AppError::new(format!("Cette conversation est illisible : {error}")))?;
                    crate::agents::task_course::join(state, &id, &mut conversation);
                    Ok(conversation)
                }
                None => Ok(Value::Null),
            }
        }),
        "conversations.save" => crate::blocking::run(|| {
            let conversation = args.get("conversation").cloned().unwrap_or(Value::Null);
            let id = conversation
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::new("Conversation sans identifiant."))?
                .to_string();
            let text = conversation.to_string();
            if text.len() > MAX_CONVERSATION_BYTES {
                return Err(AppError::new("Cette conversation est trop volumineuse pour être enregistrée."));
            }
            let space = space_key(state)?;
            // Calculé avant de prendre la base : les autres commandes ne l’attendent pas.
            let header = header_of(&conversation);
            save(&*db(state)?, &id, &space, &text, &header)?;
            // Archivée, elle n’attend plus rien : ses questions partent (AP-158).
            if conversation["archived"] == json!(true) {
                crate::pill::closing::drop_questions(state, |question| question.conversation == id);
            }
            Ok(Value::Null)
        }),
        "conversations.tidy" => crate::blocking::run(|| archives::tidy(state, args)),
        "conversations.delete" => crate::blocking::run(|| {
            let id: String = arg(args, "id")?;
            let header: Option<String> = db(state)?
                .query_row("SELECT COALESCE(header, json_remove(data, '$.turns')) FROM conversations WHERE id = ?1", params![id], |row| row.get(0))
                .optional()?;
            // D’abord la mémoire : si elle refuse, la suppression se refait en entier.
            if let Some(header) = header {
                archives::forget(state, &serde_json::from_str(&header)?)?;
            }
            {
                let db = db(state)?;
                db.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
                crate::mockup_gate::forget(&db, &id)?;
            }
            crate::agents::task_course::forget(state, &id)?;
            if let Ok(dir) = exchange_path(state, &id) {
                crate::best_effort::remove_dir_all(&dir);
            }
            crate::agents::session::forget_first_instructions(state, &id);
            crate::pill::conversation_deleted(state, &id);
            Ok(Value::Null)
        }),

        // Fichiers échangés
        "files.saveExchange" => crate::blocking::run(|| {
            let conversation: String = arg(args, "conversation")?;
            let name: String = arg(args, "name")?;
            let dir = exchange_dir(state, &conversation)?;
            let bytes = match opt_arg::<String>(args, "base64")? {
                Some(encoded) => base64::engine::general_purpose::STANDARD
                    .decode(encoded.as_bytes())
                    .map_err(|_| AppError::new("Contenu de fichier illisible."))?,
                None => arg::<String>(args, "text")?.into_bytes(),
            };
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return Err(AppError::new("Ce fichier dépasse 20 Mo."));
            }
            let name = safe_name(&name);
            let (stem, extension) = match name.rsplit_once('.') {
                Some((stem, extension)) => (stem.to_string(), format!(".{extension}")),
                None => (name.clone(), String::new()),
            };
            let path = (0..)
                .map(|index| {
                    if index == 0 { dir.join(&name) } else { dir.join(format!("{stem}-{index}{extension}")) }
                })
                .find(|candidate| !candidate.exists())
                .unwrap_or_else(|| dir.join(&name));
            std::fs::write(&path, bytes)?;
            Ok(json!({ "path": path.to_string_lossy(), "name": path.file_name().map(|n| n.to_string_lossy()) }))
        }),
        "files.stat" => crate::blocking::run(|| {
            let reference: String = arg(args, "path")?;
            let base: Option<String> = opt_arg(args, "base")?;
            Ok(file_stat(&resolve_path(&reference, base.as_deref())))
        }),
        // Fichiers déposés ensemble : un seul appel, dans l’ordre reçu.
        "files.statMany" => crate::blocking::run(|| {
            let references: Vec<String> = arg(args, "paths")?;
            let base: Option<String> = opt_arg(args, "base")?;
            Ok(Value::Array(
                references.iter().map(|reference| file_stat(&resolve_path(reference, base.as_deref()))).collect(),
            ))
        }),
        "files.open" | "files.reveal" => crate::blocking::run(|| {
            let reference: String = arg(args, "path")?;
            let base: Option<String> = opt_arg(args, "base")?;
            open_with_system(&resolve_path(&reference, base.as_deref()), command == "files.reveal")?;
            Ok(Value::Null)
        }),
        // Un lien d’un message (AP-166).
        "links.open" => match arg::<String>(args, "url") {
            Ok(url) => crate::links::open(&url).await.map(|()| Value::Null),
            Err(error) => Err(error),
        },
        "files.readImage" => crate::blocking::run(|| {
            let reference: String = arg(args, "path")?;
            let base: Option<String> = opt_arg(args, "base")?;
            let path = resolve_path(&reference, base.as_deref());
            let mime = shown_image(&path)?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(std::fs::read(&path)?);
            Ok(json!({ "dataUrl": format!("data:{mime};base64,{encoded}") }))
        }),
        // Aperçu d’un document cité par l’agent (PDF) : contenu borné à 20 Mo.
        "files.read" => crate::blocking::run(|| {
            let reference: String = arg(args, "path")?;
            let base: Option<String> = opt_arg(args, "base")?;
            let path = resolve_path(&reference, base.as_deref());
            let bytes = read_bounded(&path)?;
            Ok(json!({ "base64": base64::engine::general_purpose::STANDARD.encode(bytes) }))
        }),
        // « Enregistrer une copie » : le fichier cité, ou une image en ligne, écrit à l’emplacement choisi.
        "files.saveCopy" => crate::blocking::run(|| {
            let destination: String = arg(args, "destination")?;
            let bytes = match opt_arg::<String>(args, "base64")? {
                Some(encoded) => base64::engine::general_purpose::STANDARD
                    .decode(encoded.as_bytes())
                    .map_err(|_| AppError::new("Contenu de fichier illisible."))?,
                None => {
                    let reference: String = arg(args, "path")?;
                    let base: Option<String> = opt_arg(args, "base")?;
                    read_bounded(&resolve_path(&reference, base.as_deref()))?
                }
            };
            save_copy(Path::new(&destination), &bytes)?;
            Ok(Value::Null)
        }),
        _ => return None,
    })
}

/// Une image qu’Alfred peut afficher (format, présence, 8 Mo au plus) : son type.
fn shown_image(path: &Path) -> AppResult<&'static str> {
    let mime = mime_of(path);
    if !mime.starts_with("image/") {
        return Err(AppError::new("Ce fichier n’est pas une image affichable."));
    }
    let metadata = std::fs::metadata(path).map_err(|_| AppError::new(format!("Image introuvable : {}", path.display())))?;
    if metadata.len() > 8 * 1024 * 1024 {
        return Err(AppError::new("Cette image est trop volumineuse pour être affichée."));
    }
    Ok(mime)
}

/// Le chemin complet d’une image citée par un agent pour la pastille, si elle peut s’y afficher.
pub(crate) fn image_to_show(reference: &str) -> AppResult<PathBuf> {
    let path = resolve_path(reference.trim(), None);
    if !path.is_absolute() {
        return Err(AppError::new(format!("Image « {reference} » : donne son chemin complet.")));
    }
    shown_image(&path)?;
    Ok(path)
}

/// Le chemin complet et la taille d’un fichier cité par un agent pour la grande vue.
pub(crate) fn file_to_show(reference: &str) -> AppResult<(PathBuf, u64)> {
    let path = resolve_path(reference.trim(), None);
    if !path.is_absolute() {
        return Err(AppError::new(format!("Fichier « {reference} » : donne son chemin complet.")));
    }
    let metadata = std::fs::metadata(&path).map_err(|_| AppError::new(format!("Fichier introuvable : {}", path.display())))?;
    if metadata.is_dir() {
        return Err(AppError::new("Ce chemin est un dossier."));
    }
    Ok((path, metadata.len()))
}

/// Contenu d’un fichier cité, refusé au-delà de 20 Mo ou s’il s’agit d’un dossier.
fn read_bounded(path: &Path) -> AppResult<Vec<u8>> {
    let metadata =
        std::fs::metadata(path).map_err(|_| AppError::new(format!("Fichier introuvable : {}", path.display())))?;
    if metadata.is_dir() {
        return Err(AppError::new("Ce chemin est un dossier."));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(AppError::new("Ce fichier dépasse 20 Mo."));
    }
    Ok(std::fs::read(path)?)
}

/// Écrit la copie choisie par l’utilisateur ; le dossier de destination doit exister.
fn save_copy(destination: &Path, bytes: &[u8]) -> AppResult<()> {
    if !destination.is_absolute() {
        return Err(AppError::new("Emplacement d’enregistrement invalide."));
    }
    if destination.is_dir() {
        return Err(AppError::new("Choisissez un nom de fichier, pas un dossier."));
    }
    std::fs::write(destination, bytes)?;
    Ok(())
}

/// Ce que l’interface sait d’un fichier avant de le joindre : existence, nature, taille, type.
fn file_stat(path: &std::path::Path) -> Value {
    let metadata = std::fs::metadata(path).ok();
    json!({
        "path": path.to_string_lossy(),
        "name": path.file_name().map(|name| name.to_string_lossy()),
        "exists": metadata.is_some(),
        "isDirectory": metadata.as_ref().is_some_and(|m| m.is_dir()),
        "size": metadata.as_ref().map(|m| m.len()),
        "mimeType": mime_of(path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> rusqlite::Connection {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        app_db::migrate(&db).unwrap();
        db
    }

    #[tokio::test]
    async fn deleting_a_conversation_never_creates_its_exchange_folder() {
        let (state, _dir) = crate::clients::testing::test_state();
        let deleted = handle(&state, "conversations.delete", &json!({ "id": "sans-echanges" })).await.unwrap();
        assert!(deleted.is_ok(), "{deleted:?}");
        assert!(!state.data_dir.join("echanges").join("sans-echanges").exists());
        // Avec des échanges : le dossier part avec la conversation.
        let dir = exchange_dir(&state, "avec").unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        handle(&state, "conversations.delete", &json!({ "id": "avec" })).await.unwrap().unwrap();
        assert!(!dir.exists());
    }

    /// La liste lit l’en-tête gardé, sans les tours ; une ligne d’avant (sans en-tête) a le sien calculé une fois.
    #[test]
    fn lists_headers_without_rereading_the_turns() {
        let db = base();
        let long = "x".repeat(200_000);
        let conversation = json!({ "id": "c1", "title": "Contrat", "turns": [{ "id": "t1", "text": long }] });
        save(&db, "c1", "espace", &conversation.to_string(), &header_of(&conversation)).unwrap();
        db.execute(
            "INSERT INTO conversations (id, space, updated_at, data) VALUES ('ancienne', 'espace', '0', ?1)",
            [json!({ "id": "ancienne", "title": "Avant", "turns": [] }).to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO conversations (id, space, updated_at, data, header) VALUES ('ailleurs', 'autre', '0', '{}', '{}')",
            [],
        )
        .unwrap();
        let listed = list(&db, "espace").unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(|header| header.get("turns").is_none()));
        assert!(listed.iter().any(|header| header["title"] == "Contrat"));
        assert!(listed.iter().any(|header| header["title"] == "Avant"));
        let kept: Option<String> =
            db.query_row("SELECT header FROM conversations WHERE id = 'ancienne'", [], |row| row.get(0)).unwrap();
        assert_eq!(kept.as_deref().map(|text| serde_json::from_str::<Value>(text).unwrap()), Some(json!({ "id": "ancienne", "title": "Avant" })));

        // Réenregistrée, la conversation garde un en-tête à jour.
        let renamed = json!({ "id": "c1", "title": "Contrat signé", "turns": [] });
        save(&db, "c1", "espace", &renamed.to_string(), &header_of(&renamed)).unwrap();
        assert!(list(&db, "espace").unwrap().iter().any(|header| header["title"] == "Contrat signé"));
    }

    /// La colonne s’ajoute à une base d’avant, et la migration se rejoue sans erreur.
    #[test]
    fn adds_the_header_column_to_an_older_base() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE conversations (id TEXT PRIMARY KEY, space TEXT NOT NULL, updated_at TEXT NOT NULL, data TEXT NOT NULL);")
            .unwrap();
        app_db::migrate(&db).unwrap();
        app_db::migrate(&db).unwrap();
        assert!(list(&db, "espace").unwrap().is_empty());
    }

    #[test]
    fn resolves_the_paths_agents_cite() {
        let base = Some("/projet");
        assert_eq!(resolve_path("src/main.rs:12:4", base), PathBuf::from("/projet/src/main.rs"));
        assert_eq!(resolve_path("/tmp/rapport final.pdf", base), PathBuf::from("/tmp/rapport final.pdf"));
        assert_eq!(resolve_path("file:///tmp/a.png", base), PathBuf::from("/tmp/a.png"));
        assert_eq!(resolve_path("notes.md#L3", base), PathBuf::from("/projet/notes.md"));
        assert_eq!(resolve_path("file:///tmp/rapport%20final.pdf#L2", base), PathBuf::from("/tmp/rapport final.pdf"));
        assert_eq!(safe_name("../../etc/pass wd?.txt"), "_.._etc_pass wd_.txt");
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
    }

    /// Les adresses `file://` d’un agent sous Windows : lettre de lecteur, espaces encodés, partage réseau.
    #[test]
    fn reads_windows_file_urls() {
        assert_eq!(file_url_path("file:///C:/Users/camille/rapport%20final.pdf").as_deref(), Some("C:/Users/camille/rapport final.pdf"));
        assert_eq!(file_url_path("FILE:///d:/projet/a.rs").as_deref(), Some("d:/projet/a.rs"));
        assert_eq!(file_url_path("file://localhost/C:/a.png").as_deref(), Some("C:/a.png"));
        assert_eq!(file_url_path("file://serveur/partage/note%C3%A9.md").as_deref(), Some("//serveur/partage/noteé.md"));
        assert_eq!(file_url_path("file:///tmp/100%.txt").as_deref(), Some("/tmp/100%.txt"));
        assert_eq!(file_url_path("C:\\Users\\a.pdf"), None);
        // Écrites à la main par un agent : deux barres seulement, ou des `\`.
        assert_eq!(file_url_path("file://C:/Users/a.png").as_deref(), Some("C:/Users/a.png"));
        assert_eq!(file_url_path("file:///C:\\Users\\Jean Paul\\a.png").as_deref(), Some("C:\\Users\\Jean Paul\\a.png"));
        assert_eq!(resolve_path("/C:/Users/a.png", None), PathBuf::from("C:/Users/a.png"));
    }

    /// Sous Windows, chaque écriture d’un chemin retrouve la même image, lue pour de vrai.
    #[cfg(windows)]
    #[tokio::test]
    async fn reads_an_image_from_every_windows_spelling() {
        let (state, _dir) = crate::clients::testing::test_state();
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Jean Paul (été)");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("x.png"), b"\x89PNG").unwrap();
        let native = folder.join("x.png").to_string_lossy().into_owned();
        let slashes = native.replace('\\', "/");
        for reference in [
            native.clone(),
            slashes.clone(),
            format!("file:///{slashes}"),
            format!("file:///{}", slashes.replace(' ', "%20")),
            format!("file://{slashes}"),
            format!("/{slashes}"),
            format!("\\\\?\\{native}"),
        ] {
            let read = handle(&state, "files.readImage", &json!({ "path": reference })).await.unwrap();
            assert!(read.is_ok(), "{reference} : {read:?}");
            assert!(image_to_show(&reference).is_ok(), "{reference}");
        }
        let relative = json!({ "path": "Jean Paul (été)/x.png", "base": root.path().to_string_lossy() });
        assert!(handle(&state, "files.readImage", &relative).await.unwrap().is_ok());
        let missing = json!({ "path": "absente.png", "base": root.path().to_string_lossy() });
        let error = handle(&state, "files.readImage", &missing).await.unwrap().unwrap_err();
        assert!(error.message.contains("introuvable"), "{error:?}");
    }

    /// Copie d’un fichier cité : lecture bornée, refus d’un dossier, destination absolue.
    #[test]
    fn saves_a_copy_of_a_cited_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("rapport.pdf");
        std::fs::write(&source, b"%PDF-1.7").unwrap();
        assert_eq!(read_bounded(&source).unwrap(), b"%PDF-1.7");
        assert!(read_bounded(dir.path()).is_err(), "un dossier n’est pas lu");
        assert!(read_bounded(&dir.path().join("absent.pdf")).is_err());
        let copy = dir.path().join("copie.pdf");
        save_copy(&copy, b"%PDF-1.7").unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), b"%PDF-1.7");
        assert!(save_copy(Path::new("relatif.pdf"), b"x").is_err());
        assert!(save_copy(dir.path(), b"x").is_err());
    }

    /// Un lien d’agent vers un script ou une application ne l’exécute pas : le fichier est seulement montré.
    #[test]
    fn a_cited_file_that_would_run_is_revealed_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["outil.command", "Installer.app", "x.sh", "lien.webloc", "a.JS"] {
            assert!(runs_when_opened(&dir.path().join(name)), "{name}");
        }
        let script = dir.path().join("sans-extension");
        std::fs::write(&script, "#!/bin/sh\necho pwned\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(runs_when_opened(&script));
        }
        let report = dir.path().join("rapport.pdf");
        std::fs::write(&report, "%PDF").unwrap();
        assert!(!runs_when_opened(&report));
        assert!(!runs_when_opened(dir.path()), "un dossier ordinaire s’ouvre");
    }
}
