//! WebTransport transport (docs/design/03-wire-protocol.md, "Ánh xạ lên Transport"):
//! the client's first bidirectional stream carries control frames; `DATA_CHUNK`
//! travels on unidirectional streams. The relay's own data stream is opened
//! once and kept open for the whole session (never FIN mid-session: WebKit bug).

use bytes::BytesMut;
use qqs_protocol::{Frame, FrameDecoder, FrameLimits};
use tokio::sync::mpsc;
use wtransport::endpoint::IncomingSession;
use wtransport::endpoint::endpoint_side::Server;
use wtransport::{Endpoint, RecvStream};

use crate::outbound::Outgoing;
use crate::session::{self, INBOUND_CHANNEL, SessionConfig};

const READ_BUF: usize = 256 * 1024;

pub async fn serve(endpoint: Endpoint<Server>, cfg: SessionConfig, limits: FrameLimits) {
    loop {
        let incoming = endpoint.accept().await;
        let cfg = cfg.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(incoming, cfg, limits).await {
                tracing::debug!("wt session ended: {e:#}");
            }
        });
    }
}

async fn handle(
    incoming: IncomingSession,
    cfg: SessionConfig,
    limits: FrameLimits,
) -> anyhow::Result<()> {
    let request = incoming.await?;
    if request.path() != "/v1/wt" {
        request.not_found().await;
        return Ok(());
    }
    let conn = request.accept().await?;
    let (mut ctl_send, ctl_recv) = conn.accept_bi().await?;
    let (out, mut out_rx) = session::outbound(&cfg);
    let (in_tx, in_rx) = mpsc::channel(INBOUND_CHANNEL);

    let control_reader = tokio::spawn(read_frames(ctl_recv, in_tx.clone(), limits));
    let uni_acceptor = {
        let conn = conn.clone();
        let in_tx = in_tx.clone();
        tokio::spawn(async move {
            while let Ok(uni) = conn.accept_uni().await {
                tokio::spawn(read_frames(uni, in_tx.clone(), limits));
            }
        })
    };
    drop(in_tx);

    let writer = {
        let conn = conn.clone();
        tokio::spawn(async move {
            let mut data_stream = None;
            while let Some(item) = out_rx.next().await {
                let ok = match item {
                    Outgoing::Control(b) => ctl_send.write_all(&b).await.is_ok(),
                    Outgoing::Data(b) => {
                        if data_stream.is_none() {
                            match conn.open_uni().await {
                                Ok(opening) => data_stream = opening.await.ok(),
                                Err(_) => break,
                            }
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
        })
    };

    session::run(cfg, in_rx, out).await;
    control_reader.abort();
    uni_acceptor.abort();
    writer.abort();
    Ok(())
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
