//! Comptes d’un service qui ne parle pas HTTP : un broker MQTT (`mqtt://hote:1883`), joint par un outil en ligne de
//! commande du module (`mqttx`). Le client le déclare par `"schemes": ["mqtt", "mqtts", "ws", "wss"]` : ses comptes
//! ont alors une adresse de l’un de ces schémas, leurs identifiants restent au coffre, et Alfred ne fait jamais de
//! requête web vers eux.
//!
//! Le bouton Tester vérifie ce qu’il peut sans l’outil :
//! - `mqtt`, `mqtts`, `ws`, `wss` : une vraie connexion MQTT 3.1.1 (paquet CONNECT avec l’identifiant et le mot de
//!   passe du compte, réponse CONNACK lue), puis une déconnexion propre ; un refus d’identifiants se dit tel quel ;
//! - tout autre schéma : l’hôte et le port répondent (connexion TCP, ou TLS quand le schéma finit par `s`).

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;

use crate::kernel::error::{AppError, AppResult};

/// Délai de chaque test : connexion, poignée de main et réponse du broker.
const TIMEOUT: Duration = Duration::from_secs(8);

/// Schémas web : jamais ceux d’un compte d’outil.
const WEB: [&str; 2] = ["http", "https"];

/// Un schéma qu’un client peut déclarer : lettres minuscules, chiffres, `+`, `-`, `.`, commençant par une lettre,
/// ni `http` ni `https`.
pub fn valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
        && !WEB.contains(&scheme)
        && scheme.len() <= 32
}

/// Port par défaut d’un schéma connu.
fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "mqtt" | "tcp" => Some(1883),
        "mqtts" | "ssl" => Some(8883),
        "ws" => Some(8083),
        "wss" => Some(8084),
        _ => None,
    }
}

/// Chiffré : `mqtts`, `wss`, `ssl`, `tls`, ou un schéma qui finit par `+ssl` ou `+tls`.
pub fn encrypted(scheme: &str) -> bool {
    matches!(scheme, "mqtts" | "wss" | "ssl" | "tls") || scheme.ends_with("+ssl") || scheme.ends_with("+tls")
}

