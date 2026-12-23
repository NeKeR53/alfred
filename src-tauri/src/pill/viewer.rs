//! Ce que la grande vue sait montrer (AP-124), et comment elle le lit.
//!
//! - **Une seule réponse, donnée d’avance** ([`shown_as`]) : la carte d’une notification la lit pour proposer « Voir
//!   ici » ou non, la grande vue pour choisir son affichage. Un format absent a sa fiche, jamais un aperçu raté.
//! - **La page ne donne jamais un chemin** : elle nomme un contenu montré (question, élément). [`prepare`] dit ce qu’il
//!   faut savoir avant de l’ouvrir, ou pourquoi il ne s’ouvre pas ; le protocole [`SCHEME`] donne ses octets, par
//!   morceaux pour un son ou une vidéo.
//! - **Tout ce qui lit le disque ou convertit se lance hors des fils d’exécution** : un partage réseau absent n’attend que
//!   lui-même.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::http::{Response, StatusCode};

use super::questions::Show;
use crate::error::{AppError, AppResult};
use crate::i18n::fr;

/// Protocole qui donne à la grande vue les octets du contenu affiché.
pub const SCHEME: &str = "alfred-view";
/// Un document se lit d’un bloc : au-delà, sa fiche.
const MAX_DOCUMENT: u64 = 150 * 1024 * 1024;
/// Un texte, un code, une page web.
const MAX_TEXT: u64 = 2 * 1024 * 1024;
/// Un son ou une vidéo part par morceaux : la lecture commence sans attendre la fin.
const CHUNK: u64 = 4 * 1024 * 1024;

/// L’affichage d’un fichier dans la grande vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Pdf,
    Markdown,
    Text,
    Code,
    /// CSV, TSV.
    Table,
    Html,
    Word,
    Sheet,
    Deck,
    Audio,
    Video,
}

/// Un fichier montré tel quel : ce que la fenêtre en sait avant de l’ouvrir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownFile {
    pub path: String,
    /// Absent : la grande vue ne sait pas le montrer ; elle montre sa fiche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// Le nom d’un chemin de Mac ou de Windows.
pub fn name_of(path: &str) -> &str {
    path.trim().trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default()
}

/// Comment la grande vue montre ce fichier ; `None` : elle ne le montre pas, « Voir ici » ne se propose pas. Le nom
/// suffit : rien ne se lit sur le disque, un partage réseau absent n’attend personne.
pub fn shown_as(path: &str) -> Option<Kind> {
    // Un texte à montrer n’est pas un chemin, même s’il finit par « .png ».
    if path.trim().contains('\n') {
        return None;
    }
    let (_, extension) = name_of(path).rsplit_once('.')?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" => Kind::Image,
        "pdf" => Kind::Pdf,
        "md" | "markdown" => Kind::Markdown,
        "txt" | "log" | "text" => Kind::Text,
        "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "css" | "scss" | "rs" | "py" | "rb" | "go" | "java" | "kt"
        | "swift" | "c" | "h" | "cpp" | "hpp" | "cs" | "php" | "sql" | "sh" | "zsh" | "bash" | "ps1" | "bat" | "lua" | "r" | "diff" | "patch" => Kind::Code,
        "csv" | "tsv" => Kind::Table,
        "html" | "htm" => Kind::Html,
        "docx" | "docm" => Kind::Word,
        "xlsx" | "xlsm" | "ods" => Kind::Sheet,
        "pptx" | "pptm" => Kind::Deck,
        "mp3" | "m4a" | "aac" | "wav" | "ogg" | "oga" | "opus" | "flac" => Kind::Audio,
        "mp4" | "m4v" | "mov" | "webm" => Kind::Video,
        _ => return None,
    })
}

/// Type MIME d’un fichier montré : le lecteur d’un son ou d’une vidéo choisit son décodeur d’après lui.
fn mime_of(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
    match extension.as_deref().unwrap_or_default() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => PDF,
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "docx" | "docm" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" | "xlsm" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" | "pptm" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        // Un .mov est presque toujours du H.264 : Chromium ne le lit que sous le nom de son frère.
        "mov" if cfg!(windows) => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}
const PDF: &str = "application/pdf";

/// Le chemin du fichier que montre ce contenu : un document, une image.
pub fn path_of(show: &Show) -> Option<&str> {
    show.file.as_ref().map(|file| file.path.as_str()).or(show.image.as_deref())
}

