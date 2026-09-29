//! membership in gallery's socket.io cluster, `@socket.io/redis-adapter` 8 over gallery's redis,
//! so events sent by gallery reach imora's sockets and the other way around.

use std::{sync::Arc, time::Duration};

use futures_util::StreamExt;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use super::{hub::Hub, packet::Packet};

const CHANNEL: &str = "socket.io#/#";
const REQUEST_CHANNEL: &str = "socket.io-request#/#";
const RESPONSE_CHANNEL: &str = "socket.io-response#/#";

/// the adapter's `RequestType`.
mod request {
    pub const SOCKETS: u64 = 0;
    pub const ALL_ROOMS: u64 = 1;
    pub const REMOTE_JOIN: u64 = 2;
    pub const REMOTE_LEAVE: u64 = 3;
    pub const REMOTE_DISCONNECT: u64 = 4;
    pub const REMOTE_FETCH: u64 = 5;
    pub const SERVER_SIDE_EMIT: u64 = 6;
    pub const BROADCAST: u64 = 7;
    pub const BROADCAST_CLIENT_COUNT: u64 = 8;
    pub const BROADCAST_ACK: u64 = 9;
}

pub struct Cluster {
    uid: String,
    publish: mpsc::UnboundedSender<(String, Vec<u8>)>,
}

/// `uid2(6)`.
fn uid() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let bytes: [u8; 6] = rand::random();
    bytes.iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect()
}

