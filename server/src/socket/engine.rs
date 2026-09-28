//! engine.io 6 with the websocket transport only, as gallery configures it (`transports:
//! ['websocket']`, `cors: true`), and the socket.io client on top of each connection.

use std::{collections::HashMap, time::Duration};

use axum::{
    body::Body,
    extract::{
        FromRequestParts, Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, Method, Response, StatusCode, header},
    middleware::Next,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};

use super::{
    client,
    hub::Frame,
    packet::{self, ACK, BINARY_ACK, BINARY_EVENT, CONNECT, CONNECT_ERROR, DISCONNECT, EVENT, Packet},
};
use crate::{auth, state::AppState};

const PATH: &str = "/api/socket.io/";
const PING_INTERVAL: Duration = Duration::from_millis(25_000);
const PING_TIMEOUT: Duration = Duration::from_millis(20_000);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(45_000);
const MAX_PAYLOAD: usize = 1_000_000;

/// engine.io's error codes and messages.
#[derive(Clone, Copy)]
enum EngineError {
    UnknownTransport = 0,
    UnknownSid = 1,
    BadHandshakeMethod = 2,
    BadRequest = 3,
}

impl EngineError {
    fn message(self) -> &'static str {
        match self {
            Self::UnknownTransport => "Transport unknown",
            Self::UnknownSid => "Session ID unknown",
            Self::BadHandshakeMethod => "Bad handshake method",
            Self::BadRequest => "Bad request",
        }
    }
}

/// answers socket.io's requests before any of imora's own middleware, as socket.io intercepts
/// them before express.
pub async fn intercept(State(state): State<AppState>, request: Request, next: Next) -> Response<Body> {
    let url = request.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".into());
    if client::matches(&url) {
        return client::serve(request.method(), &url, request.headers());
    }
    if !url.starts_with(PATH) {
        return next.run(request).await;
    }
    handle(state, request, &url).await
}

/// `new URL(url).searchParams`, the last value of a repeated key wins.
fn query(url: &str) -> HashMap<String, String> {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or_default();
    let query = query.split('#').next().unwrap_or_default();
    url::form_urlencoded::parse(query.as_bytes()).into_owned().collect()
}

fn is_upgrade(headers: &HeaderMap) -> bool {
    let connection = headers.get(header::CONNECTION).and_then(|v| v.to_str().ok()).unwrap_or_default();
    headers.contains_key(header::UPGRADE)
        && connection.split(',').any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
}

/// node's `checkInvalidHeaderChar` for the origin header.
fn invalid_origin(headers: &HeaderMap) -> bool {
    headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.as_bytes().iter().any(|b| !(*b == b'\t' || (32..=126).contains(b) || *b >= 128)))
}

/// `verify`, in engine.io's order.
fn verify(
    state: &AppState,
    method: &Method,
    headers: &HeaderMap,
    query: &HashMap<String, String>,
    upgrade: bool,
) -> Result<(), EngineError> {
    if query.get("transport").map(String::as_str) != Some("websocket") {
        return Err(EngineError::UnknownTransport);
    }
    if invalid_origin(headers) {
        return Err(EngineError::BadRequest);
    }
    match query.get("sid").filter(|sid| !sid.is_empty()) {
        Some(sid) if !state.socket.has_engine(sid) => Err(EngineError::UnknownSid),
        Some(_) => Ok(()),
        None if method != Method::GET => Err(EngineError::BadHandshakeMethod),
        None if !upgrade => Err(EngineError::BadRequest),
        None => Ok(()),
    }
}

/// `abortRequest`: json with the cors header the middleware already set.
fn abort_request(error: EngineError) -> Response<Body> {
    Response::builder()
        .status(StatusCode::BAD_REQUEST)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "code": error as u8, "message": error.message() }).to_string()))
        .expect("abort response")
}

/// `abortUpgrade` and `ws`'s `abortHandshake`: a bare html answer that closes the connection.
fn abort_upgrade(status: StatusCode, message: &str, extra: Option<(&str, &str)>) -> Response<Body> {
    let mut response = Response::builder()
        .status(status)
        .header(header::CONNECTION, "close")
        .header(header::CONTENT_TYPE, "text/html")
        .header(header::CONTENT_LENGTH, message.len());
    if let Some((name, value)) = extra {
        response = response.header(name, value);
    }
    response.body(Body::from(message.to_string())).expect("abort response")
}

