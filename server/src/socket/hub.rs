//! the sockets connected to this process and their rooms, socket.io's in memory adapter.

use std::{collections::HashMap, sync::Mutex};

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use super::packet::Packet;

/// what a connection task is asked to do.
#[derive(Debug)]
pub enum Frame {
    /// an encoded socket.io packet, written as an engine.io message.
    Packet(String),
    /// `socket.disconnect(close)` for the namespace socket `sid`.
    Disconnect { sid: String, close: bool },
    /// the connection goes away without a word, as when the process exits.
    Drop,
}

pub type AckFn = Box<dyn FnOnce(Value) + Send>;

struct Member {
    tx: UnboundedSender<Frame>,
    rooms: IndexSet<String>,
    acks: HashMap<u64, AckFn>,
    handshake: Value,
}

#[derive(Default)]
struct Inner {
    sockets: IndexMap<String, Member>,
    rooms: IndexMap<String, IndexSet<String>>,
    /// the namespace's `_ids`, shared by every acknowledged broadcast.
    next_ack: u64,
}

#[derive(Default)]
pub struct Hub {
    inner: Mutex<Inner>,
}

impl Inner {
    fn join(&mut self, sid: &str, room: &str) {
        let Some(member) = self.sockets.get_mut(sid) else {
            return;
        };
        member.rooms.insert(room.to_string());
        self.rooms.entry(room.to_string()).or_default().insert(sid.to_string());
    }

    fn leave(&mut self, sid: &str, room: &str) {
        if let Some(member) = self.sockets.get_mut(sid) {
            member.rooms.shift_remove(room);
        }
        if let Some(members) = self.rooms.get_mut(room) {
            members.shift_remove(sid);
            if members.is_empty() {
                self.rooms.shift_remove(room);
            }
        }
    }

    /// `apply`: the sockets in any of `rooms`, or every socket, minus those in an `except` room.
    fn targets(&self, rooms: &[String], except: &[String]) -> Vec<String> {
        let excluded: IndexSet<&String> = except.iter().filter_map(|room| self.rooms.get(room)).flatten().collect();
        let mut out = IndexSet::new();
        if rooms.is_empty() {
            out.extend(self.sockets.keys().filter(|sid| !excluded.contains(sid)).cloned());
        } else {
            for room in rooms {
                for sid in self.rooms.get(room).into_iter().flatten() {
                    if !excluded.contains(sid) && self.sockets.contains_key(sid) {
                        out.insert(sid.clone());
                    }
                }
            }
        }
        out.into_iter().collect()
    }
}

impl Hub {
    pub fn add(&self, sid: &str, tx: UnboundedSender<Frame>, handshake: Value) {
        let mut inner = self.inner.lock().unwrap();
        inner.sockets.insert(sid.to_string(), Member { tx, rooms: IndexSet::new(), acks: HashMap::new(), handshake });
        inner.join(sid, sid);
    }

    pub fn contains(&self, sid: &str) -> bool {
        self.inner.lock().unwrap().sockets.contains_key(sid)
    }

    pub fn join(&self, sid: &str, room: &str) {
        self.inner.lock().unwrap().join(sid, room);
    }

    pub fn remove(&self, sid: &str) {
        let mut inner = self.inner.lock().unwrap();
        let rooms: Vec<String> = inner.sockets.get(sid).map(|m| m.rooms.iter().cloned().collect()).unwrap_or_default();
        for room in rooms {
            inner.leave(sid, &room);
        }
        inner.sockets.shift_remove(sid);
    }

    pub fn has_room(&self, room: &str) -> bool {
        self.inner.lock().unwrap().rooms.contains_key(room)
    }

    /// writes a packet to every targeted socket.
    pub fn broadcast(&self, packet: &Packet, rooms: &[String], except: &[String]) {
        let encoded = packet.encode();
        let inner = self.inner.lock().unwrap();
        for sid in inner.targets(rooms, except) {
            let _ = inner.sockets[&sid].tx.send(Frame::Packet(encoded.clone()));
        }
    }

    /// `broadcastWithAck`: one packet id for all sockets, `ack` runs for each answer. returns how
    /// many sockets were written to.
    pub fn broadcast_with_ack(
        &self,
        packet: &Packet,
        rooms: &[String],
        except: &[String],
        ack: impl Fn(Value) + Send + Sync + Clone + 'static,
    ) -> usize {
        let mut inner = self.inner.lock().unwrap();
        let id = inner.next_ack;
        inner.next_ack += 1;
        let mut packet = packet.clone();
        packet.id = Some(id as f64);
        let encoded = packet.encode();
        let targets = inner.targets(rooms, except);
        for sid in &targets {
            let member = inner.sockets.get_mut(sid).expect("targeted socket");
            let ack = ack.clone();
            member.acks.insert(id, Box::new(ack));
            let _ = member.tx.send(Frame::Packet(encoded.clone()));
        }
        targets.len()
    }

