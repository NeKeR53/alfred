//! Le visage d’Alfred près de l’heure (AP-103) : un smoking d’une seule couleur, et son anneau, dessinés point par point.
//! Le même tracé que `Tuxedo` de socle-ui, qui le dessine dans la pastille et dans l’app.
//!
//! - Au repos : le smoking seul. Il se tait : barré, plus pâle.
//! - Il travaille : l’anneau tourne.
//! - Ce qui attend l’utilisateur se compte en bas à droite (AP-129) : de 1 à 9, puis « 9+ ». À zéro, rien.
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
}

/// Le compteur : l’accent de l’espace, tel quel, et un chiffre qui s’y lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Badge {
    /// De 1 à 10 ; 10 se lit « 9+ ».
    count: u8,
    color: Rgb,
}

impl Badge {
    /// `None` à zéro : rien à dire, rien à montrer.
    pub fn of(count: usize, color: Rgb) -> Option<Self> {
        (count > 0).then(|| Self { count: count.min(10) as u8, color })
    }

    /// Blanc, ou sombre sur un accent clair.
    fn ink(self) -> Rgb {
        let [red, green, blue] = self.color.map(f64::from);
        if 0.299 * red + 0.587 * green + 0.114 * blue > 170.0 { [28, 29, 32] } else { [255, 255, 255] }
    }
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

/// Chiffres de 3 × 5 points : les seuls lisibles à 16 px. Le dernier est « + ».
const SMALL: [&str; 11] = [
    "111101101101111", "010110010010111", "111001111100111", "111001111001111", "101101111001001", "111100111001111",
    "111100111101111", "111001001001001", "111101111101111", "111101111001111", "000010111010000",
];
/// Chiffres de 5 × 7 points, de 20 à 31 px.
const LARGE: [&str; 10] = [
    "01110100011000110001100011000101110", "00100011000010000100001000010001110", "01110100010000100110010001000011111",
    "01110100010000100110000011000101110", "00010001100101010010111110001000010", "11111100001111000001000011000101110",
    "01110100001000011110100011000101110", "11111000010001000100001000010000100", "01110100011000101110100011000101110",
    "01110100011000101111000010000101110",
];
const PLUS: usize = 10;

/// Demi-épaisseur d’un trait, en parts de la hauteur du chiffre ; sa largeur, et l’espace entre deux.
const STROKE: f64 = 0.1;
const WIDE: f64 = 0.66;
const APART: f64 = 0.06;

/// Le tracé lisse de chaque signe, haut de 1, à partir de 32 px.
fn strokes(sign: usize) -> &'static [Vec<Point>] {
    static SIGNS: std::sync::OnceLock<Vec<Vec<Vec<Point>>>> = std::sync::OnceLock::new();
    let arc = |center: Point, radius: Point, from: f64, to: f64| -> Vec<Point> {
        (0..=24)
            .map(|step| (from + (to - from) * f64::from(step) / 24.0).to_radians())
            .map(|angle| (center.0 + radius.0 * angle.cos(), center.1 + radius.1 * angle.sin()))
            .collect()
    };
    let signs = SIGNS.get_or_init(|| {
        let mut two = arc((0.33, 0.33), (0.23, 0.23), 190.0, 400.0);
        two.extend([(0.1, 0.9), (0.57, 0.9)]);
        let mut three = arc((0.32, 0.3), (0.2, 0.2), 205.0, 450.0);
        three.extend(arc((0.32, 0.7), (0.21, 0.2), 270.0, 515.0));
        let mut five = vec![(0.53, 0.1), (0.17, 0.1), (0.13, 0.49)];
        five.extend(arc((0.31, 0.65), (0.25, 0.25), 220.0, 505.0));
        let mut tail = vec![(0.48, 0.1)];
        curve((0.48, 0.1), (0.3, 0.22), (0.1, 0.42), (0.1, 0.65), &mut tail);
        let six = vec![arc((0.33, 0.65), (0.23, 0.25), 0.0, 360.0), tail];
        let nine = six.iter().map(|stroke| stroke.iter().map(|point| (WIDE - point.0, 1.0 - point.1)).collect()).collect();
        vec![
            vec![arc((0.33, 0.5), (0.23, 0.4), 0.0, 360.0)],
            vec![vec![(0.14, 0.27), (0.36, 0.1), (0.36, 0.9)]],
            vec![two],
            vec![three],
            vec![vec![(0.43, 0.9), (0.43, 0.1), (0.08, 0.69), (0.6, 0.69)]],
            vec![five],
            six,
            vec![vec![(0.1, 0.1), (0.57, 0.1), (0.25, 0.9)]],
            vec![arc((0.33, 0.3), (0.19, 0.2), 0.0, 360.0), arc((0.33, 0.7), (0.23, 0.2), 0.0, 360.0)],
            nine,
            vec![vec![(0.1, 0.55), (0.56, 0.55)], vec![(0.33, 0.32), (0.33, 0.78)]],
        ]
    });
    &signs[sign]
}

