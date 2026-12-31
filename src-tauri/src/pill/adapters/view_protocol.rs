//! Le protocole de la grande vue : la réponse de la pastille, en réponse HTTP de l’application.

use tauri::http::{HeaderValue, Response, StatusCode};

use crate::pill::viewer::Served;

pub(in crate::pill) fn response(served: Served) -> Response<Vec<u8>> {
    let mut response = Response::new(served.body);
    *response.status_mut() = StatusCode::from_u16(served.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in served.headers {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

/// Réponse du protocole de la grande vue ([`crate::pill::viewer::SCHEME`]).
pub(crate) fn shown_bytes(query: &str, range: Option<&str>) -> Response<Vec<u8>> {
    response(crate::pill::served(query, range))
}
