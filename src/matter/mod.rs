pub mod cache;
pub mod clusters;
pub mod commands;
pub mod commissioning;
mod connection;
pub mod device_types;
pub mod error;
pub mod protocol;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::matter::cache::{NodeCache, NodeSnapshot, NodeUpdate};
use crate::matter::clusters::{ClusterCommand, WritableAttribute};
use crate::matter::commands::{
    BatchedCommand, BatchedDeviceCommands, CommandStatus, DeviceCommand, WriteAttribute,
};
use crate::matter::error::MatterError;
use crate::matter::protocol::{
    EndpointId, MatterEvent, MatterNode, NodeId, Request, ServerInfo, Status, WsCommand,
};

// Updates a consumer can fall behind by before it gets `Lagged` and has to
// resynchronise from a new snapshot.
const UPDATES_CAPACITY: usize = 1024;

#[derive(Clone, Debug)]
pub enum ConnectionStatus {
    Connecting,
    Connected(ServerInfo),
    // Waiting to retry, with the reason the last attempt failed.
    Disconnected(String),
    // The server's schema version is not supported; retried slowly.
    Incompatible(ServerInfo),
}

#[derive(Clone)]
pub struct MatterClient {
    inner: Arc<Inner>,
}

type ReplySlot = oneshot::Sender<Result<Value, MatterError>>;

struct Inner {
    outgoing: mpsc::Sender<Outgoing>,
    // std Mutex: only held for map operations, never across an `.await`.
    pending: Mutex<HashMap<u64, ReplySlot>>,
    next_id: AtomicU64,
    // Id of the current connection, 0 while disconnected. Frames queued for an
    // older connection are dropped instead of being sent after a reconnect.
    epoch: AtomicU64,
    status: watch::Sender<ConnectionStatus>,
    request_timeout: Duration,
    // std RwLock: never held across an `.await`. Updates are broadcast while
    // the write lock is held, so `watch()` gets no gap and no overlap.
    cache: RwLock<NodeCache>,
    updates: broadcast::Sender<Arc<NodeUpdate>>,
}

struct Outgoing {
    epoch: u64,
    message_id: u64,
    frame: String,
}

impl MatterClient {
    #[must_use]
    pub fn spawn(url: String, request_timeout: Duration, shutdown: CancellationToken) -> Self {
        let (outgoing_tx, outgoing_rx) = mpsc::channel(256);
        let inner = Arc::new(Inner {
            outgoing: outgoing_tx,
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            epoch: AtomicU64::new(0),
            status: watch::Sender::new(ConnectionStatus::Connecting),
            request_timeout,
            cache: RwLock::new(NodeCache::default()),
            updates: broadcast::Sender::new(UPDATES_CAPACITY),
        });
        tokio::spawn(connection::run(
            Arc::clone(&inner),
            url,
            outgoing_rx,
            shutdown,
        ));
        Self { inner }
    }

    /// # Errors
    ///
    /// Returns [`MatterError::Disconnected`] if there is no connection or it
    /// drops before the response, [`MatterError::Timeout`] if no response
    /// arrives within the configured request timeout, [`MatterError::Server`]
    /// if matterjs-server answers with an error, and
    /// [`MatterError::Protocol`] if the result doesn't match `C::Response`.
    pub async fn call<C: WsCommand>(&self, command: &C) -> Result<C::Response, MatterError> {
        self.call_with_timeout(command, self.inner.request_timeout)
            .await
    }

    /// # Errors
    ///
    /// Same as [`MatterClient::call`], with `timeout` as the request timeout.
    pub async fn call_with_timeout<C: WsCommand>(
        &self,
        command: &C,
        timeout: Duration,
    ) -> Result<C::Response, MatterError> {
        let epoch = self.inner.epoch.load(Ordering::Acquire);
        if epoch == 0 {
            return Err(MatterError::Disconnected);
        }
        let message_id = self.inner.next_message_id();
        let frame = serde_json::to_string(&Request::new(message_id, command))?;

        let (reply_tx, reply_rx) = oneshot::channel();
        let _guard = PendingGuard::register(&self.inner, message_id, reply_tx);
        self.inner
            .outgoing
            .send(Outgoing {
                epoch,
                message_id,
                frame,
            })
            .await
            .map_err(|_| MatterError::Disconnected)?;

        let result = tokio::time::timeout(timeout, reply_rx)
            .await
            .map_err(|_| MatterError::Timeout)?
            .map_err(|_| MatterError::Disconnected)??;
        Ok(serde_json::from_value(result)?)
    }

