//! Windows : bac à sable d’un agent à fiche par AppContainer, sans droits d’administrateur ni fenêtre UAC.
//!
//! - Un profil AppContainer par agent (`CreateAppContainerProfile`, par utilisateur, sans élévation). Le conteneur ne
//!   lit rien du profil de l’utilisateur par défaut : il passe seulement par les ACE qu’Alfred pose pour son SID
//!   (`Enclosure::acl_plan`) : modification sur le dossier de travail et les dossiers d’écriture, lecture et exécution
//!   sur les dossiers en lecture seule et le programme d’OpenCode, refus explicite sur les dossiers refusés (utile sous
//!   un dossier accordé). Les commandes du shell et leurs enfants restent dans le conteneur.
//! - Poser une ACE demande le droit de changer les autorisations du dossier (WRITE_DAC), que l’utilisateur a sur ce qu’il
//!   possède (son profil, ses projets). Un dossier d’un autre propriétaire ou un lecteur réseau (le conteneur n’y
//!   accède pas sans capacité d’entreprise) ne peut pas être accordé : la session ne s’ouvre pas et le dit. Jamais
//!   d’élévation, jamais de repli silencieux sans clôture.
//! - Les ACE posées sont notées par agent (`<données>/opencode/enclos/<profil>.json`) : un dossier retiré perd la sienne à
//!   la session suivante ; `forget` retire tout et supprime le profil.
//! - Capacité réseau : `internetClient` (fournisseur du modèle). L’AppContainer coupe la boucle locale (127.0.0.1) dans
//!   les deux sens, sauf exemption qui demande l’administrateur : c’est mesuré par l’essai de la CI
//!   (`a_standard_user_runs_a_process_in_an_app_container`).

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetExplicitEntriesFromAclW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW,
    DENY_ACCESS, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SET_ACCESS, SE_FILE_OBJECT, TRUSTEE_IS_SID,
    TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    EqualSid, FreeSid, ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
    UpdateProcThreadAttribute, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

use super::enclosure::Access;

const ERROR_ALREADY_EXISTS_HRESULT: i32 = 0x8007_00B7_u32 as i32;
const ERROR_ACCESS_DENIED: u32 = 5;
const DRIVE_REMOTE: u32 = 4;
const SE_GROUP_ENABLED: u32 = 4;
const FILE_GENERIC_READ: u32 = 0x0012_0089;
const FILE_GENERIC_WRITE: u32 = 0x0012_0116;
const FILE_GENERIC_EXECUTE: u32 = 0x0012_00A0;
const DELETE: u32 = 0x0001_0000;
const FILE_DELETE_CHILD: u32 = 0x40;
/// Capacité `internetClient` : le serveur joint le fournisseur du modèle.
const INTERNET_CLIENT: &str = "S-1-15-3-1";

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

fn last_error() -> u32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or_default() as u32
}

/// Nom du profil AppContainer d’un agent : 64 caractères au plus, lettres, chiffres et points.
pub fn profile_name(agent: &str) -> String {
    format!("Alfred.Agent.{}", super::enclosure::agent_sid(agent).replace('-', "").chars().rev().take(24).collect::<String>())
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

    fn parse(text: &str) -> Result<Sid, String> {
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

/// Profil AppContainer de ce nom, créé s’il n’existe pas (sans élévation : il vit sous le profil de l’utilisateur).
pub fn container(name: &str, display: &str) -> Result<Sid, String> {
    let (name, display) = (wide(name), wide(display));
    let mut pointer: PSID = null_mut();
    let mut result = unsafe { CreateAppContainerProfile(name.as_ptr(), display.as_ptr(), display.as_ptr(), null(), 0, &mut pointer) };
    if result == ERROR_ALREADY_EXISTS_HRESULT {
        result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut pointer) };
    }
    if result < 0 || pointer.is_null() {
        return Err(format!("Windows refuse de créer le conteneur de l’agent (0x{:08x}).", result as u32));
    }
    Ok(Sid { pointer, local: false })
}

