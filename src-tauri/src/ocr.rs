//! Lecture du texte des images (OCR), en local : PP-OCRv6 small de PaddleOCR (détection puis reconnaissance des
//! lignes, 50 langues dont le français), exécuté par ONNX Runtime avec la crate `oar-ocr`. Sert à `documents.ocr`, et
//! à `documents.extractText` pour les images et les pages de PDF scannés.
//!
//! **Modèle** : deux dépôts officiels de PaddlePaddle sur Hugging Face (`PP-OCRv6_small_det_onnx`,
//! `PP-OCRv6_small_rec_onnx`, Apache 2.0), 31 Mo en tout, téléchargés comme les autres modèles d’Alfred
//! (`model_files.rs` : même source, même cache, même vérification) avec l’accord de l’utilisateur, dans Réglages ›
//! Modèles. Le dictionnaire des caractères est lu dans `inference.yml` du modèle de reconnaissance.
//!
//! **Choix mesurés** (M5 Pro, facture A4 à 200 ppp) : small lit aussi bien que medium (139 Mo) et 4,7 fois plus
//! vite (0,24 s contre 1,1 s). Le processeur va plus vite que CoreML (0,24 s contre 0,3 à 0,6 s ; 1,1 s contre 3,2 s
//! pour medium) : les formes d’entrée variables de ces modèles empêchent CoreML de compiler une fois pour toutes.
//! Le calcul se fait donc sur le processeur, partout.
//!
//! **Processus** : l’exécutable d’Alfred relancé (`--ocr-worker`, `compute_worker.rs`), qui garde le modèle chargé.
//! Les pages d’un PDF y sont rendues en images par hayro (Rust pur, sans pdfium à embarquer). Une image ou un PDF
//! piégé qui le fait tomber ne ferme pas Alfred : il est relancé une fois.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::compute_worker::{Failure, Worker};
use crate::error::{AppError, AppResult};
use crate::model_files::{short_revision, unsupported, Installed, ModelSpec};
use crate::state::AppState;

const DETECTION: ModelSpec = ModelSpec {
    repo: "PaddlePaddle/PP-OCRv6_small_det_onnx",
    legacy_dir: "PP-OCRv6_small_det_onnx",
    // Révision publiée quand Alfred a adopté ce modèle.
    legacy_revision: "28fe5895c24fd108c19eb3e8479f4ab385fbfc62",
    files: &["inference.onnx", "inference.yml"],
};
const RECOGNITION: ModelSpec = ModelSpec {
    repo: "PaddlePaddle/PP-OCRv6_small_rec_onnx",
    legacy_dir: "PP-OCRv6_small_rec_onnx",
    legacy_revision: "b8f84f0b80c529de40b4fbb3544b84fa7233a513",
    files: &["inference.onnx", "inference.yml"],
};
/// Nom montré à l’utilisateur.
pub const MODEL: &str = "PaddlePaddle PP-OCRv6 small";
/// 9 880 512 + 885 octets pour la détection, 21 159 378 + 150 579 pour la reconnaissance.
const DETECTION_BYTES: u64 = 9_881_397;
const RECOGNITION_BYTES: u64 = 21_309_957;
/// En Mo de 1 024 Ko, comme le reste des Réglages.
pub const MODEL_SIZE_MB: u64 = 30;

/// Résolution du rendu d’une page de PDF : 200 points par pouce, comme un scanner de bureau.
const PDF_DPI: f32 = 200.0;
/// Plus grand côté d’une page rendue, en pixels (une affiche A0 ne prend pas des centaines de Mo).
const PDF_MAX_SIDE: f32 = 3_500.0;

fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Lecture des images (OCR) : {error}"))
}

