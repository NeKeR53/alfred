//! Le moteur de lecture des images (PP-OCR par ONNX Runtime) et le processus d’Alfred qui le garde chargé.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::documents::ocr::{character_dict, decode_image, model_error, open_pdf, render_page};
use crate::kernel::error::{AppError, AppResult};
use crate::platform::compute_worker::Worker;

pub(in crate::documents) use crate::platform::compute_worker::Failure;

/// Le processus de lecture, vu d’Alfred. Le lâcher l’arrête.
pub(in crate::documents) struct Process(Worker);

impl Process {
    /// Lance `program` avec l’option `flag`, qui en fait le processus de lecture.
    pub fn start(program: &Path, flag: &str, detection: &Path, recognition: &Path) -> Result<Self, Failure> {
        let detection = detection.to_string_lossy().to_string();
        Worker::start(program, &[flag, &detection], recognition).map(Self)
    }

    pub fn call(&self, args: &Value) -> Result<Value, Failure> {
        self.0.call(args)
    }
}

/// L’exécutable d’Alfred.
pub(in crate::documents) fn own_program() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}

struct Reader {
    ocr: oar_ocr::oarocr::OAROCR,
    /// Le dernier PDF ouvert, gardé pour ses pages suivantes.
    pdf: std::cell::RefCell<Option<(PathBuf, hayro::hayro_syntax::Pdf)>>,
}

fn load_reader(detection: &Path, recognition: &Path) -> AppResult<Reader> {
    use oar_ocr::core::config::OrtSessionConfig;
    use oar_ocr::domain::tasks::TextDetectionConfig;
    crate::platform::onnx_runtime::ready().map_err(model_error)?;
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
pub(in crate::documents) fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [detection, recognition] = &args[..] else { return 2 };
    lower_priority();
    crate::platform::compute_worker::serve(
        || Ok((load_reader(Path::new(detection), Path::new(recognition))?, "processeur".to_string())),
        |reader, args| Ok(reader.answer(args)),
    )
}