/// Pourquoi un fichier ne se lit pas, en une phrase pour l’utilisateur.
fn unreadable(error: &std::io::Error) -> AppError {
    AppError::new(match error.kind() {
        std::io::ErrorKind::NotFound => fr("Ce fichier n’est plus là."),
        std::io::ErrorKind::PermissionDenied => fr("Alfred n’a pas le droit de lire ce fichier."),
        _ => fr("Ce fichier ne répond pas."),
    })
}

/// Un document Office chiffré n’est plus une archive : il prend l’ancien format binaire.
fn is_locked(path: &Path) -> bool {
    let mut start = [0u8; 8];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]
}

/// Ce que la page doit savoir avant de montrer ce fichier : son adresse et son type, ou son texte. L’erreur est la raison
/// que dit sa fiche. Une présentation se convertit ici, si le poste le peut : la page garde son cadre d’attente.
pub fn prepare(question: &str, item: &str, path: &Path) -> AppResult<Value> {
    prepare_with(question, item, path, &Default::default())
}

fn prepare_with(question: &str, item: &str, path: &Path, options: &crate::document_pages::Options) -> AppResult<Value> {
    let metadata = std::fs::metadata(path).map_err(|error| unreadable(&error))?;
    if metadata.is_dir() {
        return Err(AppError::new("C’est un dossier."));
    }
    let Some(kind) = shown_as(&path.to_string_lossy()) else { return Ok(json!({})) };
    let limit = match kind {
        Kind::Markdown | Kind::Text | Kind::Code | Kind::Html => MAX_TEXT,
        Kind::Audio | Kind::Video => u64::MAX,
        _ => MAX_DOCUMENT,
    };
    if metadata.len() > limit {
        return Err(AppError::new("Ce fichier est trop lourd pour se lire ici."));
    }
    if metadata.len() == 0 {
        return Err(AppError::new("Ce fichier est vide."));
    }
    if limit == MAX_TEXT {
        return Ok(json!({ "text": super::files::text_of(path)? }));
    }
    if matches!(kind, Kind::Word | Kind::Sheet | Kind::Deck) && is_locked(path) {
        return Err(AppError::new("Ce fichier est protégé par un mot de passe."));
    }
    let stamp = metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_millis());
    let mut found = json!({ "type": mime_of(path) });
    let mut as_pdf = false;
    if kind == Kind::Deck {
        // Sans convertisseur, le moteur du socle dessine les diapositives, sans leurs graphiques : la vue le dit.
        as_pdf = crate::document_pages::as_pdf(path, options)?.is_some();
        found = if as_pdf { json!({ "type": PDF }) } else { json!({ "type": mime_of(path), "rough": true }) };
    }
    found["src"] = json!(address(question, item, path, stamp, as_pdf));
    Ok(found)
}

/// Convertit d’avance une présentation annoncée : elle sera prête quand l’utilisateur l’ouvrira.
pub fn warm(file: &ShownFile) {
    if file.kind != Some(Kind::Deck) || super::APP.get().is_none() {
        return;
    }
    let path = PathBuf::from(&file.path);
    drop(tauri::async_runtime::spawn_blocking(move || {
        if !is_locked(&path) {
            let _ = crate::document_pages::as_pdf(&path, &Default::default());
        }
    }));
}

/// L’adresse d’un contenu montré. Son nom est dans le chemin : certains lecteurs s’y fient. `v` change avec le fichier.
fn address(question: &str, item: &str, path: &Path, stamp: u128, as_pdf: bool) -> String {
    let base = if cfg!(windows) { format!("http://{SCHEME}.localhost") } else { format!("{SCHEME}://localhost") };
    let Ok(mut url) = url::Url::parse(&base) else { return base };
    url.set_path(name_of(&path.to_string_lossy()));
    let mut query = url.query_pairs_mut();
    query.append_pair("question", question).append_pair("item", item).append_pair("v", &stamp.to_string());
    if as_pdf {
        query.append_pair("as", "pdf");
    }
    drop(query);
    url.into()
}

/// Ce que demande une adresse : question, élément, et « en PDF » pour une présentation convertie.
fn asked(query: &str) -> Option<(String, String, bool)> {
    let find = |name: &str| url::form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    Some((find("question")?, find("item")?, find("as").as_deref() == Some("pdf")))
}

