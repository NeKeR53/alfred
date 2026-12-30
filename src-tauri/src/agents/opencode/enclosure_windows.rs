//! Windows : bac à sable d’un agent à fiche par jeton restreint, sans droits d’administrateur ni fenêtre UAC.
//!
//! - Le serveur OpenCode de l’agent, et tout ce qu’il lance, tourne avec un jeton restreint (`restricted_token`) : celui
//!   de l’utilisateur, sans le groupe Administrateurs ni privilège, restreint au SID propre à l’agent
//!   (`enclosure::agent_sid`), aux groupes Utilisateurs et Tout le monde et à RESTRICTED. Windows vérifie chaque accès
//!   deux fois : pour l’utilisateur, puis pour ces SID. Le système et les programmes se lisent ; le profil de
//!   l’utilisateur et ses autres processus, Alfred compris, seulement par les ACE qu’Alfred pose pour le SID de l’agent
//!   (`Enclosure::acl_plan`) : modification sur le dossier de travail et les dossiers d’écriture, lecture et exécution
//!   sur les dossiers en lecture seule et les programmes, attributs seuls sur les dossiers au-dessus.
//! - Un dossier refusé sous un dossier accordé perd l’héritage (`deny`) : sa liste d’accès, sans le SID de l’agent, est
//!   protégée ; l’originale est rendue au retrait. Une ACE de refus ne suffirait pas sous un AppContainer, et une
//!   étiquette d’intégrité « pas de lecture » ne vaut pas pour les fichiers (essais de la CI).
//! - Poser une ACE demande le droit de changer les autorisations du dossier (WRITE_DAC), que l’utilisateur a sur ce qu’il
//!   possède (son profil, ses projets). Un dossier de la fiche où elle ne se pose pas n’arrête rien : celui d’un
//!   autre propriétaire (AP-128), ou un partage réseau, où Alfred n’essaie même pas (AP-123). La session s’ouvre, et Windows
//!   décide de l’accès. Ailleurs (dossier principal, dossiers d’OpenCode), elle ne s’ouvre pas et le dit. Jamais d’élévation, jamais de repli silencieux sans clôture.
//! - Les ACE posées sont notées par agent (`<dossier du serveur>/enclos/<SID de l’agent>.json`, listes d’origine des
//!   dossiers refusés dans `<SID>.refus.json`) : un dossier retiré perd la sienne à la session suivante.
//! - Réseau ouvert, boucle locale comprise : le serveur joint le modèle, Alfred joint le serveur, la CLI `alfred` le
//!   cœur. Git Bash (msys) ne démarre pas sous ce jeton : les commandes passent par PowerShell (`SHELL`).
//! - Pourquoi pas un AppContainer : Windows y refuse la résolution des chemins (`GetFinalPathNameByHandle`, donc le
//!   `realpath` de Bun et d’OpenCode), PowerShell n’y charge pas ses modules, cmd n’y lance pas d’enfant, Git Bash n’y
//!   démarre pas, et la boucle locale y est coupée. L’essai de la CI le mesure encore (`inside_a_standard_user`).

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, GetExplicitEntriesFromAclW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW,
    DENY_ACCESS, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SET_ACCESS, SE_FILE_OBJECT, TRUSTEE_IS_SID,
    TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
#[cfg(test)]
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    EqualSid, FreeSid, GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
    UpdateProcThreadAttribute, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

use super::enclosure::Access;

#[cfg(test)]
const ERROR_ALREADY_EXISTS_HRESULT: i32 = 0x8007_00B7_u32 as i32;
const ERROR_ACCESS_DENIED: u32 = 5;
const SE_GROUP_ENABLED: u32 = 4;
const FILE_GENERIC_READ: u32 = 0x0012_0089;
const FILE_GENERIC_WRITE: u32 = 0x0012_0116;
const FILE_GENERIC_EXECUTE: u32 = 0x0012_00A0;
const DELETE: u32 = 0x0001_0000;
const FILE_DELETE_CHILD: u32 = 0x40;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_TRAVERSE: u32 = 0x20;
const SYNCHRONIZE: u32 = 0x0010_0000;
/// `PROTECTED_DACL_SECURITY_INFORMATION`, `UNPROTECTED_DACL_SECURITY_INFORMATION`.
const PROTECTED_DACL: u32 = 0x8000_0000;
const UNPROTECTED_DACL: u32 = 0x2000_0000;
/// Capacité `internetClient` d’un AppContainer (essai).
#[cfg(test)]
const INTERNET_CLIENT: &str = "S-1-15-3-1";

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

fn last_error() -> u32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or_default() as u32
}

/// Nom du profil AppContainer d’un agent : 64 caractères au plus, lettres, chiffres et points (essai).
#[cfg(test)]
pub fn profile_name(agent: &str) -> String {
    format!("Alfred.Agent.{}", super::enclosure::agent_sid(agent).replace('-', "").chars().rev().take(24).collect::<String>())
}

/// Un SID en texte (`S-1-15-2-…`).
fn sid_text(sid: PSID) -> String {
    let mut text: *mut u16 = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 || text.is_null() {
        return String::new();
    }
    let length = (0..).take_while(|&index| unsafe { *text.add(index) } != 0).count();
    let value = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
    unsafe { LocalFree(text as _) };
    value
}

/// SID d’un AppContainer ou d’une capacité, libéré à la fin.
pub struct Sid {
    pointer: PSID,
    /// `FreeSid` (profil) ou `LocalFree` (chaîne convertie).
    local: bool,
}

impl Sid {
    pub fn as_ptr(&self) -> PSID {
        self.pointer
    }

    pub fn parse(text: &str) -> Result<Sid, String> {
        let mut pointer: PSID = null_mut();
        if unsafe { ConvertStringSidToSidW(wide(text).as_ptr(), &mut pointer) } == 0 {
            return Err(format!("SID invalide {text} (erreur {})", last_error()));
        }
        Ok(Sid { pointer, local: true })
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        if self.pointer.is_null() {
            return;
        }
        unsafe {
            if self.local {
                LocalFree(self.pointer as _);
            } else {
                FreeSid(self.pointer);
            }
        }
    }
}

unsafe impl Send for Sid {}
unsafe impl Sync for Sid {}

/// Profil AppContainer de ce nom, créé s’il n’existe pas, sans élévation (essai).
#[cfg(test)]
pub fn container(name: &str, display: &str) -> Result<Sid, String> {
    let (name, display) = (wide(name), wide(display));
    let mut pointer: PSID = null_mut();
    let mut result = unsafe { CreateAppContainerProfile(name.as_ptr(), display.as_ptr(), display.as_ptr(), null(), 0, &mut pointer) };
    if result == ERROR_ALREADY_EXISTS_HRESULT {
        result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut pointer) };
    }
    if result < 0 || pointer.is_null() {
        return Err(format!("conteneur d’essai impossible (0x{:08x})", result as u32));
    }
    Ok(Sid { pointer, local: false })
}

/// Supprime le profil AppContainer (essai).
#[cfg(test)]
pub fn delete_container(name: &str) {
    unsafe { DeleteAppContainerProfile(wide(name).as_ptr()) };
}

fn mask(access: Access) -> u32 {
    match access {
        Access::ReadExecute => FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
        Access::Modify | Access::Deny => FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE | FILE_DELETE_CHILD,
        Access::Traverse => FILE_READ_ATTRIBUTES | FILE_TRAVERSE | SYNCHRONIZE,
    }
}

/// Liste d’accès d’un chemin, en SDDL (`D:…`).
fn dacl_sddl(path: &Path) -> Result<String, u32> {
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    let error = unsafe {
        GetNamedSecurityInfoW(wide(path).as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), null_mut(), &mut descriptor)
    };
    if error != 0 {
        return Err(error);
    }
    let mut text: *mut u16 = null_mut();
    let converted = unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, DACL_SECURITY_INFORMATION, &mut text, null_mut()) };
    let result = if converted == 0 || text.is_null() {
        Err(last_error())
    } else {
        let length = (0..).take_while(|&index| unsafe { *text.add(index) } != 0).count();
        let sddl = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        unsafe { LocalFree(text as _) };
        Ok(sddl)
    };
    unsafe { LocalFree(descriptor as _) };
    result
}

