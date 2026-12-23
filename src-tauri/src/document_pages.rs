//! Pages d’un document en images, pour qu’Alfred les montre en présentation (AP-92, `docs/agents-et-pastille.md`).
//!
//! - **PDF** : chaque page rendue par hayro, déjà embarqué pour l’OCR. Rien à installer.
//! - **Présentation** (pptx, ppt, odp, key) : d’abord un PDF, puis ses pages. Le PDF vient, dans l’ordre, du PDF voisin
//!   du même nom (pas plus ancien que la présentation), de LibreOffice sans fenêtre s’il est installé, puis de
//!   PowerPoint en arrière-plan, par COM sans fenêtre, sous Windows. Sans aucun d’eux, un pptx rend le texte de chaque
//!   diapositive (`office::pptx_slides`).
//! - **Borné** : au plus `MAX_PAGES` pages par appel (`from` pour la suite), chaque conversion arrêtée après
//!   `CONVERT_WAIT`. Les images restent dans un cache du dossier temporaire, par fichier, taille et date : un second
//!   appel ne refait rien.
//! - **Hors des fils d’exécution** : l’appelant lance `pages` dans `spawn_blocking` (rendu et conversion prennent des
//!   secondes).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

/// Pages rendues au plus par appel : autant qu’une série de la pastille (`questions::MAX_SHOWS`).
pub const MAX_PAGES: usize = 50;
/// Une conversion (LibreOffice, PowerPoint) qui dépasse ce temps est arrêtée.
const CONVERT_WAIT: Duration = Duration::from_secs(90);
/// Résolution de l’affichage : nette sur un écran Retina, sans fichier de plusieurs Mo.
const SHOW_DPI: f32 = 150.0;
/// Plus grand côté d’une page montrée, en pixels.
const SHOW_MAX_SIDE: f32 = 1_600.0;

/// Extensions lues comme une présentation.
const DECKS: [&str; 5] = ["pptx", "pptm", "ppt", "odp", "key"];

/// D’où viennent les pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Converter {
    LibreOffice,
    /// PowerPoint par COM, sans fenêtre (Windows).
    App,
}

/// Réglages d’un rendu : les tests coupent les convertisseurs et rendent petit.
pub struct Options<'a> {
    pub converters: &'a [Converter],
    pub max_side: f32,
    pub cache: PathBuf,
}

impl Default for Options<'static> {
    fn default() -> Self {
        Self { converters: &[Converter::LibreOffice, Converter::App], max_side: SHOW_MAX_SIDE, cache: std::env::temp_dir().join("alfred-pages") }
    }
}

/// Les pages de `path` à partir de `from` (0 pour la première), en images ou, à défaut, en texte.
pub fn pages(path: &Path, from: usize, options: &Options) -> AppResult<Value> {
    if !path.is_absolute() {
        return Err(AppError::new("Donne le chemin absolu du fichier."));
    }
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_lowercase();
    let is_deck = DECKS.contains(&extension.as_str());
    if extension != "pdf" && !is_deck {
        return Err(AppError::new("Seuls un PDF ou une présentation (pptx, ppt, odp, key) se montrent en pages."));
    }
    let metadata = std::fs::metadata(path).map_err(|error| AppError::new(format!("Ce fichier est illisible : {error}")))?;
    let dir = cache_of(path, &metadata, options)?;
    if !is_deck {
        return render(path, &dir, from, options, "pdf");
    }
    match deck_pdf(path, &metadata, &dir, options) {
        Ok((pdf, source)) => render(&pdf, &dir, from, options, source),
        Err(failures) => slides_as_text(path, &extension, from, &failures),
    }
}

/// Le PDF d’une présentation, pour la montrer telle qu’elle est : le voisin, ou une conversion gardée. `None` : ce poste
/// ne sait pas la convertir.
pub fn as_pdf(path: &Path, options: &Options) -> AppResult<Option<PathBuf>> {
    let metadata = std::fs::metadata(path).map_err(|error| AppError::new(format!("Ce fichier est illisible : {error}")))?;
    let dir = cache_of(path, &metadata, options)?;
    // Une conversion qui a échoué échouera encore : elle ne refait pas attendre.
    let has_failed = || failed().contains(&dir);
    if pdf_beside(path, &metadata).is_none() && has_failed() {
        return Ok(None);
    }
    Ok(match deck_pdf(path, &metadata, &dir, options) {
        Ok((pdf, _)) => Some(pdf),
        Err(failures) => {
            if !failures.is_empty() {
                log::warn!("Présentation non convertie : {}", failures.join(" ; "));
                failed().insert(dir);
            }
            None
        }
    })
}

