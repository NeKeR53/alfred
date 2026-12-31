//! Les requêtes HTTP des comptes : clients partagés, envoi et lecture des réponses.

use std::sync::OnceLock;

use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Version};
use tokio::io::{AsyncRead, AsyncWrite};
use url::Url;

use crate::accounts::clients::{
    follows_redirect, proxy_exemptions, FilePart, MultipartValue, Payload, Profile, CONNECT_TIMEOUT, DOWNLOAD_STALL,
    REQUEST_TIMEOUT,
};

/// Client HTTP partagé pour ce profil ; `insecure` accepte un certificat non vérifié.
///
/// Réseau d’entreprise : les certificats viennent du magasin du système (Trousseau, magasin de Windows), le proxy
/// des variables d’environnement puis des réglages du système (macOS, « Paramètres Internet » de Windows). Sous
/// Windows, un fichier PAC qui ne nomme qu’un proxy est suivi comme pour git (`git_network.rs`).
/// Le client HTTP n’a pas pu se construire, avec la raison de la bibliothèque.
pub(crate) struct BuildError(pub String);

pub(in crate::accounts) fn shared(insecure: bool, profile: Profile) -> Result<Http, BuildError> {
    client(insecure, profile).map(Http)
}

/// Le client partagé d’une requête ordinaire, certificats vérifiés, pour qui envoie lui-même.
pub fn shared_default() -> Result<reqwest::Client, BuildError> {
    client(false, Profile::Request)
}

fn client(insecure: bool, profile: Profile) -> Result<reqwest::Client, BuildError> {
    let build = || -> Result<reqwest::Client, BuildError> {
        let mut builder = reqwest::Client::builder()
            .danger_accept_invalid_certs(insecure)
            .user_agent(concat!("Alfred/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if follows_redirect(attempt.previous(), attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }));
        builder = match profile {
            Profile::Request => builder.timeout(REQUEST_TIMEOUT),
            Profile::Download => builder.connect_timeout(CONNECT_TIMEOUT).read_timeout(DOWNLOAD_STALL),
            // Une connexion qui passe en WebSocket sort du pool : HTTP/1.1 seulement, aucune limite de durée.
            Profile::Stream => builder.connect_timeout(CONNECT_TIMEOUT).http1_only(),
        };
        builder = windows_pac_proxy(builder);
        builder.build().map_err(|error| BuildError(error.to_string()))
    };
    // Chaque test a son propre exécuteur : un client partagé y garderait des connexions d’un exécuteur arrêté.
    if cfg!(test) {
        return build();
    }
    static SHARED: [[OnceLock<reqwest::Client>; 3]; 2] =
        [[OnceLock::new(), OnceLock::new(), OnceLock::new()], [OnceLock::new(), OnceLock::new(), OnceLock::new()]];
    let shared = &SHARED[usize::from(insecure)][profile as usize];
    if let Some(client) = shared.get() {
        return Ok(client.clone());
    }
    let client = build()?;
    Ok(shared.get_or_init(|| client).clone())
}

/// Sous Windows, le proxy d’un fichier PAC (`AutoConfigURL`) que reqwest ne lit pas, quand l’environnement et les
/// « Paramètres Internet » n’en donnent pas d’autre. Ailleurs, rien ne change (`system_proxy` est vide).
fn windows_pac_proxy(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    if crate::platform::git_network::env_proxy(|name| std::env::var(name).ok()) {
        return builder;
    }
    let system = crate::platform::git_network::system_proxy();
    let Some(pac) = system.pac_proxy.filter(|_| !system.enabled) else { return builder };
    let address = if pac.contains("://") { pac } else { format!("http://{pac}") };
    let Ok(proxy) = reqwest::Proxy::all(&address) else { return builder };
    let exempt = proxy_exemptions(system.bypass.as_deref());
    builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_string(&exempt)))
}

/// Un échec réseau : sa nature et la chaîne de ses causes, sans l’adresse (elle peut porter une clé d’API).
pub(crate) struct Failure {
    pub timeout: bool,
    pub connect: bool,
    /// Du message le plus général à la cause la plus profonde.
    pub chain: Vec<String>,
}

impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        let error = error.without_url();
        let mut cause: &dyn std::error::Error = &error;
        let mut chain = vec![cause.to_string()];
        while let Some(source) = cause.source() {
            chain.push(source.to_string());
            cause = source;
        }
        Self { timeout: error.is_timeout(), connect: error.is_connect(), chain }
    }
}

/// Un corps qui n’a pas pu être posé sur une requête.
pub(in crate::accounts) enum BodyError<'a> {
    Unreadable(&'a FilePart, std::io::Error),
    Mime(&'a FilePart),
}

/// Requête en préparation.
pub(in crate::accounts) struct Draft(reqwest::RequestBuilder);

/// Un client HTTP partagé.
pub(in crate::accounts) struct Http(reqwest::Client);

impl Http {
    pub fn draft(&self, method: Method, url: Url) -> Draft {
        Draft(self.0.request(method, url))
    }
}

impl Draft {
    pub fn http11(self) -> Self {
        Self(self.0.version(Version::HTTP_11))
    }

    /// Ajoute un en-tête.
    pub fn header(self, name: HeaderName, value: HeaderValue) -> Self {
        Self(self.0.header(name, value))
    }

    /// Pose ces en-têtes, à la place de ceux de même nom.
    pub fn headers(self, headers: HeaderMap) -> Self {
        Self(self.0.headers(headers))
    }

    /// Formulaire, avec son type.
    pub fn form(self, fields: &[(&str, &str)]) -> Self {
        Self(self.0.form(fields))
    }

    pub fn body(self, bytes: Vec<u8>) -> Self {
        Self(self.0.body(bytes))
    }

    /// Pose le corps. Rappelée à chaque essai : un corps lu en flux ne se relit pas.
    pub async fn payload(self, payload: &Payload) -> Result<Self, BodyError<'_>> {
        let request = self.0;
        Ok(Self(match payload {
            Payload::None => request,
            Payload::Bytes(bytes, _) => request.body(bytes.clone()),
            Payload::Form(pairs) => request.body(url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()),
            Payload::File(file) => request.body(file_body(file).await?),
            Payload::Multipart(parts) => {
                let mut form = reqwest::multipart::Form::new();
                for (name, value) in parts {
                    form = match value {
                        MultipartValue::Text(text) => form.text(name.clone(), text.clone()),
                        MultipartValue::File(file) => {
                            let part = reqwest::multipart::Part::stream_with_length(file_body(file).await?, file.size)
                                .file_name(file.name.clone())
                                .mime_str(&file.mime)
                                .map_err(|_| BodyError::Mime(file))?;
                            form.part(name.clone(), part)
                        }
                    };
                }
                request.multipart(form)
            }
        }))
    }

    pub async fn send(self) -> Result<Reply, Failure> {
        Ok(Reply(self.0.send().await?))
    }
}

/// Corps d’un fichier lu en flux, jamais chargé en mémoire.
async fn file_body(file: &FilePart) -> Result<reqwest::Body, BodyError<'_>> {
    let opened = tokio::fs::File::open(&file.path).await.map_err(|error| BodyError::Unreadable(file, error))?;
    Ok(reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::with_capacity(opened, 64 * 1024)))
}

/// Réponse reçue, corps non lu.
pub(crate) struct Reply(reqwest::Response);

impl Reply {
    pub fn status(&self) -> StatusCode {
        self.0.status()
    }

    pub fn headers(&self) -> &HeaderMap {
        self.0.headers()
    }

    pub fn url(&self) -> &Url {
        self.0.url()
    }

    pub fn content_length(&self) -> Option<u64> {
        self.0.content_length()
    }

    /// Le morceau suivant du corps ; `None` à la fin.
    pub async fn chunk(&mut self) -> Result<Option<impl AsRef<[u8]> + Send + use<>>, Failure> {
        Ok(self.0.chunk().await?)
    }

    pub async fn text(self) -> Result<String, Failure> {
        Ok(self.0.text().await?)
    }

    /// La connexion elle-même, après un changement de protocole.
    pub async fn upgrade(self) -> Result<impl AsyncRead + AsyncWrite + Unpin + Send + 'static, Failure> {
        Ok(self.0.upgrade().await?)
    }
}