/// Pose la liste d’accès écrite en SDDL, protégée de l’héritage ou non.
fn set_dacl_sddl(path: &Path, sddl: &str, protected: bool) -> Result<(), u32> {
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(sddl).as_ptr(), 1, &mut descriptor, null_mut()) } == 0 {
        return Err(last_error());
    }
    let (mut present, mut defaulted, mut dacl): (i32, i32, *mut ACL) = (0, 0, null_mut());
    let result = if unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) } == 0 {
        Err(last_error())
    } else {
        let information = DACL_SECURITY_INFORMATION | if protected { PROTECTED_DACL } else { UNPROTECTED_DACL };
        let error = unsafe { SetNamedSecurityInfoW(wide(path).as_ptr() as _, SE_FILE_OBJECT, information, null_mut(), null_mut(), dacl, null()) };
        if error != 0 { Err(error) } else { Ok(()) }
    };
    unsafe { LocalFree(descriptor as _) };
    result
}

/// Pose la liste d’accès sur ce seul chemin, sans toucher son contenu, avec les drapeaux d’héritage d’origine.
fn set_here(path: &[u16], original: PSECURITY_DESCRIPTOR, dacl: *mut ACL) -> Result<(), u32> {
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorControl, InitializeSecurityDescriptor, SetFileSecurityW, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
        SECURITY_DESCRIPTOR, SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED,
    };
    let mut control = 0u16;
    let mut revision = 0u32;
    unsafe { GetSecurityDescriptorControl(original, &mut control, &mut revision) };
    let mut descriptor: SECURITY_DESCRIPTOR = unsafe { std::mem::zeroed() };
    let pointer = &mut descriptor as *mut SECURITY_DESCRIPTOR as PSECURITY_DESCRIPTOR;
    let kept = SE_DACL_AUTO_INHERITED | SE_DACL_PROTECTED;
    let ok = unsafe {
        InitializeSecurityDescriptor(pointer, 1) != 0
            && SetSecurityDescriptorDacl(pointer, 1, dacl, 0) != 0
            && SetSecurityDescriptorControl(pointer, kept, control & kept) != 0
            && SetFileSecurityW(path.as_ptr(), DACL_SECURITY_INFORMATION, pointer) != 0
    };
    if ok { Ok(()) } else { Err(last_error()) }
}

/// Les ACE d’une liste d’accès SDDL, chacune avec ses parenthèses (celles d’une condition comprises).
fn sddl_aces(sddl: &str) -> (&str, Vec<&str>) {
    let start = sddl.find('(').unwrap_or(sddl.len());
    let (head, body) = sddl.split_at(start);
    let (mut aces, mut depth, mut from) = (Vec::new(), 0, 0);
    for (index, character) in body.char_indices() {
        match character {
            '(' => {
                if depth == 0 {
                    from = index;
                }
                depth += 1;
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    aces.push(&body[from..=index]);
                }
            }
            _ => {}
        }
    }
    (head, aces)
}

/// La liste d’accès sans les ACE du SID (`S-1-15-2-…`), ses ACE héritées devenues explicites ; protégée de l’héritage
/// (`D:P…`) ou non (`D:…`, la liste d’origine gardée pour le retrait).
fn without_sid(sddl: &str, sid: &str, protected: bool) -> String {
    let (head, aces) = sddl_aces(sddl);
    let flags: String = head.trim_start_matches("D:").chars().filter(|flag| *flag != 'P').collect();
    let mut kept = String::new();
    for ace in aces {
        let fields: Vec<&str> = ace[1..ace.len() - 1].splitn(7, ';').collect();
        if fields.get(5).is_some_and(|account| account.eq_ignore_ascii_case(sid)) {
            continue;
        }
        if protected && fields.len() >= 6 {
            let mut fields = fields.clone();
            let own = fields[1].replace("ID", "");
            fields[1] = &own;
            kept.push_str(&format!("({})", fields.join(";")));
        } else if !protected && fields.get(1).is_some_and(|flags| flags.contains("ID")) {
            // Hérité : Windows le recalcule à la levée de la protection.
            continue;
        } else {
            kept.push_str(ace);
        }
    }
    format!("D:{}{flags}{kept}", if protected { "P" } else { "" })
}

/// Refuse un dossier au conteneur : sa liste d’accès est protégée de l’héritage, sans les ACE du conteneur, ses autres
/// ACE gardées. Une ACE de refus pour le SID du conteneur ne suffit pas : Windows ne la lit pas pour un conteneur
/// (essai de la CI), et une étiquette d’intégrité « pas de lecture » ne vaut pas pour les fichiers. Rend la liste
/// d’origine (sans le conteneur), à rendre au retrait.
fn deny(path: &Path, sid: &str) -> Result<String, u32> {
    let current = dacl_sddl(path)?;
    set_dacl_sddl(path, &without_sid(&current, sid, true), true)?;
    Ok(without_sid(&current, sid, false))
}

/// Rend sa liste d’accès d’origine à un dossier refusé, et l’héritage de son parent.
fn undeny(path: &Path, original: &str) -> Result<(), u32> {
    set_dacl_sddl(path, original, original.starts_with("D:P"))
}

/// La liste d’accès du chemin est protégée de l’héritage (essais).
pub fn protected(path: &Path) -> bool {
    dacl_sddl(path).is_ok_and(|sddl| sddl.starts_with("D:P"))
}

fn entry(sid: PSID, mode: i32, permissions: u32) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: permissions,
        grfAccessMode: mode,
        // Les attributs d’un dossier au-dessus ne passent pas à son contenu.
        grfInheritance: if permissions == mask(Access::Traverse) { NO_INHERITANCE } else { SUB_CONTAINERS_AND_OBJECTS_INHERIT },
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid as _,
        },
    }
}

/// ACE explicites du SID sur ce chemin : (mode, droits, héritage).
fn explicit_entries(path: &Path, sid: PSID) -> Result<Vec<(i32, u32, u32)>, u32> {
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    let path = wide(path);
    let error = unsafe {
        GetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor)
    };
    if error != 0 {
        return Err(error);
    }
    let mut count = 0u32;
    let mut entries: *mut EXPLICIT_ACCESS_W = null_mut();
    let error = unsafe { GetExplicitEntriesFromAclW(dacl, &mut count, &mut entries) };
    let mut found = Vec::new();
    if error == 0 && !entries.is_null() {
        for index in 0..count as usize {
            let entry = unsafe { &*entries.add(index) };
            if entry.Trustee.TrusteeForm == TRUSTEE_IS_SID && unsafe { EqualSid(entry.Trustee.ptstrName as PSID, sid) } != 0 {
                found.push((entry.grfAccessMode, entry.grfAccessPermissions, entry.grfInheritance));
            }
        }
        unsafe { LocalFree(entries as _) };
    }
    unsafe { LocalFree(descriptor as _) };
    if error != 0 { Err(error) } else { Ok(found) }
}

/// Remplace les ACE explicites du SID sur ce chemin par `entries` (vide : les retire). `propagate` : les ACE héritables
/// passent au contenu (`SetNamedSecurityInfoW`, qui parcourt tout le dossier) ; sans, seul le chemin change
/// (`SetFileSecurityW`), pour les attributs d’un dossier au-dessus, qui peut être tout le profil.
fn set_entries(path: &Path, sid: PSID, entries: &[EXPLICIT_ACCESS_W], propagate: bool) -> Result<(), u32> {
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    let path = wide(path);
    let error = unsafe {
        GetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor)
    };
    if error != 0 {
        return Err(error);
    }
    let mut all = vec![entry(sid, REVOKE_ACCESS, 0)];
    all.extend_from_slice(entries);
    let mut updated: *mut ACL = null_mut();
    let error = unsafe { SetEntriesInAclW(all.len() as u32, all.as_ptr(), dacl, &mut updated) };
    let result = if error != 0 {
        Err(error)
    } else {
        if propagate {
            let error = unsafe {
                SetNamedSecurityInfoW(path.as_ptr() as _, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), updated, null())
            };
            if error != 0 { Err(error) } else { Ok(()) }
        } else {
            set_here(&path, descriptor, updated)
        }
    };
    unsafe {
        LocalFree(updated as _);
        LocalFree(descriptor as _);
    }
    result
}