pub fn missing_model() -> AppError {
    AppError::new(
        "La lecture du texte des images (OCR) n’est pas encore installée : l’utilisateur télécharge son modèle dans Réglages › Modèles › Voir, entendre, chercher.",
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Modèle installé
// ---------------------------------------------------------------------------------------------------------------

/// Les deux modèles, s’ils sont complets.
fn installed_pair(data_dir: &Path, hub_cache: Option<&Path>) -> Option<(Installed, Installed)> {
    let find = |spec: &ModelSpec| match hub_cache {
        Some(cache) => spec.installed_in(data_dir, cache),
        None => spec.installed(data_dir),
    };
    Some((find(&DETECTION)?, find(&RECOGNITION)?))
}

fn installed(state: &AppState) -> Option<(Installed, Installed)> {
    installed_pair(&state.data_dir, None)
}

/// Le dictionnaire des caractères, dans `PostProcess.character_dict` d’`inference.yml` : une liste YAML d’un caractère
/// par ligne, entre apostrophes quand il le faut (`''` pour l’apostrophe elle-même). Un caractère par ligne en sortie.
pub fn character_dict(yaml: &str) -> Option<String> {
    let mut lines = yaml.lines().skip_while(|line| line.trim_end() != "  character_dict:").skip(1);
    let mut out = Vec::new();
    for line in lines.by_ref() {
        let Some(item) = line.strip_prefix("  - ") else { break };
        let item = match item.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
            Some(quoted) => quoted.replace("''", "'"),
            None => match item.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
                Some(quoted) => serde_json::from_str::<String>(&format!("\"{quoted}\"")).ok()?,
                None => item.to_string(),
            },
        };
        out.push(item);
    }
    (out.len() > 1).then(|| out.join("\n") + "\n")
}

// ---------------------------------------------------------------------------------------------------------------
// Processus de lecture
// ---------------------------------------------------------------------------------------------------------------

/// Premier argument qui fait de l’exécutable le processus de lecture ; suivent le dossier du modèle de détection et
/// celui du modèle de reconnaissance.
pub const WORKER_FLAG: &str = "--ocr-worker";

struct Reader {
    ocr: oar_ocr::oarocr::OAROCR,
    /// Le dernier PDF ouvert, gardé pour ses pages suivantes.
    pdf: std::cell::RefCell<Option<(PathBuf, hayro::hayro_syntax::Pdf)>>,
}

fn load_reader(detection: &Path, recognition: &Path) -> AppResult<Reader> {
    use oar_ocr::core::config::OrtSessionConfig;
    use oar_ocr::domain::tasks::TextDetectionConfig;
    crate::onnx_runtime::ready().map_err(model_error)?;
    let yaml = std::fs::read_to_string(recognition.join("inference.yml")).map_err(model_error)?;
    let dict = character_dict(&yaml).ok_or_else(|| AppError::new("dictionnaire des caractères absent d’inference.yml"))?;
    // La moitié des cœurs, entre 2 et 8 : le reste de l’ordinateur garde la main.
    let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 8);
    let mut session = OrtSessionConfig::new();
    session.intra_threads = Some(threads);
    let ocr = oar_ocr::oarocr::OAROCRBuilder::new(detection.join("inference.onnx"), recognition.join("inference.onnx"), "")
        .character_dict_content(dict)
        // Seuils officiels de PP-OCRv6 (`DBPostProcess` de PaddleOCR).
        .text_detection_config(TextDetectionConfig {
            score_threshold: 0.2,
            box_threshold: 0.45,
            unclip_ratio: 1.4,
            max_candidates: 3000,
            ..TextDetectionConfig::default()
        })
        .ort_session(session)
        .build()
        .map_err(|error| AppError::new(error.to_string()))?;
    Ok(Reader { ocr, pdf: std::cell::RefCell::new(None) })
}

/// Décode une image en tenant compte de son orientation EXIF (photo de téléphone prise de côté).
fn decode_image(bytes: &[u8]) -> AppResult<image::RgbImage> {
    use image::ImageDecoder;
    let unreadable = |error: &dyn std::fmt::Display| AppError::new(format!("Cette image est illisible : {error}"));
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| unreadable(&error))?
        .into_decoder()
        .map_err(|error| unreadable(&error))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|error| unreadable(&error))?;
    image.apply_orientation(orientation);
    Ok(image.to_rgb8())
}

pub(crate) fn open_pdf(bytes: Vec<u8>) -> AppResult<hayro::hayro_syntax::Pdf> {
    hayro::hayro_syntax::Pdf::new(bytes).map_err(|error| AppError::new(format!("Ce PDF n’a pas pu être lu : {error:?}")))
}

/// Une page d’un PDF rendue en image, à 200 points par pouce sur fond blanc.
fn render_page(pdf: &hayro::hayro_syntax::Pdf, index: usize) -> AppResult<image::RgbImage> {
    render_page_at(pdf, index, PDF_DPI, PDF_MAX_SIDE)
}