/// Adresse d’un compte d’outil : un des schémas déclarés, un hôte, ni identifiants, ni paramètres, ni ancre.
pub fn check_tool_url(text: &str, what: &str, schemes: &[String]) -> AppResult<Url> {
    let url = Url::parse(text.trim()).map_err(|_| AppError::new(format!("{what} n’est pas une adresse valide.")))?;
    if !schemes.iter().any(|scheme| scheme == url.scheme()) || url.host_str().is_none_or(str::is_empty) {
        return Err(AppError::new(format!(
            "{what} doit commencer par {} (par exemple {}://broker.exemple.fr:1883).",
            schemes.iter().map(|scheme| format!("{scheme}://")).collect::<Vec<_>>().join(", "),
            schemes.first().map(String::as_str).unwrap_or("mqtt")
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::new(format!("{what} ne doit pas contenir d’identifiants : ils vont dans le coffre.")));
    }
    if url.fragment().is_some() || url.query().is_some() {
        return Err(AppError::new(format!("{what} ne doit contenir ni paramètres ni ancre.")));
    }
    Ok(url)
}

/// Hôte, port et schéma d’une adresse de compte d’outil.
pub struct Endpoint {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn endpoint(url: &Url) -> AppResult<Endpoint> {
    let host = url.host_str().unwrap_or_default().trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port().or_else(|| default_port(url.scheme())).ok_or_else(|| {
        AppError::new(format!("Indiquer le port dans l’adresse ({}://{host}:<port>).", url.scheme()))
    })?;
    Ok(Endpoint { scheme: url.scheme().to_string(), host, port, path: url.path().to_string() })
}

/// Identifiants d’un compte d’outil, lus au coffre par l’appelant ; `None` pour un compte anonyme.
pub struct Login {
    pub username: String,
    pub password: String,
}

/// Résultat d’un test, de la forme de celui d’un compte web : `{ ok, status, message, reason }`.
fn outcome(ok: bool, message: impl Into<String>, reason: Option<&str>) -> Value {
    let message: String = message.into();
    json!({ "ok": ok, "status": null, "message": message, "reason": reason })
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// Teste un compte d’outil (voir l’en-tête du module). Un échec est un résultat, jamais une erreur.
pub async fn test(url: &Url, login: Option<&Login>, insecure: bool) -> Value {
    match tokio::time::timeout(TIMEOUT, run_test(url, login, insecure)).await {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => {
            let reason = error.detail.as_ref().and_then(|detail| detail["reason"].as_str()).unwrap_or("error").to_string();
            outcome(false, error.message, Some(&reason))
        }
        Err(_) => outcome(
            false,
            crate::kernel::i18n::fr(format!("Le service n’a pas répondu en {} s.", TIMEOUT.as_secs())),
            Some("timeout"),
        ),
    }
}

/// Vérifie seulement que l’hôte et le port répondent (parcours de configuration, avant d’envoyer un compte).
pub async fn reachable(url: &Url, insecure: bool) -> Value {
    let attempt = async {
        let target = endpoint(url)?;
        open(&target, insecure).await.map(|_| target)
    };
    match tokio::time::timeout(TIMEOUT, attempt).await {
        Ok(Ok(target)) => outcome(true, crate::kernel::i18n::fr(format!("{}:{} répond.", target.host, target.port)), None),
        Ok(Err(error)) => outcome(false, error.message, Some("unreachable")),
        Err(_) => outcome(false, crate::kernel::i18n::fr(format!("Le service n’a pas répondu en {} s.", TIMEOUT.as_secs())), Some("timeout")),
    }
}

async fn run_test(url: &Url, login: Option<&Login>, insecure: bool) -> AppResult<Value> {
    let target = endpoint(url)?;
    let stream = open(&target, insecure).await?;
    let mqtt = matches!(target.scheme.as_str(), "mqtt" | "mqtts" | "tcp" | "ssl");
    let websocket = matches!(target.scheme.as_str(), "ws" | "wss");
    let packet = connect_packet(&format!("alfred-test-{}", std::process::id()), login);
    let code = if mqtt {
        mqtt_over_stream(stream, &packet).await?
    } else if websocket {
        mqtt_over_websocket(stream, &target, &packet).await?
    } else {
        return Ok(outcome(true, crate::kernel::i18n::fr(format!("{}:{} répond.", target.host, target.port)), None));
    };
    Ok(connack_outcome(code))
}

fn connack_outcome(code: u8) -> Value {
    match code {
        0 => outcome(true, crate::kernel::i18n::fr("Le broker accepte la connexion."), None),
        4 => outcome(false, crate::kernel::i18n::fr("Le broker refuse l’identifiant ou le mot de passe."), Some("refused")),
        5 => outcome(false, crate::kernel::i18n::fr("Le broker refuse ce compte (non autorisé)."), Some("forbidden")),
        1 => outcome(false, crate::kernel::i18n::fr("Le broker n’accepte pas MQTT 3.1.1."), Some("error")),
        2 => outcome(false, crate::kernel::i18n::fr("Le broker refuse l’identifiant de client."), Some("error")),
        3 => outcome(false, crate::kernel::i18n::fr("Le broker est indisponible."), Some("error")),
        other => outcome(false, crate::kernel::i18n::fr(format!("Le broker répond par le code {other}.")), Some("error")),
    }
}

/// Connexion TCP, puis TLS si le schéma est chiffré.
async fn open(target: &Endpoint, insecure: bool) -> AppResult<Box<dyn Io>> {
    let tcp = TcpStream::connect((target.host.as_str(), target.port)).await.map_err(|error| {
        AppError::with_detail(
            crate::kernel::i18n::fr(format!("{}:{} ne répond pas : {error}", target.host, target.port)),
            json!({ "reason": "unreachable" }),
        )
    })?;
    if !encrypted(&target.scheme) {
        return Ok(Box::new(tcp));
    }
    let connector = tokio_rustls::TlsConnector::from(Arc::new(tls_config(insecure)));
    let name = rustls::pki_types::ServerName::try_from(target.host.clone())
        .map_err(|_| AppError::new(format!("Nom d’hôte invalide : « {} ».", target.host)))?;
    let tls = connector.connect(name, tcp).await.map_err(|error| {
        AppError::with_detail(
            crate::kernel::i18n::fr(format!("La connexion chiffrée avec {} a échoué : {error}", target.host)),
            json!({ "reason": "tls" }),
        )
    })?;
    Ok(Box::new(tls))
}

fn tls_config(insecure: bool) -> rustls::ClientConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("versions TLS par défaut");
    if insecure {
        return builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAll(provider)))
            .with_no_client_auth();
    }
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(cert);
    }
    builder.with_root_certificates(roots).with_no_client_auth()
}