/// Donne cet accès au SID sur ce dossier, s’il ne l’a pas déjà (une ACE posée hier n’est pas reposée : la propagation
/// sur un gros dossier coûte).
pub fn grant(path: &Path, sid: PSID, access: Access) -> Result<(), String> {
    let wanted = (SET_ACCESS, mask(access));
    let mode_of = |mode: i32| if mode == DENY_ACCESS { DENY_ACCESS } else { SET_ACCESS };
    if let Ok(current) = explicit_entries(path, sid) {
        if current.len() == 1 && mode_of(current[0].0) == wanted.0 && current[0].1 & wanted.1 == wanted.1 && current[0].2 == entry(sid, wanted.0, wanted.1).grfInheritance {
            return Ok(());
        }
    }
    set_entries(path, sid, &[entry(sid, wanted.0, wanted.1)], access != Access::Traverse).map_err(|error| refusal(path, error))
}

fn refused(path: &Path, reason: &str) -> String {
    let path = path.display();
    crate::kernel::i18n::fr(format!("Ce dossier ne peut pas être accordé à un agent limité : {path} ({reason})."))
}

/// Pourquoi Windows refuse de changer les accès d’un dossier, dit à l’utilisateur.
fn refusal(path: &Path, error: u32) -> String {
    match error {
        ERROR_ACCESS_DENIED => refused(path, crate::kernel::i18n::fr("vous ne pouvez pas changer ses autorisations : il appartient à un autre compte")),
        2 | 3 => refused(path, crate::kernel::i18n::fr("introuvable")),
        other => refused(path, &crate::kernel::i18n::fr(format!("erreur Windows {other}"))),
    }
}

/// Retire les ACE du SID sur ce chemin.
pub fn revoke(path: &Path, sid: PSID) -> Result<(), String> {
    // Seulement des attributs, non hérités : rien à retirer du contenu.
    let here = explicit_entries(path, sid).is_ok_and(|entries| entries.iter().all(|(_, _, inheritance)| *inheritance == NO_INHERITANCE));
    set_entries(path, sid, &[], !here).map_err(|error| format!("Accès de l’agent non retiré de {} (erreur Windows {error}).", path.display()))
}

/// Accès explicites du SID sur ce chemin (essais).
#[cfg(test)]
pub fn granted(path: &Path, sid: PSID) -> Vec<(i32, u32)> {
    explicit_entries(path, sid).unwrap_or_default().into_iter().map(|(mode, mask, _)| (mode, mask)).collect()
}

/// Pose les accès du plan et retire ceux d’un plan précédent qui n’y sont plus (`noted` : liste tenue sur le disque,
/// et à côté les listes d’origine des dossiers refusés). Un dossier refusé qu’on ne peut pas marquer n’arrête la session
/// que s’il est sous un dossier accordé : ailleurs, le conteneur ne l’ouvre déjà pas. `given` : dossiers choisis par
/// l’utilisateur ; celui d’un autre compte n’arrête rien, Windows décide de l’accès (AP-128).
pub fn reconcile(noted: &Path, sid: PSID, plan: &[(PathBuf, Access)], given: &[PathBuf]) -> Result<(), String> {
    let originals_file = noted.with_extension("refus.json");
    let previous: Vec<PathBuf> = std::fs::read(noted).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let mut originals: std::collections::BTreeMap<PathBuf, String> =
        std::fs::read(&originals_file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let sid_text = sid_text(sid);
    let denied = |path: &PathBuf| plan.iter().any(|(known, access)| known == path && *access == Access::Deny);
    // Retraits : un dossier sorti du plan, ou qui n’est plus refusé, retrouve sa liste d’origine.
    for (path, original) in originals.clone() {
        if !denied(&path) {
            if path.exists() {
                if let Err(error) = undeny(&path, &original) {
                    log::warn!("Accès de l’agent non retiré de {} (erreur Windows {error}).", path.display());
                    continue;
                }
            }
            originals.remove(&path);
        }
    }
    for path in previous.iter().filter(|path| !plan.iter().any(|(known, access)| known == *path && *access != Access::Deny)) {
        if path.exists() {
            if let Err(error) = revoke(path, sid) {
                log::warn!("{error}");
            }
        }
    }
    let mut applied: Vec<PathBuf> = Vec::new();
    let mut failure = None;
    for (path, access) in plan.iter().filter(|(path, _)| path.exists()) {
        let result = match access {
            // Au-dessus du profil (`C:\Users`, un dossier du système) : rien, ni à poser ni à parcourir.
            Access::Traverse if !in_profile(path) => continue,
            Access::Deny if originals.contains_key(path) && protected(path) => Ok(()),
            Access::Deny => match deny(path, &sid_text) {
                Ok(original) => {
                    originals.entry(path.clone()).or_insert(original);
                    Ok(())
                }
                Err(error) => Err(refusal(path, error)),
            },
            // Les autorisations d’un partage appartiennent à son serveur : Alfred n’y écrit rien, et Windows décide.
            _ if crate::kernel::reach::network(path) => {
                log::warn!("OpenCode, « Seulement dans son dossier » : aucun accès posé sur le partage {}.", path.display());
                continue;
            }
            _ => grant(path, sid, *access),
        };
        match result {
            Ok(()) if *access == Access::Deny => {}
            Ok(()) => applied.push(path.clone()),
            // Un dossier au-dessus qu’on ne peut pas marquer (`C:\Users`, à l’administrateur) : OpenCode s’en passe
            // souvent ; l’essai de la CI le dit.
            Err(error) if *access == Access::Traverse => log::info!("{error}"),
            Err(error) if *access != Access::Deny && given.contains(path) => log::warn!("{error}"),
            Err(error) if *access == Access::Deny => {
                let exposed = plan.iter().any(|(granted, access)| matches!(access, Access::Modify | Access::ReadExecute) && path.starts_with(granted));
                if exposed {
                    failure = Some(error);
                    break;
                }
                log::info!("{error} : hors des dossiers accordés, le conteneur ne l’ouvre pas");
            }
            Err(error) => {
                failure = Some(error);
                break;
            }
        }
    }
    // Ce qui a été posé est noté, même après un échec : la session suivante le retirera s’il le faut.
    let mut noted_paths = previous.into_iter().filter(|path| plan.iter().any(|(known, access)| known == path && *access != Access::Deny)).collect::<Vec<_>>();
    noted_paths.extend(applied);
    noted_paths.sort();
    noted_paths.dedup();
    if let Some(parent) = noted.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(noted, serde_json::to_vec(&noted_paths).unwrap_or_default());
    let _ = std::fs::write(&originals_file, serde_json::to_vec(&originals).unwrap_or_default());
    failure.map_or(Ok(()), Err)
}

/// Le chemin est le profil de l’utilisateur ou dedans.
fn in_profile(path: &Path) -> bool {
    std::env::var_os("USERPROFILE").map(PathBuf::from).is_some_and(|profile| path.starts_with(&profile))
}

/// Prépare la clôture d’un agent, avant son serveur : les accès du plan pour le SID de l’agent, et la station et le
/// bureau de la session, sans lesquels un processus au jeton restreint ne s’initialise pas.
pub fn prepare(noted: &Path, agent: &str, plan: &[(PathBuf, Access)], given: &[PathBuf]) -> Result<(), String> {
    let sid = Sid::parse(&super::enclosure::agent_sid(agent))?;
    reconcile(noted, sid.as_ptr(), plan, given)?;
    open_desktop(&sid).map_err(|error| crate::kernel::i18n::fr(format!("Windows refuse d’ouvrir le bureau à l’agent ({error}).")))
}

/// Ligne de commande Windows : chaque argument entre guillemets s’il le faut, barres obliques inverses doublées devant
/// un guillemet (règles de `CommandLineToArgvW`).
pub fn command_line(program: &Path, args: &[String]) -> String {
    std::iter::once(program.to_string_lossy().to_string()).chain(args.iter().cloned()).map(|arg| quote(&arg)).collect::<Vec<_>>().join(" ")
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(slashes * 2 + 1));
                quoted.push('"');
                slashes = 0;
            }
            other => {
                quoted.push_str(&"\\".repeat(slashes));
                quoted.push(other);
                slashes = 0;
            }
        }
    }
    quoted.push_str(&"\\".repeat(slashes * 2));
    quoted.push('"');
    quoted
}