/// Réponse du protocole : les octets du contenu affiché, et d’aucun autre fichier. `path_of` rend son chemin.
pub fn respond(query: &str, range: Option<&str>, path_of: impl Fn(&str, &str) -> Option<PathBuf>) -> Response<Vec<u8>> {
    respond_with(query, range, path_of, &Default::default())
}

fn respond_with(
    query: &str,
    range: Option<&str>,
    path_of: impl Fn(&str, &str) -> Option<PathBuf>,
    options: &crate::document_pages::Options,
) -> Response<Vec<u8>> {
    let Some((path, as_pdf)) = asked(query).and_then(|(question, item, as_pdf)| Some((path_of(&question, &item)?, as_pdf))) else {
        return refused(StatusCode::NOT_FOUND);
    };
    // Déjà convertie par `prepare` : elle vient du cache.
    let path = if as_pdf { crate::document_pages::as_pdf(&path, options).ok().flatten().unwrap_or(path) } else { path };
    match read(&path, range) {
        Ok(response) => response,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => refused(StatusCode::NOT_FOUND),
        Err(error) => {
            log::warn!("Contenu non lu pour la grande vue : {error}");
            refused(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

fn refused(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    response.headers_mut().insert("Access-Control-Allow-Origin", tauri::http::HeaderValue::from_static("*"));
    response
}

/// Le fichier entier, ou le morceau demandé (`Range`), au plus [`CHUNK`].
fn read(path: &Path, range: Option<&str>) -> std::io::Result<Response<Vec<u8>>> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let headers = Response::builder()
        .header("Content-Type", mime_of(path))
        .header("Accept-Ranges", "bytes")
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*");
    let built = |response: tauri::http::Result<Response<Vec<u8>>>| response.map_err(std::io::Error::other);
    let Some(range) = range else {
        // Un son ou une vidéo se demande toujours par morceaux ; un document est déjà borné par `prepare`.
        if size > MAX_DOCUMENT {
            return Ok(refused(StatusCode::PAYLOAD_TOO_LARGE));
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.read_to_end(&mut bytes)?;
        return built(headers.status(StatusCode::OK).header("Content-Length", bytes.len()).body(bytes));
    };
    let Some((start, end)) = part_of(range, size) else {
        return built(headers.status(StatusCode::RANGE_NOT_SATISFIABLE).header("Content-Range", format!("bytes */{size}")).body(Vec::new()));
    };
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((end - start + 1) as usize);
    file.take(end - start + 1).read_to_end(&mut bytes)?;
    built(
        headers
            .status(StatusCode::PARTIAL_CONTENT)
            .header("Content-Range", format!("bytes {start}-{end}/{size}"))
            .header("Content-Length", bytes.len())
            .body(bytes),
    )
}

/// Premier et dernier octets demandés (« bytes=0-1 », « bytes=500- », « bytes=-200 ») ; `None` : hors du fichier.
fn part_of(range: &str, size: u64) -> Option<(u64, u64)> {
    let first = range.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (start, end) = first.split_once('-')?;
    let (start, end) = match (start.trim(), end.trim()) {
        ("", last) => (size.checked_sub(last.parse::<u64>().ok()?.min(size))?, size.checked_sub(1)?),
        (start, "") => (start.parse().ok()?, size.checked_sub(1)?),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(size.checked_sub(1)?)),
    };
    (start <= end && start < size).then(|| (start, end.min(start + CHUNK - 1)))
}

/// Un geste de l’utilisateur sur le fichier montré.
pub fn act_on(path: &Path, gesture: &str) -> AppResult<()> {
    match gesture {
        "open" => crate::conversations::open_with_system(path, false),
        "reveal" => crate::conversations::open_with_system(path, true),
        "copy" => {
            std::fs::metadata(path).map_err(|error| unreadable(&error))?;
            clipboard::copy(path).then_some(()).ok_or_else(|| AppError::new("Ce fichier n’a pas pu être copié."))
        }
        other => Err(AppError::new(format!("Action inconnue : « {other} »."))),
    }
}

/// Le fichier dans le presse-papiers : il se colle dans un dossier, un mail, une conversation.
#[cfg(target_os = "macos")]
mod clipboard {
    use std::path::Path;

    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};

    /// `NSPasteboard` s’emploie depuis tout fil ; ses objets temporaires partent avec la réserve.
    pub fn copy(path: &Path) -> bool {
        let Ok(text) = std::ffi::CString::new(path.to_string_lossy().as_bytes()) else { return false };
        objc2::rc::autoreleasepool(|_| {
            // SAFETY : sélecteurs publics d’AppKit, receveurs non nuls, arguments des types attendus.
            unsafe {
                let name: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()];
                let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: name];
                let files: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: url];
                let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
                let _: isize = msg_send![board, clearContents];
                let written: Bool = msg_send![board, writeObjects: files];
                written.as_bool()
            }
        })
    }
}