/// Les présentations que ce poste n’a pas su convertir, jusqu’au redémarrage.
fn failed() -> MutexGuard<'static, HashSet<PathBuf>> {
    static FAILED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);
    FAILED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Dossier du cache d’un fichier, prêt à écrire.
fn cache_of(path: &Path, metadata: &std::fs::Metadata, options: &Options) -> AppResult<PathBuf> {
    let dir = options.cache.join(fingerprint(path, metadata));
    std::fs::create_dir_all(&dir).map_err(|error| AppError::new(format!("Le cache des pages n’a pas pu être créé : {error}")))?;
    Ok(dir)
}

/// Le PDF d’une présentation, et d’où il vient ; sinon les conversions échouées.
fn deck_pdf(path: &Path, metadata: &std::fs::Metadata, dir: &Path, options: &Options) -> Result<(PathBuf, &'static str), Vec<String>> {
    /// Une conversion à la fois : la seconde demande du même fichier trouve le PDF de la première.
    static ONE: Mutex<()> = Mutex::new(());
    if let Some(beside) = pdf_beside(path, metadata) {
        return Ok((beside, "pdf-voisin"));
    }
    let converted = dir.join("presentation.pdf");
    if converted.is_file() {
        return Ok((converted, "conversion"));
    }
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if converted.is_file() {
        return Ok((converted, "conversion"));
    }
    // Écrit à côté puis renommé : personne ne lit un PDF à moitié écrit.
    let partial = dir.join("conversion.pdf");
    let mut failures = Vec::new();
    for converter in options.converters {
        match convert(*converter, path, dir, &partial) {
            Ok(Some(source)) => match std::fs::rename(&partial, &converted) {
                Ok(()) => return Ok((converted, source)),
                Err(error) => failures.push(error.to_string()),
            },
            Ok(None) => {}
            Err(error) => failures.push(error.message),
        }
    }
    Err(failures)
}

/// Dossier du cache d’un fichier : son chemin, sa taille et sa date. Un fichier modifié est rendu à nouveau.
fn fingerprint(path: &Path, metadata: &std::fs::Metadata) -> String {
    let modified = metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |time| time.as_nanos());
    let digest = Sha256::digest(format!("{}\n{}\n{modified}", path.display(), metadata.len()).as_bytes());
    crate::hex::encode(&digest[..12])
}

/// Le PDF du même nom à côté de la présentation, s’il n’est pas plus ancien qu’elle.
fn pdf_beside(path: &Path, metadata: &std::fs::Metadata) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?.to_lowercase();
    let deck_time = metadata.modified().ok()?;
    std::fs::read_dir(path.parent()?).ok()?.flatten().map(|entry| entry.path()).find(|candidate| {
        let same_name = candidate.file_stem().and_then(|name| name.to_str()).is_some_and(|name| name.to_lowercase() == stem);
        let is_pdf = candidate.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
        same_name && is_pdf && std::fs::metadata(candidate).and_then(|meta| meta.modified()).is_ok_and(|time| time >= deck_time)
    })
}

/// Rend les pages `from..from + MAX_PAGES` du PDF dans `dir`, en gardant celles déjà rendues.
fn render(pdf_path: &Path, dir: &Path, from: usize, options: &Options, source: &str) -> AppResult<Value> {
    let wanted = Wanted { pdf: pdf_path.into(), dir: dir.into(), pages: Pages::From(from), dpi: SHOW_DPI, max_side: options.max_side };
    let Rendered { total, images } = rendered(&wanted)?;
    if total == 0 {
        return Err(unreadable());
    }
    if from >= total {
        return Err(AppError::new(format!("Ce document a {total} pages.")));
    }
    let end = from + images.len();
    let pages: Vec<Value> = images.iter().map(|(index, image)| json!({ "page": index + 1, "image": image.to_string_lossy() })).collect();
    let mut found = json!({ "total": total, "source": source, "pages": pages });
    if end < total {
        found["next"] = json!(format!("Suite : `--from {}`.", end + 1));
    }
    Ok(found)
}

// --- Rendu dans un processus à part ------------------------------------------------------------------------------

/// Option de ligne de commande : le processus lit une demande [`Wanted`] sur son entrée et écrit [`Rendered`].
pub const RENDER_PDF_FLAG: &str = "--alfred-rendre-pdf";
/// Temps laissé au rendu de `MAX_PAGES` pages.
#[cfg(not(test))]
const RENDER_WAIT: Duration = Duration::from_secs(300);

/// Les pages à rendre, à partir de 0.
#[derive(Debug, Serialize, Deserialize)]
pub enum Pages {
    /// Au plus [`MAX_PAGES`], à partir de celle-ci.
    From(usize),
    These(Vec<usize>),
    All,
}

