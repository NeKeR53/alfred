//! Les appels au système, par leurs interfaces natives.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub(crate) use mac::Native;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use self::windows::Native;

#[cfg(not(any(target_os = "macos", windows)))]
mod other;
#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) use other::Native;
