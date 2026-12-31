//! Le processus de calcul à part : l’exécutable d’Alfred relancé, dont la panne ne ferme pas Alfred.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};
use crate::platform::compute_worker::{self, Failure, Worker};

/// Pourquoi un processus n’a pas répondu.
pub(in crate::ai) enum Stopped {
    /// Il est tombé, n’a pas démarré, ou son calcul a échoué : un autre moteur peut y arriver.
    Crashed(String),
    Refused(AppError),
}

impl Stopped {
    pub(in crate::ai) fn into_error(self) -> AppError {
        match self {
            Stopped::Crashed(reason) => AppError::new(reason),
            Stopped::Refused(error) => error,
        }
    }
}

impl From<Failure> for Stopped {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Crashed(reason) => Stopped::Crashed(reason),
            Failure::Refused(error) => Stopped::Refused(error),
        }
    }
}

/// Un calcul fait dans Alfred qui a échoué : le même refus que celui d’un processus.
pub(in crate::ai) fn refused(error: AppError) -> Stopped {
    Failure::Refused(error).into()
}

/// L’exécutable qui tourne.
pub(in crate::ai) fn own_program() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}

pub(in crate::ai) struct Process(Worker);

impl Process {
    pub(in crate::ai) fn start(program: &Path, args: &[&str], dir: &Path) -> Result<Self, Stopped> {
        Ok(Self(Worker::start(program, args, dir)?))
    }

    pub(in crate::ai) fn call(&self, args: &Value) -> Result<Value, Stopped> {
        Ok(self.0.call(args)?)
    }

    pub(in crate::ai) fn call_for(&self, args: &Value, timeout: Duration) -> Result<Value, Stopped> {
        Ok(self.0.call_for(args, timeout)?)
    }
}

/// Le côté processus : charge le modèle, puis répond jusqu’à la fin de son entrée.
pub(in crate::ai) fn serve<M>(load: impl FnOnce() -> AppResult<(M, String)>, answer: impl Fn(&M, &Value) -> AppResult<Value>) -> i32 {
    compute_worker::serve(load, answer)
}
