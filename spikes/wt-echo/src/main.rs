//! Phase 0.3 spike: which browsers/devices can reach a Rust relay over
//! WebTransport (self-signed cert via `serverCertificateHashes`) and over the
//! WebSocket fallback, and how fast each goes on the LAN.
//!
//! Speaks real qqs-protocol frames: PING/PONG, FILE_ANNOUNCE → ACK,
//! DATA_CHUNK upload → FILE_VERIFIED, RESUME_REQUEST → DATA_CHUNK download.
//!
//! Ports: UDP 4433 (WebTransport), TCP 8443 (HTTPS page + wss), TCP 8080 (HTTP page, localhost only).

use std::collections::HashMap;
use std::io::Write as _;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use bytes::{Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use qqs_protocol::{
    ControlMessage, DataChunk, FileAnnounceAck, FileId, FileVerified, Frame, FrameDecoder,
    FrameLimits, Message, MsgType, Ping, decode_frame,
};
use tokio::sync::mpsc;
use wtransport::endpoint::IncomingSession;
use wtransport::{Endpoint, Identity, ServerConfig};

const WT_PORT: u16 = 4433;
/// Second endpoint, identical except for a larger per-stream receive window.
const WT_PORT_BIG_WINDOW: u16 = 4434;
const BIG_STREAM_WINDOW: u32 = 16 * 1024 * 1024;
const HTTPS_PORT: u16 = 8443;
const HTTP_PORT: u16 = 8080;
const CHUNK_SIZE: u32 = 1024 * 1024;
const LIMITS: FrameLimits = FrameLimits::new(CHUNK_SIZE, 64 * 1024);
const PAGE: &str = include_str!("page.html");

#[derive(Clone)]
struct AppState {
    page: Arc<String>,
    results: Arc<Mutex<std::fs::File>>,
    /// One shared 1 MiB "ciphertext + tag", cloned (not copied) into every download chunk.
    sealed: Bytes,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_target(true)
        .init();
    let lan_ip = std::env::args().nth(1).map(|s| s.parse()).transpose()?.or_else(lan_ip);
    let mut sans = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
    if let Some(ip) = lan_ip {
        sans.push(ip.to_string());
    }
    // serverCertificateHashes requires ECDSA and validity <= 14 days.
    let identity = Identity::self_signed_builder()
        .subject_alt_names(&sans)
        .from_now_utc()
        .validity_days(13)
        .build()
        .context("self-signed cert")?;
    let cert = &identity.certificate_chain().as_slice()[0];
    let hash: Vec<String> = cert.hash().as_ref().iter().map(u8::to_string).collect();
    let tls = axum_server::tls_rustls::RustlsConfig::from_der(
        vec![cert.der().to_vec()],
        identity.private_key().secret_der().to_vec(),
    )
    .await?;

    let state = AppState {
        page: Arc::new(
            PAGE.replace("__CERT_HASH__", &hash.join(","))
                .replace("__WT_PORT__", &WT_PORT.to_string())
                .replace("__CHUNK_SIZE__", &CHUNK_SIZE.to_string()),
        ),
        results: Arc::new(Mutex::new(
            std::fs::OpenOptions::new().create(true).append(true).open("results.jsonl")?,
        )),
        sealed: Bytes::from((0..CHUNK_SIZE + 16).map(|i| (i % 251) as u8).collect::<Vec<u8>>()),
    };

    let make_endpoint = |port: u16, stream_window: Option<u32>| {
        let mut transport = wtransport::config::QuicTransportConfig::default();
        if let Some(w) = stream_window {
            transport.stream_receive_window(w.into());
            transport.send_window(8 * u64::from(w));
        }
        Endpoint::server(
            ServerConfig::builder()
                .with_bind_default(port)
                .with_custom_transport(identity.clone_identity(), transport)
                .keep_alive_interval(Some(Duration::from_secs(3)))
                .build(),
        )
    };
    let wt = make_endpoint(WT_PORT, None)?;
    let wt_big = make_endpoint(WT_PORT_BIG_WINDOW, Some(BIG_STREAM_WINDOW))?;
    println!("WebTransport  udp/{WT_PORT_BIG_WINDOW}  (same, stream_receive_window = {BIG_STREAM_WINDOW} bytes)");

    let app = Router::new()
        .route("/", get(page))
        .route("/ws", get(ws_upgrade))
        .route("/report", post(report))
        .with_state(state.clone())
        .layer(axum::middleware::from_fn(log_request));

    println!("WebTransport  udp/{WT_PORT}  (cert valid 13 days, SANs: {})", sans.join(", "));
    println!("Mac:          http://localhost:{HTTP_PORT}/");
    match lan_ip {
        Some(ip) => println!("Phones (LAN): https://{ip}:{HTTPS_PORT}/   (accept the certificate warning)"),
        None => println!("Phones (LAN): no LAN IP found; pass it as the first argument"),
    }
    println!("Results are appended to results.jsonl\n");

    let https = axum_server::bind_rustls(SocketAddr::from(([0, 0, 0, 0], HTTPS_PORT)), tls)
        .serve(app.clone().into_make_service());
    let http = axum::serve(tokio::net::TcpListener::bind(("127.0.0.1", HTTP_PORT)).await?, app);
    tokio::select! {
        r = https => r.context("https")?,
        r = http => r.context("http")?,
        () = accept_wt(wt, state.clone(), "default-window") => {}
        () = accept_wt(wt_big, state, "big-window") => {}
    }
    Ok(())
}

async fn log_request(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let line = format!("{} {}", req.method(), req.uri().path());
    let res = next.run(req).await;
    println!("http {line} -> {}", res.status().as_u16());
    res
}

/// The interface address used for the default route (no packet is sent).
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

async fn page(State(s): State<AppState>) -> Html<String> {
    Html(s.page.as_str().to_owned())
}

async fn report(State(s): State<AppState>, body: String) -> impl IntoResponse {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else {
        return "bad json";
    };
    println!("REPORT {}", summarize(&v));
    if let Ok(mut f) = s.results.lock() {
        let _ = writeln!(f, "{v}");
    }
    "ok"
}

fn summarize(v: &serde_json::Value) -> String {
    let t = |k: &str| {
        let r = &v[k];
        if let Some(e) = r["error"].as_str() {
            format!("{k}: FAIL ({e})")
        } else {
            format!(
                "{k}: rtt {} ms, up {} Mbit/s, down {} Mbit/s",
                r["rtt_ms"], r["up_mbps"], r["down_mbps"]
            )
        }
    };
    format!("[{}] {} | {}", v["label"].as_str().unwrap_or("?"), t("wt"), t("ws"))
}

/// Per-connection protocol state shared by both transports.
#[derive(Default)]
struct Session {
    /// file_id -> (total_chunks, received)
    uploads: HashMap<FileId, (u32, u32)>,
}

enum Action {
    Reply(Frame),
    Download { file_id: FileId, chunks: u32 },
}

impl Session {
    fn handle(&mut self, frame: &Frame) -> Vec<Action> {
        let reply = |m: ControlMessage| Action::Reply(Frame::control(0, &m));
        match frame.message() {
            Ok(Message::Control(ControlMessage::Ping(p))) => {
                vec![reply(ControlMessage::Pong(Ping { ts: p.ts }))]
            }
            Ok(Message::Control(ControlMessage::FileAnnounce(a))) => {
                self.uploads.insert(a.file_id, (a.total_chunks, 0));
                vec![reply(ControlMessage::FileAnnounceAck(FileAnnounceAck {
                    file_id: a.file_id,
                    ok: true,
                    code: None,
                    message: None,
                }))]
            }
            Ok(Message::Control(ControlMessage::ResumeRequest(r))) => {
                let chunks = r.missing.iter().map(|[a, b]| b - a).sum();
                vec![Action::Download { file_id: r.file_id, chunks }]
            }
            Ok(Message::DataChunk(c)) => match self.uploads.get_mut(&c.file_id) {
                Some((total, got)) => {
                    *got += 1;
                    if *got == *total {
                        let file_id = c.file_id;
                        self.uploads.remove(&file_id);
                        vec![reply(ControlMessage::FileVerified(FileVerified { file_id, ok: true }))]
                    } else {
                        vec![]
                    }
                }
                None => vec![],
            },
            Ok(_) => vec![],
            Err(e) => {
                eprintln!("bad frame {:?}: {e}", frame.msg_type);
                vec![]
            }
        }
    }
}

fn chunk_frames(file_id: FileId, chunks: u32, sealed: &Bytes) -> impl Iterator<Item = Bytes> {
    let sealed = sealed.clone();
    (0..chunks).map(move |chunk_index| {
        Frame::data_chunk(0, &DataChunk { file_id, chunk_index, sealed: sealed.clone() }).to_bytes()
    })
}

// ---------------------------------------------------------------- WebSocket

async fn ws_upgrade(ws: WebSocketUpgrade, State(s): State<AppState>) -> impl IntoResponse {
    ws.protocols(["qqs.v1"])
        .max_message_size(2 * 1024 * 1024)
        .on_upgrade(move |socket| ws_session(socket, s))
}

async fn ws_session(socket: WebSocket, state: AppState) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Bytes>(16);
    let writer = tokio::spawn(async move {
        while let Some(b) = rx.recv().await {
            if sink.send(WsMessage::Binary(b)).await.is_err() {
                break;
            }
        }
    });
    let mut session = Session::default();
    while let Some(Ok(msg)) = stream.next().await {
        let WsMessage::Binary(bytes) = msg else { continue };
        let frame = match decode_frame(&bytes, &LIMITS) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("ws framing error: {e}");
                break;
            }
        };
        for action in session.handle(&frame) {
            match action {
                Action::Reply(f) => {
                    let _ = tx.send(f.to_bytes()).await;
                }
                Action::Download { file_id, chunks } => {
                    let tx = tx.clone();
                    let frames: Vec<Bytes> = chunk_frames(file_id, chunks, &state.sealed).collect();
                    tokio::spawn(async move {
                        for f in frames {
                            if tx.send(f).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        }
    }
    writer.abort();
}

// ------------------------------------------------------------- WebTransport

async fn accept_wt(
    endpoint: Endpoint<wtransport::endpoint::endpoint_side::Server>,
    state: AppState,
    name: &'static str,
) {
    loop {
        let incoming = endpoint.accept().await;
        let state = state.clone();
        tokio::spawn(async move {
            println!("[{name}] new wt connection");
            if let Err(e) = wt_session(incoming, state).await {
                eprintln!("wt session ended: {e:#}");
            }
        });
    }
}

async fn wt_session(incoming: IncomingSession, state: AppState) -> Result<()> {
    let request = incoming.await?;
    if request.path() != "/v1/wt" {
        request.not_found().await;
        return Ok(());
    }
    println!("wt session from origin {:?}, user-agent {:?}", request.origin(), request.user_agent());
    let conn = Arc::new(request.accept().await?);
    let started = std::time::Instant::now();
    let received = Arc::new(std::sync::atomic::AtomicU64::new(0));
    {
        let (conn, received) = (conn.clone(), received.clone());
        tokio::spawn(async move {
            let reason = conn.closed().await;
            println!(
                "wt CLOSED after {:.2}s, upload bytes received {}: {reason:?}",
                started.elapsed().as_secs_f64(),
                received.load(std::sync::atomic::Ordering::Relaxed)
            );
        });
    }
    let session = Arc::new(Mutex::new(Session::default()));

    let (mut ctl_send, mut ctl_recv) = conn.accept_bi().await?;
    let (tx, mut rx) = mpsc::channel::<Bytes>(16);
    tokio::spawn(async move {
        while let Some(b) = rx.recv().await {
            if ctl_send.write_all(&b).await.is_err() {
                break;
            }
        }
    });

    // Upload streams: every incoming uni stream carries DATA_CHUNK frames.
    {
        let (conn, session, tx) = (conn.clone(), session.clone(), tx.clone());
        tokio::spawn(async move {
            while let Ok(mut uni) = conn.accept_uni().await {
                let (session, tx, received) = (session.clone(), tx.clone(), received.clone());
                println!("wt uni stream accepted at {:.2}s", started.elapsed().as_secs_f64());
                tokio::spawn(async move {
                    let mut dec = FrameDecoder::new(LIMITS);
                    let mut buf = BytesMut::with_capacity(2 * CHUNK_SIZE as usize);
                    let mut tmp = vec![0u8; 256 * 1024];
                    let mut total: u64 = 0;
                    let mut next_mark: u64 = 0;
                    loop {
                        let n = match uni.read(&mut tmp).await {
                            Ok(Some(n)) => n,
                            Ok(None) => {
                                println!("wt uni stream finished, {total} bytes");
                                break;
                            }
                            Err(e) => {
                                println!("wt uni stream read error after {total} bytes: {e:?}");
                                break;
                            }
                        };
                        total += n as u64;
                        received.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
                        if total >= next_mark {
                            println!("wt uni +{:.2}s total {total} bytes (read {n})", started.elapsed().as_secs_f64());
                            next_mark += 4 * 1024 * 1024;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        loop {
                            let frame = match dec.decode(&mut buf) {
                                Ok(Some(f)) => f,
                                Ok(None) => break,
                                Err(e) => {
                                    println!("wt uni stream framing error: {e}");
                                    return;
                                }
                            };
                            let actions = session.lock().map(|mut s| s.handle(&frame)).unwrap_or_default();
                            for a in actions {
                                if let Action::Reply(f) = a {
                                    let _ = tx.send(f.to_bytes()).await;
                                }
                            }
                        }
                    }
                });
            }
        });
    }

    // Control stream.
    let mut dec = FrameDecoder::new(LIMITS);
    let mut buf = BytesMut::new();
    let mut tmp = vec![0u8; 64 * 1024];
    while let Some(n) = ctl_recv.read(&mut tmp).await? {
        buf.extend_from_slice(&tmp[..n]);
        while let Some(frame) = dec.decode(&mut buf)? {
            if frame.msg_type == MsgType::DataChunk {
                continue;
            }
            let actions = session.lock().map(|mut s| s.handle(&frame)).unwrap_or_default();
            for a in actions {
                match a {
                    Action::Reply(f) => {
                        let _ = tx.send(f.to_bytes()).await;
                    }
                    Action::Download { file_id, chunks } => {
                        let conn = conn.clone();
                        let frames: Vec<Bytes> = chunk_frames(file_id, chunks, &state.sealed).collect();
                        tokio::spawn(async move {
                            let result = async {
                                let mut uni = conn.open_uni().await?.await?;
                                for f in frames {
                                    uni.write_all(&f).await?;
                                }
                                uni.finish().await?;
                                anyhow::Ok(())
                            };
                            if let Err(e) = result.await {
                                eprintln!("wt download failed: {e:#}");
                            }
                        });
                    }
                }
            }
        }
    }
    Ok(())
}
