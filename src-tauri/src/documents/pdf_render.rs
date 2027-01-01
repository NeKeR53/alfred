//! Ouvrir un PDF et rendre une de ses pages en image, par hayro (Rust pur, sans pdfium à embarquer).

use crate::kernel::error::{AppError, AppResult};

pub(crate) fn open_pdf(bytes: Vec<u8>) -> AppResult<hayro::hayro_syntax::Pdf> {
    hayro::hayro_syntax::Pdf::new(bytes).map_err(|error| AppError::new(format!("Ce PDF n’a pas pu être lu : {error:?}")))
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
