//! Minimal QQS client connection over WebSocket or WebTransport.
//!
//! The relay uses a self-signed certificate in benchmarks and tests, so
//! certificate verification is disabled here. Never reuse this code outside
//! load tests.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use bytes::BytesMut;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use qqs_protocol::{
    ControlMessage, Frame, FrameDecoder, FrameLimits, Message, MsgType, Ping, decode_frame,
};
use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use wtransport::endpoint::ConnectOptions;
use wtransport::{ClientConfig, Connection, Endpoint, RecvStream, SendStream};

const INBOUND: usize = 4;
const READ_BUF: usize = 256 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a handshake answer may take before the run fails instead of hanging.
const EXPECT_TIMEOUT: Duration = Duration::from_secs(30);
/// The relay closes a connection that sends nothing for `transport.idle_timeout`
/// (45 s in the sample config); like the web client, ping after 15 s of silence.
const KEEPALIVE: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Transport {
    Ws,
    Wt,
}

/// Where and how to reach the relay.
#[derive(Debug, Clone)]
pub struct Target {
    pub transport: Transport,
    /// `name:port`: TCP for WebSocket, UDP for WebTransport.
    pub addr: String,
    /// TLS for WebSocket; WebTransport always has it.
    pub tls: bool,
    /// Sent as `Origin`, which a relay started with `--config` checks.
    pub origin: Option<String>,
    /// Caps the TCP receive buffer of WebSocket connections. Over loopback,
    /// Linux grows it to several MiB, enough to hide a slow receiver from the
    /// relay; `None` leaves the kernel's default, which a real network needs.
    pub recv_buffer: Option<u32>,
    /// Also ping this often, to time control frames through the room actor
    /// (`PING` is answered there); `None`: keepalive pings only.
    pub probe_every: Option<Duration>,
}

enum Writer {
    Ws(SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, WsMessage>),
    Wt {
        conn: Connection,
        control: SendStream,
        data: Option<SendStream>,
    },
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ws(_) => "Writer::Ws",
            Self::Wt { .. } => "Writer::Wt",
        })
    }
}

#[derive(Debug)]
pub struct Conn {
    writer: Writer,
    inbound: mpsc::Receiver<Frame>,
    last_sent: Instant,
    probe_every: Option<Duration>,
    last_probe: Instant,
    /// `PING` → `PONG` round trips, in ms.
    control_rtts: Vec<u32>,
}

impl Conn {
    pub async fn connect(target: &Target, limits: FrameLimits) -> anyhow::Result<Self> {
        let connecting = async {
            match target.transport {
                Transport::Ws => connect_ws(target, limits).await,
                Transport::Wt => connect_wt(target, limits).await,
            }
        };
        tokio::time::timeout(CONNECT_TIMEOUT, connecting)
            .await
            .context("relay did not answer the connection in time")?
    }

    pub async fn send(&mut self, frame: &Frame) -> anyhow::Result<()> {
        let bytes = frame.to_bytes();
        match &mut self.writer {
            Writer::Ws(sink) => sink.send(WsMessage::Binary(bytes)).await?,
            Writer::Wt {
                conn,
                control,
                data,
            } => {
                if frame.msg_type == MsgType::DataChunk {
                    if data.is_none() {
                        // One uni stream for the whole session, never FIN'd mid-session.
                        *data = Some(conn.open_uni().await?.await?);
                    }
                    if let Some(stream) = data.as_mut() {
                        stream.write_all(&bytes).await?;
                    }
                } else {
                    control.write_all(&bytes).await?;
                }
            }
        }
        self.last_sent = Instant::now();
        Ok(())
    }

    /// The next frame, or `None` once the connection is closed. Pings while
    /// waiting, so a receiver that only listens is not closed as idle.
    pub async fn recv(&mut self) -> Option<Frame> {
        loop {
            let keepalive = self.last_sent + KEEPALIVE;
            let ping_at = self
                .probe_every
                .map_or(keepalive, |every| keepalive.min(self.last_probe + every));
            tokio::select! {
                frame = self.inbound.recv() => {
                    if let Some(f) = &frame {
                        self.record_pong(f);
                    }
                    return frame;
                }
                () = tokio::time::sleep_until(ping_at.into()) => {
                    if self.ping().await.is_err() {
                        return None;
                    }
                }
            }
        }
    }

    async fn ping(&mut self) -> anyhow::Result<()> {
        self.last_probe = Instant::now();
        let ping = ControlMessage::Ping(Ping { ts: unix_ms() });
        self.send(&Frame::control(0, &ping)).await
    }

    fn record_pong(&mut self, frame: &Frame) {
        if let Ok(Message::Control(ControlMessage::Pong(pong))) = frame.message() {
            let rtt = unix_ms().saturating_sub(pong.ts);
            self.control_rtts
                .push(u32::try_from(rtt).unwrap_or(u32::MAX));
        }
    }

    /// Round trips of every `PING` answered so far, in ms.
    #[must_use]
    pub fn control_rtts(&self) -> &[u32] {
        &self.control_rtts
    }