/// Une page d’un PDF rendue en image sur fond blanc, à `dpi` points par pouce, sans dépasser `max_side` pixels.
pub(crate) fn render_page_at(pdf: &hayro::hayro_syntax::Pdf, index: usize, dpi: f32, max_side: f32) -> AppResult<image::RgbImage> {
    use hayro::vello_cpu::color::palette::css::WHITE;
    let pages = pdf.pages();
    let page = pages.get(index).ok_or_else(|| AppError::new(format!("Ce PDF n’a pas de page {}.", index + 1)))?;
    let (width, height) = page.render_dimensions();
    let scale = (dpi / 72.0).min(max_side / width.max(height).max(1.0));
    let cache = hayro::RenderCache::new();
    let pixmap = hayro::render(
        page,
        &cache,
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
    );
    let (w, h) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    // Fond blanc opaque : les composantes prémultipliées sont celles de l’image.
    let rgb: Vec<u8> = pixmap.data_as_u8_slice().as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
    image::RgbImage::from_raw(w, h, rgb).ok_or_else(|| AppError::new("La page n’a pas pu être rendue."))
}

impl Reader {
    /// Texte d’une image : les lignes dans l’ordre de lecture, avec leur certitude et leur cadre.
    fn read(&self, image: image::RgbImage) -> AppResult<Value> {
        let results = self.ocr.predict(vec![image]).map_err(|error| AppError::new(error.to_string()))?;
        let mut lines = Vec::new();
        let mut text = String::new();
        for region in results.first().map(|result| result.text_regions.as_slice()).unwrap_or_default() {
            let Some((line, confidence)) = region.text_with_confidence() else { continue };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (x0, y0, x1, y1) = region.bounding_box.aabb();
            text.push_str(line);
            text.push('\n');
            lines.push(json!({
                "text": line,
                "confidence": (f64::from(confidence) * 1000.0).round() / 1000.0,
                "box": [x0.round(), y0.round(), x1.round(), y1.round()],
            }));
        }
        Ok(json!({ "text": text.trim_end(), "lines": lines }))
    }

    fn pdf_page(&self, path: &Path, page: Option<usize>) -> AppResult<Value> {
        let mut opened = self.pdf.borrow_mut();
        if opened.as_ref().is_none_or(|(open, _)| open != path) {
            let bytes = std::fs::read(path).map_err(|error| AppError::new(format!("PDF introuvable : {error}")))?;
            *opened = Some((path.to_path_buf(), open_pdf(bytes)?));
        }
        let Some((_, pdf)) = opened.as_ref() else { return Err(AppError::new("Ce PDF n’a pas pu être lu.")) };
        let Some(index) = page else { return Ok(json!({ "pages": pdf.pages().len() })) };
        self.read(render_page(pdf, index)?)
    }

    /// Une demande : `{"image": base64}`, `{"pdf": chemin, "page": n}` (à partir de 0) ou `{"pdf": chemin}` (nombre de
    /// pages). Une erreur du contenu (image illisible) est une réponse, pas une panne : `{"error": …}` dans le résultat.
    fn answer(&self, args: &Value) -> Value {
        let result = if let Some(data) = args["image"].as_str() {
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|_| AppError::new("Image mal transmise."))
                .and_then(|bytes| decode_image(&bytes))
                .and_then(|image| self.read(image))
        } else if let Some(path) = args["pdf"].as_str() {
            self.pdf_page(Path::new(path), args["page"].as_u64().map(|page| page as usize))
        } else {
            Err(AppError::new("Demande inconnue."))
        };
        result.unwrap_or_else(|error| json!({ "error": error.message }))
    }
}

/// La lecture passe après le reste de l’ordinateur : elle sert surtout en arrière-plan (index des fichiers).
fn lower_priority() {
    #[cfg(unix)]
    // SAFETY : change seulement la priorité de ce processus.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
    #[cfg(windows)]
    // SAFETY : pseudo-poignée du processus courant, toujours valide.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS};
        SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    }
}

/// Le processus de lecture, jusqu’à la fin de son entrée.
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [detection, recognition] = &args[..] else { return 2 };
    lower_priority();
    crate::compute_worker::serve(
        || Ok((load_reader(Path::new(detection), Path::new(recognition))?, "processeur".to_string())),
        |reader, args| Ok(reader.answer(args)),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// État du modèle, dans Alfred
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct ModelState {
    loaded: Option<Arc<Worker>>,
    downloading: Option<(u64, u64)>,
    /// Échec du dernier téléchargement.
    error: Option<String>,
    /// Modèle installé qu’Alfred n’a pas pu charger.
    damaged: Option<String>,
}

fn model_state() -> &'static Mutex<ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ModelState::default()))
}

fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    model_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Un seul démarrage du processus à la fois.
fn starting() -> std::sync::MutexGuard<'static, ()> {
    static START: Mutex<()> = Mutex::new(());
    START.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn worker(state: &AppState) -> AppResult<Arc<Worker>> {
    if let Some(worker) = lock().loaded.clone() {
        return Ok(worker);
    }
    let _start = starting();
    if let Some(worker) = lock().loaded.clone() {
        return Ok(worker);
    }
    let (detection, recognition) = installed(state).ok_or_else(missing_model)?;
    let exe = std::env::current_exe().map_err(model_error)?;
    let detection_dir = detection.dir.to_string_lossy().to_string();
    match Worker::start(&exe, &[WORKER_FLAG, &detection_dir], &recognition.dir) {
        Ok(worker) => {
            let worker = Arc::new(worker);
            let mut current = lock();
            current.damaged = None;
            current.loaded = Some(worker.clone());
            Ok(worker)
        }
        Err(failure) => {
            let detail = failure.into_error().message;
            let error = model_error(unsupported(&RECOGNITION, &recognition, &detail));
            lock().damaged = Some(error.message.clone());
            state.emit("ocr:changed", Value::Null);
            Err(error)
        }
    }
}

/// Une demande au processus. S’il est tombé, il est relancé une fois.
fn call(state: &AppState, args: &Value) -> AppResult<Value> {
    for attempt in 0..2 {
        let worker = worker(state)?;
        match worker.call(args) {
            Ok(mut reply) => {
                return match reply.get_mut("error").map(Value::take) {
                    Some(error) => Err(AppError::new(error.as_str().unwrap_or("Lecture impossible.").to_string())),
                    None => Ok(reply),
                };
            }
            Err(failure) => {
                let mut current = lock();
                if current.loaded.as_ref().is_some_and(|loaded| Arc::ptr_eq(loaded, &worker)) {
                    current.loaded = None;
                }
                drop(current);
                if attempt == 1 {
                    return Err(model_error(failure.into_error().message));
                }
                log::warn!("OCR : {} ; processus relancé", match &failure {
                    Failure::Crashed(reason) => reason.clone(),
                    Failure::Refused(error) => error.message.clone(),
                });
            }
        }
    }
    Err(model_error("lecture impossible"))
}

/// Un PDF posé dans un fichier temporaire le temps de sa lecture par le processus.
struct TempPdf(PathBuf);

impl TempPdf {
    fn new(bytes: &[u8]) -> AppResult<Self> {
        let path = std::env::temp_dir().join(format!("alfred-ocr-{}.pdf", uuid::Uuid::new_v4()));
        std::fs::write(&path, bytes).map_err(model_error)?;
        Ok(Self(path))
    }
}

impl Drop for TempPdf {
    fn drop(&mut self) {
        crate::best_effort::remove_file(&self.0);
    }
}

/// La lecture des images, telle que `documents` s’en sert.
pub trait Ocr {
    /// Texte et lignes d’une image.
    fn image(&self, bytes: &[u8]) -> AppResult<Value>;
    /// Texte des pages données d’un PDF (numérotées à partir de 0) ; `None` : toutes. Rend (page, texte).
    fn pdf(&self, bytes: &[u8], pages: Option<&[usize]>) -> AppResult<Vec<(usize, String)>>;
}

/// La lecture par le processus d’Alfred.
pub struct Local<'a>(&'a AppState);

impl Ocr for Local<'_> {
    fn image(&self, bytes: &[u8]) -> AppResult<Value> {
        call(self.0, &json!({ "image": base64::engine::general_purpose::STANDARD.encode(bytes) }))
    }

    fn pdf(&self, bytes: &[u8], pages: Option<&[usize]>) -> AppResult<Vec<(usize, String)>> {
        let file = TempPdf::new(bytes)?;
        let path = file.0.to_string_lossy().to_string();
        let all: Vec<usize> = match pages {
            Some(pages) => pages.to_vec(),
            None => {
                let count = call(self.0, &json!({ "pdf": path }))?["pages"].as_u64().unwrap_or(0);
                (0..count as usize).collect()
            }
        };
        // Une demande par page : chacune reste courte, et une page illisible n’empêche pas les autres.
        all.into_iter()
            .map(|page| {
                let reply = call(self.0, &json!({ "pdf": path, "page": page }))?;
                Ok((page, reply["text"].as_str().unwrap_or_default().to_string()))
            })
            .collect()
    }
}