/// Distance de ce point au trait.
fn from_stroke((x, y): Point, stroke: &[Point]) -> f64 {
    let to_segment = |pair: &[Point]| {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(f64::EPSILON)).clamp(0.0, 1.0);
        (x - ax - t * dx).hypot(y - ay - t * dy)
    };
    stroke.windows(2).map(to_segment).fold(f64::INFINITY, f64::min)
}

/// Où tombe ce point (en pixels) : `None` hors du compteur et de son jour, `Some(None)` dans le jour qui le détache du
/// smoking, sinon sa couleur.
fn badge(size: u32, badge: Badge, (x, y): Point) -> Option<Option<Rgb>> {
    let whole = f64::from(size);
    // Entier : aux petites tailles, le chiffre tombe juste sur les pixels.
    let side = if size <= 16 { 9.0 } else { (whole * 0.55).round() };
    let gap = (whole / 20.0).round().max(1.0);
    let (x, y) = (x - whole + side, y - whole + side);
    let corner = side * 0.3;
    if x < -gap || y < -gap {
        return None;
    }
    // Le jour : seul son coin vers le smoking est arrondi.
    let (dx, dy) = (corner - x, corner - y);
    if dx > 0.0 && dy > 0.0 && dx.hypot(dy) > corner + gap {
        return None;
    }
    let half = side / 2.0;
    let (dx, dy) = ((x - half).abs() - half + corner, (y - half).abs() - half + corner);
    if dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) > corner {
        return Some(None);
    }
    let signs: &[usize] = if badge.count > 9 { &[9, PLUS] } else { &[badge.count as usize] };
    let on = if size >= 32 {
        let height = side * if signs.len() > 1 { 0.45 } else { 0.55 };
        let wide = signs.len() as f64 * (WIDE + APART) - APART;
        let (x, y) = ((x - half) / height + wide / 2.0, (y - half) / height + 0.5);
        signs.iter().enumerate().any(|(rank, sign)| strokes(*sign).iter().any(|stroke| from_stroke((x - rank as f64 * (WIDE + APART), y), stroke) <= STROKE))
    } else {
        let large = size >= 20 && signs.len() == 1;
        let (columns, rows) = if large { (5, 7) } else { (3, 5) };
        let wide = signs.len() as i64 * (columns + 1) - 1;
        let start = |free: f64| (free / 2.0).round() as i64;
        let (column, row) = (x.floor() as i64 - start(side - wide as f64), y.floor() as i64 - start(side - rows as f64));
        let (rank, column) = (column.div_euclid(columns + 1), column.rem_euclid(columns + 1));
        let sign = usize::try_from(rank).ok().and_then(|rank| signs.get(rank));
        let inside = column < columns && (0..rows).contains(&row);
        sign.filter(|_| inside).is_some_and(|sign| {
            let dots = if large { LARGE[*sign] } else { SMALL[*sign] };
            dots.as_bytes()[(row * columns + column) as usize] == b'1'
        })
    };
    Some(Some(if on { badge.ink() } else { badge.color }))
}