    /// # Errors
    ///
    /// Same as [`MatterClient::call`].
    pub async fn invoke<C: ClusterCommand>(
        &self,
        node_id: NodeId,
        endpoint_id: EndpointId,
        command: &C,
    ) -> Result<C::Response, MatterError> {
        self.call(&DeviceCommand::new(node_id, endpoint_id, command))
            .await
    }

    // One status per command, in order; the caller decides what a partial
    // failure means.
    /// # Errors
    ///
    /// Same as [`MatterClient::call`].
    pub async fn invoke_batch(
        &self,
        node_id: NodeId,
        commands: Vec<BatchedCommand>,
    ) -> Result<Vec<CommandStatus>, MatterError> {
        self.call(&BatchedDeviceCommands { node_id, commands })
            .await
    }

    /// # Errors
    ///
    /// Same as [`MatterClient::call`], and [`MatterError::Status`] if the
    /// device refuses the write.
    pub async fn write_attribute<A: WritableAttribute>(
        &self,
        node_id: NodeId,
        endpoint_id: EndpointId,
        value: &A::Value,
    ) -> Result<(), MatterError> {
        let results = self
            .call(&WriteAttribute::<A>::new(node_id, endpoint_id, value))
            .await?;
        match results
            .into_iter()
            .find(|result| result.status != Status::Success)
        {
            Some(result) => Err(MatterError::Status {
                status: result.status,
                cluster_status: None,
            }),
            None => Ok(()),
        }
    }

    #[must_use]
    pub fn status(&self) -> watch::Receiver<ConnectionStatus> {
        self.inner.status.subscribe()
    }

    // The snapshot holds everything up to its `seq`; the receiver gets every
    // update after it. The cache keeps its last state while disconnected.
    #[must_use]
    pub fn watch(&self) -> (NodeSnapshot, broadcast::Receiver<Arc<NodeUpdate>>) {
        let cache = self.inner.cache();
        let updates = self.inner.updates.subscribe();
        (cache.snapshot(), updates)
    }

    #[must_use]
    pub fn nodes(&self) -> HashMap<NodeId, Arc<MatterNode>> {
        self.inner.cache().snapshot().nodes
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        matches!(*self.inner.status.borrow(), ConnectionStatus::Connected(_))
    }

    #[must_use]
    pub fn node(&self, node_id: NodeId) -> Option<Arc<MatterNode>> {
        self.inner.cache().node(node_id)
    }
}

impl Inner {
    fn next_message_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn pending(&self) -> MutexGuard<'_, HashMap<u64, ReplySlot>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn complete(&self, message_id: u64, result: Result<Value, MatterError>) {
        if let Some(slot) = self.pending().remove(&message_id) {
            // The caller may have given up already; nothing to do then.
            let _ = slot.send(result);
        }
    }

    fn cache(&self) -> RwLockReadGuard<'_, NodeCache> {
        self.cache.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn cache_mut(&self) -> RwLockWriteGuard<'_, NodeCache> {
        self.cache.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn resync(&self, nodes: Vec<MatterNode>) {
        let mut cache = self.cache_mut();
        let update = cache.replace(nodes);
        // Fails only when nobody is subscribed.
        let _ = self.updates.send(Arc::new(update));
    }

    fn apply(&self, event: MatterEvent) {
        let mut cache = self.cache_mut();
        let update = cache.apply(event);
        let _ = self.updates.send(Arc::new(update));
    }

    fn connected(&self, epoch: u64, server_info: ServerInfo) {
        self.status
            .send_replace(ConnectionStatus::Connected(server_info));
        self.epoch.store(epoch, Ordering::Release);
    }

    // Marks the connection as gone and fails every waiting request. Requests
    // that register after this see `epoch == 0`, or have their frame dropped
    // by the connection task because its epoch is stale.
    fn disconnected(&self, status: ConnectionStatus) {
        self.epoch.store(0, Ordering::Release);
        self.status.send_replace(status);
        let pending = std::mem::take(&mut *self.pending());
        for slot in pending.into_values() {
            let _ = slot.send(Err(MatterError::Disconnected));
        }
    }
}

// Removes the reply slot when the request ends for any reason, including the
// caller's future being dropped (e.g. the HTTP client went away).
struct PendingGuard<'a> {
    inner: &'a Inner,
    message_id: u64,
}

impl<'a> PendingGuard<'a> {
    fn register(inner: &'a Inner, message_id: u64, slot: ReplySlot) -> Self {
        inner.pending().insert(message_id, slot);
        Self { inner, message_id }
    }
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        self.inner.pending().remove(&self.message_id);
    }
}
