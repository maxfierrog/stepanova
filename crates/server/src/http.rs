//! # HTTP Module
//!
//! The server on the network: envelopes on one route, each a sealed request
//! answered by a sealed response, and raw objects on another, read by hash
//! and written to their hash, refused if their bytes are not that object.
//! A device carries its token as a bearer token; objects are read and
//! written only for a device the server answers (401 otherwise). A request
//! comes from the server's own computer if it comes from a loopback
//! address, or from the very address it reached, as a connection from the
//! same host does. The service's work runs off the network's threads.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Bytes;
use axum::extract::ConnectInfo;
use axum::extract::DefaultBodyLimit;
use axum::extract::Path;
use axum::extract::State;
use axum::extract::connect_info::Connected;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::routing::get;
use axum::routing::post;
use axum::serve as answer;
use axum::serve::IncomingStream;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::hash::Hash;
use stepanova_core::wire::Again;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::OBJECTS;
use stepanova_core::wire::Response;
use tokio::net::TcpListener;
use tokio::task;

use crate::Caller;
use crate::Service;

/* API STRUCTURES */

/// The two ends of a connection: where the device is, and the server's
/// address it reached, if the system says.
#[derive(Clone, Copy, Debug)]
pub struct Link {
    local: Option<SocketAddr>,
    peer: SocketAddr,
}

/* IMPLEMENTATIONS */

impl Connected<IncomingStream<'_, TcpListener>> for Link {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Link {
            local: stream.io().local_addr().ok(),
            peer: *stream.remote_addr(),
        }
    }
}

impl Link {
    /// Whether it comes from the server's own computer.
    fn local(&self) -> bool {
        let ip = self.peer.ip();
        ip.is_loopback()
            || self
                .local
                .is_some_and(|local| local.ip() == ip)
    }
}

/// Serves `service` on `listener` until the process ends.
pub async fn serve(service: Arc<Service>, listener: TcpListener) -> Result<()> {
    let objects = format!("{OBJECTS}{{hash}}");
    let routes = Router::new()
        .route(MESSAGES, post(message))
        .route(&objects, get(fetch).put(store))
        .layer(DefaultBodyLimit::disable())
        .with_state(service)
        .into_make_service_with_connect_info::<Link>();
    answer(listener, routes).await?;
    Ok(())
}

/// Binds `address` for [`serve`].
pub async fn bind(address: SocketAddr) -> Result<TcpListener> {
    Ok(TcpListener::bind(address).await?)
}

/// Answers a sealed request with a sealed response.
async fn message(
    State(service): State<Arc<Service>>,
    ConnectInfo(link): ConnectInfo<Link>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Vec<u8>) {
    let Ok(Message::Request(request)) = open::<Message>(&body) else {
        return (StatusCode::BAD_REQUEST, Vec::new());
    };
    let caller = Caller {
        token: token(&headers),
        local: link.local(),
    };
    let answered =
        task::spawn_blocking(move || service.serve(request, &caller)).await;
    let response = answered
        .unwrap_or_else(|e| Response::refused(Again::Later, e.to_string()));
    (StatusCode::OK, seal(&Message::Response(response)))
}

/// Object `hash`, if the server holds it and answers the device.
async fn fetch(
    State(service): State<Arc<Service>>,
    Path(hash): Path<String>,
    headers: HeaderMap,
) -> Result<Vec<u8>, StatusCode> {
    let hash = Hash::parse(&hash).ok_or(StatusCode::BAD_REQUEST)?;
    let token = token(&headers);
    let allowed = service.allows(token.as_deref());
    if !allowed.unwrap_or(false) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let found = task::spawn_blocking(move || service.get(hash)).await;
    found
        .ok()
        .flatten()
        .ok_or(StatusCode::NOT_FOUND)
}

/// Stores the body as object `hash`, if it is that object and the server
/// answers the device.
async fn store(
    State(service): State<Arc<Service>>,
    Path(hash): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let Some(hash) = Hash::parse(&hash) else {
        return StatusCode::BAD_REQUEST;
    };
    let token = token(&headers);
    if !service
        .allows(token.as_deref())
        .unwrap_or(false)
    {
        return StatusCode::UNAUTHORIZED;
    }
    let stored = task::spawn_blocking(move || service.put(hash, &body)).await;
    match stored {
        Ok(Ok(())) => StatusCode::NO_CONTENT,
        Ok(Err(_)) => StatusCode::UNPROCESSABLE_ENTITY,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// The bearer token `headers` carry, if any.
fn token(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?;
    value
        .strip_prefix("Bearer ")
        .map(str::to_owned)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_link_is_local_from_loopback_or_from_the_address_it_reached() {
        let at = |text: &str| text.parse::<SocketAddr>().unwrap();
        let link = |peer, local| Link {
            local: Some(at(local)),
            peer: at(peer),
        };
        assert!(link("127.0.0.1:5000", "127.0.0.1:7830").local());
        let own = link("192.168.1.20:5000", "192.168.1.20:7830");
        assert!(own.local(), "the same host, by its own address");
        assert!(!link("192.168.1.31:5000", "192.168.1.20:7830").local());
        let tablet = link("10.11.99.1:5000", "10.11.99.2:7830");
        assert!(!tablet.local(), "the tablet, over USB");
    }
}
