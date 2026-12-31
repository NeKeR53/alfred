//! L’icône près de l’heure : Tauri, la barre des menus du Mac et la barre des tâches de Windows.

use tauri::AppHandle;

use super::screen::Screen;
use crate::kernel::contracts::app::TRAY_ID;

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

/// L’image de départ de l’icône.
pub fn first_image() -> tauri::image::Image<'static> {
    let (pixels, side) = crate::pill::icon::first_pixels();
    tauri::image::Image::new_owned(pixels, side, side)
}

pub(in crate::pill) struct BarLook {
    pub dark: bool,
    /// Côté de l’image, en pixels.
    pub size: u32,
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::ffi::c_void;

    /// 20 points, à deux pixels par point.
    const SIDE: f64 = 20.0;
    const SIZE: u32 = 40;

    unsafe extern "C" {
        fn alfred_bar_is_dark(item: *mut c_void) -> bool;
        fn alfred_set_icon(item: *mut c_void, png: *const c_void, length: usize, side: f64, tinted: bool);
    }

    /// Lit ou règle l’icône (`NSStatusItem`) sur le fil principal ; `None` : pas d’icône, ou rien de lu.
    pub fn with_status_item<T: Send + 'static>(screen: &Screen, read: impl FnOnce(*mut c_void) -> Option<T> + Send + 'static) -> Option<T> {
        with_icon(&screen.0, move |tray| {
            tray.with_inner_tray_icon(move |tray| {
                let item = tray.ns_status_item()?;
                read(std::ptr::from_ref(&*item).cast_mut().cast())
            })
            .ok()
            .flatten()
        })
    }

    pub fn look_of_bar(screen: &Screen) -> BarLook {
        // SAFETY : sur le fil principal, avec l’icône vivante.
        let dark = with_status_item(screen, |item| Some(unsafe { alfred_bar_is_dark(item) }));
        BarLook { dark: dark.unwrap_or(false), size: SIZE }
    }

    /// Seul, le smoking se laisse teinter par le système, comme les icônes voisines ; avec son anneau ou son compteur, il garde l’accent.
    pub fn paint(screen: &Screen, image: &[u8], size: u32, tinted: bool) {
        let mut png = std::io::Cursor::new(Vec::new());
        let written = image::RgbaImage::from_raw(size, size, image.to_vec()).map(|image| image.write_to(&mut png, image::ImageFormat::Png));
        if !matches!(written, Some(Ok(()))) {
            return;
        }
        let png = png.into_inner();
        with_status_item(screen, move |item| {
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

    /// Taille de la petite icône à l’échelle de la barre : l’image n’est jamais étirée.
    pub fn look_of_bar(_screen: &Screen) -> BarLook {
        let class: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain([0]).collect();
        // SAFETY : lectures sans effet ; sans barre, l’échelle est celle de 100 %.
        let size = unsafe {
            let dpi = GetDpiForWindow(FindWindowW(class.as_ptr(), std::ptr::null()));
            GetSystemMetricsForDpi(SM_CXSMICON, if dpi == 0 { 96 } else { dpi })
        };
        BarLook { dark: crate::pill::adapters::promotion::dark_bar(), size: size.clamp(16, 64) as u32 }
    }

    pub fn paint(screen: &Screen, image: &[u8], size: u32, _tinted: bool) {
        let image = tauri::image::Image::new_owned(image.to_vec(), size, size);
        with_icon(&screen.0, move |tray| tray.set_icon(Some(image)).ok());
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    use super::*;

    pub fn look_of_bar(_screen: &Screen) -> BarLook {
        BarLook { dark: false, size: 32 }
    }
    pub fn paint(_screen: &Screen, _image: &[u8], _size: u32, _tinted: bool) {}
}

#[cfg(target_os = "macos")]
pub(in crate::pill) use system::with_status_item;
pub(in crate::pill) use system::{look_of_bar, paint};