    /// Waits at most `wait` for the next frame; `None` on timeout or close.
    pub async fn recv_within(&mut self, wait: Duration) -> Option<Frame> {
        tokio::time::timeout(wait, self.recv()).await.ok().flatten()
    }

    /// Receives frames until one of `msg_type` arrives.
    pub async fn expect(&mut self, msg_type: MsgType) -> anyhow::Result<Frame> {
        while let Some(f) = self.recv_within(EXPECT_TIMEOUT).await {
            if f.msg_type == msg_type {
                return Ok(f);
            }
            if f.msg_type == MsgType::Error {
                bail!("relay error: {}", String::from_utf8_lossy(&f.payload));
            }
        }
        bail!(
            "no {} before the connection closed or went quiet",
            msg_type.name().unwrap_or("?")
        )
    }
}

async fn connect_ws(target: &Target, limits: FrameLimits) -> anyhow::Result<Conn> {
    let scheme = if target.tls { "wss" } else { "ws" };
    let mut request = format!("{scheme}://{}/v1/ws", target.addr).into_client_request()?;
    let headers = request.headers_mut();
    headers.insert("Sec-WebSocket-Protocol", "qqs.v1".parse()?);
    if let Some(origin) = &target.origin {
        headers.insert("Origin", origin.parse()?);
    }
    let connector = Connector::Rustls(Arc::new(insecure_tls()?));
    let tcp = connect_tcp(target).await.context("tcp connect")?;
    let (ws, _) =
        tokio_tungstenite::client_async_tls_with_config(request, tcp, None, Some(connector))
            .await
            .context("websocket connect")?;
    let (sink, mut stream) = ws.split();
    let (tx, rx) = mpsc::channel(INBOUND);
    tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let WsMessage::Binary(bytes) = msg else {
                continue;
            };
            let Ok(frame) = decode_frame(&bytes, &limits) else {
                break;
            };
            if tx.send(frame).await.is_err() {
                break;
            }
        }
    });
    Ok(Conn {
        writer: Writer::Ws(sink),
        inbound: rx,
        last_sent: Instant::now(),
        probe_every: target.probe_every,
        last_probe: Instant::now(),
        control_rtts: Vec::new(),
    })
}

/// Tries each address the name resolves to, as `TcpStream::connect` does:
/// `localhost` gives `::1` first, which an IPv4-only relay refuses.
async fn connect_tcp(target: &Target) -> anyhow::Result<TcpStream> {
    let mut last_error = None;
    for addr in tokio::net::lookup_host(&target.addr).await? {
        match connect_tcp_to(addr, target.recv_buffer).await {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.map_or_else(
        || anyhow::anyhow!("relay address did not resolve"),
        Into::into,
    ))
}

async fn connect_tcp_to(addr: SocketAddr, recv_buffer: Option<u32>) -> std::io::Result<TcpStream> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    if let Some(size) = recv_buffer {
        // Before connecting, so the window offered in the handshake already fits it.
        socket.set_recv_buffer_size(size)?;
    }
    let tcp = socket.connect(addr).await?;
    tcp.set_nodelay(true)?;
    Ok(tcp)
}

async fn connect_wt(target: &Target, limits: FrameLimits) -> anyhow::Result<Conn> {
    let config = ClientConfig::builder()
        .with_bind_default()
        .with_no_cert_validation()
        .build();
    let mut options = ConnectOptions::builder(format!("https://{}/v1/wt", target.addr));
    if let Some(origin) = &target.origin {
        options = options.add_header("origin", origin);
    }
    let conn = Endpoint::client(config)?
        .connect(options)
        .await
        .context("webtransport connect")?;
    let (control, control_recv) = conn.open_bi().await?.await?;
    let (tx, rx) = mpsc::channel(INBOUND);
    tokio::spawn(read_frames(control_recv, tx.clone(), limits));
    let acceptor = conn.clone();
    tokio::spawn(async move {
        while let Ok(uni) = acceptor.accept_uni().await {
            tokio::spawn(read_frames(uni, tx.clone(), limits));
        }
    });
    Ok(Conn {
        writer: Writer::Wt {
            conn,
            control,
            data: None,
        },
        inbound: rx,
        last_sent: Instant::now(),
        probe_every: target.probe_every,
        last_probe: Instant::now(),
        control_rtts: Vec::new(),
    })
}

async fn read_frames(mut stream: RecvStream, tx: mpsc::Sender<Frame>, limits: FrameLimits) {
    let mut decoder = FrameDecoder::new(limits);
    let mut buf = BytesMut::with_capacity(READ_BUF);
    let mut tmp = vec![0u8; READ_BUF];
    while let Ok(Some(n)) = stream.read(&mut tmp).await {
        buf.extend_from_slice(&tmp[..n]);
        while let Ok(Some(frame)) = decoder.decode(&mut buf) {
            if tx.send(frame).await.is_err() {
                return;
            }
        }
    }
}

pub(crate) fn insecure_tls() -> anyhow::Result<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    Ok(
        rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify(provider)))
            .with_no_client_auth(),
    )
}

#[derive(Debug)]
struct NoVerify(Arc<CryptoProvider>);

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
