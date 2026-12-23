//! End-to-end scenarios (docs/plan/test-plan.md, multi-person rooms): the
//! relay as `--config` builds it, on a real socket, driven by the simulated
//! clients of `qqs-loadtest`. WebSocket only: WebTransport needs a QUIC
//! endpoint and is covered by `qqs-loadtest --transport wt` runs.

mod leaving;
mod limits;
mod liveness;
mod transfer;

use std::net::SocketAddr;

use qqs_loadtest::api::create_room;
use qqs_loadtest::client::{Conn, Target, Transport};
use qqs_loadtest::host::Host;
use qqs_loadtest::payload::FilePlan;
use qqs_loadtest::peer::{Joined, Seat, join};
use qqs_protocol::{DEFAULT_CONTROL_FRAME_MAX, FileId, FrameLimits, MsgType};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::Config;
use crate::{http, server};

const EXAMPLE: &str = include_str!("../../../../config/relay.example.toml");
const ORIGIN: &str = "https://quickquicksend.example.com";
/// Small chunks and queues, so a few MiB exercise lagging and resume.
const CHUNK: u32 = 64 * 1024;
const SMALL_FRAMES: [(&str, &str); 3] = [
    ("QQS_FRAME__CHUNK_SIZE_MIN", "16KiB"),
    ("QQS_FRAME__CHUNK_SIZE_MAX", "64KiB"),
    ("QQS_CAPACITY__PER_RECEIVER_QUEUE", "256KiB"),
];

/// What the kernels on both ends absorb before a slow receiver holds the relay
/// back. Left to grow, Linux grants a loopback connection several MiB on each
/// side, more than a test file, so no receiver would ever look slow (macOS
/// keeps them far smaller). Setting a size also stops the kernel growing it.
const SEND_BUFFER: u32 = 256 * 1024;
const RECV_BUFFER: u32 = 256 * 1024;

/// Accepted sockets inherit the listener's send buffer.
fn loopback_listener() -> tokio::net::TcpListener {
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    socket
        .set_send_buffer_size(SEND_BUFFER)
        .expect("send buffer");
    socket.bind(([127, 0, 0, 1], 0).into()).expect("bind");
    socket.listen(1024).expect("listen")
}

/// A relay listening on a loopback port.
struct Relay {
    addr: SocketAddr,
}

impl Relay {
    /// The example config with small frames, plus `overrides`.
    async fn start(overrides: &[(&str, &str)]) -> Self {
        let env = SMALL_FRAMES
            .iter()
            .chain(overrides)
            .map(|&(k, v)| (k.to_owned(), v.to_owned()));
        let config = Config::from_toml(EXAMPLE, env).expect("config");
        let app = http::router(server::build(&config).expect("app").http);
        let listener = loopback_listener();
        let addr = listener.local_addr().expect("addr");
        let service = app.into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(axum::serve(listener, service).into_future());
        Self { addr }
    }

    fn target(&self) -> Target {
        Target {
            transport: Transport::Ws,
            addr: self.addr.to_string(),
            tls: false,
            origin: Some(ORIGIN.into()),
            recv_buffer: Some(RECV_BUFFER),
            probe_every: None,
        }
    }

    async fn connect(&self) -> Conn {
        let limits = FrameLimits::new(CHUNK, DEFAULT_CONTROL_FRAME_MAX);
        Conn::connect(&self.target(), limits)
            .await
            .expect("connect")
    }

    /// One counter from `/metrics`.
    async fn metric(&self, name: &str) -> u64 {
        let mut tcp = tokio::net::TcpStream::connect(self.addr)
            .await
            .expect("connect");
        let request = format!("GET /metrics HTTP/1.0\r\nHost: {}\r\n\r\n", self.addr);
        tcp.write_all(request.as_bytes()).await.expect("write");
        let mut body = String::new();
        tcp.read_to_string(&mut body).await.expect("read");
        body.lines()
            .find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
            .unwrap_or_else(|| panic!("no {name} in /metrics"))
    }
}

/// A member that has joined and holds the file key.
struct Member {
    conn: Conn,
    seat: Seat,
    joined: Joined,
}

/// A room created over REST with `receivers` approved, subscribed members.
struct Room {
    host: Host,
    members: Vec<Member>,
}

impl Room {
    /// `seat`, then the file announced and its key given to every member.
    async fn open(relay: &Relay, receivers: usize, plan: FilePlan) -> Self {
        let mut room = Self::seat(relay, receivers, plan).await;
        let ids = room.member_ids();
        room.host
            .announce(&ids)
            .await
            .expect("announce")
            .expect("announce accepted");
        room.host.wrap_keys(&ids).await.expect("wrap keys");
        for member in &mut room.members {
            member.conn.expect(MsgType::KeyWrap).await.expect("key");
        }
        room
    }

    /// A room created over REST with `receivers` members joined and approved.
    async fn seat(relay: &Relay, receivers: usize, plan: FilePlan) -> Self {
        let created = create_room(&relay.target()).await.expect("create room");
        let mut conn = relay.connect().await;
        join(
            &mut conn,
            &Seat::host(&created.room_code, &created.host_token),
        )
        .await
        .expect("host joins");
        let mut host = Host::new(conn, plan);
        let mut members = Vec::new();
        for _ in 0..receivers {
            let seat = Seat::member(&created.room_code);
            let mut conn = relay.connect().await;
            let joined = join(&mut conn, &seat).await.expect("member joins");
            members.push(Member { conn, seat, joined });
        }
        host.admit(receivers).await.expect("admit");
        Self { host, members }
    }

    fn member_ids(&self) -> Vec<u32> {
        self.members.iter().map(|m| m.joined.peer_id).collect()
    }
}

fn plan(size: u64) -> FilePlan {
    FilePlan::new(FileId([0x42; 16]), size, CHUNK, true)
}
