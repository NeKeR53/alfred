//! Là où le modèle calcule : dans Alfred, ou dans son processus.

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
use std::path::Path;

use serde_json::{json, Value};

use super::answers::result_json;
use super::laya::Laya;
use super::questions::{parse_request, Request};
use super::spec::{model_error, SPEC};
use crate::ai::adapters::compute_process::{self, Process, Stopped};
use crate::ai::model_files::{unsupported, Installed};
use crate::kernel::error::AppResult;

/// Charge le modèle installé. Un échec veut dire que cette révision a changé de format (configuration, noms de
/// tenseurs) : l’erreur le dit, avec ce qui manque. Les fichiers ont été vérifiés au téléchargement.
pub(super) fn load_installed(installed: &Installed, cpu_only: bool) -> AppResult<Laya> {
    Laya::load(&installed.dir, cpu_only).map_err(|error| {
        let detail = error.message.trim_start_matches("Modèle de décision : ").to_string();
        model_error(unsupported(&SPEC, installed, &detail))
    })
}

/// Où calculer sous Windows : 0, le processus sur la carte graphique ; 1, le processus sur le processeur ; 2, dans Alfred
/// avec candle. Monte d’un cran à chaque panne, jusqu’au prochain lancement d’Alfred.
static FALLBACK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(super) fn fall_back(reason: &str) {
    let level = FALLBACK.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    log::warn!("Décisions : {reason} ; calcul {}", if level == 0 { "sur le processeur" } else { "dans Alfred" });
}

/// Là où Laya calcule.
pub(super) enum Engine {
    /// Dans Alfred, avec candle : Metal sur Mac, le processeur ailleurs.
    Local(Box<Laya>),
    /// Dans son processus, avec ggml (Windows) : une panne du pilote ne ferme pas Alfred.
    Worker(Process),
}

impl Engine {
    pub(super) fn start(installed: &Installed) -> AppResult<Self> {
        while cfg!(all(windows, target_arch = "x86_64")) {
            let mode = match FALLBACK.load(std::sync::atomic::Ordering::SeqCst) {
                0 => "gpu",
                1 => "cpu",
                _ => break,
            };
            let launch = compute_process::own_program().map_err(|error| Stopped::Crashed(error.to_string())).and_then(|exe| Process::start(&exe, &[WORKER_FLAG, mode], &installed.dir));
            match launch {
                Ok(worker) => return Ok(Engine::Worker(worker)),
                Err(failure) => fall_back(&failure.into_error().message),
            }
        }
        Ok(Engine::Local(Box::new(load_installed(installed, false)?)))
    }

    /// `args` : la demande telle que reçue ; `request`, la même, lue.
    pub(super) fn decide(&self, args: &Value, request: &Request) -> Result<Value, Stopped> {
        match self {
            Engine::Local(laya) => laya.decide(request).map(|answers| result_json(request, &answers)).map_err(compute_process::refused),
            Engine::Worker(worker) => worker.call(args),
        }
    }
}

/// Premier argument qui fait de l’exécutable le processus des décisions ; suivent `gpu` ou `cpu` et le dossier du modèle.
pub const WORKER_FLAG: &str = "--decide-worker";

/// Le processus des décisions, jusqu’à la fin de son entrée. Sans carte graphique, ggml calcule sur le processeur, cinq fois
/// plus vite que candle.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [mode, dir] = &args[..] else { return 2 };
    compute_process::serve(
        || {
            let laya = Laya::load_ggml(Path::new(dir), mode == "cpu")?;
            // Une décision à blanc : la carte y prépare ses programmes, et un pilote qui ne va pas se voit.
            let request = parse_request(&json!({ "text": "Bonjour", "type": "yesno", "question": "Est-ce une salutation ?" }))?;
            laya.decide(&request)?;
            let device = laya.network.device();
            Ok((laya, device))
        },
        |laya, args| {
            let request = parse_request(args)?;
            Ok(result_json(&request, &laya.decide(&request)?))
        },
    )
}

#[cfg(not(any(target_os = "macos", all(windows, target_arch = "x86_64"))))]
pub fn worker_main(_args: Vec<std::ffi::OsString>) -> i32 {
    println!("{}", json!({ "error": "moteur absent de cet ordinateur" }));
    1
}