/// Ce qu’Alfred demande au processus de rendu.
#[derive(Debug, Serialize, Deserialize)]
pub struct Wanted {
    pub pdf: PathBuf,
    /// Dossier des images ; une page déjà rendue y est gardée.
    pub dir: PathBuf,
    pub pages: Pages,
    pub dpi: f32,
    pub max_side: f32,
}

/// Nombre de pages du PDF, et l’image de chaque page rendue.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Rendered {
    pub total: usize,
    pub images: Vec<(usize, PathBuf)>,
}

/// Rend les pages demandées. Un PDF mal formé peut faire paniquer le moteur : seul son processus tombe, et c’est une
/// erreur de ce fichier.
#[cfg(not(test))]
pub fn rendered(wanted: &Wanted) -> AppResult<Rendered> {
    use crate::isolated::{read, Failure};
    let reply = read(RENDER_PDF_FLAG, serde_json::to_vec(wanted)?, RENDER_WAIT).map_err(|failure| match failure {
        Failure::Crashed => unreadable(),
        Failure::TooLong => AppError::new("Ce PDF est trop long à rendre : rendu arrêté après cinq minutes."),
        Failure::Told(message) => AppError::new(message),
    })?;
    serde_json::from_slice(&reply).map_err(|_| unreadable())
}

#[cfg(test)]
pub fn rendered(wanted: &Wanted) -> AppResult<Rendered> {
    render_in_process(wanted)
}

/// Point d’entrée du processus de rendu : rend le code de sortie.
pub fn render_from_stdin() -> i32 {
    use crate::isolated;
    isolated::end_on_panic();
    isolated::answer(isolated::request().and_then(|bytes| Ok(serde_json::to_vec(&render_in_process(&serde_json::from_slice(&bytes)?)?)?)))
}

fn render_in_process(wanted: &Wanted) -> AppResult<Rendered> {
    let bytes = std::fs::read(&wanted.pdf).map_err(|error| AppError::new(format!("Ce PDF est illisible : {error}")))?;
    let pdf = crate::ocr::open_pdf(bytes)?;
    let total = pdf.pages().len();
    let indexes: Vec<usize> = match &wanted.pages {
        Pages::From(from) => (*from..from.saturating_add(MAX_PAGES).min(total)).collect(),
        Pages::These(pages) => pages.clone(),
        Pages::All => (0..total).collect(),
    };
    let side = wanted.max_side.round() as u32;
    let mut images = Vec::with_capacity(indexes.len());
    for index in indexes {
        let image = wanted.dir.join(format!("page-{:03}-{side}.png", index + 1));
        if !image.is_file() {
            let rendered = crate::ocr::render_page_at(&pdf, index, wanted.dpi, wanted.max_side)?;
            let partial = image.with_extension("tmp");
            rendered
                .save_with_format(&partial, image::ImageFormat::Png)
                .and_then(|()| std::fs::rename(&partial, &image).map_err(image::ImageError::IoError))
                .map_err(|error| AppError::new(format!("La page {} n’a pas pu être écrite : {error}", index + 1)))?;
        }
        images.push((index, image));
    }
    Ok(Rendered { total, images })
}

fn unreadable() -> AppError {
    AppError::new("Ce PDF n’a pas pu être lu.")
}

/// Sans convertisseur : le texte de chaque diapositive d’un pptx, à montrer en texte.
fn slides_as_text(path: &Path, extension: &str, from: usize, failures: &[String]) -> AppResult<Value> {
    let advice = "Pour voir les diapositives telles qu’elles sont, enregistre-la aussi en PDF à côté, ou installe LibreOffice.";
    if !["pptx", "pptm"].contains(&extension) {
        return Err(AppError::new(format!("Cette présentation n’a pas pu être convertie en images. {advice}")));
    }
    let bytes = std::fs::read(path).map_err(|error| AppError::new(format!("Ce fichier est illisible : {error}")))?;
    let slides = crate::office::pptx_slides(&bytes)?;
    let total = slides.len();
    if from >= total.max(1) {
        return Err(AppError::new(format!("Cette présentation a {total} diapositives.")));
    }
    let end = (from + MAX_PAGES).min(total);
    let pages: Vec<Value> = slides[from..end].iter().enumerate().map(|(offset, text)| json!({ "page": from + offset + 1, "text": text })).collect();
    let mut notice = format!("Seulement le texte des diapositives : aucun moyen de les rendre en images. {advice}");
    if !failures.is_empty() {
        notice.push_str(&format!(" Conversion échouée : {}", failures.join(" ; ")));
    }
    let mut found = json!({ "total": total, "source": "texte", "pages": pages, "notice": notice });
    if end < total {
        found["next"] = json!(format!("Suite : `--from {}`.", end + 1));
    }
    Ok(found)
}