/// Supprime le profil AppContainer (agent supprimé).
pub fn delete_container(name: &str) {
    unsafe { DeleteAppContainerProfile(wide(name).as_ptr()) };
}

fn mask(access: Access) -> u32 {
    match access {
        Access::ReadExecute => FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
        Access::Modify | Access::Deny => FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE | FILE_DELETE_CHILD,
    }
}

fn entry(sid: PSID, mode: i32, permissions: u32) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: permissions,
        grfAccessMode: mode,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid as _,
        },
    }
}

/// Lecteur réseau ou chemin UNC : le conteneur n’y accède pas sans capacité d’entreprise.
fn remote(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.starts_with(r"\\") {
        return true;
    }
    let root: String = text.chars().take(3).collect();
    root.len() == 3 && root.ends_with(":\\") && unsafe { GetDriveTypeW(wide(&root).as_ptr()) } == DRIVE_REMOTE
}

/// ACE explicites du SID sur ce chemin : (mode, droits).
fn explicit_entries(path: &Path, sid: PSID) -> Result<Vec<(i32, u32)>, u32> {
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
                found.push((entry.grfAccessMode, entry.grfAccessPermissions));
            }
        }
        unsafe { LocalFree(entries as _) };
    }
    unsafe { LocalFree(descriptor as _) };
    if error != 0 { Err(error) } else { Ok(found) }
}

/// Remplace les ACE explicites du SID sur ce chemin par `entries` (vide : les retire). Héritées par le contenu.
fn set_entries(path: &Path, sid: PSID, entries: &[EXPLICIT_ACCESS_W]) -> Result<(), u32> {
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
        let error = unsafe {
            SetNamedSecurityInfoW(path.as_ptr() as _, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), updated, null())
        };
        if error != 0 { Err(error) } else { Ok(()) }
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
    let refused = |reason: &str| format!("Ce dossier ne peut pas être accordé à un agent limité : {} ({reason}).", path.display());
    if remote(path) {
        return Err(refused("lecteur réseau : un agent limité n’y accède pas"));
    }
    let wanted = (if access == Access::Deny { DENY_ACCESS } else { SET_ACCESS }, mask(access));
    let mode_of = |mode: i32| if mode == DENY_ACCESS { DENY_ACCESS } else { SET_ACCESS };
    if let Ok(current) = explicit_entries(path, sid) {
        if current.len() == 1 && mode_of(current[0].0) == wanted.0 && current[0].1 & wanted.1 == wanted.1 {
            return Ok(());
        }
    }
    set_entries(path, sid, &[entry(sid, wanted.0, wanted.1)]).map_err(|error| match error {
        ERROR_ACCESS_DENIED => refused("vous ne pouvez pas changer ses autorisations : il appartient à un autre compte"),
        2 | 3 => refused("introuvable"),
        other => refused(&format!("erreur Windows {other}")),
    })
}

/// Retire les ACE du SID sur ce chemin.
pub fn revoke(path: &Path, sid: PSID) -> Result<(), String> {
    set_entries(path, sid, &[]).map_err(|error| format!("Accès de l’agent non retiré de {} (erreur Windows {error}).", path.display()))
}

/// Accès explicites du SID sur ce chemin (essais).
pub fn granted(path: &Path, sid: PSID) -> Vec<(i32, u32)> {
    explicit_entries(path, sid).unwrap_or_default()
}

