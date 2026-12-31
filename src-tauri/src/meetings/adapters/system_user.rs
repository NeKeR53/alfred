//! Le nom du compte ouvert sur ce poste.

/// Le nom de l’utilisateur dans le système : la voix gardée sous ce nom est la sienne. Lu une fois : un annuaire
/// d’entreprise peut être lent.
pub(in crate::meetings) fn user_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| shown_name().unwrap_or_else(|| std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default())).clone()
}

#[cfg(target_os = "macos")]
fn shown_name() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/id").arg("-F").output().ok()?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string()).filter(|name| !name.is_empty())
}

/// Le nom affiché du compte : celui de l’annuaire (compte d’entreprise ou Microsoft), sinon celui du compte local.
#[cfg(windows)]
fn shown_name() -> Option<String> {
    use windows_sys::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, NetUserGetInfo, USER_INFO_10};
    use windows_sys::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};

    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    // SAFETY : `size` donne la place de `buffer`, et reçoit la longueur écrite.
    if unsafe { GetUserNameExW(NameDisplay, buffer.as_mut_ptr(), &mut size) } {
        let name = String::from_utf16_lossy(&buffer[..(size as usize).min(buffer.len())]).trim_matches(['\0', ' ']).to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    let account: Vec<u16> = std::env::var("USERNAME").ok()?.encode_utf16().chain([0]).collect();
    let mut info: *mut u8 = std::ptr::null_mut();
    // SAFETY : `account` finit par zéro ; au succès, `info` est un USER_INFO_10 à rendre par NetApiBufferFree.
    let name = unsafe {
        let found = NetUserGetInfo(std::ptr::null(), account.as_ptr(), 10, &mut info) == 0 && !info.is_null();
        let full = if found { (*info.cast::<USER_INFO_10>()).usri10_full_name } else { std::ptr::null_mut() };
        let name = if full.is_null() {
            String::new()
        } else {
            let length = (0..).take_while(|&at| *full.add(at) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(full, length))
        };
        if !info.is_null() {
            NetApiBufferFree(info.cast());
        }
        name
    };
    Some(name.trim().to_string()).filter(|name| !name.is_empty())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn shown_name() -> Option<String> {
    None
}