// --- Conversion en PDF ------------------------------------------------------------------------------------------

/// Convertit la présentation en `target`. `Ok(None)` : ce convertisseur n’est pas sur ce poste.
fn convert(converter: Converter, deck: &Path, dir: &Path, target: &Path) -> AppResult<Option<&'static str>> {
    match converter {
        Converter::LibreOffice => {
            let Some(soffice) = libreoffice() else { return Ok(None) };
            let profile = dir.join("profil-libreoffice");
            let profile_url = format!("file:///{}", profile.to_string_lossy().replace('\\', "/").trim_start_matches('/'));
            let mut command = std::process::Command::new(soffice);
            command
                .arg("--headless")
                .arg("--norestore")
                .arg(format!("-env:UserInstallation={profile_url}"))
                .args(["--convert-to", "pdf", "--outdir"])
                .arg(dir)
                .arg(deck);
            run(command, "LibreOffice")?;
            let written = dir.join(deck.file_stem().unwrap_or_default()).with_extension("pdf");
            std::fs::rename(&written, target).map_err(|_| AppError::new("LibreOffice n’a pas écrit de PDF."))?;
            Ok(Some("libreoffice"))
        }
        Converter::App => app_convert(deck, dir, target),
    }
}

/// LibreOffice du poste, s’il est installé.
fn libreoffice() -> Option<PathBuf> {
    let installed = [
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
        "/usr/bin/soffice",
        "/usr/bin/libreoffice",
    ];
    installed.iter().map(PathBuf::from).find(|path| path.is_file()).or_else(|| {
        crate::python::env::find_program("soffice", crate::agents::search_path(), cfg!(windows), &[])
    })
}

#[cfg(windows)]
fn app_convert(deck: &Path, dir: &Path, target: &Path) -> AppResult<Option<&'static str>> {
    // PowerPoint par COM, sans fenêtre (`WithWindow` faux), en lecture seule ; 32 = ppSaveAsPDF.
    const SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
try { $app = New-Object -ComObject PowerPoint.Application } catch { exit 3 }
$deck = $app.Presentations.Open($args[0], $true, $false, $false)
try { $deck.SaveAs($args[1], 32) } finally { $deck.Close(); if ($app.Presentations.Count -eq 0) { $app.Quit() } }
"#;
    let script = dir.join("vers-pdf.ps1");
    std::fs::write(&script, SCRIPT).map_err(|error| AppError::new(error.to_string()))?;
    let mut command = std::process::Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script).arg(deck).arg(target);
    match run(command, "PowerPoint") {
        Ok(()) if target.is_file() => Ok(Some("powerpoint")),
        Ok(()) => Err(AppError::new("PowerPoint n’a pas écrit de PDF.")),
        Err(error) if error.message.contains("code 3") => Ok(None),
        Err(error) => Err(error),
    }
}

/// Sur Mac, Keynote piloté par AppleScript reste bloqué à l’ouverture d’un pptx (délai d’AppleEvent dépassé, essai
/// du 2026-12-22) : pas de conversion par l’application.
#[cfg(not(windows))]
fn app_convert(_deck: &Path, _dir: &Path, _target: &Path) -> AppResult<Option<&'static str>> {
    Ok(None)
}