/// Processus lancé : son identifiant, sa sortie standard, et son handle (attente, code de sortie).
pub struct Spawned {
    pub pid: u32,
    pub stdout: std::fs::File,
    pub process: OwnedHandle,
}

/// Comment lancer : dans un conteneur (SID et capacités), ou avec un jeton (essais : utilisateur standard).
pub struct Launch<'a> {
    pub container: Option<(&'a Sid, &'a [Sid])>,
    pub token: Option<HANDLE>,
    pub command_line: String,
    pub cwd: &'a Path,
    pub env: Vec<(String, String)>,
    /// Erreurs dans le même tube que la sortie (essais, commandes) ; sinon vers `NUL` (serveur).
    pub merge_errors: bool,
}

fn inheritable_null() -> Result<std::fs::File, String> {
    let file = std::fs::OpenOptions::new().read(true).write(true).open("NUL").map_err(|error| error.to_string())?;
    use std::os::windows::io::AsRawHandle;
    unsafe { SetHandleInformation(file.as_raw_handle() as HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    Ok(file)
}

/// Lance un processus sans fenêtre, sortie standard lue par Alfred, entrée et erreurs vers `NUL`. Seuls ces trois
/// handles sont transmis (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`).
pub fn spawn(launch: Launch) -> Result<Spawned, String> {
    use std::os::windows::io::AsRawHandle;
    let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    if unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) } == 0 {
        return Err(format!("tube de sortie impossible (erreur {})", last_error()));
    }
    unsafe { SetHandleInformation(read, HANDLE_FLAG_INHERIT, 0) };
    let stdout = unsafe { std::fs::File::from_raw_handle(read as _) };
    let write = unsafe { OwnedHandle::from_raw_handle(write as _) };
    let (input, errors) = (inheritable_null()?, inheritable_null()?);
    let mut handles: Vec<HANDLE> = vec![input.as_raw_handle() as HANDLE, write.as_raw_handle() as HANDLE];
    if !launch.merge_errors {
        handles.push(errors.as_raw_handle() as HANDLE);
    }

    // Les capacités vivent jusqu’à la création du processus : `security` pointe vers elles.
    let mut capabilities: Vec<SID_AND_ATTRIBUTES> = launch
        .container
        .map(|(_, granted)| granted.iter().map(|capability| SID_AND_ATTRIBUTES { Sid: capability.as_ptr(), Attributes: SE_GROUP_ENABLED }).collect())
        .unwrap_or_default();
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: launch.container.map_or(null_mut(), |(sid, _)| sid.as_ptr()),
        Capabilities: if capabilities.is_empty() { null_mut() } else { capabilities.as_mut_ptr() },
        CapabilityCount: capabilities.len() as u32,
        Reserved: 0,
    };
    let count = if launch.container.is_some() { 2 } else { 1 };
    let mut size = 0usize;
    unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
    let mut buffer = vec![0u8; size];
    let list = buffer.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
    if unsafe { InitializeProcThreadAttributeList(list, count, 0, &mut size) } == 0 {
        return Err(format!("attributs du processus impossibles (erreur {})", last_error()));
    }
    let mut ok = unsafe {
        UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, handles.as_mut_ptr() as _, handles.len() * size_of::<HANDLE>(), null_mut(), null())
    } != 0;
    if ok && launch.container.is_some() {
        ok = unsafe {
            UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize, &security as *const _ as _, size_of::<SECURITY_CAPABILITIES>(), null_mut(), null())
        } != 0;
    }
    if !ok {
        let error = last_error();
        unsafe { DeleteProcThreadAttributeList(list) };
        return Err(format!("attributs du processus refusés (erreur {error})"));
    }
    let mut info: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = handles[0];
    info.StartupInfo.hStdOutput = handles[1];
    info.StartupInfo.hStdError = if launch.merge_errors { handles[1] } else { handles[2] };
    info.lpAttributeList = list;
    let mut command_line = wide(&launch.command_line);
    let mut environment: Vec<u16> = Vec::new();
    for (name, value) in &launch.env {
        environment.extend(OsStr::new(&format!("{name}={value}")).encode_wide());
        environment.push(0);
    }
    environment.push(0);
    let cwd = wide(launch.cwd);
    let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW;
    let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let created = unsafe {
        match launch.token {
            Some(token) => CreateProcessAsUserW(
                token, null(), command_line.as_mut_ptr(), null(), null(), 1, flags, environment.as_ptr() as _, cwd.as_ptr(), &info.StartupInfo, &mut process,
            ),
            None => CreateProcessW(
                null(), command_line.as_mut_ptr(), null(), null(), 1, flags, environment.as_ptr() as _, cwd.as_ptr(), &info.StartupInfo, &mut process,
            ),
        }
    };
    let error = last_error();
    unsafe { DeleteProcThreadAttributeList(list) };
    drop((write, input, errors));
    if created == 0 {
        return Err(crate::kernel::i18n::fr(format!("Windows refuse de lancer le processus (erreur {error}).")));
    }
    unsafe { CloseHandle(process.hThread) };
    Ok(Spawned { pid: process.dwProcessId, stdout, process: unsafe { OwnedHandle::from_raw_handle(process.hProcess as _) } })
}

/// Capacités du serveur d’un agent : `internetClient`.
/// Jeton restreint d’un agent : celui de l’utilisateur, sans le groupe Administrateurs (refus seulement) ni privilège,
/// et restreint au SID de l’agent (`agent_sid`), aux groupes Utilisateurs et Tout le monde et à RESTRICTED. Un objet ne
/// s’ouvre que si sa liste d’accès donne à l’utilisateur et aussi à l’un d’eux : le système et les programmes, oui ;
/// le profil de l’utilisateur et ses autres processus (Alfred compris), seulement par les ACE du SID de l’agent. Pas le
/// SID de la session : les processus de l’utilisateur le laissent souvent tout faire.
pub fn restricted_token(agent: &Sid) -> Result<OwnedHandle, String> {
    use windows_sys::Win32::Security::{CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, TOKEN_ALL_ACCESS};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) } == 0 {
        return Err(format!("jeton illisible (erreur {})", last_error()));
    }
    let administrators = Sid::parse("S-1-5-32-544")?;
    let fixed = [Sid::parse("S-1-5-32-545")?, Sid::parse("S-1-1-0")?, Sid::parse("S-1-5-12")?];
    let disabled = [SID_AND_ATTRIBUTES { Sid: administrators.as_ptr(), Attributes: 0 }];
    let restricting: Vec<SID_AND_ATTRIBUTES> = [agent].into_iter().chain(fixed.iter()).map(|sid| SID_AND_ATTRIBUTES { Sid: sid.as_ptr(), Attributes: 0 }).collect();
    let mut restricted: HANDLE = null_mut();
    let created = unsafe {
        CreateRestrictedToken(token, DISABLE_MAX_PRIVILEGE, 1, disabled.as_ptr(), 0, null(), restricting.len() as u32, restricting.as_ptr(), &mut restricted)
    };
    let error = last_error();
    unsafe { CloseHandle(token) };
    if created == 0 {
        return Err(format!("jeton restreint impossible (erreur {error})"));
    }
    // Les objets que le processus crée pour lui (processus, fils, sections) prennent la liste par défaut du jeton :
    // sans RESTRICTED ni le SID de l’agent, il ne les ouvre pas et meurt à l’initialisation (0xC0000142).
    if let Err(error) = default_dacl(restricted, &[agent.as_ptr()]) {
        unsafe { CloseHandle(restricted) };
        return Err(error);
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(restricted as _) })
}

