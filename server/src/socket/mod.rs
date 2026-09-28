//! gallery's realtime socket: a websocket only socket.io 4 server at `/api/socket.io`, and a
//! member of gallery's `@socket.io/redis-adapter` cluster so events cross between both servers.

mod client;
mod cluster;
mod engine;
pub mod events;
mod hub;
pub mod packet;
mod semver;

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use serde_json::Value;

pub use engine::intercept;

/// gallery's server events, from this process and from the cluster: `(name, payload)`.
pub type ServerEvents = tokio::sync::broadcast::Sender<(String, Value)>;

pub struct Socket {
    hub: Arc<hub::Hub>,
    events: ServerEvents,
    cluster: Option<cluster::Cluster>,
    engines: Mutex<HashSet<String>>,
}

impl Socket {
    /// joins gallery's cluster when a redis is configured, serves local sockets only otherwise.
    pub fn new(redis: Option<redis::ConnectionInfo>) -> Self {
        let hub = Arc::new(hub::Hub::default());
        let (events, _) = tokio::sync::broadcast::channel(1024);
        let cluster = redis.and_then(|info| match cluster::Cluster::start(info, hub.clone(), events.clone()) {
            Ok(cluster) => Some(cluster),
            Err(error) => {
                tracing::warn!("unable to join the socket cluster: {error}");
                None
            }
        });
        if cluster.is_none() {
            tracing::info!("no redis configured, realtime events stay on this server");
        }
        Self { hub, events, cluster, engines: Mutex::default() }
    }

    /// `clientSend`: an event for the sockets in `room`, on every node.
    pub fn send(&self, event: &str, room: &str, args: Vec<Value>) {
        let packet = packet::event(event, args);
        let rooms = [room.to_string()];
        if let Some(cluster) = &self.cluster {
            cluster.broadcast(&packet, &rooms);
        }
        self.hub.broadcast(&packet, &rooms, &[]);
    }

    /// `clientBroadcast`: an event for every socket, on every node.
    pub fn broadcast(&self, event: &str, args: Vec<Value>) {
        let packet = packet::event(event, args);
        if let Some(cluster) = &self.cluster {
            cluster.broadcast(&packet, &[]);
        }
        self.hub.broadcast(&packet, &[], &[]);
    }

    /// `serverSend`: an event for gallery's other nodes, and for this process, which is gallery's api
    /// and microservices workers at once.
    pub fn server_send(&self, event: &str, args: Vec<Value>) {
        tracing::debug!("Server event: {event} (send)");
        let _ = self.events.send((event.to_string(), args.first().cloned().unwrap_or(Value::Null)));
        if let Some(cluster) = &self.cluster {
            let mut data = vec![Value::from(event)];
            data.extend(args);
            cluster.server_side_emit(data);
        }
    }

    /// closes every local socket, the restart's last step so clients reconnect to the new process.
    pub fn drop_all(&self) {
        self.hub.drop_all();
    }

    /// every server event, whichever node sent it.
    pub fn server_events(&self) -> tokio::sync::broadcast::Receiver<(String, Value)> {
        self.events.subscribe()
    }

    fn has_engine(&self, id: &str) -> bool {
        self.engines.lock().unwrap().contains(id)
    }

    fn add_engine(&self, id: &str) {
        self.engines.lock().unwrap().insert(id.to_string());
    }

    fn remove_engine(&self, id: &str) {
        self.engines.lock().unwrap().remove(id);
    }
}