    /// `onack`: the callback waiting on `id`, called with the first argument.
    pub fn ack(&self, sid: &str, id: f64, args: Value) {
        if id.fract() != 0.0 || id < 0.0 {
            return;
        }
        let callback = self.inner.lock().unwrap().sockets.get_mut(sid).and_then(|m| m.acks.remove(&(id as u64)));
        if let Some(callback) = callback {
            callback(args.as_array().and_then(|args| args.first()).cloned().unwrap_or(Value::Null));
        }
    }

    /// `sockets(rooms)`, the ids of the targeted sockets.
    pub fn sockets(&self, rooms: &[String]) -> Vec<String> {
        self.inner.lock().unwrap().targets(rooms, &[])
    }

    /// every room with a socket, each socket's own id included.
    pub fn all_rooms(&self) -> Vec<String> {
        self.inner.lock().unwrap().rooms.keys().cloned().collect()
    }

    /// `addSockets`, the targeted sockets join `new_rooms`.
    pub fn add_sockets(&self, rooms: &[String], except: &[String], new_rooms: &[String]) {
        let mut inner = self.inner.lock().unwrap();
        for sid in inner.targets(rooms, except) {
            for room in new_rooms {
                inner.join(&sid, room);
            }
        }
    }

    /// `delSockets`, the targeted sockets leave `old_rooms`.
    pub fn del_sockets(&self, rooms: &[String], except: &[String], old_rooms: &[String]) {
        let mut inner = self.inner.lock().unwrap();
        for sid in inner.targets(rooms, except) {
            for room in old_rooms {
                inner.leave(&sid, room);
            }
        }
    }

    /// `disconnectSockets`, each targeted socket is asked to disconnect.
    pub fn disconnect_sockets(&self, rooms: &[String], except: &[String], close: bool) {
        let inner = self.inner.lock().unwrap();
        for sid in inner.targets(rooms, except) {
            let _ = inner.sockets[&sid].tx.send(Frame::Disconnect { sid: sid.clone(), close });
        }
    }

    /// every connection is dropped, what clients see when a node restarts.
    pub fn drop_all(&self) {
        let inner = self.inner.lock().unwrap();
        for member in inner.sockets.values() {
            let _ = member.tx.send(Frame::Drop);
        }
    }

    pub fn disconnect(&self, sid: &str, close: bool) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.sockets.get(sid).map(|m| m.tx.send(Frame::Disconnect { sid: sid.to_string(), close })).is_some()
    }

    /// `fetchSockets`, what a remote node learns about each targeted socket.
    pub fn fetch(&self, rooms: &[String], except: &[String]) -> Vec<Value> {
        let inner = self.inner.lock().unwrap();
        inner
            .targets(rooms, except)
            .into_iter()
            .map(|sid| {
                let member = &inner.sockets[&sid];
                serde_json::json!({
                    "id": sid,
                    "handshake": member.handshake,
                    "rooms": member.rooms.iter().collect::<Vec<_>>(),
                    "data": {},
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::socket::packet::event;
    use tokio::sync::mpsc;

    fn packets(rx: &mut mpsc::UnboundedReceiver<Frame>) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            if let Frame::Packet(packet) = frame {
                out.push(packet);
            }
        }
        out
    }

    #[test]
    fn targets_rooms_minus_excluded_rooms() {
        let hub = Hub::default();
        let (a_tx, mut a) = mpsc::unbounded_channel();
        let (b_tx, mut b) = mpsc::unbounded_channel();
        hub.add("a", a_tx, Value::Null);
        hub.add("b", b_tx, Value::Null);
        hub.join("a", "user");
        hub.join("b", "user");
        hub.join("b", "session");

        hub.broadcast(&event("x", vec![]), &["user".into()], &["session".into()]);
        assert_eq!((packets(&mut a).len(), packets(&mut b).len()), (1, 0));
        hub.broadcast(&event("y", vec![]), &[], &[]);
        assert_eq!((packets(&mut a).len(), packets(&mut b).len()), (1, 1));

        assert_eq!(hub.all_rooms(), vec!["a", "b", "user", "session"]);
        hub.remove("b");
        assert_eq!(hub.all_rooms(), vec!["a", "user"]);
        assert!(!hub.has_room("session"));
    }

    #[test]
    fn acknowledged_broadcasts_share_one_id() {
        let hub = Hub::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        hub.add("a", tx, Value::Null);
        let got = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let count = hub.broadcast_with_ack(&event("x", vec![]), &[], &[], move |v| sink.lock().unwrap().push(v));
        assert_eq!(count, 1);
        assert_eq!(packets(&mut rx), vec![r#"20["x"]"#]);
        hub.ack("a", 0.0, serde_json::json!(["ok", 2]));
        hub.ack("a", 0.0, serde_json::json!(["again"]));
        assert_eq!(*got.lock().unwrap(), vec![Value::from("ok")]);
    }
}