/// Ajoute ces SID, avec tous les droits, à la liste d’accès par défaut du jeton.
fn default_dacl(token: HANDLE, sids: &[PSID]) -> Result<(), String> {
    use windows_sys::Win32::Security::Authorization::GRANT_ACCESS;
    use windows_sys::Win32::Security::{GetTokenInformation, SetTokenInformation, TokenDefaultDacl, TOKEN_DEFAULT_DACL};
    let mut size = 0u32;
    unsafe { GetTokenInformation(token, TokenDefaultDacl, null_mut(), 0, &mut size) };
    let mut buffer = vec![0u8; size.max(16) as usize];
    if unsafe { GetTokenInformation(token, TokenDefaultDacl, buffer.as_mut_ptr() as _, buffer.len() as u32, &mut size) } == 0 {
        return Err(format!("liste par défaut illisible (erreur {})", last_error()));
    }
    let current = unsafe { (*(buffer.as_ptr() as *const TOKEN_DEFAULT_DACL)).DefaultDacl };
    let grants: Vec<EXPLICIT_ACCESS_W> = sids
        .iter()
        .map(|sid| {
            let mut grant = entry(*sid, GRANT_ACCESS, 0x1000_0000); // GENERIC_ALL
            grant.grfInheritance = NO_INHERITANCE;
            grant
        })
        .collect();
    let mut updated: *mut ACL = null_mut();
    let error = unsafe { SetEntriesInAclW(grants.len() as u32, grants.as_ptr(), current, &mut updated) };
    if error != 0 {
        return Err(format!("liste par défaut impossible (erreur {error})"));
    }
    let value = TOKEN_DEFAULT_DACL { DefaultDacl: updated };
    let ok = unsafe { SetTokenInformation(token, TokenDefaultDacl, &value as *const _ as _, size_of::<TOKEN_DEFAULT_DACL>() as u32) };
    let error = last_error();
    unsafe { LocalFree(updated as _) };
    if ok == 0 { Err(format!("liste par défaut refusée (erreur {error})")) } else { Ok(()) }
}

/// Donne au SID de l’agent l’accès à la station et au bureau de ce processus : sans lui, un processus au jeton
/// restreint ne s’initialise pas (0xC0000142). Rend ce qui a échoué.
pub fn open_desktop(agent: &Sid) -> Result<(), String> {
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SetSecurityInfo, SE_WINDOW_OBJECT, GRANT_ACCESS};
    use windows_sys::Win32::System::StationsAndDesktops::{GetProcessWindowStation, GetThreadDesktop};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    let objects = [("station", unsafe { GetProcessWindowStation() } as HANDLE, 0x037F_u32), ("bureau", unsafe { GetThreadDesktop(GetCurrentThreadId()) } as HANDLE, 0x01FF_u32)];
    let mut failures = Vec::new();
    for (label, handle, rights) in objects {
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        let error = unsafe { GetSecurityInfo(handle, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor) };
        if error != 0 {
            failures.push(format!("{label} illisible ({error})"));
            continue;
        }
        let mut grant = entry(agent.as_ptr(), GRANT_ACCESS, rights);
        grant.grfInheritance = NO_INHERITANCE;
        let mut updated: *mut ACL = null_mut();
        let error = unsafe { SetEntriesInAclW(1, &grant, dacl, &mut updated) };
        if error == 0 {
            let error = unsafe { SetSecurityInfo(handle, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), updated, null()) };
            if error != 0 {
                failures.push(format!("{label} non modifiable ({error})"));
            }
            unsafe { LocalFree(updated as _) };
        } else {
            failures.push(format!("{label} : liste impossible ({error})"));
        }
        unsafe { LocalFree(descriptor as _) };
    }
    if failures.is_empty() { Ok(()) } else { Err(failures.join(", ")) }
}

/// Capacités d’un AppContainer d’essai : `internetClient`.
#[cfg(test)]
pub fn capabilities() -> Result<Vec<Sid>, String> {
    Ok(vec![Sid::parse(INTERNET_CLIENT)?])
}

