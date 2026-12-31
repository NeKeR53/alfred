//! WebSocket : poignée de main, trames reçues et envoyées.

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::WebSocketStream;

/// Ce que la connexion donne à lire.
pub(in crate::accounts) enum Incoming {
    Text(String),
    Binary(Vec<u8>),
    /// Fermeture annoncée, avec son code et sa raison si le service les donne.
    Closed(Option<(u16, String)>),
    /// Trame de service (ping, pong).
    Other,
    Failed(String),
    Ended,
}

fn incoming(received: Option<Result<Message, Error>>) -> Incoming {
    match received {
        Some(Ok(Message::Text(text))) => Incoming::Text(text.as_str().to_string()),
        Some(Ok(Message::Binary(bytes))) => Incoming::Binary(bytes.to_vec()),
        Some(Ok(Message::Close(frame))) => Incoming::Closed(frame.map(|frame| (u16::from(frame.code), frame.reason.as_str().to_string()))),
        Some(Ok(_)) => Incoming::Other,
        Some(Err(error)) => Incoming::Failed(error.to_string()),
        None => Incoming::Ended,
    }
}

/// La clé d’une poignée de main (« Sec-WebSocket-Key »).
pub(in crate::accounts) fn new_key() -> String {
    generate_key()
}

/// La réponse « Sec-WebSocket-Accept » que le protocole attend pour cette clé.
pub(in crate::accounts) fn accept_for(key: &str) -> String {
    derive_accept_key(key.as_bytes())
}

pub(in crate::accounts) struct Socket<S>(WebSocketStream<S>);

/// Côté client d’une connexion HTTP déjà passée au protocole WebSocket ; `max` borne un message et une trame.
pub(in crate::accounts) async fn upgraded<S: AsyncRead + AsyncWrite + Unpin>(stream: S, max: usize) -> Socket<S> {
    let config = WebSocketConfig::default().max_message_size(Some(max)).max_frame_size(Some(max));
    Socket(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}

/// Pourquoi la poignée de main n’a pas abouti.
pub(in crate::accounts) enum HandshakeError {
    Address(String),
    Refused(String),
}

/// Fait la poignée de main sur une connexion ouverte, avec ce sous-protocole.
pub(in crate::accounts) async fn connect<S: AsyncRead + AsyncWrite + Unpin>(
    address: &str,
    protocol: &'static str,
    stream: S,
) -> Result<Socket<S>, HandshakeError> {
    let mut request = address.into_client_request().map_err(|error| HandshakeError::Address(error.to_string()))?;
    request.headers_mut().insert("Sec-WebSocket-Protocol", protocol.parse().expect("en-tête valide"));
    let (socket, _) = tokio_tungstenite::client_async(request, stream).await.map_err(|error| HandshakeError::Refused(error.to_string()))?;
    Ok(Socket(socket))
}

impl<S: AsyncRead + AsyncWrite + Unpin> Socket<S> {
    pub(in crate::accounts) async fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.0.send(Message::Binary(bytes.into())).await.map_err(|error| error.to_string())
    }

    pub(in crate::accounts) async fn receive(&mut self) -> Incoming {
        incoming(self.0.next().await)
    }

    pub(in crate::accounts) async fn close(&mut self) {
        let _ = self.0.close(None).await;
    }

    /// Lire et écrire en même temps.
    pub(in crate::accounts) fn split(self) -> (Writer<S>, Reader<S>) {
        let (writer, reader) = self.0.split();
        (Writer(writer), Reader(reader))
    }
}

pub(in crate::accounts) struct Reader<S>(SplitStream<WebSocketStream<S>>);

impl<S: AsyncRead + AsyncWrite + Unpin> Reader<S> {
    pub(in crate::accounts) async fn receive(&mut self) -> Incoming {
        incoming(self.0.next().await)
    }
}

pub(in crate::accounts) struct Writer<S>(SplitSink<WebSocketStream<S>, Message>);

impl<S: AsyncRead + AsyncWrite + Unpin> Writer<S> {
    pub(in crate::accounts) async fn send_text(&mut self, text: String) -> Result<(), String> {
        self.0.send(Message::text(text)).await.map_err(|error| error.to_string())
    }

    pub(in crate::accounts) async fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.0.send(Message::binary(bytes)).await.map_err(|error| error.to_string())
    }

    pub(in crate::accounts) async fn close(&mut self) {
        let _ = self.0.send(Message::Close(None)).await;
        let _ = self.0.close().await;
    }
}
