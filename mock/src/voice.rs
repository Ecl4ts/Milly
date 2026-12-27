//! A fake Discord voice server: the voice websocket and the UDP socket for the audio.

use std::net::SocketAddr;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use crate::PATIENCE;

pub const SSRC: u32 = 4321;
pub const SECRET_KEY: [u8; 32] = [7; 32];

/// Listens for voice connections.
pub struct VoiceServer {
    listener: TcpListener,
}

/// What the library sent over the voice websocket.
#[derive(Debug, PartialEq)]
pub enum VoiceMessage {
    Json(Value),
    /// The op code and the data.
    Binary(u8, Vec<u8>),
}

/// One connection of the library to the voice server.
pub struct VoiceConnection {
    socket: WebSocketStream<TcpStream>,
    udp: UdpSocket,
    /// The data of the IDENTIFY that [`handshake`](Self::handshake) got.
    pub identify: Value,
    /// The data of the SELECT_PROTOCOL that [`handshake`](Self::handshake) got.
    pub protocol: Value,
    /// Where the audio comes from.
    pub client: Option<SocketAddr>,
}

impl VoiceServer {
    pub async fn start() -> Self {
        Self { listener: TcpListener::bind("127.0.0.1:0").await.unwrap() }
    }

    /// The `endpoint` for a VOICE_SERVER_UPDATE.
    pub fn endpoint(&self) -> String {
        format!("ws://{}", self.listener.local_addr().unwrap())
    }

    /// Waits for the library to open the websocket.
    pub async fn accept(&self) -> VoiceConnection {
        let (stream, _) =
            timeout(PATIENCE, self.listener.accept()).await.expect("no voice connection").unwrap();
        let socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        VoiceConnection { socket, udp, identify: Value::Null, protocol: Value::Null, client: None }
    }

    /// Accepts a connection and completes the handshake with it.
    pub async fn session(&self, mode: &str, dave_version: u16) -> VoiceConnection {
        let mut connection = self.accept().await;
        connection.handshake(mode, dave_version).await;
        connection
    }
}

impl VoiceConnection {
    pub async fn send(&mut self, op: u8, data: Value) {
        self.send_json(json!({ "op": op, "d": data })).await;
    }

    /// Sends a whole payload, for example one with a sequence number.
    pub async fn send_json(&mut self, payload: Value) {
        self.socket.send(Frame::text(payload.to_string())).await.unwrap();
    }

    pub async fn send_binary(&mut self, seq: u16, op: u8, data: &[u8]) {
        let message = [&seq.to_be_bytes()[..], &[op], data].concat();
        self.socket.send(Frame::binary(message)).await.unwrap();
    }

    /// Everything from HELLO to the first SPEAKING. `mode` is the only encryption mode on offer.
    pub async fn handshake(&mut self, mode: &str, dave_version: u16) {
        self.send(8, json!({ "heartbeat_interval": 100 })).await;
        self.identify = self.expect_op(0).await;
        let address = self.udp.local_addr().unwrap();
        let modes = ["something_new", mode];
        let ready = json!({ "ssrc": SSRC, "ip": address.ip(), "port": address.port(), "modes": modes });
        self.send(2, ready).await;

        let request = self.packet().await;
        assert_eq!(request[..8], [&[0, 1, 0, 70], &SSRC.to_be_bytes()[..]].concat());
        let mut answer = [0; 74];
        answer[1] = 2;
        answer[8..19].copy_from_slice(b"203.0.113.9");
        answer[72..].copy_from_slice(&50_004_u16.to_be_bytes());
        self.udp.send_to(&answer, self.client.unwrap()).await.unwrap();

        self.protocol = self.expect_op(1).await;
        let session =
            json!({ "mode": mode, "secret_key": SECRET_KEY, "dave_protocol_version": dave_version });
        self.send(4, session).await;
        assert_eq!(self.expect_op(5).await["speaking"], 0);
    }

    /// The next message. Heartbeats are acknowledged and skipped. `None` means that the connection was
    /// closed.
    pub async fn next(&mut self) -> Option<VoiceMessage> {
        loop {
            match timeout(PATIENCE, self.socket.next()).await.expect("nothing was sent") {
                Some(Ok(Frame::Text(text))) => {
                    let payload: Value = serde_json::from_str(&text).expect("invalid JSON");
                    if payload["op"] != 3 {
                        return Some(VoiceMessage::Json(payload));
                    }
                    self.send(6, json!({ "t": payload["d"]["t"] })).await;
                }
                Some(Ok(Frame::Binary(data))) => {
                    return Some(VoiceMessage::Binary(data[0], data[1..].to_vec()));
                }
                Some(Ok(Frame::Close(_)) | Err(_)) | None => return None,
                Some(Ok(_)) => {}
            }
        }
    }

    /// The data of the next message, which must be JSON with this op code.
    pub async fn expect_op(&mut self, op: u8) -> Value {
        match self.next().await {
            Some(VoiceMessage::Json(mut payload)) if payload["op"] == op => payload["d"].take(),
            other => panic!("expected op {op}, not {other:?}"),
        }
    }

    /// The data of the next message, which must be binary with this op code.
    pub async fn expect_binary(&mut self, op: u8) -> Vec<u8> {
        match self.next().await {
            Some(VoiceMessage::Binary(got, data)) if got == op => data,
            other => panic!("expected binary op {op}, not {other:?}"),
        }
    }

    /// The next UDP packet.
    pub async fn packet(&mut self) -> Vec<u8> {
        let mut buffer = vec![0; 4096];
        let received = timeout(PATIENCE, self.udp.recv_from(&mut buffer)).await.expect("no UDP packet");
        let (length, client) = received.unwrap();
        self.client = Some(client);
        buffer.truncate(length);
        buffer
    }

    /// Waits for the library to close the connection and returns the close code, if there was one.
    pub async fn wait_closed(&mut self) -> Option<u16> {
        loop {
            match timeout(PATIENCE, self.socket.next()).await.expect("not closed") {
                Some(Ok(Frame::Close(frame))) => return frame.map(|f| f.code.into()),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return None,
            }
        }
    }

    pub async fn close(mut self, code: u16) {
        let _ = self.socket.close(Some(CloseFrame { code: code.into(), reason: "".into() })).await;
    }
}
