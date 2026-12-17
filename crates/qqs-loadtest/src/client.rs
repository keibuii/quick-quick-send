//! Minimal QQS client connection over WebSocket or WebTransport.
//!
//! The relay uses a self-signed certificate in benchmarks, so certificate
//! verification is disabled here. Never reuse this code outside load tests.

use std::sync::Arc;

use anyhow::{Context, bail};
use bytes::BytesMut;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use qqs_protocol::{Frame, FrameDecoder, FrameLimits, MsgType, decode_frame};
use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use wtransport::{ClientConfig, Connection, Endpoint, RecvStream, SendStream};

const INBOUND: usize = 4;
const READ_BUF: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Transport {
    Ws,
    Wt,
}

enum Writer {
    Ws(SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, WsMessage>),
    Wt {
        conn: Connection,
        control: SendStream,
        data: Option<SendStream>,
    },
}

pub struct Conn {
    writer: Writer,
    inbound: mpsc::Receiver<Frame>,
}

impl Conn {
    /// `host` is `name:port`: TCP for WS, UDP for WT.
    pub async fn connect(
        transport: Transport,
        host: &str,
        limits: FrameLimits,
    ) -> anyhow::Result<Self> {
        match transport {
            Transport::Ws => connect_ws(host, limits).await,
            Transport::Wt => connect_wt(host, limits).await,
        }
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
        Ok(())
    }

    pub async fn recv(&mut self) -> Option<Frame> {
        self.inbound.recv().await
    }

    /// Receives frames until one of `msg_type` arrives.
    pub async fn expect(&mut self, msg_type: MsgType) -> anyhow::Result<Frame> {
        while let Some(f) = self.recv().await {
            if f.msg_type == msg_type {
                return Ok(f);
            }
            if f.msg_type == MsgType::Error {
                bail!("relay error: {}", String::from_utf8_lossy(&f.payload));
            }
        }
        bail!(
            "connection closed while waiting for {}",
            msg_type.name().unwrap_or("?")
        )
    }
}

async fn connect_ws(host: &str, limits: FrameLimits) -> anyhow::Result<Conn> {
    let mut request = format!("wss://{host}/v1/ws").into_client_request()?;
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", "qqs.v1".parse()?);
    let connector = Connector::Rustls(Arc::new(insecure_tls()?));
    let (ws, _) =
        tokio_tungstenite::connect_async_tls_with_config(request, None, true, Some(connector))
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
    })
}

async fn connect_wt(host: &str, limits: FrameLimits) -> anyhow::Result<Conn> {
    let config = ClientConfig::builder()
        .with_bind_default()
        .with_no_cert_validation()
        .build();
    let conn = Endpoint::client(config)?
        .connect(format!("https://{host}/v1/wt"))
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

fn insecure_tls() -> anyhow::Result<rustls::ClientConfig> {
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