/// Couleur et opacité de l’anneau dans cette direction, `None` hors de lui.
fn ring(shape: &Shape, (x, y): Point, turn: f64, accent: Rgb) -> Option<(Rgb, f64)> {
    let within = |inset: f64| {
        let (half, corner) = (0.5 - inset, (shape.corner - inset).max(0.0));
        let (dx, dy) = ((x - 0.5).abs() - half + corner, (y - 0.5).abs() - half + corner);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) <= corner
    };
    if !within(0.0) || within(shape.ring) {
        return None;
    }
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
pub fn draw(size: u32, shape: &Shape, face: Face, told: Option<Badge>, ink: Rgb, accent: Rgb) -> Vec<u8> {
    let turn = match face {
        Face::Turning(step) => Some(f64::from(step % STEPS) / f64::from(STEPS)),
        Face::Rest | Face::Muted => None,
    };
    let side = if turn.is_some() { shape.ringed } else { shape.alone };
    let at = |pixel: u32, fine: u32| (f64::from(pixel) + (f64::from(fine) + 0.5) / f64::from(FINE)) / f64::from(size);
    let point = |x: f64, y: f64| -> Option<(Rgb, f64)> {
        let whole = f64::from(size);
        if let Some(found) = told.and_then(|told| badge(size, told, (x * whole, y * whole))) {
            return found.map(|color| (color, 1.0));
        }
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
                let image = draw(size, &shape, face, None, INK, ACCENT);
                assert_eq!(image.len(), (size * size * 4) as usize);
                assert!(image.chunks(4).all(|pixel| pixel[3] == 0 || pixel[..3] == INK), "{face:?}");
                assert_eq!(alpha(&image, size, size - 1, 0), 0);
            }
            assert!(!colors(&draw(size, &shape, Face::Rest, None, INK, ACCENT)).is_empty());
            assert!(colors(&draw(size, &shape, Face::Muted, None, INK, ACCENT)).is_empty(), "plus pâle quand il se tait");
        }
    }

    /// L’anneau touche les bords, et chaque étape se voit.
    #[test]
    fn the_ring_turns() {
        for (shape, size) in [(WINDOWS, 16), (MAC, 40)] {
            let turned = |step: u8| draw(size, &shape, Face::Turning(step), None, INK, ACCENT);
            assert_eq!(colors(&turned(0)), [INK, ACCENT].into());
            for (x, y) in [(size / 2, 0), (0, size / 2), (size - 1, size / 2), (size / 2, size - 1)] {
                assert!(alpha(&turned(0), size, x, y) > 60, "{size} : {x},{y}");
            }
            let turns: std::collections::HashSet<_> = (0..STEPS).map(turned).collect();
            assert_eq!(turns.len(), usize::from(STEPS));
            assert_eq!(turned(STEPS), turned(0));
        }
    }

    /// Chaque nombre a son dessin, à toutes les échelles de Windows et sur le Mac ; au-delà de neuf, « 9+ ».
    #[test]
    fn every_count_is_told_apart() {
        for (shape, size) in [(WINDOWS, 16), (WINDOWS, 20), (WINDOWS, 24), (WINDOWS, 32), (MAC, 40)] {
            let counted = |count: usize| draw(size, &shape, Face::Rest, Badge::of(count, ACCENT), INK, ACCENT);
            let all: std::collections::HashSet<_> = (0..=10).map(counted).collect();
            assert_eq!(all.len(), 11, "{size}");
            assert_eq!(counted(10), counted(250));
            let one = counted(1);
            assert!(colors(&one).is_superset(&[INK, ACCENT, [255, 255, 255]].into()), "{size}");
            // Le nœud papillon reste entier : le compteur est en bas à droite.
            let bow = |image: &[u8]| image[..(size * size * 4 / 3) as usize].to_vec();
            assert_eq!(bow(&one), bow(&counted(0)), "{size}");
            // Un jour vide le détache du smoking.
            let side = if size <= 16 { 9 } else { (f64::from(size) * 0.55).round() as u32 };
            assert_eq!(alpha(&one, size, size - side - 1, size - 2), 0, "{size}");
        }
        assert_eq!(Badge::of(0, ACCENT), None);
        assert_eq!(Badge::of(3, [250, 210, 60]).unwrap().ink(), INK, "un accent clair porte un chiffre sombre");
    }

    /// À 16 px, le chiffre tombe juste sur les pixels : aucun point gris.
    #[test]
    fn a_small_count_is_sharp() {
        let image = draw(16, &WINDOWS, Face::Rest, Badge::of(3, ACCENT), INK, ACCENT);
        let white = image.chunks(4).filter(|pixel| pixel[..3] == [255, 255, 255] && pixel[3] == 255).count();
        assert_eq!(white, SMALL[3].bytes().filter(|dot| *dot == b'1').count());
    }
}