/// `ws`'s own checks of an upgrade request, after engine.io accepted it.
fn check_websocket(method: &Method, headers: &HeaderMap) -> Option<Response<Body>> {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if method != Method::GET {
        return Some(abort_upgrade(StatusCode::METHOD_NOT_ALLOWED, "Invalid HTTP method", None));
    }
    if !text("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        return Some(abort_upgrade(StatusCode::BAD_REQUEST, "Invalid Upgrade header", None));
    }
    let key_ok = text("sec-websocket-key").is_some_and(|key| {
        key.len() == 24
            && key.ends_with("==")
            && key[..22].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    });
    if !key_ok {
        return Some(abort_upgrade(StatusCode::BAD_REQUEST, "Missing or invalid Sec-WebSocket-Key header", None));
    }
    if text("sec-websocket-version") != Some("13") {
        return Some(abort_upgrade(
            StatusCode::BAD_REQUEST,
            "Missing or invalid Sec-WebSocket-Version header",
            Some(("Sec-WebSocket-Version", "13, 8")),
        ));
    }
    None
}

async fn handle(state: AppState, request: Request, url: &str) -> Response<Body> {
    let (mut parts, _) = request.into_parts();
    let query = query(url);
    let upgrade = is_upgrade(&parts.headers);

    if !upgrade && parts.method == Method::OPTIONS {
        return client::preflight(&parts.headers);
    }
    if let Err(error) = verify(&state, &parts.method, &parts.headers, &query, upgrade) {
        return if upgrade {
            abort_upgrade(StatusCode::BAD_REQUEST, error.message(), None)
        } else {
            abort_request(error)
        };
    }
    if !upgrade {
        // a known session asking over http is handed to its websocket transport, which never answers.
        std::future::pending::<()>().await;
    }
    if let Some(response) = check_websocket(&parts.method, &parts.headers) {
        return response;
    }
    let Ok(ws) = WebSocketUpgrade::from_request_parts(&mut parts, &state).await else {
        return abort_upgrade(StatusCode::BAD_REQUEST, "Bad Request", None);
    };

    // an upgrade of an existing session, or an engine.io 3 client, is dropped right after the handshake.
    let accepted = !query.contains_key("sid") && query.get("EIO").map(String::as_str) == Some("4");
    let handshake = Handshake { headers: parts.headers.clone(), url: url.to_string(), query };
    let mut response =
        ws.max_message_size(MAX_PAYLOAD).max_frame_size(MAX_PAYLOAD).on_upgrade(move |mut socket| async move {
            if accepted {
                Connection::run(state, socket, handshake).await;
            } else {
                let _ = socket.close().await;
            }
        });
    response.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".parse().expect("header value"));
    response
}

/// what socket.io records about the request that opened a connection.
struct Handshake {
    headers: HeaderMap,
    url: String,
    query: HashMap<String, String>,
}

impl Handshake {
    fn to_json(&self, auth: &Value) -> Value {
        let mut headers = serde_json::Map::new();
        for name in self.headers.keys() {
            let values: Vec<&str> = self.headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).collect();
            headers.insert(name.as_str().to_string(), Value::from(values.join(", ")));
        }
        let now = jiff::Timestamp::now();
        json!({
            "headers": headers,
            "time": now.strftime("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)").to_string(),
            "address": "",
            "xdomain": self.headers.contains_key(header::ORIGIN),
            "secure": false,
            "issued": now.as_millisecond(),
            "url": self.url,
            "query": self.query,
            "auth": auth,
        })
    }
}

/// `base64id.generateId`, 15 random bytes in url safe base64.
pub fn base64id() -> String {
    use base64::Engine;
    let bytes: [u8; 15] = rand::random();
    base64::engine::general_purpose::STANDARD.encode(bytes).replace('/', "_").replace('+', "-")
}

enum Flow {
    Continue,
    Close,
}

/// binary attachments still expected by a packet, `BinaryReconstructor`.
struct Reconstruction {
    packet: Packet,
    remaining: u32,
}

/// one engine.io connection and its socket on the main namespace.
struct Connection {
    state: AppState,
    handshake: Handshake,
    tx: mpsc::UnboundedSender<Frame>,
    sid: Option<String>,
    joined: bool,
    reconstruction: Option<Reconstruction>,
    outgoing: Vec<String>,
}

