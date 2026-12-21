//! WebSocket transport: HTTP/1.1 Upgrade (RFC 6455), one frame per binary message.

use std::net::SocketAddr;

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use qqs_protocol::{FrameLimits, decode_frame};
use tokio::sync::mpsc;

use crate::http::ApiError;
use crate::outbound::Outgoing;
use crate::quota::{ConnectionPermit, IpPrefix};
use crate::session::{self, INBOUND_CHANNEL, SessionConfig};

#[derive(Debug, Clone)]
pub struct WsState {
    pub session: SessionConfig,
    pub frame_limits: FrameLimits,
}

pub async fn upgrade(
    ws: WebSocketUpgrade,
    State(state): State<WsState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    let client = IpPrefix::from(peer.ip());
    let Some(permit) = state.session.quotas.connections.admit(client) else {
        return ApiError::server_busy("Too many connections").into_response();
    };
    let max = state.frame_limits.chunk_size as usize + 1024;
    ws.protocols(["qqs.v1"])
        .max_message_size(max)
        .max_frame_size(max)
        .on_upgrade(move |socket| handle(socket, state, client, permit))
        .into_response()
}

/// Holds `_permit` until the connection ends.
async fn handle(socket: WebSocket, state: WsState, client: IpPrefix, _permit: ConnectionPermit) {
    let (mut sink, mut stream) = socket.split();
    let (out, mut out_rx) = session::outbound(&state.session);
    let (in_tx, in_rx) = mpsc::channel(INBOUND_CHANNEL);
    // Either half failing ends the session at once, even while it waits for
    // a room: the reader cannot see the socket end while its frame waits.
    let (writer_out, reader_out) = (out.clone(), out.clone());

    // A write to a peer that is gone fails: pinging finds a dead peer even
    // when nothing else is sent to it. Pongs do not count as activity, so
    // `idle_timeout` still closes clients that stopped sending.
    let ping_every = state.session.idle_timeout / 3;
    let writer = tokio::spawn(async move {
        let mut ping =
            tokio::time::interval_at(tokio::time::Instant::now() + ping_every, ping_every);
        loop {
            let item = tokio::select! {
                item = out_rx.next() => match item {
                    Some(item) => item,
                    None => break,
                },
                _ = ping.tick() => {
                    if sink.send(WsMessage::Ping(Bytes::new())).await.is_err() {
                        break;
                    }
                    continue;
                }
            };
            let (bytes, data_len) = match item {
                Outgoing::Control(b) => (b, None),
                Outgoing::Data(b) => {
                    let n = b.len();
                    (b, Some(n))
                }
            };
            if sink.send(WsMessage::Binary(bytes)).await.is_err() {
                break;
            }
            if let Some(n) = data_len {
                out_rx.written(n);
            }
        }
        writer_out.close();
    });

    let limits = state.frame_limits;
    let reader = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let WsMessage::Binary(bytes) = msg else {
                continue;
            };
            let Ok(frame) = decode_frame(&bytes, &limits) else {
                break;
            };
            if in_tx.send(frame).await.is_err() {
                break;
            }
        }
        reader_out.close();
    });

    session::run(state.session, client, in_rx, out).await;
    reader.abort();
    session::flush(writer).await;
}
