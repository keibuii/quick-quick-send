//! Router tests without sockets, plus one end-to-end WebSocket join.

use std::net::SocketAddr;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use qqs_protocol::{
    ControlMessage, ErrorCode, Frame, Hello, JoinRoom, Message, PROTOCOL_VERSION, Role,
    decode_frame,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

use super::router;
use crate::config::Config;
use crate::server;

const EXAMPLE: &str = include_str!("../../../../config/relay.example.toml");
const ORIGIN: &str = "https://quickquicksend.example.com";

fn config(overrides: &[(&str, &str)]) -> Config {
    let env = overrides.iter().map(|&(k, v)| (k.to_owned(), v.to_owned()));
    Config::from_toml(EXAMPLE, env).expect("config")
}

/// The network requests come from unless a test says otherwise.
const CLIENT: [u8; 4] = [203, 0, 113, 9];

fn app(config: &Config) -> Router {
    app_from(config, CLIENT)
}

/// The router as served, with every request coming from `peer`.
fn app_from(config: &Config, peer: [u8; 4]) -> Router {
    let router = router(server::build(config).expect("app").http);
    router.layer(MockConnectInfo(SocketAddr::from((peer, 40_000))))
}

async fn send(app: &Router, request: Request<Body>) -> Response {
    app.clone().oneshot(request).await.expect("infallible")
}

async fn json_body(response: Response) -> Value {
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json body")
}

fn post_room(origin: Option<&str>, body: &str) -> Request<Body> {
    let mut builder =
        Request::post("/api/v1/rooms").header(header::CONTENT_TYPE, "application/json");
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    builder.body(Body::from(body.to_owned())).expect("request")
}

fn get(path: &str, origin: Option<&str>) -> Request<Body> {
    let mut builder = Request::get(path);
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    builder.body(Body::empty()).expect("request")
}

#[tokio::test]
async fn healthz_is_public() {
    let response = send(&app(&config(&[])), get("/healthz", None)).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn limits_are_served_to_allowed_origins_with_cors() {
    let response = send(&app(&config(&[])), get("/api/v1/limits", Some(ORIGIN))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        ORIGIN
    );
    let body = json_body(response).await;
    assert_eq!(body["mode"], "normal");
    assert_eq!(body["chunk_size"], 1_048_576);
    assert_eq!(body["max_receivers"], 5);
    assert_eq!(body["idle_ttl_seconds"], 900);
    assert_eq!(body["disconnect_grace_seconds"], 600);
    assert_eq!(body["protocol_versions"], json!([PROTOCOL_VERSION]));
}

/// Browsers send no `Origin` on a GET to the page's own origin, which is how
/// the web app is deployed.
#[tokio::test]
async fn limits_are_served_to_the_relays_own_origin() {
    let response = send(&app(&config(&[])), get("/api/v1/limits", None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers();
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    assert_eq!(headers[header::VARY], "Origin");
}

#[tokio::test]
async fn foreign_origins_are_refused_and_only_reads_may_leave_it_out() {
    const EVIL: Option<&str> = Some("https://evil.example.com");
    let app = app(&config(&[]));
    let refused = [
        get("/api/v1/limits", EVIL),
        post_room(EVIL, "{}"),
        post_room(None, "{}"),
        get("/v1/ws", EVIL),
        get("/v1/ws", None),
    ];
    for request in refused {
        let response = send(&app, request).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(json_body(response).await["code"], "ORIGIN_NOT_ALLOWED");
    }
}

#[tokio::test]
async fn cors_preflight_is_answered() {
    let request = Request::builder()
        .method(Method::OPTIONS)
        .uri("/api/v1/rooms")
        .header(header::ORIGIN, ORIGIN)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Body::empty())
        .expect("request");
    let response = send(&app(&config(&[])), request).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_METHODS],
        "GET, POST"
    );
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        ORIGIN
    );
}

