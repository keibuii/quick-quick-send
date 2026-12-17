//! One certificate serves both listeners: rustls for TCP (HTTPS + WebSocket)
//! and a wtransport identity for UDP (HTTP/3 + WebTransport).

use std::path::Path;

use anyhow::Context;
use axum_server::tls_rustls::RustlsConfig;
use wtransport::Identity;

/// Self-signed certificates are short-lived: WebTransport's
/// `serverCertificateHashes` only accepts certificates valid for < 14 days.
const SELF_SIGNED_VALIDITY_DAYS: u32 = 13;

#[derive(Debug)]
pub struct Tls {
    pub rustls: RustlsConfig,
    pub identity: Identity,
}

impl Tls {
    pub async fn from_pem_files(cert: &Path, key: &Path) -> anyhow::Result<Self> {
        let rustls = RustlsConfig::from_pem_file(cert, key)
            .await
            .with_context(|| format!("TLS certificate {}", cert.display()))?;
        let identity = Identity::load_pemfiles(cert, key)
            .await
            .context("WebTransport identity")?;
        Ok(Self { rustls, identity })
    }

    /// For benchmarks and local development only.
    pub async fn self_signed(subject_alt_names: &[String]) -> anyhow::Result<Self> {
        let identity = Identity::self_signed_builder()
            .subject_alt_names(subject_alt_names)
            .from_now_utc()
            .validity_days(SELF_SIGNED_VALIDITY_DAYS)
            .build()
            .context("self-signed certificate")?;
        let cert = identity
            .certificate_chain()
            .as_slice()
            .first()
            .context("empty certificate chain")?;
        let rustls = RustlsConfig::from_der(
            vec![cert.der().to_vec()],
            identity.private_key().secret_der().to_vec(),
        )
        .await?;
        Ok(Self { rustls, identity })
    }
}