/// Lance un convertisseur sans fenêtre et l’arrête après `CONVERT_WAIT`.
fn run(mut command: std::process::Command, name: &str) -> AppResult<()> {
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(|error| AppError::new(format!("{name} n’a pas pu démarrer : {error}")))?;
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|error| AppError::new(error.to_string()))? {
            return if status.success() { Ok(()) } else { Err(AppError::new(format!("{name} a échoué (code {}).", status.code().unwrap_or(-1)))) };
        }
        if started.elapsed() > CONVERT_WAIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::new(format!("{name} a mis plus de {} secondes : conversion arrêtée.", CONVERT_WAIT.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::{render_pdf, Block};
    use crate::office::{render_pptx, Slide};

    fn options(cache: &Path) -> Options<'static> {
        Options { converters: &[], max_side: 120.0, cache: cache.to_path_buf() }
    }

    /// Un PDF de `count` pages, une par titre.
    fn pdf(count: usize) -> Vec<u8> {
        let mut blocks = Vec::new();
        for page in 1..=count {
            if page > 1 {
                blocks.push(Block::PageBreak);
            }
            blocks.push(Block::Heading { text: format!("Page {page}"), level: 1 });
        }
        render_pdf(None, &blocks)
    }

    fn deck() -> Vec<u8> {
        let slide = |title: &str, text: &str| Slide { title: Some(title.into()), text: Some(text.into()), ..Slide::default() };
        render_pptx(None, &[slide("Budget", "Trois postes"), slide("Planning", "Mars à juin")]).unwrap()
    }

    fn images(found: &Value) -> Vec<PathBuf> {
        found["pages"].as_array().unwrap().iter().map(|page| PathBuf::from(page["image"].as_str().unwrap())).collect()
    }

    #[test]
    fn each_page_of_a_pdf_becomes_an_image() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rapport.pdf");
        std::fs::write(&file, pdf(3)).unwrap();
        let found = pages(&file, 0, &options(&dir.path().join("cache"))).unwrap();
        assert_eq!(found["total"], 3);
        assert_eq!(found["source"], "pdf");
        let shown = images(&found);
        assert_eq!(shown.len(), 3);
        for (index, image) in shown.iter().enumerate() {
            let decoded = image::open(image).unwrap();
            assert!(decoded.width().max(decoded.height()) <= 120, "page {} rendue petite", index + 1);
        }
        assert_eq!(found["pages"][2]["page"], 3);
        assert!(found.get("next").is_none());
    }

    #[test]
    fn a_long_pdf_is_shown_fifty_pages_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("long.pdf");
        std::fs::write(&file, pdf(MAX_PAGES + 5)).unwrap();
        let cache = dir.path().join("cache");
        let first = pages(&file, 0, &options(&cache)).unwrap();
        assert_eq!(first["total"], MAX_PAGES + 5);
        assert_eq!(images(&first).len(), MAX_PAGES);
        assert!(first["next"].as_str().unwrap().contains(&format!("--from {}", MAX_PAGES + 1)));
        let rest = pages(&file, MAX_PAGES, &options(&cache)).unwrap();
        assert_eq!(images(&rest).len(), 5);
        assert_eq!(rest["pages"][0]["page"], MAX_PAGES + 1);
        assert!(pages(&file, MAX_PAGES + 5, &options(&cache)).unwrap_err().message.contains("55 pages"));
    }

    #[test]
    fn a_second_call_reuses_the_rendered_pages() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rapport.pdf");
        std::fs::write(&file, pdf(2)).unwrap();
        let cache = dir.path().join("cache");
        let first = images(&pages(&file, 0, &options(&cache)).unwrap());
        let written = std::fs::metadata(&first[0]).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let second = images(&pages(&file, 0, &options(&cache)).unwrap());
        assert_eq!(first, second);
        assert_eq!(std::fs::metadata(&second[0]).unwrap().modified().unwrap(), written, "rien n’est rendu deux fois");
    }

    #[test]
    fn a_deck_with_its_pdf_beside_it_shows_the_pdf_pages() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Revue.pptx");
        std::fs::write(&file, deck()).unwrap();
        std::fs::write(dir.path().join("Revue.pdf"), pdf(2)).unwrap();
        let found = pages(&file, 0, &options(&dir.path().join("cache"))).unwrap();
        assert_eq!(found["source"], "pdf-voisin");
        assert_eq!(images(&found).len(), 2);
    }

    #[test]
    fn without_any_converter_a_deck_gives_the_text_of_its_slides() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Revue.pptx");
        std::fs::write(&file, deck()).unwrap();
        let found = pages(&file, 0, &options(&dir.path().join("cache"))).unwrap();
        assert_eq!(found["source"], "texte");
        assert_eq!(found["total"], 2);
        assert!(found["pages"][0]["text"].as_str().unwrap().contains("Budget"));
        assert!(found["pages"][1]["text"].as_str().unwrap().contains("Mars à juin"));
        assert!(found["pages"][0].get("image").is_none());
        assert!(found["notice"].as_str().unwrap().contains("LibreOffice"));
    }

    #[test]
    fn other_files_and_missing_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("note.txt");
        std::fs::write(&note, "bonjour").unwrap();
        assert!(pages(&note, 0, &options(dir.path())).unwrap_err().message.contains("PDF"));
        assert!(pages(&dir.path().join("absent.pdf"), 0, &options(dir.path())).is_err());
        assert!(pages(Path::new("relatif.pdf"), 0, &options(dir.path())).unwrap_err().message.contains("absolu"));
    }

    #[test]
    fn a_broken_pdf_is_an_error_not_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("casse.pdf");
        std::fs::write(&file, b"%PDF-1.7 pas vraiment").unwrap();
        assert!(pages(&file, 0, &options(dir.path())).is_err());
    }
}