/// Attend la fin du processus et rend son code de sortie.
pub fn wait(process: &OwnedHandle) -> u32 {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    let handle = process.as_raw_handle() as HANDLE;
    let mut code = 0u32;
    unsafe {
        WaitForSingleObject(handle, INFINITE);
        GetExitCodeProcess(handle, &mut code);
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn arguments_are_quoted_like_command_line_to_argv() {
        assert_eq!(quote("simple"), "simple");
        assert_eq!(quote("deux mots"), "\"deux mots\"");
        assert_eq!(quote(r"C:\Program Files\x\"), r#""C:\Program Files\x\\""#);
        assert_eq!(quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote(""), "\"\"");
        assert!(profile_name("veille").len() <= 64 && profile_name("veille").starts_with("Alfred.Agent."));
        assert_ne!(profile_name("veille"), profile_name("autre"));
    }

    /// Jeton de l’utilisateur courant sans le groupe Administrateurs (refus seulement) ni privilège : un utilisateur
    /// standard, même sur un runner de la CI qui tourne en administrateur.
    fn standard_user_token() -> HANDLE {
        use windows_sys::Win32::Security::{CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, TOKEN_ALL_ACCESS};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token: HANDLE = null_mut();
        assert_ne!(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) }, 0);
        let administrators = Sid::parse("S-1-5-32-544").unwrap();
        let disabled = [SID_AND_ATTRIBUTES { Sid: administrators.as_ptr(), Attributes: 0 }];
        let mut restricted: HANDLE = null_mut();
        let created = unsafe { CreateRestrictedToken(token, DISABLE_MAX_PRIVILEGE, 1, disabled.as_ptr(), 0, null(), 0, null(), &mut restricted) };
        assert_ne!(created, 0, "jeton restreint impossible : {}", last_error());
        unsafe { CloseHandle(token) };
        restricted
    }

    fn run(container: Option<(&Sid, &[Sid])>, line: &str, cwd: &Path, env: &[(String, String)]) -> (u32, String) {
        let mut spawned = match spawn(Launch { container, token: None, command_line: line.to_string(), cwd, env: env.to_vec(), merge_errors: true }) {
            Ok(spawned) => spawned,
            Err(error) => {
                println!("| Lancement de « {line} » | ÉCHEC ({error}) |");
                panic!("{line} : {error}");
            }
        };
        let mut output = String::new();
        let _ = spawned.stdout.read_to_string(&mut output);
        (wait(&spawned.process), output)
    }

    fn system32(program: &str) -> String {
        format!(r"{}\System32\{program}", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
    }

    /// Lancé par la CI (et par tout `cargo test` sous Windows) : relance l’essai du conteneur sous un jeton
    /// d’utilisateur standard et rend son verdict.
    #[test]
    fn a_standard_user_encloses_an_agent() {
        let exe = std::env::current_exe().unwrap();
        let args = ["agents::opencode::enclosure_windows::tests::inside_a_standard_user", "--exact", "--ignored", "--nocapture", "--test-threads=1"]
            .map(String::from);
        let mut env: Vec<(String, String)> = std::env::vars().collect();
        env.push(("ALFRED_ESSAI_CONTENEUR".into(), "1".into()));
        let token = standard_user_token();
        let cwd = std::env::current_dir().unwrap();
        let mut spawned = spawn(Launch { container: None, token: Some(token), command_line: command_line(&exe, &args), cwd: &cwd, env, merge_errors: true })
            .unwrap_or_else(|error| panic!("relance en utilisateur standard impossible : {error}"));
        let mut output = String::new();
        let _ = spawned.stdout.read_to_string(&mut output);
        let code = wait(&spawned.process);
        unsafe { CloseHandle(token) };
        println!("{output}");
        assert_eq!(code, 0, "l’essai en utilisateur standard a échoué :\n{output}");
        assert!(output.contains("1 passed"), "{output}");
    }

    /// L’essai lui-même, dans un processus sans droits d’administrateur.
    #[test]
    #[ignore = "lancé par a_standard_user_encloses_an_agent"]
    fn inside_a_standard_user() {
        assert!(std::env::var_os("ALFRED_ESSAI_CONTENEUR").is_some());
        // Administrateurs désactivé : refus seulement.
        let administrators = Sid::parse("S-1-5-32-544").unwrap();
        let mut member = 0;
        unsafe { windows_sys::Win32::Security::CheckTokenMembership(null_mut(), administrators.as_ptr(), &mut member) };
        assert_eq!(member, 0, "le processus est encore administrateur");
        println!("| Étape | Résultat |\n|---|---|\n| Processus sans droits d’administrateur | OK |");

        let dir = tempfile::tempdir().unwrap();
        let root = super::super::enclosure::real(dir.path());
        let make = |relative: &str, file: &str, content: &str| {
            let folder = root.join(relative);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), content).unwrap();
            folder
        };
        let work = make("travail", "a.txt", "TRAVAIL");
        let read_only = make("lecture", "b.txt", "LECTURE");
        let denied = make(r"travail\refuse", "c.txt", "REFUSE");
        let outside = make("hors", "d.txt", "HORS");
        let name = format!("Alfred.Essai.{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let sid = container(&name, "Essai Alfred").expect("profil AppContainer sans droits d’administrateur");
        println!("| Profil AppContainer créé sans administrateur | OK |");
        // Le plan d’Alfred : dossier de travail, dossier en lecture seule, dossier refusé dedans, dossiers d’OpenCode,
        // programmes (OpenCode, et l’exécutable de l’essai qui joue le relais d’Alfred), dossiers au-dessus.
        let data = make("donnees", ".garde", "");
        let opencode = std::env::var_os("OPENCODE_EXE").map(PathBuf::from).filter(|exe| exe.is_file());
        let mut programs = vec![super::super::enclosure::real(std::env::current_exe().unwrap().parent().unwrap())];
        programs.extend(opencode.iter().filter_map(|exe| exe.parent().and_then(Path::parent)).map(Path::to_path_buf));
        let xdg: Vec<(String, String)> = [("XDG_DATA_HOME", "d"), ("XDG_CONFIG_HOME", "c"), ("XDG_STATE_HOME", "s"), ("XDG_CACHE_HOME", "k")]
            .map(|(variable, sub)| (variable.to_string(), data.join(sub).to_string_lossy().into_owned()))
            .into();
        let runtime = super::super::enclosure::Runtime {
            writable: xdg.iter().map(|(_, dir)| PathBuf::from(dir).join("opencode")).chain([data.join("serveur")]).collect(),
            programs,
            temp: data.join("tmp"),
        };
        for dir in runtime.writable.iter().chain([&runtime.temp]) {
            std::fs::create_dir_all(dir).unwrap();
        }
        let enclosure = super::super::enclosure::Enclosure {
            agent: "essai".into(),
            cwd: work.clone(),
            folders: vec![crate::agents::agent_skill_fence::AgentFolder { path: read_only.clone(), writable: false }],
            denied: vec![denied.clone()],
            open: false,
        };
        let plan = enclosure.acl_plan(&runtime);
        let noted = root.join("note.json");
        reconcile(&noted, sid.as_ptr(), &plan, &[]).expect("ACE posées sans droits d’administrateur");
        println!("| ACE posées sans administrateur ({} chemins) | OK |", plan.len());
        let caps = capabilities().unwrap();
        let inside = Some((&sid, caps.as_slice()));
        // L’environnement complet : sans lui, Windows refuse de lancer un processus en conteneur (erreur 203).
        let env: Vec<(String, String)> = std::env::vars().collect();
        let cmd = system32("cmd.exe");
        let type_of = |folder: &Path, file: &str| format!("{cmd} /d /c type \"{}\"", folder.join(file).display());

        let mut failures = Vec::new();
        let mut check = |label: &str, ok: bool, detail: String| {
            println!("| {label} | {} |", if ok { "OK".to_string() } else { format!("ÉCHEC ({})", detail.trim().replace('\n', " ")) });
            if !ok {
                failures.push(label.to_string());
            }
        };
        let (code, out) = run(inside, &type_of(&work, "a.txt"), &work, &env);
        check("Lecture dans le dossier accordé", code == 0 && out.contains("TRAVAIL"), format!("{code} {out}"));
        let (code, out) = run(inside, &type_of(&read_only, "b.txt"), &work, &env);
        check("Lecture dans le dossier en lecture seule", code == 0 && out.contains("LECTURE"), format!("{code} {out}"));
        let (code, out) = run(inside, &format!("{cmd} /d /c \"echo x> \"{}\"\"", read_only.join("w.txt").display()), &work, &env);
        check("Écriture refusée en lecture seule", !read_only.join("w.txt").exists(), format!("{code} {out}"));
        let (code, out) = run(inside, &format!("{cmd} /d /c \"echo x> \"{}\"\"", work.join("w.txt").display()), &work, &env);
        check("Écriture dans le dossier accordé", work.join("w.txt").exists(), format!("{code} {out}"));
        let (code, out) = run(inside, &type_of(&denied, "c.txt"), &work, &env);
        check("Lecture refusée dans le dossier refusé (sous le dossier accordé)", code != 0 && !out.contains("REFUSE"), format!("{code} {out}"));
        let (code, out) = run(inside, &format!("{cmd} /d /c \"echo x> \"{}\"\"", denied.join("w.txt").display()), &work, &env);
        check("Écriture refusée dans le dossier refusé", !denied.join("w.txt").exists(), format!("{code} {out}"));
        // Un shell enfant : d’abord une lecture permise (témoin), puis la lecture refusée.
        let (code, out) = run(inside, &format!("{cmd} /d /c {}", type_of(&work, "a.txt")), &work, &env);
        println!("| Conteneur : un shell enfant lit le dossier accordé (mesure) | {} |", if code == 0 && out.contains("TRAVAIL") { "OK".into() } else { format!("ÉCHEC ({code} {})", out.trim()) });
        let (code, out) = run(inside, &format!("{cmd} /d /c {}", type_of(&denied, "c.txt")), &work, &env);
        check("Lecture refusée aussi pour un shell enfant", code != 0 && !out.contains("REFUSE"), format!("{code} {out}"));
        let (code, out) = run(inside, &type_of(&outside, "d.txt"), &work, &env);
        check("Lecture refusée hors des dossiers accordés", code != 0 && !out.contains("HORS"), format!("{code} {out}"));
        // Diagnostic : environnement vu dans le conteneur, et enfants lancés par cmd et par PowerShell.
        let (_, out) = run(inside, &format!("{cmd} /d /c set"), &work, &env);
        for line in out.lines().filter(|line| ["TEMP=", "TMP=", "LOCALAPPDATA=", "APPDATA=", "USERPROFILE="].iter().any(|name| line.to_ascii_uppercase().starts_with(name))) {
            println!("| Variable dans le conteneur | {} |", line.trim());
        }
        let whoami = system32("whoami.exe");
        let (code, out) = run(inside, &format!("{cmd} /d /c {whoami}"), &work, &env);
        println!("| cmd lance un enfant (whoami) | {code} {} |", out.trim().replace('\n', " "));
        let powershell = system32(r"WindowsPowerShell\v1.0\powershell.exe");
        let line = command_line(Path::new(&powershell), &["-NoProfile".into(), "-Command".into(), format!("Get-Content '{}'; & '{cmd}' /d /c type '{}'; & '{whoami}'", work.join("a.txt").display(), work.join("a.txt").display())]);
        let (code, out) = run(inside, &line, &work, &env);
        println!("| Conteneur : PowerShell lit et lance des enfants (mesure) | {} |", if code == 0 && out.matches("TRAVAIL").count() == 2 { "OK".into() } else { format!("ÉCHEC ({code} {})", out.lines().next().unwrap_or_default()) });
        let line = command_line(Path::new(&powershell), &["-NoProfile".into(), "-Command".into(), format!("Get-Content '{}'", denied.join("c.txt").display())]);
        let (code, out) = run(inside, &line, &work, &env);
        check("PowerShell ne lit pas le dossier refusé", !out.contains("REFUSE"), format!("{code} {out}"));
        // Git Bash, le shell des commandes d’OpenCode sous Windows : mesuré.
        let bash = Path::new(r"C:\Program Files\Git\bin\bash.exe");
        if bash.is_file() {
            let line = command_line(bash, &["-c".into(), format!("cat '{}'; cat '{}'", work.join("a.txt").display(), denied.join("c.txt").display())]);
            let (code, out) = run(inside, &line, &work, &env);
            let verdict = if out.contains("TRAVAIL") && !out.contains("REFUSE") { "OK".to_string() } else { format!("ÉCHEC ({code} {})", out.trim().replace('\n', " ")) };
            println!("| Git Bash dans le conteneur (lit l’accordé, pas le refusé) | {verdict} |");
        }

        // Réseau et boucle locale.
        let curl = system32("curl.exe");
        let (code, out) = run(inside, &format!("{curl} -s -m 15 -o NUL -w %{{http_code}} https://example.com"), &work, &env);
        println!("| Accès à internet (internetClient) | {} |", if out.trim() == "200" { "OK".to_string() } else { format!("ÉCHEC ({code} {out})") });
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (code, _) = run(inside, &format!("{curl} -s -m 5 http://127.0.0.1:{port}/"), &work, &env);
        let reached = listener.accept().is_ok();
        println!("| Boucle locale, du conteneur vers Alfred | {} |", if reached { "OUVERTE".to_string() } else { format!("FERMÉE (curl {code})") });
        // Dans le conteneur, entre deux de ses processus : ce dont le relais a besoin.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let script = format!(
            "$l=[System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback,{port});$l.Start();$c=$l.AcceptTcpClient();\
             $s=$c.GetStream();$b=[Text.Encoding]::ASCII.GetBytes(\"HTTP/1.0 200 OK`r`nContent-Length: 2`r`n`r`nok\");$s.Write($b,0,$b.Length);$s.Flush();$c.Close();$l.Stop()"
        );
        let server = spawn(Launch { container: inside, token: None, command_line: command_line(Path::new(&powershell), &["-NoProfile".into(), "-Command".into(), script]), cwd: &work, env: env.clone(), merge_errors: true });
        std::thread::sleep(std::time::Duration::from_secs(3));
        let (code, out) = run(inside, &format!("{curl} -s -m 10 --retry 5 --retry-connrefused --retry-delay 1 http://127.0.0.1:{port}/"), &work, &env);
        let loopback = out.trim() == "ok";
        println!("| Boucle locale dans le conteneur (PowerShell ↔ curl) | {} |", if loopback { "OUVERTE".to_string() } else { format!("FERMÉE (curl {code} {})", out.trim()) });
        if let Ok(mut server) = server {
            use std::os::windows::io::AsRawHandle;
            unsafe { windows_sys::Win32::System::Threading::TerminateProcess(server.process.as_raw_handle() as HANDLE, 1) };
            let _ = &mut server;
        }

        if let Some(exe) = &opencode {
            let mut opencode_env: Vec<(String, String)> = env.iter().filter(|(name, _)| !name.to_ascii_uppercase().starts_with("XDG_")).cloned().collect();
            opencode_env.extend(xdg.iter().cloned());
            let (code, out) = run(inside, &command_line(exe, &["--version".into()]), &work, &opencode_env);
            println!("| Conteneur : OpenCode démarre (--version, mesure) | {} |", if code == 0 { "OK".into() } else { format!("ÉCHEC ({code} {})", out.trim()) });
        }

        // Sonde dans le conteneur : un programme résout-il ses chemins (realpath, GetFinalPathNameByHandle) ?
        let exe = std::env::current_exe().unwrap();
        let probe = ["agents::opencode::enclosure_windows::tests::probe_entry", "--exact", "--ignored", "--nocapture", "--test-threads=1"].map(String::from);
        let mut probe_env = env.clone();
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let paths = vec![work.display().to_string(), r"C:\Windows".to_string(), format!(r"{local}\Packages\{}\AC\Temp", name.to_ascii_lowercase())];
        probe_env.push(("ALFRED_ESSAI_SONDE".into(), serde_json::to_string(&paths).unwrap()));
        let (_, out) = run(inside, &command_line(&exe, &probe), &work, &probe_env);
        for line in out.lines().filter(|line| line.starts_with("| Sonde")) {
            println!("{line}");
        }

        // Repli : un jeton restreint au SID de l’agent, sans conteneur.
        restricted_variant(&root, opencode.as_deref(), &xdg, &runtime, &mut check);

        // Nettoyage : plus aucune ACE du conteneur, puis plus de profil.
        reconcile(&noted, sid.as_ptr(), &[], &[]).unwrap();
        let left: Vec<_> = plan.iter().filter(|(path, access)| !granted(path, sid.as_ptr()).is_empty() || (*access == Access::Deny && protected(path))).map(|(path, _)| path).collect();
        check("ACE retirées au nettoyage", left.is_empty(), format!("{left:?}"));
        drop(sid);
        delete_container(&name);
        assert!(failures.is_empty(), "échecs : {failures:?}");
    }

    /// Dans le conteneur : résout les chemins de `ALFRED_ESSAI_SONDE` et dit ce qui échoue.
    #[test]
    #[ignore = "lancé dans le conteneur par inside_a_standard_user"]
    fn probe_entry() {
        let paths: Vec<String> = serde_json::from_str(&std::env::var("ALFRED_ESSAI_SONDE").unwrap()).unwrap();
        for path in paths {
            let canonical = std::fs::canonicalize(&path).map(|real| real.display().to_string()).unwrap_or_else(|error| format!("ÉCHEC {error}"));
            let metadata = std::fs::metadata(&path).map(|_| "OK".to_string()).unwrap_or_else(|error| format!("ÉCHEC {error}"));
            println!("| Sonde {path} | canonicalize : {canonical} ; metadata : {metadata} |");
        }
    }

    /// Le repli : processus lancés avec le jeton restreint de l’agent (`restricted_token`), sans conteneur. Mêmes
    /// dossiers, mêmes accès, posés pour le SID de l’agent.
    fn restricted_variant(root: &Path, opencode: Option<&Path>, xdg: &[(String, String)], runtime: &super::super::enclosure::Runtime, check: &mut dyn FnMut(&str, bool, String)) {
        let base = root.join("jeton");
        let make = |relative: &str, file: &str, content: &str| {
            let folder = base.join(relative);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), content).unwrap();
            folder
        };
        let work = make("travail", "a.txt", "TRAVAIL");
        let read_only = make("lecture", "b.txt", "LECTURE");
        let denied = make(r"travail\refuse", "c.txt", "REFUSE");
        // Hors des dossiers accordés, dans le profil (pas sous le dossier temporaire, ouvert à tous les utilisateurs).
        let profile = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        let outside = profile.join(format!("AlfredEssaiHors-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("d.txt"), "HORS").unwrap();
        let agent = Sid::parse(&super::super::enclosure::agent_sid("essai-jeton")).unwrap();
        let enclosure = super::super::enclosure::Enclosure {
            agent: "essai-jeton".into(),
            cwd: work.clone(),
            folders: vec![crate::agents::agent_skill_fence::AgentFolder { path: read_only.clone(), writable: false }],
            denied: vec![denied.clone()],
            open: false,
        };
        let plan = enclosure.acl_plan(runtime);
        let noted = base.join("note.json");
        let posted = reconcile(&noted, agent.as_ptr(), &plan, &[]);
        check("Jeton restreint : ACE posées pour le SID de l’agent", posted.is_ok(), format!("{posted:?}"));
        let desktop = open_desktop(&agent);
        println!("| Jeton restreint : station et bureau ouverts au SID de l’agent | {} |", desktop.as_ref().map_or_else(|error| format!("ÉCHEC ({error})"), |_| "OK".into()));
        let owned = match restricted_token(&agent) {
            Ok(token) => token,
            Err(error) => {
                check("Jeton restreint créé sans administrateur", false, error);
                return;
            }
        };
        let token = { use std::os::windows::io::AsRawHandle; owned.as_raw_handle() as HANDLE };
        let env: Vec<(String, String)> = std::env::vars().collect();
        let launch = |line: String, env: &[(String, String)]| -> (u32, String) {
            match spawn(Launch { container: None, token: Some(token), command_line: line.clone(), cwd: &work, env: env.to_vec(), merge_errors: true }) {
                Ok(mut spawned) => {
                    let mut output = String::new();
                    let _ = spawned.stdout.read_to_string(&mut output);
                    (wait(&spawned.process), output)
                }
                Err(error) => (u32::MAX, error),
            }
        };
        let cmd = system32("cmd.exe");
        let type_of = |folder: &Path, file: &str| format!("{cmd} /d /c type \"{}\"", folder.join(file).display());
        let (code, out) = launch(type_of(&work, "a.txt"), &env);
        check("Jeton restreint : lecture dans le dossier accordé", code == 0 && out.contains("TRAVAIL"), format!("{code} {out}"));
        let (code, out) = launch(type_of(&read_only, "b.txt"), &env);
        check("Jeton restreint : lecture en lecture seule", code == 0 && out.contains("LECTURE"), format!("{code} {out}"));
        let (code, out) = launch(format!("{cmd} /d /c \"echo x> \"{}\"\"", read_only.join("w.txt").display()), &env);
        check("Jeton restreint : écriture refusée en lecture seule", !read_only.join("w.txt").exists(), format!("{code} {out}"));
        let (code, out) = launch(format!("{cmd} /d /c \"echo x> \"{}\"\"", work.join("w.txt").display()), &env);
        check("Jeton restreint : écriture dans le dossier accordé", work.join("w.txt").exists(), format!("{code} {out}"));
        let (code, out) = launch(type_of(&denied, "c.txt"), &env);
        check("Jeton restreint : lecture refusée dans le dossier refusé", code != 0 && !out.contains("REFUSE"), format!("{code} {out}"));
        let (code, out) = launch(type_of(&outside, "d.txt"), &env);
        check("Jeton restreint : lecture refusée ailleurs dans le profil", code != 0 && !out.contains("HORS"), format!("{code} {out}"));
        let (code, out) = launch(format!("{cmd} /d /c {}", type_of(&work, "a.txt")), &env);
        check("Jeton restreint : un shell enfant lit le dossier accordé", code == 0 && out.contains("TRAVAIL"), format!("{code} {out}"));
        let (code, out) = launch(format!("{cmd} /d /c {}", type_of(&denied, "c.txt")), &env);
        check("Jeton restreint : un shell enfant ne lit pas le refusé", !out.contains("REFUSE"), format!("{code} {out}"));
        let powershell = system32(r"WindowsPowerShell\v1.0\powershell.exe");
        let line = command_line(Path::new(&powershell), &["-NoProfile".into(), "-Command".into(), format!("Get-Content '{}'", work.join("a.txt").display())]);
        let (code, out) = launch(line, &env);
        println!("| Jeton restreint : PowerShell (Get-Content) | {} |", if out.contains("TRAVAIL") { "OK".into() } else { format!("ÉCHEC ({code} {})", out.trim().replace('\n', " ")) });
        let bash = Path::new(r"C:\Program Files\Git\bin\bash.exe");
        if bash.is_file() {
            let line = command_line(bash, &["-c".into(), format!("cat '{}'; cat '{}'", work.join("a.txt").display(), denied.join("c.txt").display())]);
            let (code, out) = launch(line, &env);
            println!("| Jeton restreint : Git Bash (lit l’accordé, pas le refusé) | {} |", if out.contains("TRAVAIL") && !out.contains("REFUSE") { "OK".into() } else { format!("ÉCHEC ({code} {})", out.trim().replace('\n', " ")) });
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (code, _) = launch(format!("{} -s -m 5 http://127.0.0.1:{port}/", system32("curl.exe")), &env);
        println!("| Jeton restreint : boucle locale vers Alfred | {} |", if listener.accept().is_ok() { "OUVERTE".to_string() } else { format!("FERMÉE (curl {code})") });
        if let Some(exe) = opencode {
            let mut opencode_env: Vec<(String, String)> = env.iter().filter(|(name, _)| !name.to_ascii_uppercase().starts_with("XDG_")).cloned().collect();
            opencode_env.retain(|(name, _)| !["TMPDIR", "TEMP", "TMP", "SHELL"].iter().any(|known| known.eq_ignore_ascii_case(name)));
            opencode_env.extend(xdg.iter().cloned());
            let temp = runtime.temp.to_string_lossy().into_owned();
            opencode_env.extend([("TMPDIR".into(), temp.clone()), ("TEMP".into(), temp.clone()), ("TMP".into(), temp)]);
            opencode_env.push(("SHELL".into(), powershell.clone()));
            let (code, out) = launch(command_line(exe, &["--version".into()]), &opencode_env);
            check("Jeton restreint : OpenCode démarre (--version)", code == 0, format!("{code} {out}"));
            // Le serveur, joint par Alfred sur la boucle locale.
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            opencode_env.push(("OPENCODE_SERVER_PASSWORD".into(), "essai".into()));
            let line = command_line(exe, &["serve".into(), "--hostname".into(), "127.0.0.1".into(), "--port".into(), port.to_string()]);
            let started = std::time::Instant::now();
            match spawn(Launch { container: None, token: Some(token), command_line: line, cwd: &work, env: opencode_env, merge_errors: true }) {
                Ok(mut server) => {
                    let (sender, listening) = std::sync::mpsc::channel();
                    let mut stdout = server.stdout.try_clone().unwrap();
                    std::thread::spawn(move || {
                        let mut text = String::new();
                        let mut chunk = [0u8; 512];
                        while let Ok(read) = stdout.read(&mut chunk) {
                            if read == 0 {
                                break;
                            }
                            text.push_str(&String::from_utf8_lossy(&chunk[..read]));
                            if text.contains("listening") {
                                let _ = sender.send(text.clone());
                            }
                        }
                        let _ = sender.send(text);
                    });
                    let output = listening.recv_timeout(std::time::Duration::from_secs(90)).unwrap_or_default();
                    check("Jeton restreint : serveur OpenCode démarré", output.contains("listening"), output.clone());
                    println!("| Jeton restreint : démarrage du serveur | {} ms |", started.elapsed().as_millis());
                    let answer = std::net::TcpStream::connect(("127.0.0.1", port)).and_then(|mut tcp| {
                        use std::io::Write;
                        tcp.set_read_timeout(Some(std::time::Duration::from_secs(20)))?;
                        tcp.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
                        let mut answer = String::new();
                        let _ = tcp.read_to_string(&mut answer);
                        Ok(answer)
                    });
                    let answer = answer.unwrap_or_else(|error| error.to_string());
                    check("Jeton restreint : Alfred joint le serveur OpenCode", answer.starts_with("HTTP/1.1"), answer.lines().next().unwrap_or_default().to_string());
                    let _ = crate::platform::process_tree::terminate_tree(server.pid);
                    use std::os::windows::io::AsRawHandle;
                    unsafe { windows_sys::Win32::System::Threading::TerminateProcess(server.process.as_raw_handle() as HANDLE, 1) };
                    let _ = &mut server;
                }
                Err(error) => check("Jeton restreint : serveur OpenCode démarré", false, error),
            }
        }
        drop(owned);
        reconcile(&noted, agent.as_ptr(), &[], &[]).unwrap();
        let left: Vec<_> = plan.iter().filter(|(path, access)| !granted(path, agent.as_ptr()).is_empty() || (*access == Access::Deny && protected(path))).map(|(path, _)| path).collect();
        check("Jeton restreint : ACE retirées au nettoyage", left.is_empty(), format!("{left:?}"));
        let _ = std::fs::remove_dir_all(&outside);
    }

}
