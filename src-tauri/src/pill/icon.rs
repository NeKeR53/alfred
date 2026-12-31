//! L’icône d’Alfred près de l’heure (AP-103) : la seule. Son anneau tourne quand il travaille. Un nombre
//! dit ce qui attend l’utilisateur (AP-130). Elle change ici, sans réveiller la page : au repos, rien ne tourne.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use tauri::AppHandle;

use super::face::{self, Badge, Face, Rgb};
use crate::kernel::contracts::app::TRAY_ID;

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

/// Lit ou règle l’icône, sur le fil principal et nulle part ailleurs. `TrayIcon` compte ses copies sans verrou (`Rc`) : la
/// cloner ou la rendre depuis un autre fil fausse le compte, libère l’icône trop tôt et ferme Alfred. Seul le résultat
/// revient ; `None` : pas d’icône, rien de lu, ou Alfred qui se ferme.
pub fn with_icon<T: Send + 'static>(app: &AppHandle, act: impl FnOnce(&tauri::tray::TrayIcon) -> Option<T> + Send + 'static) -> Option<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let owner = app.clone();
    app.run_on_main_thread(move || {
        let _ = sender.send(owner.tray_by_id(TRAY_ID).and_then(|tray| act(&tray)));
    })
    .ok()?;
    receiver.recv().ok().flatten()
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
pub fn start(app: &AppHandle) {
    if std::mem::replace(&mut wanted().running, true) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let (mut step, mut last, mut kept) = (0u8, None, std::collections::HashMap::new());
        let mut bar = look_of_bar(&app);
        loop {
            let (look, badge, accent, round) = {
                let wanted = wanted();
                (wanted.look, Badge::of(wanted.count, wanted.accent), wanted.accent, wanted.round)
            };
            // La barre change de couleur ou d’échelle : relue une fois par tour, ou par minute au repos.
            if step == 0 || look.step().is_none() {
                bar = look_of_bar(&app);
            }
            let (ink, accent) = colors(bar.dark, accent);
            let face = look.face(step);
            let picture = (bar.size, face, badge, ink, accent);
            if last != Some(picture) {
                if kept.len() > 4 * usize::from(face::STEPS) {
                    kept.clear();
                }
                let image = kept.entry(picture).or_insert_with(|| face::draw(bar.size, &SHAPE, face, badge, ink, accent));
                paint(&app, image, bar.size, badge.is_none() && (face == Face::Rest || face == Face::Muted));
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

struct BarLook {
    dark: bool,
    /// Côté de l’image, en pixels.
    size: u32,
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::ffi::c_void;

    pub const SHAPE: face::Shape = face::MAC;
    /// 20 points, à deux pixels par point.
    const SIDE: f64 = 20.0;
    const SIZE: u32 = 40;

    unsafe extern "C" {
        fn alfred_bar_is_dark(item: *mut c_void) -> bool;
        fn alfred_set_icon(item: *mut c_void, png: *const c_void, length: usize, side: f64, tinted: bool);
    }

    /// Lit ou règle l’icône (`NSStatusItem`) sur le fil principal ; `None` : pas d’icône, ou rien de lu.
    pub fn with_status_item<T: Send + 'static>(app: &AppHandle, read: impl FnOnce(*mut c_void) -> Option<T> + Send + 'static) -> Option<T> {
        with_icon(app, move |tray| {
            tray.with_inner_tray_icon(move |tray| {
                let item = tray.ns_status_item()?;
                read(std::ptr::from_ref(&*item).cast_mut().cast())
            })
            .ok()
            .flatten()
        })
    }

    pub fn look_of_bar(app: &AppHandle) -> BarLook {
        // SAFETY : sur le fil principal, avec l’icône vivante.
        let dark = with_status_item(app, |item| Some(unsafe { alfred_bar_is_dark(item) }));
        BarLook { dark: dark.unwrap_or(false), size: SIZE }
    }

    /// Seul, le smoking se laisse teinter par le système, comme les icônes voisines ; avec son anneau ou son compteur, il garde l’accent.
    pub fn paint(app: &AppHandle, image: &[u8], size: u32, tinted: bool) {
        let mut png = std::io::Cursor::new(Vec::new());
        let written = image::RgbaImage::from_raw(size, size, image.to_vec()).map(|image| image.write_to(&mut png, image::ImageFormat::Png));
        if !matches!(written, Some(Ok(()))) {
            return;
        }
        let png = png.into_inner();
        with_status_item(app, move |item| {
            // SAFETY : sur le fil principal, avec l’icône vivante ; `png` vit pendant l’appel.
            unsafe { alfred_set_icon(item, png.as_ptr().cast(), png.len(), SIDE, tinted) };
            Some(())
        });
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SM_CXSMICON};

    pub const SHAPE: face::Shape = face::WINDOWS;

    /// Taille de la petite icône à l’échelle de la barre : l’image n’est jamais étirée.
    pub fn look_of_bar(_app: &AppHandle) -> BarLook {
        let class: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain([0]).collect();
        // SAFETY : lectures sans effet ; sans barre, l’échelle est celle de 100 %.
        let size = unsafe {
            let dpi = GetDpiForWindow(FindWindowW(class.as_ptr(), std::ptr::null()));
            GetSystemMetricsForDpi(SM_CXSMICON, if dpi == 0 { 96 } else { dpi })
        };
        BarLook { dark: super::super::promotion::dark_bar(), size: size.clamp(16, 64) as u32 }
    }

    pub fn paint(app: &AppHandle, image: &[u8], size: u32, _tinted: bool) {
        let image = tauri::image::Image::new_owned(image.to_vec(), size, size);
        with_icon(app, move |tray| tray.set_icon(Some(image)).ok());
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    use super::*;

    pub const SHAPE: face::Shape = face::WINDOWS;

    pub fn look_of_bar(_app: &AppHandle) -> BarLook {
        BarLook { dark: false, size: 32 }
    }
    pub fn paint(_app: &AppHandle, _image: &[u8], _size: u32, _tinted: bool) {}
}

#[cfg(target_os = "macos")]
pub use system::with_status_item;
use system::{look_of_bar, paint, SHAPE};

/// L’image de départ, avant que le fil ne lise la barre.
pub fn first() -> tauri::image::Image<'static> {
    const SIZE: u32 = 32;
    tauri::image::Image::new_owned(face::draw(SIZE, &SHAPE, Face::Rest, None, colors(false, ACCENT).0, ACCENT), SIZE, SIZE)
}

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