impl Connection {
    async fn run(state: AppState, socket: WebSocket, handshake: Handshake) {
        let engine_id = base64id();
        state.socket.add_engine(&engine_id);
        let (mut sink, mut stream) = socket.split();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut conn = Connection {
            state: state.clone(),
            handshake,
            tx,
            sid: None,
            joined: false,
            reconstruction: None,
            outgoing: vec![],
        };

        let open = json!({
            "sid": engine_id,
            "upgrades": [],
            "pingInterval": PING_INTERVAL.as_millis() as u64,
            "pingTimeout": PING_TIMEOUT.as_millis() as u64,
            "maxPayload": MAX_PAYLOAD,
        });
        let mut alive = sink.send(Message::Text(format!("0{}", packet::to_js_json(&open)).into())).await.is_ok();

        let started = Instant::now();
        let mut next_ping = started + PING_INTERVAL;
        let mut pong_deadline: Option<Instant> = None;

        while alive {
            let heartbeat = pong_deadline.unwrap_or(next_ping);
            let flow = tokio::select! {
                frame = rx.recv() => match frame {
                    Some(frame) => conn.on_frame(frame),
                    None => Flow::Close,
                },
                message = stream.next() => match message {
                    Some(Ok(Message::Text(text))) => conn.on_text(text.as_str(), &mut next_ping, &mut pong_deadline),
                    Some(Ok(Message::Binary(bytes))) => conn.on_binary(&bytes),
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => Flow::Continue,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => Flow::Close,
                },
                () = sleep_until(heartbeat) => {
                    if pong_deadline.is_some() {
                        tracing::debug!("websocket ping timeout");
                        Flow::Close
                    } else {
                        conn.outgoing.push("2".into());
                        pong_deadline = Some(Instant::now() + PING_TIMEOUT);
                        Flow::Continue
                    }
                },
                () = sleep_until(started + CONNECT_TIMEOUT), if !conn.joined => Flow::Close,
            };

            for text in conn.outgoing.drain(..) {
                if sink.send(Message::Text(text.into())).await.is_err() {
                    alive = false;
                    break;
                }
            }
            if matches!(flow, Flow::Close) {
                break;
            }
        }

        if let Some(sid) = conn.sid.take() {
            tracing::info!("Websocket Disconnect: {sid}");
            state.socket.hub.remove(&sid);
        }
        state.socket.remove_engine(&engine_id);
        let _ = sink.send(Message::Close(None)).await;
    }

    fn write(&mut self, packet: &str) {
        self.outgoing.push(format!("4{packet}"));
    }

    fn on_frame(&mut self, frame: Frame) -> Flow {
        match frame {
            Frame::Packet(packet) => {
                if self.sid.is_some() {
                    self.write(&packet);
                }
                Flow::Continue
            }
            Frame::Disconnect { sid, close } => {
                if self.sid.as_deref() != Some(&sid) {
                    return Flow::Continue;
                }
                self.write(&Packet::new(DISCONNECT, None).encode());
                self.state.socket.hub.remove(&sid);
                self.sid = None;
                if close { Flow::Close } else { Flow::Continue }
            }
            Frame::Drop => Flow::Close,
        }
    }

    /// engine.io's `decodePacket` and `onPacket`.
    fn on_text(&mut self, text: &str, next_ping: &mut Instant, pong_deadline: &mut Option<Instant>) -> Flow {
        let mut chars = text.chars();
        match chars.next() {
            Some('3') => {
                *pong_deadline = None;
                *next_ping = Instant::now() + PING_INTERVAL;
                Flow::Continue
            }
            Some('4') if text.len() > 1 => self.on_message(&text[1..]),
            // a message without data, a close, a ping from the client or an unknown type all close.
            Some('4' | '1' | '2') | None => Flow::Close,
            Some('b') => {
                use base64::Engine;
                match base64::engine::general_purpose::STANDARD.decode(&text[1..]) {
                    Ok(bytes) => self.on_binary(&bytes),
                    Err(_) => Flow::Close,
                }
            }
            Some('0' | '5' | '6') => Flow::Continue,
            Some(_) => Flow::Close,
        }
    }

    fn on_binary(&mut self, _bytes: &[u8]) -> Flow {
        let Some(reconstruction) = self.reconstruction.as_mut() else {
            return Flow::Close;
        };
        reconstruction.remaining -= 1;
        if reconstruction.remaining == 0 {
            let packet = self.reconstruction.take().expect("reconstruction").packet;
            return self.on_decoded(packet);
        }
        Flow::Continue
    }