impl Cluster {
    pub fn start(info: redis::ConnectionInfo, hub: Arc<Hub>, events: super::ServerEvents) -> anyhow::Result<Self> {
        let client = redis::Client::open(info)?;
        let uid = uid();
        let (publish, queue) = mpsc::unbounded_channel();
        tokio::spawn(publisher(client.clone(), queue));
        let node = Node { uid: uid.clone(), hub, publish: publish.clone(), events };
        tokio::spawn(async move {
            loop {
                if let Err(error) = node.subscribe(&client).await {
                    tracing::warn!("socket cluster connection lost: {error}");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        Ok(Self { uid, publish })
    }

    /// `RedisAdapter#broadcast`, a single room gets its own channel.
    pub fn broadcast(&self, packet: &Packet, rooms: &[String]) {
        let channel = match rooms {
            [room] => format!("{CHANNEL}{room}#"),
            _ => CHANNEL.to_string(),
        };
        let mut raw_packet = Map::new();
        raw_packet.insert("type".into(), Value::from(packet.kind));
        raw_packet.insert("data".into(), packet.data.clone().unwrap_or(Value::Null));
        raw_packet.insert("nsp".into(), Value::from(packet.nsp.clone()));
        let message = json!([self.uid, raw_packet, { "rooms": rooms, "except": [], "flags": {} }]);
        let _ = self.publish.send((channel, encode(&message)));
    }

    /// `serverSideEmit` without an acknowledgement, a json request.
    pub fn server_side_emit(&self, data: Vec<Value>) {
        let request = json!({ "uid": self.uid, "type": request::SERVER_SIDE_EMIT, "data": data });
        let _ = self.publish.send((REQUEST_CHANNEL.to_string(), request.to_string().into_bytes()));
    }
}

/// publishes in order through one connection, reconnecting as needed.
async fn publisher(client: redis::Client, mut queue: mpsc::UnboundedReceiver<(String, Vec<u8>)>) {
    let mut connection: Option<redis::aio::ConnectionManager> = None;
    while let Some((channel, payload)) = queue.recv().await {
        if connection.is_none() {
            match redis::aio::ConnectionManager::new(client.clone()).await {
                Ok(manager) => connection = Some(manager),
                Err(error) => {
                    tracing::warn!("unable to publish to the socket cluster: {error}");
                    continue;
                }
            }
        }
        let manager = connection.as_mut().expect("connection");
        let result: redis::RedisResult<i64> =
            redis::cmd("PUBLISH").arg(&channel).arg(payload).query_async(manager).await;
        if let Err(error) = result {
            tracing::warn!("unable to publish to the socket cluster: {error}");
        }
    }
}

struct Node {
    uid: String,
    hub: Arc<Hub>,
    events: super::ServerEvents,
    publish: mpsc::UnboundedSender<(String, Vec<u8>)>,
}

impl Node {
    async fn subscribe(&self, client: &redis::Client) -> redis::RedisResult<()> {
        let mut pubsub = client.get_async_pubsub().await?;
        pubsub.psubscribe(format!("{CHANNEL}*")).await?;
        pubsub.subscribe(REQUEST_CHANNEL).await?;
        pubsub.subscribe(RESPONSE_CHANNEL).await?;
        pubsub.subscribe(format!("{RESPONSE_CHANNEL}{}#", self.uid)).await?;
        tracing::info!("joined gallery's socket cluster as {}", self.uid);

        let mut messages = pubsub.on_message();
        while let Some(message) = messages.next().await {
            let channel = message.get_channel_name().to_string();
            let payload = message.get_payload_bytes();
            if channel.starts_with(CHANNEL) {
                self.on_message(&channel, payload);
            } else if channel.starts_with(REQUEST_CHANNEL) {
                self.on_request(payload);
            }
        }
        Ok(())
    }

    fn respond(&self, response: Vec<u8>) {
        let _ = self.publish.send((RESPONSE_CHANNEL.to_string(), response));
    }

    /// `onmessage`: a broadcast from another node, written to the local sockets it targets.
    fn on_message(&self, channel: &str, payload: &[u8]) {
        let room = channel.get(CHANNEL.len()..channel.len().saturating_sub(1).max(CHANNEL.len())).unwrap_or_default();
        if !room.is_empty() && !self.hub.has_room(room) {
            return;
        }
        let Some(Value::Array(message)) = decode(payload) else {
            return;
        };
        let [uid, packet, opts, ..] = message.as_slice() else {
            return;
        };
        if uid.as_str() == Some(&self.uid) {
            return;
        }
        let Some(packet) = to_packet(packet) else {
            return;
        };
        if packet.nsp != "/" {
            return;
        }
        // a node sends `on_config_update` to clients just before `ConfigUpdate` to the nodes, and
        // clients reload the config on it: the cache has to go before they hear about the save,
        // which node does by handling both messages in one turn of its event loop.
        if packet.data.as_ref().and_then(|data| data.get(0)).and_then(Value::as_str) == Some("on_config_update") {
            crate::system_config::invalidate_cache();
        }
        self.hub.broadcast(&packet, &strings(&opts["rooms"]), &strings(&opts["except"]));
    }

    /// `onrequest`: json when it starts with `{`, msgpack otherwise.
    fn on_request(&self, payload: &[u8]) {
        let request = if payload.first() == Some(&b'{') {
            serde_json::from_slice::<Value>(payload).ok()
        } else {
            decode(payload)
        };
        let Some(request) = request else {
            return;
        };
        let request_id = request.get("requestId").cloned().unwrap_or(Value::Null);
        let has_opts = request.get("opts").is_some_and(|opts| !opts.is_null());
        let (rooms, except) = (strings(&request["opts"]["rooms"]), strings(&request["opts"]["except"]));

        match request["type"].as_u64() {
            Some(request::SOCKETS) => {
                let sockets = self.hub.sockets(&strings(&request["rooms"]));
                self.respond(json!({ "requestId": request_id, "sockets": sockets }).to_string().into_bytes());
            }
            Some(request::ALL_ROOMS) => {
                let rooms = self.hub.all_rooms();
                self.respond(json!({ "requestId": request_id, "rooms": rooms }).to_string().into_bytes());
            }
            Some(kind @ (request::REMOTE_JOIN | request::REMOTE_LEAVE)) => {
                if has_opts {
                    let targets = strings(&request["rooms"]);
                    if kind == request::REMOTE_JOIN {
                        self.hub.add_sockets(&rooms, &except, &targets);
                    } else {
                        self.hub.del_sockets(&rooms, &except, &targets);
                    }
                    return;
                }
                let (Some(sid), Some(room)) = (request["sid"].as_str(), request["room"].as_str()) else {
                    return;
                };
                if !self.hub.contains(sid) {
                    return;
                }
                if kind == request::REMOTE_JOIN {
                    self.hub.join(sid, room);
                } else {
                    self.hub.del_sockets(&[sid.to_string()], &[], &[room.to_string()]);
                }
                self.respond(json!({ "requestId": request_id }).to_string().into_bytes());
            }
            Some(request::REMOTE_DISCONNECT) => {
                let close = request["close"].as_bool().unwrap_or(false);
                if has_opts {
                    self.hub.disconnect_sockets(&rooms, &except, close);
                    return;
                }
                if request["sid"].as_str().is_some_and(|sid| self.hub.disconnect(sid, close)) {
                    self.respond(json!({ "requestId": request_id }).to_string().into_bytes());
                }
            }
            Some(request::REMOTE_FETCH) => {
                let sockets = self.hub.fetch(&rooms, &except);
                self.respond(json!({ "requestId": request_id, "sockets": sockets }).to_string().into_bytes());
            }
            Some(request::SERVER_SIDE_EMIT) => {
                if request["uid"].as_str() == Some(&self.uid) {
                    return;
                }
                let data = request["data"].as_array().cloned().unwrap_or_default();
                self.on_server_event(&data, (!request_id.is_null()).then_some(request_id));
            }
            Some(request::BROADCAST) => {
                let Some(packet) = to_packet(&request["packet"]) else {
                    return;
                };
                let publish = self.publish.clone();
                let ack_request = request_id.clone();
                let count = self.hub.broadcast_with_ack(&packet, &rooms, &except, move |arg| {
                    let ack = json!({ "type": request::BROADCAST_ACK, "requestId": ack_request, "packet": arg });
                    let _ = publish.send((RESPONSE_CHANNEL.to_string(), encode(&ack)));
                });
                let response =
                    json!({ "type": request::BROADCAST_CLIENT_COUNT, "requestId": request_id, "clientCount": count });
                self.respond(response.to_string().into_bytes());
            }
            _ => {}
        }
    }

    /// the server events gallery's nodes listen to: `AppRestart` is acknowledged with `ok` and the
    /// node restarts, into or out of maintenance mode as the database now says.
    fn on_server_event(&self, data: &[Value], request_id: Option<Value>) {
        match data.first().and_then(Value::as_str) {
            Some("AppRestart") => {
                tracing::info!(
                    "Restarting due to event... {}",
                    data.get(1).map(|state| state.to_string()).unwrap_or_default()
                );
                if let Some(request_id) = request_id {
                    let response = json!({ "type": request::SERVER_SIDE_EMIT, "requestId": request_id, "data": "ok" });
                    self.respond(response.to_string().into_bytes());
                }
                crate::maintenance::exit_app();
            }
            Some(event) => {
                tracing::debug!("Server event: {event} (receive)");
                if event == "ConfigUpdate" {
                    crate::system_config::invalidate_cache();
                }
                let _ = self.events.send((event.to_string(), data.get(1).cloned().unwrap_or(Value::Null)));
            }
            None => {}
        }
    }
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

fn to_packet(value: &Value) -> Option<Packet> {
    let kind = value["type"].as_u64().filter(|k| *k <= 6)? as u8;
    Some(Packet {
        kind,
        nsp: value["nsp"].as_str().unwrap_or("/").to_string(),
        id: value["id"].as_f64(),
        data: value.get("data").filter(|d| !d.is_null()).cloned(),
        attachments: None,
    })
}

/// notepack's encoding of a json value, whole numbers as integers.
pub fn encode(value: &Value) -> Vec<u8> {
    fn convert(value: &Value) -> rmpv::Value {
        match value {
            Value::Null => rmpv::Value::Nil,
            Value::Bool(b) => rmpv::Value::Boolean(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    rmpv::Value::from(i)
                } else if let Some(u) = n.as_u64() {
                    rmpv::Value::from(u)
                } else {
                    let f = n.as_f64().unwrap_or(f64::NAN);
                    if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.2e18 {
                        rmpv::Value::from(f as i64)
                    } else {
                        rmpv::Value::F64(f)
                    }
                }
            }
            Value::String(s) => rmpv::Value::from(s.as_str()),
            Value::Array(items) => rmpv::Value::Array(items.iter().map(convert).collect()),
            Value::Object(map) => {
                rmpv::Value::Map(map.iter().map(|(k, v)| (rmpv::Value::from(k.as_str()), convert(v))).collect())
            }
        }
    }
    let mut out = Vec::new();
    let _ = rmpv::encode::write_value(&mut out, &convert(value));
    out
}

/// notepack's decoding as json: timestamps become iso dates like `JSON.stringify` of a `Date`,
/// `undefined` is dropped from objects and null in arrays. binary data is not supported.
pub fn decode(bytes: &[u8]) -> Option<Value> {
    enum Converted {
        Value(Value),
        Undefined,
    }
    fn convert(value: &rmpv::Value) -> Option<Converted> {
        Some(Converted::Value(match value {
            rmpv::Value::Nil => Value::Null,
            rmpv::Value::Boolean(b) => Value::Bool(*b),
            rmpv::Value::Integer(i) => match (i.as_i64(), i.as_u64()) {
                (Some(i), _) => Value::from(i),
                (_, Some(u)) => Value::from(u),
                _ => Value::Null,
            },
            rmpv::Value::F32(f) => js_float(f64::from(*f)),
            rmpv::Value::F64(f) => js_float(*f),
            rmpv::Value::String(s) => Value::from(String::from_utf8_lossy(s.as_bytes()).into_owned()),
            rmpv::Value::Binary(_) => return None,
            rmpv::Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|item| match convert(item)? {
                        Converted::Value(v) => Some(v),
                        Converted::Undefined => Some(Value::Null),
                    })
                    .collect::<Option<_>>()?,
            ),
            rmpv::Value::Map(entries) => {
                let mut map = Map::new();
                for (key, item) in entries {
                    let key = match key {
                        rmpv::Value::String(s) => String::from_utf8_lossy(s.as_bytes()).into_owned(),
                        other => other.to_string(),
                    };
                    if let Converted::Value(v) = convert(item)? {
                        map.insert(key, v);
                    }
                }
                Value::Object(map)
            }
            rmpv::Value::Ext(0, data) if data.as_slice() == [0] => return Some(Converted::Undefined),
            rmpv::Value::Ext(-1, data) => timestamp(data),
            rmpv::Value::Ext(..) => Value::Null,
        }))
    }
    let value = rmpv::decode::read_value(&mut &bytes[..]).ok()?;
    match convert(&value)? {
        Converted::Value(value) => Some(value),
        Converted::Undefined => Some(Value::Null),
    }
}

/// a float as json, whole numbers javascript can hold exactly as integers.
fn js_float(f: f64) -> Value {
    if f.is_finite() && f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0 {
        return Value::from(f as i64);
    }
    serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
}

/// the msgpack timestamp extension as `Date#toJSON` prints it, milliseconds included.
fn timestamp(data: &[u8]) -> Value {
    let (seconds, nanos): (i64, u32) = match data.len() {
        4 => (i64::from(u32::from_be_bytes(data.try_into().expect("4 bytes"))), 0),
        8 => {
            let raw = u64::from_be_bytes(data.try_into().expect("8 bytes"));
            ((raw & 0x3_ffff_ffff) as i64, (raw >> 34) as u32)
        }
        12 => (
            i64::from_be_bytes(data[4..12].try_into().expect("8 bytes")),
            u32::from_be_bytes(data[..4].try_into().expect("4 bytes")),
        ),
        _ => return Value::Null,
    };
    let millis = seconds * 1000 + i64::from(nanos / 1_000_000);
    jiff::Timestamp::from_millisecond(millis)
        .map(|t| Value::from(t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()))
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_notepack_messages() {
        // notepack.encode(["uid", { type: 2, data: ["x", { a: 1, b: undefined, d: new Date(1767225600123) }], nsp: "/" }, { rooms: ["r"], except: [], flags: {} }])
        let mut bytes = vec![
            0x93, 0xa3, b'u', b'i', b'd', 0x83, 0xa4, b't', b'y', b'p', b'e', 0x02, 0xa4, b'd', b'a', b't', b'a', 0x92,
        ];
        bytes.extend([0xa1, b'x', 0x82, 0xa1, b'a', 0x01, 0xa1, b'd', 0xd7, 0xff]);
        let (s, ns) = (1767225600u64, 123_000_000u64);
        bytes.extend(((ns << 34) | s).to_be_bytes());
        bytes.extend([0xa3, b'n', b's', b'p', 0xa1, b'/']);
        bytes.extend([0x83, 0xa5, b'r', b'o', b'o', b'm', b's', 0x91, 0xa1, b'r', 0xa6]);
        bytes.extend(b"except");
        bytes.extend([0x90, 0xa5]);
        bytes.extend(b"flags");
        bytes.push(0x80);

        let decoded = decode(&bytes).unwrap();
        assert_eq!(
            decoded,
            json!(["uid", { "type": 2, "data": ["x", { "a": 1, "d": "2026-01-01T00:00:00.123Z" }], "nsp": "/" }, { "rooms": ["r"], "except": [], "flags": {} }])
        );
        assert_eq!(decode(&[0x92, 0xd4, 0x00, 0x00, 0xcb, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0]).unwrap(), json!([null, 1.5]));
        assert_eq!(decode(&[0xcb, 0x40, 0x14, 0, 0, 0, 0, 0, 0]).unwrap(), json!(5));
    }

    #[test]
    fn round_trips_json() {
        let value = json!({ "rooms": ["a"], "n": 1.5, "i": -3, "big": 1u64 << 40, "s": "é", "nil": null });
        assert_eq!(decode(&encode(&value)).unwrap(), value);
    }
}
