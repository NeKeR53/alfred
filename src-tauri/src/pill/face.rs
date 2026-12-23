//! Le visage d’Alfred près de l’heure (AP-103) : un smoking d’une seule couleur, et son anneau, dessinés point par point.
//! Le même tracé que `Tuxedo` de socle-ui, qui le dessine dans la pastille et dans l’app.
//!
//! - Au repos : le smoking seul. Il se tait : barré, plus pâle.
//! - Il travaille : l’anneau tourne. Il a quelque chose à dire : l’anneau est plein, à l’accent.
//! - Windows n’offre que la petite icône (16 px à 100 %) : l’anneau y est dedans. La barre des menus du Mac laisse
//!   20 points : l’anneau entoure le smoking.

/// Images d’un tour d’anneau.
pub const STEPS: u8 = 14;

/// Ce que montre l’icône.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Face {
    #[default]
    Rest,
    Muted,
    /// Étape du tour, de 0 à `STEPS`.
    Turning(u8),
    Full,
}

pub type Rgb = [u8; 3];
type Point = (f64, f64);

/// Le dessin d’un système : tout est en parts du côté de l’image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Côté du smoking seul, puis dans son anneau.
    alone: f64,
    ringed: f64,
    ring: f64,
    /// Rayon du coin de l’anneau : celui des avatars, en carré arrondi (AP-103).
    corner: f64,
    /// Opacité du smoking barré.
    muted: f64,
}

// Chaque dessin n’existe que sur son système ; les essais regardent les deux partout.
#[cfg(any(not(target_os = "macos"), test))]
pub const WINDOWS: Shape = Shape { alone: 1.0, ringed: 0.6, ring: 0.1, corner: 0.3, muted: 0.45 };
#[cfg(any(target_os = "macos", test))]
pub const MAC: Shape = Shape { alone: 0.9, ringed: 0.55, ring: 0.1, corner: 0.3, muted: 0.75 };

/// Points par côté de pixel : les bords sont lisses.
const FINE: u32 = 8;
/// Cadre du dessin : `viewBox` de `Tuxedo`.
const FRAME: (f64, f64, f64) = (3.0, 8.6, 58.0);

fn curve(from: Point, a: Point, b: Point, to: Point, out: &mut Vec<Point>) {
    for step in 1..=24 {
        let t = f64::from(step) / 24.0;
        let u = 1.0 - t;
        let at = |from: f64, a: f64, b: f64, to: f64| u * u * u * from + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * to;
        out.push((at(from.0, a.0, b.0, to.0), at(from.1, a.1, b.1, to.1)));
    }
}

fn inside(outline: &[Point], (x, y): Point) -> bool {
    let mut hit = false;
    let mut last = outline[outline.len() - 1];
    for &point in outline {
        if (point.1 > y) != (last.1 > y) && x < (last.0 - point.0) * (y - point.1) / (last.1 - point.1) + point.0 {
            hit = !hit;
        }
        last = point;
    }
    hit
}

/// Le veston et le nœud ; le bouton du col est un cercle.
fn tuxedo(at: Point) -> bool {
    static OUTLINES: std::sync::OnceLock<(Vec<Point>, Vec<Point>)> = std::sync::OnceLock::new();
    let (jacket, bow) = OUTLINES.get_or_init(|| {
        let mut jacket = vec![(4.0, 61.0)];
        curve((4.0, 61.0), (4.0, 40.0), (10.0, 22.0), (17.6, 14.0), &mut jacket);
        jacket.extend([(32.0, 56.0), (46.4, 14.0)]);
        curve((46.4, 14.0), (54.0, 22.0), (60.0, 40.0), (60.0, 61.0), &mut jacket);
        (jacket, vec![(22.8, 16.6), (32.0, 20.6), (41.2, 16.6), (41.2, 29.0), (32.0, 25.0), (22.8, 29.0)])
    });
    inside(jacket, at) || inside(bow, at) || (at.0 - 32.0).hypot(at.1 - 22.8) <= 3.9
}

/// Distance à la barre du smoking qui se tait.
fn from_bar((x, y): Point) -> f64 {
    let (from, along) = ((6.0, 14.0), (52.0, 50.0));
    let t = (((x - from.0) * along.0 + (y - from.1) * along.1) / (along.0 * along.0 + along.1 * along.1)).clamp(0.0, 1.0);
    (x - from.0 - t * along.0).hypot(y - from.1 - t * along.1)
}

