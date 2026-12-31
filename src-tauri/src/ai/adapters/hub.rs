//! Le réseau vers une source de modèles : un GET vers un miroir, ou la bibliothèque `hf-hub` pour huggingface.co.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Pourquoi un téléchargement n’a pas abouti.
pub(in crate::ai) enum HubFailure {
    /// La source refuse : `401`, et `401 Unauthorized`.
    Status(u16, String),
    /// Certificat refusé, et la cause TLS quand elle se dit sans adresse ni secret.
    Certificate(Option<String>),
    Timeout,
    /// Réponse interrompue ou mal formée.
    Cut,
    Unreachable,
    /// Le jeton ne s’écrit pas dans un en-tête.
    BadToken,
    /// Écriture impossible dans le cache.
    Cache(String),
    /// Un autre programme télécharge ce modèle.
    Locked,
    /// Le transfert Xet s’est interrompu.
    Interrupted,
    Other(String),
}

fn status_of(status: reqwest::StatusCode) -> HubFailure {
    HubFailure::Status(status.as_u16(), status.to_string())
}

fn failure_of(failure: &reqwest::Error) -> HubFailure {
    if let Some(status) = failure.status() {
        return status_of(status);
    }
    if crate::ai::model_files::certificate_refused(failure) {
        return HubFailure::Certificate(crate::ai::model_files::certificate_diagnostic(failure));
    }
    if failure.is_timeout() {
        return HubFailure::Timeout;
    }
    if failure.is_decode() || failure.is_body() {
        return HubFailure::Cut;
    }
    HubFailure::Unreachable
}

/// Un client vers un miroir. Les redirections se suivent à la main : les en-têtes `X-Linked-*` sont sur la première
/// réponse, et le jeton ne doit pas suivre vers un autre hôte.
pub(in crate::ai) struct Mirror(reqwest::Client);

impl Mirror {
    pub(in crate::ai) fn new() -> Result<Self, HubFailure> {
        reqwest::Client::builder()
            .user_agent(format!("alfred/{}; hf-hub/0.5.0", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map(Mirror)
            .map_err(|failure| failure_of(&failure))
    }

    pub(in crate::ai) async fn get(&self, url: &url::Url, token: Option<&str>) -> Result<Answer, HubFailure> {
        let mut request = self.0.get(url.clone());
        if let Some(token) = token {
            let value = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| HubFailure::BadToken)?;
            request = request.header(reqwest::header::AUTHORIZATION, value);
        }
        request.send().await.map(Answer).map_err(|failure| failure_of(&failure))
    }
}

/// Une réponse du miroir.
pub(in crate::ai) struct Answer(reqwest::Response);

impl Answer {
    pub(in crate::ai) fn header(&self, name: &str) -> Option<String> {
        self.0.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string)
    }

    pub(in crate::ai) fn redirects(&self) -> bool {
        self.0.status().is_redirection()
    }

    /// Le refus, si la réponse n’est pas un succès.
    pub(in crate::ai) fn refusal(&self) -> Option<(u16, String)> {
        let status = self.0.status();
        (!status.is_success()).then(|| (status.as_u16(), status.to_string()))
    }

    pub(in crate::ai) fn content_length(&self) -> Option<u64> {
        self.0.content_length()
    }

    pub(in crate::ai) async fn body(self) -> Result<Vec<u8>, HubFailure> {
        self.0.bytes().await.map(|body| body.to_vec()).map_err(|failure| failure_of(&failure))
    }

    /// Le morceau suivant ; `None` à la fin.
    pub(in crate::ai) async fn chunk(&mut self) -> Result<Option<impl AsRef<[u8]>>, HubFailure> {
        self.0.chunk().await.map_err(|failure| failure_of(&failure))
    }
}

/// `snapshot_download` de la bibliothèque : les seuls fichiers `files` de `repo`, rangés dans `cache`. Rend le dossier
/// de la révision.
pub(in crate::ai) async fn snapshot(
    repo: &str,
    files: &[&str],
    endpoint: &str,
    token: Option<String>,
    cache: &Path,
    report: Arc<dyn Fn(u64, u64) + Send + Sync>,
) -> Result<PathBuf, HubFailure> {
    let agent = format!("alfred/{}; hf-hub/1.0.0", env!("CARGO_PKG_VERSION"));
    let mut builder = hf_hub::HFClient::builder().endpoint(endpoint).cache_dir(cache).user_agent(agent);
    // Sans jeton, la bibliothèque relirait elle-même les variables et le fichier : la même réponse.
    if let Some(token) = token {
        builder = builder.token(token);
    }
    let client = builder.build().map_err(|failure| library_failure(&failure))?;
    let (owner, name) = hf_hub::split_id(repo);
    client
        .model(owner, name)
        .snapshot_download()
        .allow_patterns(files.iter().map(|file| file.to_string()).collect::<Vec<_>>())
        .progress(hf_hub::progress::Progress::new(LibraryProgress { report, state: Default::default() }))
        .send()
        .await
        .map_err(|failure| library_failure(&failure))
}

fn library_failure(failure: &hf_hub::HFError) -> HubFailure {
    use hf_hub::HFError;
    match failure {
        HFError::AuthRequired { context } | HFError::Forbidden { context } | HFError::Http { context } | HFError::RateLimited { context, .. } => {
            status_of(reqwest::StatusCode::from_u16(context.status.as_u16()).unwrap_or(reqwest::StatusCode::BAD_GATEWAY))
        }
        HFError::RepoNotFound { .. } | HFError::RevisionNotFound { .. } | HFError::EntryNotFound { .. } => status_of(reqwest::StatusCode::NOT_FOUND),
        HFError::Io(failure) => HubFailure::Cache(failure.to_string()),
        HFError::CacheLockTimeout { .. } => HubFailure::Locked,
        other if crate::ai::model_files::certificate_refused(other) => HubFailure::Certificate(None),
        HFError::Request { source, .. } if source.is_timeout() => HubFailure::Timeout,
        HFError::Request { .. } => HubFailure::Unreachable,
        HFError::Xet { .. } => HubFailure::Interrupted,
        other => HubFailure::Other(other.to_string()),
    }
}

/// Avancement de la bibliothèque : par fichier (GET) et pour l’ensemble des fichiers Xet.
struct LibraryProgress {
    report: Arc<dyn Fn(u64, u64) + Send + Sync>,
    state: std::sync::Mutex<LibraryBytes>,
}

#[derive(Default)]
struct LibraryBytes {
    total: u64,
    xet: u64,
    files: std::collections::HashMap<String, u64>,
}

impl hf_hub::progress::ProgressHandler for LibraryProgress {
    fn on_progress(&self, event: &hf_hub::progress::ProgressEvent) {
        use hf_hub::progress::{DownloadEvent, ProgressEvent};
        let ProgressEvent::Download(event) = event else { return };
        let Ok(mut state) = self.state.lock() else { return };
        match event {
            DownloadEvent::Start { total_bytes, .. } => state.total = state.total.max(*total_bytes),
            DownloadEvent::Progress { files } => {
                for file in files {
                    state.files.insert(file.filename.clone(), file.bytes_completed);
                }
            }
            DownloadEvent::AggregateProgress { bytes_completed, .. } => state.xet = *bytes_completed,
            DownloadEvent::Complete => {
                state.xet = state.total;
                state.files.clear();
            }
        }
        let received = state.xet + state.files.values().sum::<u64>();
        let received = if state.total > 0 { received.min(state.total) } else { received };
        (self.report)(received, state.total.max(received));
    }
}