/// La lecture des images, si son modèle est installé.
pub fn reader(state: &AppState) -> Option<Local<'_>> {
    installed(state).map(|_| Local(state))
}

/// Consigne donnée au modèle de vision d’un service pour lire une image.
const SERVICE_PROMPT: &str = "Transcris exactement tout le texte visible de cette image, dans l’ordre de lecture, une ligne de texte par ligne. Ne traduis pas, ne commente pas, n’ajoute rien. Sans texte visible, réponds par une chaîne vide.";

/// La lecture des images par un service compatible OpenAI (`ai_providers`) : chaque image part au modèle de vision
/// du service. Les pages d’un PDF sont rendues ici, dans Alfred (hayro, Rust pur), puis envoyées une à une.
pub struct Service(pub crate::ai_providers::RemoteProvider);

impl Service {
    fn read_png(&self, mime: &str, bytes: Vec<u8>) -> AppResult<String> {
        use crate::ai_providers::{block_on, chat, ChatMessage, ChatOptions};
        let message = ChatMessage::user_with_image(SERVICE_PROMPT, mime, bytes);
        let text = block_on(chat(&self.0, &[message], ChatOptions::default())).map_err(|error| model_error(error.message))?;
        Ok(text.trim().trim_start_matches("```").trim_end_matches("```").trim().to_string())
    }
}

fn png_of(image: &image::RgbImage) -> AppResult<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).map_err(model_error)?;
    Ok(out.into_inner())
}

impl Ocr for Service {
    fn image(&self, bytes: &[u8]) -> AppResult<Value> {
        // Une image que le service ne lirait pas (TIFF, BMP, orientation EXIF) part en PNG redressé.
        let text = match image::guess_format(bytes) {
            Ok(image::ImageFormat::Png) => self.read_png("image/png", bytes.to_vec())?,
            Ok(image::ImageFormat::WebP) => self.read_png("image/webp", bytes.to_vec())?,
            _ => self.read_png("image/png", png_of(&decode_image(bytes)?)?)?,
        };
        let lines: Vec<Value> = text.lines().map(str::trim).filter(|line| !line.is_empty()).map(|line| json!({ "text": line })).collect();
        Ok(json!({ "text": text, "lines": lines }))
    }

    fn pdf(&self, bytes: &[u8], pages: Option<&[usize]>) -> AppResult<Vec<(usize, String)>> {
        use crate::document_pages::{rendered, Pages, Wanted};
        // Le rendu se fait dans un processus à part : un PDF abîmé ne ferme pas Alfred.
        let dir = std::env::temp_dir().join(format!("alfred-ocr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let read = (|| {
            let path = dir.join("document.pdf");
            std::fs::write(&path, bytes)?;
            let pages = pages.map_or(Pages::All, |pages| Pages::These(pages.to_vec()));
            let found = rendered(&Wanted { pdf: path, dir: dir.clone(), pages, dpi: PDF_DPI, max_side: PDF_MAX_SIDE })?;
            found.images.into_iter().map(|(page, image)| Ok((page, self.read_png("image/png", std::fs::read(image)?)?))).collect()
        })();
        crate::best_effort::remove_dir_all(&dir);
        read
    }
}

/// La lecture des images pour un module : le service choisi (le sien, celui d’Alfred), sinon le modèle local
/// installé. `Ok(None)` : rien d’installé, et le module ne déclare pas l’OCR (l’appelant dit où l’installer). Un
/// module qui déclare l’OCR reçoit l’erreur « à configurer » (`ai-setup`). À appeler dans un fil bloquant.
pub fn reader_for<'a>(state: &'a AppState, module: &str) -> AppResult<Option<Box<dyn Ocr + 'a>>> {
    use crate::ai_providers::{declares, resolve_for_module_blocking, Capability};
    match resolve_for_module_blocking(state, module, Capability::Ocr) {
        Ok(provider) => Ok(match provider.remote() {
            Some(remote) => Some(Box::new(Service(remote.clone()))),
            None => reader(state).map(|local| Box::new(local) as Box<dyn Ocr>),
        }),
        Err(error) if declares(state, module, Capability::Ocr) => Err(error),
        Err(_) => Ok(None),
    }
}

/// La lecture des images pour un agent (AP-14) : le service choisi pour l’OCR, sinon le modèle local installé ; `None`
/// si rien ne lit les images. À appeler dans un fil bloquant.
pub fn reader_any(state: &AppState) -> AppResult<Option<Box<dyn Ocr + '_>>> {
    let remote = crate::ai_providers::resolve_blocking(state, crate::ai_providers::Capability::Ocr).ok().and_then(|provider| provider.remote().cloned());
    Ok(match remote {
        Some(remote) => Some(Box::new(Service(remote))),
        None => reader(state).map(|local| Box::new(local) as Box<dyn Ocr>),
    })
}

