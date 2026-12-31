//! Les programmes du poste qui convertissent une présentation.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// LibreOffice du poste, s’il est installé.
pub(in crate::documents) fn libreoffice() -> Option<PathBuf> {
    let installed = [
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
        "/usr/bin/soffice",
        "/usr/bin/libreoffice",
    ];
    installed.iter().map(PathBuf::from).find(|path| path.is_file()).or_else(|| {
        crate::platform::programs::find_program("soffice", crate::platform::programs::search_path(), cfg!(windows), &[])
    })
}

/// Pourquoi un programme n’a pas abouti.
pub(in crate::documents) enum RunError {
    Start(std::io::Error),
    Wait(std::io::Error),
    Code(i32),
    TooLong,
}

/// Lance un programme sans fenêtre et l’arrête après `wait`.
pub(in crate::documents) fn run_hidden(program: &Path, args: &[&OsStr], wait: Duration) -> Result<(), RunError> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(RunError::Start)?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(RunError::Wait)? {
            return if status.success() { Ok(()) } else { Err(RunError::Code(status.code().unwrap_or(-1))) };
        }
        if started.elapsed() > wait {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunError::TooLong);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