/// Couleur et opacité de l’anneau dans cette direction, `None` hors de lui.
fn ring(shape: &Shape, (x, y): Point, turn: Option<f64>, accent: Rgb) -> Option<(Rgb, f64)> {
    let within = |inset: f64| {
        let (half, corner) = (0.5 - inset, (shape.corner - inset).max(0.0));
        let (dx, dy) = ((x - 0.5).abs() - half + corner, (y - 0.5).abs() - half + corner);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) <= corner
    };
    if !within(0.0) || within(shape.ring) {
        return None;
    }
    let Some(turn) = turn else { return Some((accent, 1.0)) };
    // Une trace pâle, puis l’accent sur le dernier tiers.
    const TRACE: ([f64; 3], f64) = ([128.0, 132.0, 140.0], 0.36);
    let angle = ((x - 0.5).atan2(0.5 - y) / std::f64::consts::TAU - turn).rem_euclid(1.0);
    let share = ((angle - 0.62) / 0.04).clamp(0.0, 1.0);
    let alpha = TRACE.1 + (1.0 - TRACE.1) * share;
    let mut color = [0; 3];
    for (channel, value) in color.iter_mut().enumerate() {
        *value = ((TRACE.0[channel] * TRACE.1 * (1.0 - share) + f64::from(accent[channel]) * share) / alpha).round() as u8;
    }
    Some((color, alpha))
}

/// L’image, en RVBA, de `size` pixels de côté.
pub fn draw(size: u32, shape: &Shape, face: Face, ink: Rgb, accent: Rgb) -> Vec<u8> {
    let turn = match face {
        Face::Turning(step) => Some(Some(f64::from(step % STEPS) / f64::from(STEPS))),
        Face::Full => Some(None),
        Face::Rest | Face::Muted => None,
    };
    let side = if turn.is_some() { shape.ringed } else { shape.alone };
    let at = |pixel: u32, fine: u32| (f64::from(pixel) + (f64::from(fine) + 0.5) / f64::from(FINE)) / f64::from(size);
    let point = |x: f64, y: f64| -> Option<(Rgb, f64)> {
        if let Some(found) = turn.and_then(|turn| ring(shape, (x, y), turn, accent)) {
            return Some(found);
        }
        let on = |value: f64, from: f64| from + (value - (1.0 - side) / 2.0) / side * FRAME.2;
        let drawn = (on(x, FRAME.0), on(y, FRAME.1));
        if face != Face::Muted {
            return tuxedo(drawn).then_some((ink, 1.0));
        }
        let bar = from_bar(drawn);
        (bar <= 2.3 || (bar > 5.5 && tuxedo(drawn))).then_some((ink, shape.muted))
    };
    let mut image = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0; 4];
            for fine in 0..FINE * FINE {
                if let Some((color, alpha)) = point(at(x, fine % FINE), at(y, fine / FINE)) {
                    for channel in 0..3 {
                        sum[channel] += f64::from(color[channel]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            let color = |channel: usize| if sum[3] > 0.0 { (sum[channel] / sum[3]).round() as u8 } else { 0 };
            image.extend([color(0), color(1), color(2), (sum[3] / f64::from(FINE * FINE) * 255.0).round() as u8]);
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Rgb = [28, 29, 32];
    const ACCENT: Rgb = [22, 120, 111];

    fn alpha(image: &[u8], size: u32, x: u32, y: u32) -> u8 {
        image[((y * size + x) * 4 + 3) as usize]
    }

    fn colors(image: &[u8]) -> std::collections::HashSet<[u8; 3]> {
        image.chunks(4).filter(|pixel| pixel[3] == 255).map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect()
    }

    /// Une seule couleur : ni or, ni tuile. Les coins restent vides.
    #[test]
    fn the_face_is_a_tuxedo_in_one_color() {
        for (shape, size) in [(WINDOWS, 16), (WINDOWS, 24), (MAC, 40)] {
            for face in [Face::Rest, Face::Muted] {
                let image = draw(size, &shape, face, INK, ACCENT);
                assert_eq!(image.len(), (size * size * 4) as usize);
                assert!(image.chunks(4).all(|pixel| pixel[3] == 0 || pixel[..3] == INK), "{face:?}");
                assert_eq!(alpha(&image, size, size - 1, 0), 0);
            }
            assert!(!colors(&draw(size, &shape, Face::Rest, INK, ACCENT)).is_empty());
            assert!(colors(&draw(size, &shape, Face::Muted, INK, ACCENT)).is_empty(), "plus pâle quand il se tait");
        }
    }

    /// L’anneau touche les bords ; plein, il est tout à l’accent, et la chemise se voit encore dedans.
    #[test]
    fn the_ring_is_full_or_turns() {
        for (shape, size) in [(WINDOWS, 16), (MAC, 40)] {
            let full = draw(size, &shape, Face::Full, INK, ACCENT);
            assert_eq!(colors(&full), [INK, ACCENT].into());
            for (x, y) in [(size / 2, 0), (0, size / 2), (size - 1, size / 2), (size / 2, size - 1)] {
                assert!(alpha(&full, size, x, y) > 200, "{size} : {x},{y}");
            }
            let turns: std::collections::HashSet<_> = (0..STEPS).map(|step| draw(size, &shape, Face::Turning(step), INK, ACCENT)).collect();
            assert_eq!(turns.len(), usize::from(STEPS), "chaque étape se voit");
            assert_eq!(draw(size, &shape, Face::Turning(STEPS), INK, ACCENT), draw(size, &shape, Face::Turning(0), INK, ACCENT));
        }
    }
}
