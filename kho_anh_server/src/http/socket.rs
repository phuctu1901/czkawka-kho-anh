//! The smallest Socket.IO server the Immich app is content with (Engine.IO 4 over a websocket only). The app
//! keeps this connection open while it is in the foreground; without it, it reconnects in a loop. The server
//! greets with its version and pushes `AssetUploadReadyV2` after each stored upload, which is how the app marks
//! a photo as backed up without waiting for the next sync.

use std::{sync::Arc, time::Duration};

use axum::{
    Extension,
    extract::{
        RawQuery, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use log::debug;
use serde_json::json;
use tokio::{sync::broadcast::error::RecvError, time};

use super::auth::{Auth, query_value};
use crate::{db::Credential, error::ApiError, state::AppState, version};

const PING_INTERVAL: Duration = Duration::from_secs(25);
const PING_TIMEOUT: Duration = Duration::from_secs(20);
/// Engine.IO packet types.
const OPEN: char = '0';
const PING: &str = "2";
const PONG: &str = "3";
/// Engine.IO "message" followed by the Socket.IO packet type.
const CONNECT: &str = "40";
const DISCONNECT: &str = "41";
const EVENT: &str = "42";

pub(crate) async fn socket_io(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    RawQuery(query): RawQuery,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let wants_websocket = query_value(query.as_deref(), "transport") == Some("websocket");
    match upgrade {
        Ok(upgrade) if wants_websocket => upgrade
            .max_message_size(64 * 1024)
            .on_upgrade(move |socket| serve(socket, state, auth)),
        // Long polling is not offered; the apps ask for the websocket transport directly.
        _ => ApiError::bad_request("Transport unknown").into_response(),
    }
}

async fn serve(mut socket: WebSocket, state: Arc<AppState>, auth: Auth) {
    let session_id = match &auth.credential {
        Credential::Session(session) => session.device.session_id.clone(),
        Credential::ApiKey(key) => key.id.clone(),
    };
    state.socket_opened(&session_id);
    if let Err(error) = converse(&mut socket, &state).await {
        debug!("Websocket of {session_id} ended: {error}");
    }
    state.socket_closed(&session_id);
}

async fn send(socket: &mut WebSocket, text: impl Into<String>) -> Result<(), axum::Error> {
    socket.send(Message::Text(text.into().into())).await
}

async fn converse(socket: &mut WebSocket, state: &AppState) -> Result<(), axum::Error> {
    let handshake = json!({
        "sid": uuid::Uuid::new_v4().simple().to_string(),
        "upgrades": [],
        "pingInterval": PING_INTERVAL.as_millis() as u64,
        "pingTimeout": PING_TIMEOUT.as_millis() as u64,
        "maxPayload": 1_000_000,
    });
    send(socket, format!("{OPEN}{handshake}")).await?;

    let mut events = state.hub.subscribe();
    let mut shutdown = state.shutdown.clone();
    let mut ping = time::interval_at(time::Instant::now() + PING_INTERVAL, PING_INTERVAL);
    let mut awaiting_pong = false;
    let mut joined = false;
    loop {
        tokio::select! {
            _ = shutdown.changed() => return socket.send(Message::Close(None)).await,
            _ = ping.tick() => {
                if awaiting_pong {
                    return socket.send(Message::Close(None)).await;
                }
                awaiting_pong = true;
                send(socket, PING).await?;
            }
            event = events.recv() => match event {
                Ok(packet) if joined => send(socket, &*packet).await?,
                // Events before the namespace is joined, or missed under load, are caught up by the next sync.
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return Ok(()),
            },
            message = socket.next() => {
                let Some(message) = message else {
                    return Ok(());
                };
                match message? {
                    Message::Text(text) if text.as_str() == PONG => awaiting_pong = false,
                    Message::Text(text) if text.starts_with(DISCONNECT) => return Ok(()),
                    Message::Text(text) if text.starts_with(CONNECT) && !joined => {
                        joined = true;
                        let sid = json!({ "sid": uuid::Uuid::new_v4().simple().to_string() });
                        send(socket, format!("{CONNECT}{sid}")).await?;
                        let greeting = json!(["on_server_version", version::version_json()]);
                        send(socket, format!("{EVENT}{greeting}")).await?;
                    }
                    Message::Close(_) => return Ok(()),
                    // The app only listens; whatever else it says needs no answer.
                    _ => {}
                }
            }
        }
    }
}
