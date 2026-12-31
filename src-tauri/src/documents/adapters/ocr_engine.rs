//! Le moteur de lecture des images (PP-OCR par ONNX Runtime) et le processus d’Alfred qui le garde chargé.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::kernel::error::AppResult;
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

/// Le moteur chargé.
pub(in crate::documents) struct Reader {
    ocr: oar_ocr::oarocr::OAROCR,
    /// Le dernier PDF ouvert, gardé pour ses pages suivantes.
    pdf: std::cell::RefCell<Option<(PathBuf, hayro::hayro_syntax::Pdf)>>,
}

/// Les réglages du moteur, choisis par le métier.
pub(in crate::documents) struct Settings {
    pub dictionary: String,
    pub threads: usize,
    pub score_threshold: f32,
    pub box_threshold: f32,
    pub unclip_ratio: f32,
    pub max_candidates: usize,
}

/// Une région lue : son texte, sa certitude, son cadre (gauche, haut, droite, bas).
pub(in crate::documents) struct Region {
    pub text: String,
    pub confidence: f32,
    pub bounds: (f32, f32, f32, f32),
}

/// Pourquoi un PDF n’est pas ouvert : le fichier, ou son contenu (l’erreur de `open`).
pub(in crate::documents) enum PdfError<E> {
    Missing(std::io::Error),
    Unreadable(E),
}

/// ONNX Runtime est prêt à charger un modèle.
pub(in crate::documents) fn runtime_ready() -> Result<(), String> {
    crate::platform::onnx_runtime::ready().map_err(|error| error.to_string())
}

/// Le fichier de réglages du modèle de reconnaissance, qui porte son dictionnaire.
pub(in crate::documents) fn recognition_settings(recognition: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(recognition.join("inference.yml"))
}

pub(in crate::documents) fn load(detection: &Path, recognition: &Path, settings: Settings) -> Result<Reader, String> {
    use oar_ocr::core::config::OrtSessionConfig;
    use oar_ocr::domain::tasks::TextDetectionConfig;
    let mut session = OrtSessionConfig::new();
    session.intra_threads = Some(settings.threads);
    let ocr = oar_ocr::oarocr::OAROCRBuilder::new(detection.join("inference.onnx"), recognition.join("inference.onnx"), "")
        .character_dict_content(settings.dictionary)
        .text_detection_config(TextDetectionConfig {
            score_threshold: settings.score_threshold,
            box_threshold: settings.box_threshold,
            unclip_ratio: settings.unclip_ratio,
            max_candidates: settings.max_candidates,
            ..TextDetectionConfig::default()
        })
        .ort_session(session)
        .build()
        .map_err(|error| error.to_string())?;
    Ok(Reader { ocr, pdf: std::cell::RefCell::new(None) })
}

impl Reader {
    /// Les régions d’une image, dans l’ordre de lecture.
    pub fn regions(&self, image: image::RgbImage) -> Result<Vec<Region>, String> {
        let results = self.ocr.predict(vec![image]).map_err(|error| error.to_string())?;
        Ok(results
            .first()
            .map(|result| result.text_regions.as_slice())
            .unwrap_or_default()
            .iter()
            .filter_map(|region| {
                let (text, confidence) = region.text_with_confidence()?;
                let (x0, y0, x1, y1) = region.bounding_box.aabb();
                Some(Region { text: text.to_string(), confidence, bounds: (x0, y0, x1, y1) })
            })
            .collect())
    }

    /// Le PDF de `path`, ouvert par `open` s’il ne l’est pas déjà.
    pub fn pdf<E>(
        &self,
        path: &Path,
        open: impl FnOnce(Vec<u8>) -> Result<hayro::hayro_syntax::Pdf, E>,
    ) -> Result<Option<std::cell::Ref<'_, hayro::hayro_syntax::Pdf>>, PdfError<E>> {
        {
            let mut opened = self.pdf.borrow_mut();
            if opened.as_ref().is_none_or(|(open, _)| open != path) {
                let bytes = std::fs::read(path).map_err(PdfError::Missing)?;
                *opened = Some((path.to_path_buf(), open(bytes).map_err(PdfError::Unreadable)?));
            }
        }
        Ok(std::cell::Ref::filter_map(self.pdf.borrow(), |opened| opened.as_ref().map(|(_, pdf)| pdf)).ok())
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

/// Sert les demandes du processus de lecture, à priorité basse, jusqu’à la fin de son entrée.
pub(in crate::documents) fn serve<M>(load: impl FnOnce() -> AppResult<(M, String)>, answer: impl Fn(&M, &Value) -> Value) -> i32 {
    lower_priority();
    crate::platform::compute_worker::serve(load, |model, args| Ok(answer(model, args)))
}