#[cfg(windows)]
mod clipboard {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::UI::Shell::DROPFILES;

    /// `CF_HDROP` : une liste de fichiers, comme l’Explorateur la pose.
    const FILES: u32 = 15;

    pub fn copy(path: &Path) -> bool {
        // La liste finit par deux zéros. L’Explorateur attend des barres inverses.
        let wide = path.as_os_str().encode_wide().map(|unit| if unit == u16::from(b'/') { u16::from(b'\\') } else { unit });
        let list: Vec<u16> = wide.chain([0, 0]).collect();
        let head = std::mem::size_of::<DROPFILES>();
        // SAFETY : la mémoire est allouée à la taille écrite ; elle passe au système si `SetClipboardData` réussit, et se
        // rend sinon. Le presse-papiers ouvert est toujours refermé.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, head + list.len() * 2);
            if memory.is_null() {
                return false;
            }
            let at = GlobalLock(memory);
            if at.is_null() {
                GlobalFree(memory);
                return false;
            }
            let mut drop: DROPFILES = std::mem::zeroed();
            drop.pFiles = head as u32;
            drop.fWide = 1;
            at.cast::<DROPFILES>().write_unaligned(drop);
            std::ptr::copy_nonoverlapping(list.as_ptr().cast::<u8>(), at.cast::<u8>().add(head), list.len() * 2);
            GlobalUnlock(memory);
            // Une autre application peut le tenir un instant.
            let opened = (0..10).any(|_| {
                let opened = OpenClipboard(std::ptr::null_mut()) != 0;
                if !opened {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                opened
            });
            let set = opened && {
                EmptyClipboard();
                let set = !SetClipboardData(FILES, memory).is_null();
                CloseClipboard();
                set
            };
            if !set {
                GlobalFree(memory);
            }
            set
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod clipboard {
    pub fn copy(_path: &std::path::Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sans convertisseur : ni LibreOffice ni PowerPoint ne se lancent dans un essai.
    fn options(folder: &Path) -> crate::document_pages::Options<'static> {
        crate::document_pages::Options { converters: &[], max_side: 100.0, cache: folder.join("cache") }
    }

    #[test]
    fn the_name_alone_says_what_can_be_shown() {
        for (path, kind) in [
            ("/tmp/plan.png", Kind::Image),
            (r"C:\Photos\Été.JPG", Kind::Image),
            (" /tmp/a.b.webp ", Kind::Image),
            ("logo.svg", Kind::Image),
            ("/tmp/Contrat signé.PDF", Kind::Pdf),
            ("notes.md", Kind::Markdown),
            ("journal.log", Kind::Text),
            ("main.rs", Kind::Code),
            ("lots.csv", Kind::Table),
            ("page.html", Kind::Html),
            (r"\\serveur\partage\Rapport.docx", Kind::Word),
            ("Budget.xlsx", Kind::Sheet),
            ("Budget.ods", Kind::Sheet),
            ("Revue.pptx", Kind::Deck),
            ("appel.m4a", Kind::Audio),
            ("visite.mov", Kind::Video),
        ] {
            assert_eq!(shown_as(path), Some(kind), "{path}");
        }
        let unknown = ["/tmp/projet.dwg", "/tmp/sans-extension", "/tmp/dossier.png/lisez-moi", "", "Voici\nplan.png", "a.zip", "vieux.doc", "vieux.xls", "a.ppt", "a.key", "a.heic"];
        for path in unknown {
            assert_eq!(shown_as(path), None, "{path}");
        }
    }

    #[test]
    fn a_file_is_ready_or_says_why_not() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let ready = |path: &Path| prepare_with("content:1", "2", path, &options(folder.path()));
        let why = |path: &Path| ready(path).unwrap_err().message;

        let pdf = ready(&file("Été & cie.pdf", b"%PDF-1.7")).unwrap();
        assert_eq!(pdf["type"], PDF);
        let src = url::Url::parse(pdf["src"].as_str().unwrap()).unwrap();
        assert_eq!(asked(src.query().unwrap()), Some(("content:1".into(), "2".into(), false)));
        assert!(src.path().ends_with(".pdf"), "{src}");

        assert_eq!(ready(&file("a.txt", "Été".as_bytes())).unwrap(), json!({ "text": "Été" }));
        assert_eq!(ready(&file("plan.dwg", b"AC1027")).unwrap(), json!({}), "sa fiche, sans raison");
        assert_eq!(why(&folder.path().join("parti.pdf")), "Ce fichier n’est plus là.");
        assert_eq!(why(&file("vide.pdf", b"")), "Ce fichier est vide.");
        assert_eq!(why(&file("long.log", &vec![b'a'; MAX_TEXT as usize + 1])), "Ce fichier est trop lourd pour se lire ici.");
        let locked = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1, 0, 0];
        for name in ["secret.docx", "secret.xlsx", "secret.pptx"] {
            assert_eq!(why(&file(name, &locked)), "Ce fichier est protégé par un mot de passe.", "{name}");
        }
        // Énorme : rien ne se lit. Le fichier creux n’occupe pas le disque.
        let huge = folder.path().join("énorme.pdf");
        std::fs::File::create(&huge).unwrap().set_len(MAX_DOCUMENT + 1).unwrap();
        assert_eq!(why(&huge), "Ce fichier est trop lourd pour se lire ici.");
        // Une vidéo énorme se lit : elle part par morceaux.
        let film = folder.path().join("film.mp4");
        std::fs::File::create(&film).unwrap().set_len(MAX_DOCUMENT + 1).unwrap();
        assert_eq!(ready(&film).unwrap()["type"], "video/mp4");
    }

    #[test]
    fn a_deck_without_a_converter_is_drawn_roughly_and_its_pdf_is_better() {
        let folder = tempfile::tempdir().unwrap();
        let deck = folder.path().join("Revue.pptx");
        std::fs::write(&deck, b"PK\x03\x04 pas vraiment").unwrap();
        let ready = || prepare_with("q", "1", &deck, &options(folder.path())).unwrap();
        assert_eq!(ready()["rough"], true);
        std::fs::write(folder.path().join("Revue.pdf"), b"%PDF-1.7 voisin").unwrap();
        let shown = ready();
        assert_eq!((shown["type"].as_str(), shown.get("rough")), (Some(PDF), None));
        let src = url::Url::parse(shown["src"].as_str().unwrap()).unwrap();
        let answer = respond_with(src.query().unwrap(), None, |_, _| Some(deck.clone()), &options(folder.path()));
        assert_eq!(answer.headers()["Content-Type"], PDF);
        assert_eq!(answer.body(), b"%PDF-1.7 voisin");
    }

    #[test]
    fn only_the_shown_content_is_given_and_by_parts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("son.wav");
        std::fs::write(&path, b"0123456789").unwrap();
        let known = |question: &str, item: &str| (question == "q" && item == "1").then(|| path.clone());
        let get = |query: &str, range: Option<&str>| respond_with(query, range, known, &options(folder.path()));
        assert_eq!(get("question=q&item=1", None).body(), b"0123456789");
        for (range, bytes, said) in [("bytes=0-1", &b"01"[..], "bytes 0-1/10"), ("bytes=7-", b"789", "bytes 7-9/10"), ("bytes=-2", b"89", "bytes 8-9/10"), ("bytes=5-99", b"56789", "bytes 5-9/10")] {
            let part = get("question=q&item=1", Some(range));
            assert_eq!((part.status(), part.body().as_slice()), (StatusCode::PARTIAL_CONTENT, bytes), "{range}");
            assert_eq!(part.headers()["Content-Range"], said);
        }
        assert_eq!(get("question=q&item=1", Some("bytes=10-")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        for query in ["question=q&item=2", "question=autre&item=1", "path=/etc/passwd", ""] {
            assert_eq!(get(query, None).status(), StatusCode::NOT_FOUND, "{query}");
        }
        assert_eq!(part_of("bytes=0-", 100 * CHUNK), Some((0, CHUNK - 1)), "un morceau à la fois");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(get("question=q&item=1", None).status(), StatusCode::NOT_FOUND);
    }
}