#[tokio::test]
async fn create_room_returns_code_token_and_endpoints() {
    let response = send(&app(&config(&[])), post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = json_body(response).await;
    let code = body["room_code"].as_str().expect("room_code");
    assert!(
        code.len() == 4 && code.bytes().all(|b| b.is_ascii_digit()),
        "{code}"
    );
    assert_eq!(body["host_token"].as_str().expect("host_token").len(), 43);
    assert!(
        body["expires_at"]
            .as_str()
            .expect("expires_at")
            .ends_with('Z')
    );
    assert_eq!(body["send_policy"], "host_and_members");
    assert_eq!(
        body["wt_mode"], "off",
        "WebTransport is deferred (ADR-0011)"
    );
    assert_eq!(body["endpoints"]["ws"], "wss://relay.example.com/v1/ws");
    assert!(body["endpoints"].get("wt").is_none(), "{body}");
    assert_eq!(body["limits"]["chunk_size"], 1_048_576);
}

#[tokio::test]
async fn create_room_honours_request_and_wt_mode() {
    let config = config(&[
        ("QQS_TRANSPORT__WT_MODE", "opt_in"),
        ("QQS_SERVER__WS_LISTEN", "0.0.0.0:8443"),
    ]);
    let body = r#"{"send_policy": "host_only", "shared_code": false, "device_name": "ignored"}"#;
    let response = send(&app(&config), post_room(Some(ORIGIN), body)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = json_body(response).await;
    assert_eq!(body["send_policy"], "host_only");
    assert_eq!(
        body["endpoints"]["ws"],
        "wss://relay.example.com:8443/v1/ws"
    );
    assert_eq!(body["wt_mode"], "opt_in");
    assert_eq!(body["endpoints"]["wt"], "https://relay.example.com/v1/wt");
}

#[tokio::test]
async fn create_room_rejects_bad_requests() {
    let app = app(&config(&[]));
    for (body, code) in [
        (r#"{"send_policy": "mesh"}"#, "POLICY_NOT_SUPPORTED"),
        (r#"{"send_policy": "everyone"}"#, "PROTOCOL_VIOLATION"),
        ("not json", "PROTOCOL_VIOLATION"),
    ] {
        let response = send(&app, post_room(Some(ORIGIN), body)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(json_body(response).await["code"], code, "{body}");
    }
}

#[tokio::test]
async fn full_relay_answers_server_busy_with_retry_after() {
    let app = app(&config(&[
        ("QQS_CAPACITY__MAX_ROOMS", "1"),
        ("QQS_CAPACITY__MAX_ACTIVE_TRANSFER_ROOMS", "1"),
    ]));
    let first = send(&app, post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let second = send(&app, post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(second.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(second.headers().contains_key(header::RETRY_AFTER));
    let body = json_body(second).await;
    assert_eq!(body["code"], "SERVER_BUSY");
    assert!(body["retry_after"].is_u64());
}

#[tokio::test]
async fn room_creation_is_rate_limited_per_network() {
    let app = app(&config(&[("QQS_PER_IP__ROOM_CREATE_RATE", "1/hour")]));
    let first = send(&app, post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let second = send(&app, post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(second.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(json_body(second).await["code"], "RATE_LIMITED");
}

fn check_seat(code: &str, body: &str) -> Request<Body> {
    Request::post(format!("/api/v1/rooms/{code}/seat"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, ORIGIN)
        .body(Body::from(body.to_owned()))
        .expect("request")
}

#[tokio::test]
async fn seat_check_tells_a_closed_room_from_a_lost_seat() {
    let app = app(&config(&[]));
    let created = json_body(send(&app, post_room(Some(ORIGIN), "{}")).await).await;
    let open = created["room_code"].as_str().expect("room_code");
    let closed = if open == "0000" { "0001" } else { "0000" };
    let token = r#"{"session_token": "c2Vzc2lvbg"}"#;
    for (code, seat) in [(open, "lost"), (closed, "closed")] {
        let response = send(&app, check_seat(code, token)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(json_body(response).await, json!({ "seat": seat }));
    }
    let response = send(&app, check_seat(open, "{}")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn seat_checks_are_rate_limited_like_joins() {
    let app = app(&config(&[("QQS_PER_IP__JOIN_RATE", "1/minute")]));
    let token = r#"{"session_token": "c2Vzc2lvbg"}"#;
    let first = send(&app, check_seat("0000", token)).await;
    assert_eq!(first.status(), StatusCode::OK);
    let second = send(&app, check_seat("0000", token)).await;
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn seat_checks_of_closed_rooms_count_as_failed_lookups() {
    let app = app(&config(&[("QQS_CAPACITY__FAILED_LOOKUP_RATE", "2/hour")]));
    let created = json_body(send(&app, post_room(Some(ORIGIN), "{}")).await).await;
    let open = created["room_code"].as_str().expect("room_code");
    let closed = if open == "0000" { "0001" } else { "0000" };
    let token = r#"{"session_token": "c2Vzc2lvbg"}"#;
    for code in [closed, open, closed] {
        let response = send(&app, check_seat(code, token)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = send(&app, check_seat(open, token)).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn open_rooms_are_capped_per_network() {
    let config = config(&[("QQS_PER_IP__MAX_OPEN_ROOMS", "1")]);
    let server = server::build(&config).expect("app");
    let from = |peer: [u8; 4]| {
        router(server.http.clone()).layer(MockConnectInfo(SocketAddr::from((peer, 40_000))))
    };
    let first = send(&from(CLIENT), post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let second = send(&from(CLIENT), post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json_body(second).await["code"], "IP_QUOTA_EXCEEDED");
    let elsewhere = send(&from([198, 51, 100, 7]), post_room(Some(ORIGIN), "{}")).await;
    assert_eq!(elsewhere.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn clients_behind_a_trusted_proxy_have_their_own_quota() {
    let config = config(&[
        ("QQS_PER_IP__MAX_OPEN_ROOMS", "1"),
        ("QQS_SERVER__TRUSTED_PROXIES", r#"["172.16.0.0/12"]"#),
        ("QQS_SERVER__TLS", "false"),
        ("QQS_SERVER__WS_LISTEN", "0.0.0.0:8480"),
        ("QQS_TRANSPORT__WT_MODE", "off"),
    ]);
    let app = app_from(&config, [172, 18, 0, 2]);
    let create = |client: &str| {
        let mut request = post_room(Some(ORIGIN), "{}");
        let client = client.parse().expect("header");
        request.headers_mut().insert("x-forwarded-for", client);
        send(&app, request)
    };
    let first = create("203.0.113.9").await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let endpoints = json_body(first).await["endpoints"].take();
    assert_eq!(endpoints, json!({ "ws": "wss://relay.example.com/v1/ws" }));
    let again = create("203.0.113.9").await;
    assert_eq!(again.status(), StatusCode::TOO_MANY_REQUESTS);
    let someone_else = create("198.51.100.7").await;
    assert_eq!(someone_else.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn metrics_are_only_served_to_allowed_networks() {
    let config = config(&[]);
    let inside = send(&app_from(&config, [10, 0, 3, 4]), get("/metrics", None)).await;
    assert_eq!(inside.status(), StatusCode::OK);
    let text = to_bytes(inside.into_body(), usize::MAX)
        .await
        .expect("body");
    let text = String::from_utf8(text.to_vec()).expect("utf-8");
    assert!(text.contains("\nqqs_rooms 0\n"), "{text}");
    // The example's 8 TB, for the alerts of deploy/docker/qqs.sh.
    assert!(
        text.contains("\nqqs_budget_monthly_limit_bytes 8000000000000\n"),
        "{text}"
    );

    let outside = send(&app_from(&config, [8, 8, 8, 8]), get("/metrics", None)).await;
    assert_eq!(outside.status(), StatusCode::NOT_FOUND);
}

/// `metrics_allow` is checked against the socket's own address: a proxy
/// forwards what clients claim, and a forwarded `127.0.0.1` proves nothing.
#[tokio::test]
async fn metrics_ignore_forwarded_addresses() {
    let config = config(&[
        ("QQS_SERVER__TRUSTED_PROXIES", r#"["172.16.0.0/12"]"#),
        ("QQS_SERVER__METRICS_ALLOW", r#"["127.0.0.1/32"]"#),
    ]);
    let mut request = get("/metrics", None);
    request
        .headers_mut()
        .insert("x-forwarded-for", "127.0.0.1".parse().expect("header"));
    let response = send(&app_from(&config, [172, 18, 0, 5]), request).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

/// Creates a room over REST, then joins it over a real WebSocket.
#[tokio::test]
async fn host_joins_created_room_only_with_its_token() {
    let config = config(&[]);
    let app = app(&config);
    let created = json_body(send(&app, post_room(Some(ORIGIN), "{}")).await).await;
    let code = created["room_code"].as_str().expect("room_code").to_owned();
    let token = created["host_token"]
        .as_str()
        .expect("host_token")
        .to_owned();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .into_future(),
    );

    let wrong = join_as_host(addr, &code, "AAAA").await;
    assert!(
        matches!(wrong, ControlMessage::Error(ref e) if e.code == ErrorCode::ProtocolViolation)
    );
    let right = join_as_host(addr, &code, &token).await;
    assert!(
        matches!(right, ControlMessage::RoomJoined(ref j)
            if j.peer_id == 1 && j.session_token.len() == 43),
        "{right:?}"
    );
}

/// Opens a WebSocket, sends `HELLO` + `JOIN_ROOM`, returns the answer to the join.
async fn join_as_host(addr: SocketAddr, code: &str, host_token: &str) -> ControlMessage {
    let mut request = format!("ws://{addr}/v1/ws")
        .into_client_request()
        .expect("request");
    request
        .headers_mut()
        .insert(header::ORIGIN, ORIGIN.parse().expect("origin"));
    request.headers_mut().insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        "qqs.v1".parse().expect("protocol"),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("connect");

    let hello = ControlMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        capabilities: vec!["ws".into()],
        client: Some("test".into()),
        server: None,
    });
    let join = ControlMessage::JoinRoom(JoinRoom {
        room_code: code.into(),
        role: Role::Host,
        device_name: "test".into(),
        host_token: Some(host_token.into()),
        invite_id: None,
        session_token: None,
    });
    for msg in [hello, join] {
        let bytes = Frame::control(0, &msg).to_bytes();
        ws.send(WsMessage::Binary(bytes)).await.expect("send");
    }
    let limits = qqs_protocol::FrameLimits::new(1 << 20, qqs_protocol::DEFAULT_CONTROL_FRAME_MAX);
    let mut answers = Vec::new();
    while answers.len() < 2 {
        let Some(Ok(WsMessage::Binary(bytes))) = ws.next().await else {
            panic!("connection closed after {answers:?}");
        };
        let frame = decode_frame(&bytes, &limits).expect("frame");
        let Ok(Message::Control(msg)) = frame.message() else {
            panic!("not a control message");
        };
        answers.push(msg);
    }
    answers.pop().expect("join answer")
}