/// Certificat accepté sans vérification : seulement pour un compte réglé ainsi (« certificat auto-signé »).
#[derive(Debug)]
struct AcceptAll(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAll {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

// --- MQTT 3.1.1 : CONNECT et CONNACK seulement -------------------------------------------------------------------

fn put_string(buffer: &mut Vec<u8>, text: &[u8]) {
    let length = text.len().min(u16::MAX as usize);
    buffer.extend_from_slice(&(length as u16).to_be_bytes());
    buffer.extend_from_slice(&text[..length]);
}

fn put_length(buffer: &mut Vec<u8>, mut length: usize) {
    loop {
        let mut byte = (length % 128) as u8;
        length /= 128;
        if length > 0 {
            byte |= 0x80;
        }
        buffer.push(byte);
        if length == 0 {
            break;
        }
    }
}

/// Paquet CONNECT : session propre, maintien 30 s, identifiant et mot de passe s’il y en a.
pub fn connect_packet(client_id: &str, login: Option<&Login>) -> Vec<u8> {
    let mut body = Vec::new();
    put_string(&mut body, b"MQTT");
    body.push(4); // MQTT 3.1.1
    let mut flags = 0x02u8;
    if let Some(login) = login {
        if !login.username.is_empty() {
            flags |= 0x80;
        }
        if !login.password.is_empty() {
            flags |= 0x40;
        }
    }
    body.push(flags);
    body.extend_from_slice(&30u16.to_be_bytes());
    put_string(&mut body, client_id.as_bytes());
    if let Some(login) = login {
        if !login.username.is_empty() {
            put_string(&mut body, login.username.as_bytes());
        }
        if !login.password.is_empty() {
            put_string(&mut body, login.password.as_bytes());
        }
    }
    let mut packet = vec![0x10];
    put_length(&mut packet, body.len());
    packet.extend_from_slice(&body);
    packet
}

const DISCONNECT: [u8; 2] = [0xE0, 0x00];

/// Code de retour d’un CONNACK (`20 02 <drapeaux> <code>`).
pub fn connack_code(bytes: &[u8]) -> AppResult<u8> {
    match bytes {
        [0x20, 0x02, _, code, ..] => Ok(*code),
        _ => Err(AppError::with_detail(
            crate::kernel::i18n::fr("Le service ne répond pas comme un broker MQTT."),
            json!({ "reason": "error" }),
        )),
    }
}

async fn mqtt_over_stream(mut stream: Box<dyn Io>, packet: &[u8]) -> AppResult<u8> {
    let io_error = |error: std::io::Error| {
        AppError::with_detail(crate::kernel::i18n::fr(format!("La connexion au broker a été coupée : {error}")), json!({ "reason": "error" }))
    };
    stream.write_all(packet).await.map_err(io_error)?;
    let mut reply = [0u8; 4];
    stream.read_exact(&mut reply).await.map_err(io_error)?;
    let code = connack_code(&reply)?;
    if code == 0 {
        let _ = stream.write_all(&DISCONNECT).await;
    }
    let _ = stream.shutdown().await;
    Ok(code)
}

async fn mqtt_over_websocket(stream: Box<dyn Io>, target: &Endpoint, packet: &[u8]) -> AppResult<u8> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message;
    let path = if target.path.is_empty() || target.path == "/" { "/mqtt" } else { target.path.as_str() };
    let host = if target.host.contains(':') { format!("[{}]", target.host) } else { target.host.clone() };
    let address = format!("{}://{host}:{}{path}", target.scheme, target.port);
    let mut request = address
        .as_str()
        .into_client_request()
        .map_err(|error| AppError::new(format!("Adresse WebSocket invalide : {error}")))?;
    request.headers_mut().insert("Sec-WebSocket-Protocol", "mqtt".parse().expect("en-tête valide"));
    let (mut socket, _) = tokio_tungstenite::client_async(request, stream).await.map_err(|error| {
        AppError::with_detail(
            crate::kernel::i18n::fr(format!("La poignée de main WebSocket a échoué : {error}")),
            json!({ "reason": "error" }),
        )
    })?;
    let cut = |error: tokio_tungstenite::tungstenite::Error| {
        AppError::with_detail(crate::kernel::i18n::fr(format!("La connexion au broker a été coupée : {error}")), json!({ "reason": "error" }))
    };
    socket.send(Message::Binary(packet.to_vec().into())).await.map_err(cut)?;
    let code = loop {
        match socket.next().await {
            Some(Ok(Message::Binary(bytes))) => break connack_code(&bytes)?,
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_) | Message::Text(_))) => continue,
            Some(Ok(Message::Close(_))) | None => {
                return Err(AppError::with_detail(
                    crate::kernel::i18n::fr("Le broker a fermé la connexion sans répondre."),
                    json!({ "reason": "error" }),
                ))
            }
            Some(Err(error)) => return Err(cut(error)),
        }
    };
    if code == 0 {
        let _ = socket.send(Message::Binary(DISCONNECT.to_vec().into())).await;
    }
    let _ = socket.close(None).await;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn schemes() -> Vec<String> {
        ["mqtt", "mqtts", "ws", "wss"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn une_adresse_de_broker_est_acceptee_selon_les_schemas_du_client() {
        assert!(check_tool_url("mqtt://broker.local:1883", "L’adresse", &schemes()).is_ok());
        assert!(check_tool_url("wss://broker.exemple.fr:8084/mqtt", "L’adresse", &schemes()).is_ok());
        for refused in ["https://broker.exemple.fr", "amqp://broker:5672", "mqtt://alice:secret@broker:1883", "mqtt://broker:1883?x=1", "mqtt://"] {
            assert!(check_tool_url(refused, "L’adresse", &schemes()).is_err(), "{refused}");
        }
        assert!(valid_scheme("mqtt") && valid_scheme("mqtt+ssl") && !valid_scheme("https") && !valid_scheme("MQTT") && !valid_scheme("1x"));
        let target = endpoint(&Url::parse("mqtts://broker.exemple.fr").unwrap()).unwrap();
        assert_eq!((target.host.as_str(), target.port), ("broker.exemple.fr", 8883));
        assert!(encrypted("mqtts") && encrypted("wss") && !encrypted("mqtt") && !encrypted("ws"));
    }

    #[test]
    fn le_paquet_connect_porte_l_identifiant_et_le_mot_de_passe() {
        let login = Login { username: "alice".into(), password: "secret".into() };
        let packet = connect_packet("c1", Some(&login));
        assert_eq!(packet[0], 0x10);
        assert_eq!(packet[1] as usize, packet.len() - 2);
        assert_eq!(&packet[2..8], b"\x00\x04MQTT");
        assert_eq!(packet[8], 4);
        assert_eq!(packet[9], 0x02 | 0x80 | 0x40);
        assert!(packet.ends_with(b"\x00\x05alice\x00\x06secret"));
        let anonymous = connect_packet("c1", None);
        assert_eq!(anonymous[9], 0x02);
        assert_eq!(connack_code(&[0x20, 0x02, 0, 4]).unwrap(), 4);
        assert!(connack_code(b"HTTP").is_err());
        let mut long = Vec::new();
        put_length(&mut long, 321);
        assert_eq!(long, vec![0xC1, 0x02]);
    }

    /// Faux broker : lit un CONNECT, rend le code donné si l’identifiant attendu est là, sinon 4.
    async fn fake_broker(expected: &'static [u8]) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 512];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let packet = &buffer[..read];
                let code = if packet.windows(expected.len()).any(|window| window == expected) { 0 } else { 4 };
                let _ = socket.write_all(&[0x20, 0x02, 0x00, code]).await;
            }
        });
        port
    }

    #[tokio::test]
    async fn le_test_d_un_compte_de_broker_dit_si_les_identifiants_sont_acceptes() {
        let port = fake_broker(b"\x00\x05alice\x00\x06secret").await;
        let url = Url::parse(&format!("mqtt://127.0.0.1:{port}")).unwrap();
        let good = Login { username: "alice".into(), password: "secret".into() };
        let result = test(&url, Some(&good), false).await;
        assert_eq!(result["ok"], json!(true), "{result}");
        let bad = Login { username: "alice".into(), password: "faux".into() };
        let result = test(&url, Some(&bad), false).await;
        assert_eq!((result["ok"].clone(), result["reason"].clone()), (json!(false), json!("refused")), "{result}");
        assert_eq!(reachable(&url, false).await["ok"], json!(true));
    }

    #[tokio::test]
    async fn un_broker_injoignable_est_un_resultat_pas_une_erreur() {
        // Un port tenu sans `listen` : personne n’y répond, et aucun autre test ne le reprend.
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = socket.local_addr().unwrap().port();
        let url = Url::parse(&format!("mqtt://127.0.0.1:{port}")).unwrap();
        let result = test(&url, None, false).await;
        assert_eq!((result["ok"].clone(), result["reason"].clone()), (json!(false), json!("unreachable")), "{result}");
    }
}