/// Pose les ACE du plan et retire celles d’un plan précédent qui n’y sont plus (`noted` : liste tenue sur le disque).
/// Un dossier refusé qu’on ne peut pas marquer n’arrête la session que s’il est sous un dossier accordé : ailleurs, le
/// conteneur ne l’ouvre déjà pas.
pub fn reconcile(noted: &Path, sid: PSID, plan: &[(PathBuf, Access)]) -> Result<(), String> {
    let previous: Vec<PathBuf> = std::fs::read(noted).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    for path in previous.iter().filter(|path| !plan.iter().any(|(known, _)| known == *path)) {
        if path.exists() {
            if let Err(error) = revoke(path, sid) {
                log::warn!("{error}");
            }
        }
    }
    let mut applied: Vec<PathBuf> = Vec::new();
    let mut failure = None;
    for (path, access) in plan.iter().filter(|(path, _)| path.exists()) {
        match grant(path, sid, *access) {
            Ok(()) => applied.push(path.clone()),
            Err(error) if *access == Access::Deny => {
                let exposed = plan.iter().any(|(granted, access)| *access != Access::Deny && path.starts_with(granted));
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
    let mut noted_paths = previous.into_iter().filter(|path| plan.iter().any(|(known, _)| known == path)).collect::<Vec<_>>();
    noted_paths.extend(applied);
    noted_paths.sort();
    noted_paths.dedup();
    if let Some(parent) = noted.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(noted, serde_json::to_vec(&noted_paths).unwrap_or_default());
    failure.map_or(Ok(()), Err)
}

/// Retire toutes les ACE notées pour ce profil, puis le profil (agent supprimé).
pub fn forget(noted: &Path, name: &str) {
    if let Ok(sid) = container(name, name) {
        let _ = reconcile(noted, sid.as_ptr(), &[]);
    }
    let _ = std::fs::remove_file(noted);
    delete_container(name);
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
        return Err(format!("Windows refuse de lancer le processus (erreur {error})"));
    }
    unsafe { CloseHandle(process.hThread) };
    Ok(Spawned { pid: process.dwProcessId, stdout, process: unsafe { OwnedHandle::from_raw_handle(process.hProcess as _) } })
}

/// Capacités du serveur d’un agent : `internetClient`.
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
    fn a_standard_user_runs_a_process_in_an_app_container() {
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
    #[ignore = "lancé par a_standard_user_runs_a_process_in_an_app_container"]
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
        let plan = vec![(denied.clone(), Access::Deny), (work.clone(), Access::Modify), (read_only.clone(), Access::ReadExecute)];
        let noted = root.join("note.json");
        reconcile(&noted, sid.as_ptr(), &plan).expect("ACE posées sans droits d’administrateur");
        println!("| ACE posées sans administrateur | OK |");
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
        let acl = std::process::Command::new(system32("icacls.exe")).arg(denied.join("c.txt")).output().map(|out| String::from_utf8_lossy(&out.stdout).to_string()).unwrap_or_default();
        println!("| Liste d’accès du fichier refusé | {} |", acl.trim().replace('\n', " ; ").replace('\r', ""));
        check("Lecture refusée dans le dossier refusé (sous le dossier accordé)", code != 0 && !out.contains("REFUSE"), format!("{code} {out}"));
        let (code, out) = run(inside, &format!("{cmd} /d /c {}", type_of(&denied, "c.txt")), &work, &env);
        check("Lecture refusée aussi pour un shell enfant", code != 0 && !out.contains("REFUSE"), format!("{code} {out}"));
        let (code, out) = run(inside, &type_of(&outside, "d.txt"), &work, &env);
        check("Lecture refusée hors des dossiers accordés", code != 0 && !out.contains("HORS"), format!("{code} {out}"));

        // Réseau et boucle locale : mesurés, pas exigés (la boucle locale décide du branchement d’OpenCode).
        let curl = system32("curl.exe");
        let (code, out) = run(inside, &format!("{curl} -s -m 15 -o NUL -w %{{http_code}} https://example.com"), &work, &env);
        println!("| Accès à internet (internetClient) | {} |", if out.trim() == "200" { "OK".to_string() } else { format!("ÉCHEC ({code} {out})") });
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (code, _) = run(inside, &format!("{curl} -s -m 5 http://127.0.0.1:{port}/"), &work, &env);
        let reached = listener.accept().is_ok();
        println!("| Boucle locale, du conteneur vers Alfred | {} |", if reached { "OUVERTE".to_string() } else { format!("FERMÉE (curl {code})") });

        if let Some(exe) = std::env::var_os("OPENCODE_EXE").map(PathBuf::from).filter(|exe| exe.is_file()) {
            let package = exe.parent().and_then(Path::parent).unwrap_or(&exe).to_path_buf();
            let data = make("opencode-donnees", ".garde", "");
            let mut plan = plan.clone();
            plan.push((package.clone(), Access::ReadExecute));
            plan.push((data.clone(), Access::Modify));
            match reconcile(&noted, sid.as_ptr(), &plan) {
                Ok(()) => println!("| ACE sur le programme d’OpenCode ({}) | OK |", package.display()),
                Err(error) => println!("| ACE sur le programme d’OpenCode | ÉCHEC ({error}) |"),
            }
            let moved = [("XDG_DATA_HOME", "d"), ("XDG_CONFIG_HOME", "c"), ("XDG_STATE_HOME", "s"), ("XDG_CACHE_HOME", "k"), ("USERPROFILE", "u"), ("HOME", "u"), ("TEMP", "t"), ("TMP", "t")];
            let mut opencode_env: Vec<(String, String)> = env.iter().filter(|(name, _)| !moved.iter().any(|(variable, _)| variable.eq_ignore_ascii_case(name))).cloned().collect();
            for (variable, sub) in moved {
                let folder = data.join(sub);
                std::fs::create_dir_all(&folder).unwrap();
                opencode_env.push((variable.into(), folder.to_string_lossy().to_string()));
            }
            let (code, out) = run(inside, &command_line(&exe, &["--version".into()]), &work, &opencode_env);
            println!("| OpenCode démarre dans le conteneur (--version) | {} |", if code == 0 { format!("OK ({})", out.trim()) } else { format!("ÉCHEC ({code} {out})") });
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let line = command_line(&exe, &["serve".into(), "--hostname".into(), "127.0.0.1".into(), "--port".into(), port.to_string()]);
            match spawn(Launch { container: inside, token: None, command_line: line, cwd: &work, env: opencode_env.clone(), merge_errors: false }) {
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
                    });
                    let started = listening.recv_timeout(std::time::Duration::from_secs(60));
                    println!("| Serveur OpenCode démarré dans le conteneur | {} |", if started.is_ok() { "OK" } else { "ÉCHEC (pas de « listening » en 60 s)" });
                    let connected = std::net::TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(), std::time::Duration::from_secs(5));
                    println!("| Boucle locale, d’Alfred vers le serveur du conteneur | {} |", if connected.is_ok() { "OUVERTE" } else { "FERMÉE" });
                    // Dans le même conteneur : décide si un relais (tube nommé vers Alfred, TCP local dedans) est possible.
                    let (code, out) = run(inside, &format!("{curl} -s -m 5 -o NUL -w %{{http_code}} http://127.0.0.1:{port}/"), &work, &env);
                    println!("| Boucle locale dans le conteneur (curl vers son serveur) | {} |", if out.trim().len() == 3 && out.trim() != "000" { format!("OUVERTE (HTTP {})", out.trim()) } else { format!("FERMÉE (curl {code} {out})") });
                    use std::os::windows::io::AsRawHandle;
                    unsafe { windows_sys::Win32::System::Threading::TerminateProcess(server.process.as_raw_handle() as HANDLE, 1) };
                    let _ = &mut server;
                }
                Err(error) => println!("| Serveur OpenCode démarré dans le conteneur | ÉCHEC ({error}) |"),
            }
        } else {
            println!("| OpenCode démarre dans le conteneur | non essayé (OPENCODE_EXE absent) |");
        }

        // Nettoyage : plus aucune ACE du conteneur, puis plus de profil.
        reconcile(&noted, sid.as_ptr(), &[]).unwrap();
        let left: Vec<_> = [&work, &read_only, &denied].into_iter().filter(|path| !granted(path, sid.as_ptr()).is_empty()).collect();
        check("ACE retirées au nettoyage", left.is_empty(), format!("{left:?}"));
        drop(sid);
        delete_container(&name);
        assert!(failures.is_empty(), "échecs : {failures:?}");
    }
}
