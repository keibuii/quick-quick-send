//! WebTransport transport (transport mapping in docs/design/03-wire-protocol.md):
//! the client's first bidirectional stream carries control frames; `DATA_CHUNK`
//! travels on unidirectional streams. The relay's own data stream is opened
//! once and kept open for the whole session (never FIN mid-session: WebKit bug).

use bytes::BytesMut;
use qqs_protocol::{Frame, FrameDecoder, FrameLimits};
use tokio::sync::mpsc;
use wtransport::endpoint::endpoint_side::Server;
use wtransport::endpoint::{IncomingSession, SessionRequest};
use wtransport::{Connection, Endpoint, RecvStream, SendStream};

use crate::origin::OriginPolicy;
use crate::outbound::{Outbound, OutboundRx, Outgoing};
use crate::quota::IpPrefix;
use crate::session::{self, HANDSHAKE_TIMEOUT, INBOUND_CHANNEL, SessionConfig};

const READ_BUF: usize = 256 * 1024;

/// Accepts sessions forever. With `origins`, sessions from other origins are
/// refused with 403.
pub async fn serve(
    endpoint: Endpoint<Server>,
    cfg: SessionConfig,
    limits: FrameLimits,
    origins: Option<OriginPolicy>,
) {
    loop {
        let incoming = endpoint.accept().await;
        let cfg = cfg.clone();
        let origins = origins.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(incoming, cfg, limits, origins).await {
                tracing::debug!("wt session ended: {e:#}");
            }
        });
    }
}

async fn handle(
    incoming: IncomingSession,
    cfg: SessionConfig,
    limits: FrameLimits,
    origins: Option<OriginPolicy>,
) -> anyhow::Result<()> {
    let Some(request) = admit(incoming.await?, origins.as_ref()).await else {
        return Ok(());
    };
    let client = IpPrefix::from(request.remote_address().ip());
    let Some(_permit) = cfg.quotas.connections.admit(client) else {
        request.too_many_requests().await;
        return Ok(());
    };
    let conn = request.accept().await?;
    let (ctl_send, ctl_recv) = tokio::time::timeout(HANDSHAKE_TIMEOUT, conn.accept_bi()).await??;
    let (out, out_rx) = session::outbound(&cfg);
    let (in_tx, in_rx) = mpsc::channel(INBOUND_CHANNEL);

    let control_reader = tokio::spawn(read_frames(ctl_recv, in_tx.clone(), limits));
    let uni_acceptor = tokio::spawn(accept_data_streams(conn.clone(), in_tx, limits));
    // A dead connection ends the session at once, even while it waits for a
    // room: the readers cannot see the end while their frame waits.
    let watcher = tokio::spawn(close_when_gone(conn.clone(), out.clone()));
    let writer = tokio::spawn(write_frames(conn, ctl_send, out_rx));

    session::run(cfg, client, in_rx, out).await;
    control_reader.abort();
    uni_acceptor.abort();
    watcher.abort();
    session::flush(writer).await;
    Ok(())
}

async fn close_when_gone(conn: Connection, out: Outbound) {
    conn.closed().await;
    out.close();
}

/// Refuses wrong paths (404) and, with `origins`, foreign origins (403).
async fn admit(request: SessionRequest, origins: Option<&OriginPolicy>) -> Option<SessionRequest> {
    if request.path() != "/v1/wt" {
        request.not_found().await;
        return None;
    }
    if let Some(policy) = origins
        && !request.origin().is_some_and(|o| policy.allows(o))
    {
        request.forbidden().await;
        return None;
    }
    Some(request)
}

/// Reads frames from every unidirectional stream the client opens.
async fn accept_data_streams(conn: Connection, tx: mpsc::Sender<Frame>, limits: FrameLimits) {
    while let Ok(uni) = conn.accept_uni().await {
        tokio::spawn(read_frames(uni, tx.clone(), limits));
    }
}

/// Control frames go on the control stream; data on one uni stream that is
/// opened on first use and never finished mid-session.
async fn write_frames(conn: Connection, mut ctl_send: SendStream, mut out_rx: OutboundRx) {
    let mut data_stream: Option<SendStream> = None;
    while let Some(item) = out_rx.next().await {
        let ok = match item {
            Outgoing::Control(b) => ctl_send.write_all(&b).await.is_ok(),
            Outgoing::Data(b) => {
                if data_stream.is_none() {
                    data_stream = open_data_stream(&conn).await;
                }
                let Some(stream) = data_stream.as_mut() else {
                    break;
                };
                let ok = stream.write_all(&b).await.is_ok();
                out_rx.written(b.len());
                ok
            }
        };
        if !ok {
            break;
        }
    }
}

async fn open_data_stream(conn: &Connection) -> Option<SendStream> {
    conn.open_uni().await.ok()?.await.ok()
}

async fn read_frames(mut stream: RecvStream, tx: mpsc::Sender<Frame>, limits: FrameLimits) {
    let mut decoder = FrameDecoder::new(limits);
    let mut buf = BytesMut::with_capacity(READ_BUF);
    let mut tmp = vec![0u8; READ_BUF];
    while let Ok(Some(n)) = stream.read(&mut tmp).await {
        buf.extend_from_slice(&tmp[..n]);
        loop {
            match decoder.decode(&mut buf) {
                Ok(Some(frame)) => {
                    if tx.send(frame).await.is_err() {
                        return;
                    }
                }
                Ok(None) => break,
                Err(_) => return,
            }
        }
    }
}
