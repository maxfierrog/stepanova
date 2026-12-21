//! # HTTP Module
//!
//! The server on the network: envelopes on one route, each a sealed request
//! answered by a sealed response, and raw objects on another, read by hash
//! and written to their hash, refused if their bytes are not that object.
//! The service's work runs off the network's threads.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::routing::post;
use axum::serve as answer;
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

use crate::Service;

/* IMPLEMENTATIONS */

/// Serves `service` on `listener` until the process ends.
pub async fn serve(service: Arc<Service>, listener: TcpListener) -> Result<()> {
    let objects = format!("{OBJECTS}{{hash}}");
    let routes = Router::new()
        .route(MESSAGES, post(message))
        .route(&objects, get(fetch).put(store))
        .layer(DefaultBodyLimit::disable())
        .with_state(service);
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
    body: Bytes,
) -> (StatusCode, Vec<u8>) {
    let Ok(Message::Request(request)) = open::<Message>(&body) else {
        return (StatusCode::BAD_REQUEST, Vec::new());
    };
    let answered = task::spawn_blocking(move || service.handle(request)).await;
    let response = answered
        .unwrap_or_else(|e| Response::refused(Again::Later, e.to_string()));
    (StatusCode::OK, seal(&Message::Response(response)))
}

/// Object `hash`, if the server holds it.
async fn fetch(
    State(service): State<Arc<Service>>,
    Path(hash): Path<String>,
) -> Result<Vec<u8>, StatusCode> {
    let hash = Hash::parse(&hash).ok_or(StatusCode::BAD_REQUEST)?;
    let found = task::spawn_blocking(move || service.get(hash)).await;
    found
        .ok()
        .flatten()
        .ok_or(StatusCode::NOT_FOUND)
}

/// Stores the body as object `hash`, if it is that object.
async fn store(
    State(service): State<Arc<Service>>,
    Path(hash): Path<String>,
    body: Bytes,
) -> StatusCode {
    let Some(hash) = Hash::parse(&hash) else {
        return StatusCode::BAD_REQUEST;
    };
    let stored = task::spawn_blocking(move || service.put(hash, &body)).await;
    match stored {
        Ok(Ok(())) => StatusCode::NO_CONTENT,
        Ok(Err(_)) => StatusCode::UNPROCESSABLE_ENTITY,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