    /// the socket.io decoder, `Decoder#add` with a string.
    fn on_message(&mut self, text: &str) -> Flow {
        if self.reconstruction.is_some() {
            return Flow::Close;
        }
        let Ok(mut packet) = packet::decode(text) else {
            return Flow::Close;
        };
        if packet.kind == BINARY_EVENT || packet.kind == BINARY_ACK {
            packet.kind = if packet.kind == BINARY_EVENT { EVENT } else { ACK };
            let attachments = packet.attachments.unwrap_or(0);
            if attachments > 0 {
                self.reconstruction = Some(Reconstruction { packet, remaining: attachments });
                return Flow::Continue;
            }
        }
        self.on_decoded(packet)
    }

    /// `Client#ondecoded`: only the main namespace exists.
    fn on_decoded(&mut self, packet: Packet) -> Flow {
        let socket = if packet.nsp == "/" { self.sid.clone() } else { None };
        match (socket, packet.kind) {
            (None, CONNECT) => {
                self.connect(packet);
                Flow::Continue
            }
            (Some(sid), kind) if kind != CONNECT && kind != CONNECT_ERROR => {
                match kind {
                    ACK => {
                        self.state.socket.hub.ack(&sid, packet.id.unwrap_or(f64::NAN), packet.data.unwrap_or_default())
                    }
                    DISCONNECT => {
                        tracing::info!("Websocket Disconnect: {sid}");
                        self.state.socket.hub.remove(&sid);
                        self.sid = None;
                    }
                    // gallery listens to no client event.
                    _ => {}
                }
                Flow::Continue
            }
            _ => Flow::Close,
        }
    }

    /// `Client#connect`, then `handleConnection` authenticates the new socket.
    fn connect(&mut self, packet: Packet) {
        if packet.nsp != "/" {
            let mut error = Packet::new(CONNECT_ERROR, Some(json!({ "message": "Invalid namespace" })));
            error.nsp = packet.nsp;
            self.write(&error.encode());
            return;
        }

        let sid = base64id();
        let auth = packet.data.unwrap_or_else(|| json!({}));
        self.state.socket.hub.add(&sid, self.tx.clone(), self.handshake.to_json(&auth));
        self.write(&Packet::new(CONNECT, Some(json!({ "sid": sid }))).encode());
        self.sid = Some(sid.clone());
        self.joined = true;

        // `MaintenanceWebsocketRepository.handleConnection`: the maintenance cookie picks the room.
        if let Some(worker) = &self.state.maintenance {
            let token = axum_extra::extract::CookieJar::from_headers(&self.handshake.headers)
                .get(crate::auth::cookies::MAINTENANCE_TOKEN)
                .map(|cookie| cookie.value().to_string());
            let room = if worker.is_authenticated(token.as_deref()) { "private" } else { "public" };
            self.state.socket.hub.join(&sid, room);
            tracing::info!("Websocket Connect:    {sid} ({room})");
            return;
        }
        tracing::info!("Websocket Connect:    {sid}");

        let (state, headers, tx) = (self.state.clone(), self.handshake.headers.clone(), self.tx.clone());
        tokio::spawn(async move {
            match auth::authenticate_socket(&headers, &state).await {
                Ok(auth) => {
                    let user = auth.user.id.to_string();
                    state.socket.hub.join(&sid, &user);
                    if let Some(session) = &auth.session {
                        state.socket.hub.join(&sid, &session.id.to_string());
                    }
                    match super::events::websocket_connect(&state, auth.user.id).await {
                        Ok(()) => return,
                        Err(error) => tracing::error!("Websocket connection error: {error}"),
                    }
                }
                Err(error) => tracing::error!("Websocket connection error: {}", error.message),
            }
            let unauthorized = packet::event("error", vec![Value::from("unauthorized")]);
            let _ = tx.send(Frame::Packet(unauthorized.encode()));
            let _ = tx.send(Frame::Disconnect { sid, close: false });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_queries_like_url_search_params() {
        let q = query("/api/socket.io/?EIO=4&transport=polling&transport=websocket&x=a+b%20c");
        assert_eq!(q.get("transport").map(String::as_str), Some("websocket"));
        assert_eq!(q.get("x").map(String::as_str), Some("a b c"));
        assert!(query("/api/socket.io/").is_empty());
    }

    #[test]
    fn generates_base64_ids() {
        let id = base64id();
        assert_eq!(id.len(), 20);
        assert!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }
}
