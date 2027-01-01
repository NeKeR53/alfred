//! L’icône d’Alfred près de l’heure (AP-103) : la seule. Son anneau tourne quand il travaille. Un nombre
//! dit ce qui attend l’utilisateur (AP-130). Elle change ici, sans réveiller la page : au repos, rien ne tourne.

use std::sync::{Condvar, Mutex};
use std::time::Duration;


use super::face::{self, Badge, Face, Rgb};
use super::adapters::tray;
pub use super::adapters::tray::{first_image as first, with_icon};
use super::adapters::screen::Screen;

/// Ce que l’icône doit montrer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Rest,
    /// Un appel ou du son l’oblige à se taire.
    Muted,
    /// Il travaille.
    Working,
    /// Il écoute une réunion, parfois une heure : l’anneau avance lentement, pour ne rien coûter.
    Listening,
}

/// Un tour en 1,2 s, par pas : Windows remplace l’image à chaque pas.
const STEP: Duration = Duration::from_millis(86);
const SLOW_STEP: Duration = Duration::from_millis(600);

impl Look {
    fn step(self) -> Option<Duration> {
        match self {
            Look::Working => Some(STEP),
            Look::Listening => Some(SLOW_STEP),
            Look::Rest | Look::Muted => None,
        }
    }

    fn face(self, step: u8) -> Face {
        match self {
            Look::Rest => Face::Rest,
            Look::Muted => Face::Muted,
            Look::Working | Look::Listening => Face::Turning(step),
        }
    }
}

/// Accent d’Alfred sans couleur choisie (`teal`).
const ACCENT: Rgb = [0x16, 0x78, 0x6f];

struct Wanted {
    look: Look,
    /// Ce qui attend dans la pile.
    count: usize,
    accent: Rgb,
    /// Change à chaque demande : le fil de l’icône se réveille.
    round: u64,
    running: bool,
}

static WANTED: Mutex<Wanted> = Mutex::new(Wanted { look: Look::Rest, count: 0, accent: ACCENT, round: 0, running: false });
static CHANGED: Condvar = Condvar::new();

fn wanted() -> std::sync::MutexGuard<'static, Wanted> {
    WANTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn change(edit: impl FnOnce(&mut Wanted) -> bool) {
    let mut wanted = wanted();
    if edit(&mut wanted) {
        wanted.round += 1;
        CHANGED.notify_all();
    }
}

/// Montre cet état, et ce qui attend l’utilisateur.
pub fn show(look: Look, count: usize) {
    change(|wanted| {
        let before = (wanted.look, wanted.count);
        (wanted.look, wanted.count) = (look, count);
        before != (look, count)
    });
}

/// L’accent de l’espace ouvert, dit par la fenêtre de la pastille (`#rrggbb`).
pub fn set_accent(color: Option<&str>) {
    let accent = color.and_then(parse).unwrap_or(ACCENT);
    change(|wanted| std::mem::replace(&mut wanted.accent, accent) != accent);
}

fn parse(color: &str) -> Option<Rgb> {
    let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6 && digits.is_ascii())?;
    let channel = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// Encre et accent sur cette barre : sombre, l’accent s’éclaircit pour rester lisible.
fn colors(dark: bool, accent: Rgb) -> (Rgb, Rgb) {
    if !dark {
        return ([28, 29, 32], accent);
    }
    ([236, 236, 238], accent.map(|channel| (f64::from(channel) * 0.55 + 255.0 * 0.45).round() as u8))
}

/// Le fil de l’icône : il dort tant que rien ne change, et ne tourne que si l’anneau tourne.
pub fn start(screen: &Screen) {
    if std::mem::replace(&mut wanted().running, true) {
        return;
    }
    let screen = screen.clone();
    std::thread::spawn(move || {
        let (mut step, mut last, mut kept) = (0u8, None, std::collections::HashMap::new());
        let mut bar = tray::look_of_bar(&screen);
        loop {
            let (look, badge, accent, round) = {
                let wanted = wanted();
                (wanted.look, Badge::of(wanted.count, wanted.accent), wanted.accent, wanted.round)
            };
            // La barre change de couleur ou d’échelle : relue une fois par tour, ou par minute au repos.
            if step == 0 || look.step().is_none() {
                bar = tray::look_of_bar(&screen);
            }
            let (ink, accent) = colors(bar.dark, accent);
            let face = look.face(step);
            let picture = (bar.size, face, badge, ink, accent);
            if last != Some(picture) {
                if kept.len() > 4 * usize::from(face::STEPS) {
                    kept.clear();
                }
                let image = kept.entry(picture).or_insert_with(|| face::draw(bar.size, &SHAPE, face, badge, ink, accent));
                tray::paint(&screen, image, bar.size, badge.is_none() && (face == Face::Rest || face == Face::Muted));
                last = Some(picture);
            }
            step = (step + 1) % face::STEPS;
            let wanted = wanted();
            if wanted.round == round {
                let pause = look.step().unwrap_or(Duration::from_secs(60));
                drop(CHANGED.wait_timeout_while(wanted, pause, |wanted| wanted.round == round));
            }
        }
    });
}

/// L’image de départ, avant que le fil ne lise la barre : ses pixels et son côté.
pub(super) fn first_pixels() -> (Vec<u8>, u32) {
    const SIZE: u32 = 32;
    (face::draw(SIZE, &SHAPE, Face::Rest, None, colors(false, ACCENT).0, ACCENT), SIZE)
}

#[cfg(target_os = "macos")]
const SHAPE: face::Shape = face::MAC;
#[cfg(not(target_os = "macos"))]
const SHAPE: face::Shape = face::WINDOWS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_stays_readable_on_a_dark_bar() {
        assert_eq!(parse("#16786f"), Some(ACCENT));
        assert_eq!((parse("teal"), parse("#16786"), parse("#16786é")), (None, None, None));
        assert_eq!(colors(false, ACCENT).1, ACCENT);
        // L’orange de la maquette sombre : #e2a76d à peu près.
        let light = colors(true, [0xa6, 0x5a, 0x12]).1;
        assert!(light[0] > 200 && light[1] > light[2], "{light:?}");
    }

    /// `TrayIcon` ne se touche que sur le fil principal : chaque `tray_by_id` du cœur est dans `run_on_main_thread`.
    #[test]
    fn the_icon_is_only_touched_on_the_main_thread() {
        fn sources(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|kind| kind == "rs") {
                    found.push(path);
                }
            }
        }
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let (call, guard) = (concat!("tray_by", "_id("), "run_on_main_thread(");
        let mut calls = 0;
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (at, _) in lines.iter().enumerate().filter(|(_, line)| line.contains(call)) {
                calls += 1;
                assert!(lines[at.saturating_sub(4)..=at].iter().any(|line| line.contains(guard)), "{}:{} hors du fil principal", file.display(), at + 1);
            }
        }
        assert!(calls > 0);
    }

    /// Au repos, rien ne bouge : l’icône n’a pas de pas.
    #[test]
    fn only_work_makes_the_ring_turn() {
        assert_eq!([Look::Rest, Look::Muted].map(Look::step), [None; 2]);
        assert_eq!(Look::Working.step(), Some(STEP));
        assert!(Look::Listening.step() > Look::Working.step(), "une réunion d’une heure ne coûte presque rien");
        assert_eq!(Look::Working.face(3), Face::Turning(3));
    }
}
