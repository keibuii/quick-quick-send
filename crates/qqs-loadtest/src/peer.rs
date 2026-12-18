//! `HELLO` + `JOIN_ROOM`, shared by the simulated owner and receivers.

use anyhow::bail;
use qqs_protocol::{
    ControlMessage, Frame, Hello, JoinRoom, Message, MsgType, PROTOCOL_VERSION, Role,
};

use crate::client::Conn;

/// How to take a seat in a room.
#[derive(Debug, Clone)]
pub struct Seat {
    pub room_code: String,
    pub role: Role,
    /// Required for the host.
    pub host_token: Option<String>,
    /// Set to reclaim an earlier seat after a disconnect.
    pub session_token: Option<String>,
}

impl Seat {
    #[must_use]
    pub fn host(room_code: &str, host_token: &str) -> Self {
        Self {
            room_code: room_code.into(),
            role: Role::Host,
            host_token: Some(host_token.into()),
            session_token: None,
        }
    }

    #[must_use]
    pub fn member(room_code: &str) -> Self {
        Self {
            room_code: room_code.into(),
            role: Role::Member,
            host_token: None,
            session_token: None,
        }
    }

    /// The same seat, claimed again with the token `ROOM_JOINED` gave.
    #[must_use]
    pub fn rejoin(&self, joined: &Joined) -> Self {
        Self {
            session_token: Some(joined.session_token.clone()),
            ..self.clone()
        }
    }
}

/// What `ROOM_JOINED` granted.
#[derive(Debug, Clone)]
pub struct Joined {
    pub peer_id: u32,
    pub session_token: String,
}

/// Greets the relay and joins; fails on any `ERROR` answer.
pub async fn join(conn: &mut Conn, seat: &Seat) -> anyhow::Result<Joined> {
    let hello = ControlMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        capabilities: vec![],
        client: Some("qqs-loadtest".into()),
        server: None,
    });
    conn.send(&Frame::control(0, &hello)).await?;
    conn.expect(MsgType::Hello).await?;
    let join = ControlMessage::JoinRoom(JoinRoom {
        room_code: seat.room_code.clone(),
        role: seat.role,
        device_name: "loadtest".into(),
        host_token: seat.host_token.clone(),
        invite_id: None,
        session_token: seat.session_token.clone(),
    });
    conn.send(&Frame::control(0, &join)).await?;
    let frame = conn.expect(MsgType::RoomJoined).await?;
    let Ok(Message::Control(ControlMessage::RoomJoined(joined))) = frame.message() else {
        bail!("bad ROOM_JOINED");
    };
    Ok(Joined {
        peer_id: joined.peer_id,
        session_token: joined.session_token,
    })
}