pub fn model_status(state: &AppState) -> Value {
    let current = lock();
    let installed = installed(state);
    let status = if current.downloading.is_some() {
        "downloading"
    } else if current.loaded.is_some() {
        "ready"
    } else if current.damaged.is_some() {
        "damaged"
    } else if installed.is_some() {
        "ready"
    } else {
        "missing"
    };
    json!({
        "model": MODEL,
        "sizeMb": MODEL_SIZE_MB,
        "status": status,
        "received": current.downloading.map(|(received, _)| received),
        "total": current.downloading.map(|(_, total)| total),
        "error": current.error,
        "damaged": current.damaged,
        "revision": installed.map(|(_, recognition)| short_revision(&recognition.revision)),
    })
}

/// Télécharge les deux modèles depuis la source des modèles (Hugging Face ou un miroir), en vérifiant chaque fichier.
pub fn download(state: Arc<AppState>) -> AppResult<()> {
    {
        let mut current = lock();
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, DETECTION_BYTES + RECOGNITION_BYTES));
        current.error = None;
    }
    crate::blocking::spawn(async move {
        let mut result = Ok(String::new());
        for (spec, offset, bytes) in [(&DETECTION, 0, DETECTION_BYTES), (&RECOGNITION, DETECTION_BYTES, RECOGNITION_BYTES)] {
            let notifier = state.clone();
            let notified = std::sync::atomic::AtomicU64::new(0);
            result = crate::model_files::fetch(spec, &state, bytes, model_error, move |received, _| {
                lock().downloading = Some((offset + received, DETECTION_BYTES + RECOGNITION_BYTES));
                if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 4 * 1024 * 1024 {
                    notified.store(received, std::sync::atomic::Ordering::Relaxed);
                    notifier.emit("ocr:changed", Value::Null);
                }
            })
            .await;
            if result.is_err() {
                break;
            }
        }
        {
            let mut current = lock();
            current.downloading = None;
            current.error = result.as_ref().err().map(|error| error.message.clone());
            if result.is_ok() {
                // La révision téléchargée sert au prochain usage.
                current.damaged = None;
                current.loaded = None;
            }
        }
        state.emit("ocr:changed", Value::Null);
        if result.is_ok() {
            // Les fichiers des index qui attendaient l’OCR sont relus.
            crate::file_text::kick();
        }
    });
    Ok(())
}

pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    match command {
        "ocr.model" => Some(Ok(model_status(state))),
        "ocr.download" => Some(download(state.clone()).map(|()| model_status(state))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_character_dictionary_is_read_from_the_model_settings() {
        let yaml = "PreProcess:\n  transform_ops:\n  - DecodeImage:\n      img_mode: BGR\nPostProcess:\n  name: CTCLabelDecode\n  character_dict:\n  - '!'\n  - ''''\n  - a\n  - é\n  - ' '\n  - \"\\u00e0\"\n";
        assert_eq!(character_dict(yaml).unwrap(), "!\n'\na\né\n \nà\n");
        assert!(character_dict("PostProcess:\n  name: CTCLabelDecode\n").is_none());
    }

    #[test]
    fn the_model_is_installed_only_when_both_parts_are_there() {
        let data = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        assert!(installed_pair(data.path(), Some(cache.path())).is_none());
        let place = |spec: &ModelSpec, revision: &str| {
            let dir = spec.snapshot_dir(cache.path(), revision);
            std::fs::create_dir_all(&dir).unwrap();
            for file in spec.files {
                std::fs::write(dir.join(file), b"x").unwrap();
            }
            let refs = dir.parent().unwrap().parent().unwrap().join("refs");
            std::fs::create_dir_all(&refs).unwrap();
            std::fs::write(refs.join("main"), revision).unwrap();
        };
        place(&DETECTION, "aaaa");
        assert!(installed_pair(data.path(), Some(cache.path())).is_none());
        place(&RECOGNITION, "bbbbbbbbbb");
        let (detection, recognition) = installed_pair(data.path(), Some(cache.path())).unwrap();
        assert_eq!((detection.revision.as_str(), recognition.revision.as_str()), ("aaaa", "bbbbbbbbbb"));
    }
}
