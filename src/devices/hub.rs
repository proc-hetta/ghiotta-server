use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::mem;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Mutex, MutexGuard, broadcast};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::error;

use crate::devices::projection;
use crate::matter::MatterClient;
use crate::matter::cache::NodeUpdateKind;
use crate::matter::protocol::{MatterEvent, NodeId};
use crate::models::device::{DeviceId, DeviceState};
use crate::models::device_event::{DeviceSnapshot, DeviceUpdate, DeviceUpdateKind};
use crate::models::preset::Preset;

// Changes are collected for this long and published together, so a burst of
// attribute reports (one command often changes several attributes) becomes
// one update per device.
const FLUSH_DELAY: Duration = Duration::from_millis(75);
// Updates a consumer can fall behind by before it gets `Lagged`.
const UPDATES_CAPACITY: usize = 1024;

// The devices of every node, kept current by the hub task. `seq` counts every
// update published so far, so a snapshot taken under the lock is exactly
// "everything up to `seq`", as in the node cache.
pub(super) struct Hub {
    state: RwLock<HubState>,
    preset_writes: Mutex<()>,
}

struct HubState {
    seq: u64,
    connected: bool,
    devices: HashMap<DeviceId, DeviceState>,
    // From the database; applied to every projected device.
    names: HashMap<DeviceId, String>,
    // From the database, kept by the routes that change them; here so their
    // events share the stream's `seq`.
    presets: BTreeMap<i32, Preset>,
    // `None` once the hub task has stopped: open streams end and new ones
    // can't start, instead of waiting for updates that never come.
    updates: Option<broadcast::Sender<Arc<DeviceUpdate>>>,
}

impl Hub {
    pub(super) fn spawn(
        matter: MatterClient,
        names: HashMap<DeviceId, String>,
        presets: Vec<Preset>,
        shutdown: CancellationToken,
    ) -> Arc<Self> {
        let hub = Arc::new(Self {
            state: RwLock::new(HubState {
                seq: 0,
                connected: false,
                devices: HashMap::new(),
                names,
                presets: presets
                    .into_iter()
                    .map(|preset| (preset.id, preset))
                    .collect(),
                updates: Some(broadcast::channel(UPDATES_CAPACITY).0),
            }),
            preset_writes: Mutex::new(()),
        });
        tokio::spawn(run(Arc::clone(&hub), matter, shutdown));
        hub
    }

    pub(super) fn all(&self) -> Vec<DeviceState> {
        self.state.read().sorted_devices()
    }

    pub(super) fn get(&self, id: DeviceId) -> Option<DeviceState> {
        self.state.read().devices.get(&id).cloned()
    }

    pub(super) fn watch(&self) -> Option<(DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>)> {
        let state = self.state.read();
        let updates = state.updates.as_ref()?.subscribe();
        let snapshot = DeviceSnapshot {
            seq: state.seq,
            connected: state.connected,
            devices: state.sorted_devices(),
            presets: state.presets.values().cloned().collect(),
        };
        Some((snapshot, updates))
    }

    pub(super) fn name(&self, devices: &mut [DeviceState]) {
        self.state.read().name(devices);
    }

    pub(super) fn set_names(&self, names: impl IntoIterator<Item = (DeviceId, String)>) {
        let mut state = self.state.write();
        for (id, name) in names {
            state.names.insert(id, name.clone());
            if let Some(device) = state.devices.get(&id)
                && device.name.as_ref() != Some(&name)
            {
                let device = DeviceState {
                    name: Some(name),
                    ..device.clone()
                };
                state.devices.insert(id, device.clone());
                state.publish(DeviceUpdateKind::Device {
                    device: Box::new(device),
                });
            }
        }
    }

    pub(super) fn forget_node(&self, node_id: NodeId) {
        let mut state = self.state.write();
        state.names.retain(|id, _| id.node_id != node_id);
        let changed: Vec<Preset> = state
            .presets
            .values()
            .filter(|preset| {
                preset
                    .devices
                    .iter()
                    .any(|entry| entry.id.node_id == node_id)
            })
            .map(|preset| {
                let mut preset = preset.clone();
                preset.devices.retain(|entry| entry.id.node_id != node_id);
                preset
            })
            .collect();
        // Like the database, which deletes the presets left empty.
        for preset in changed {
            if preset.devices.is_empty() {
                state.presets.remove(&preset.id);
                state.publish(DeviceUpdateKind::PresetRemoved { id: preset.id });
            } else {
                state.presets.insert(preset.id, preset.clone());
                state.publish(DeviceUpdateKind::Preset { preset });
            }
        }
    }

    pub(super) fn remembered_nodes(&self) -> BTreeSet<NodeId> {
        let state = self.state.read();
        let named = state.names.keys().map(|id| id.node_id);
        let in_presets = state
            .presets
            .values()
            .flat_map(|preset| preset.devices.iter().map(|entry| entry.id.node_id));
        named.chain(in_presets).collect()
    }

    pub(super) async fn lock_presets(&self) -> MutexGuard<'_, ()> {
        self.preset_writes.lock().await
    }

    pub(super) fn presets(&self) -> Vec<Preset> {
        self.state.read().presets.values().cloned().collect()
    }

    pub(super) fn preset(&self, id: i32) -> Option<Preset> {
        self.state.read().presets.get(&id).cloned()
    }

    pub(super) fn set_preset(&self, preset: Preset) {
        let mut state = self.state.write();
        if state.presets.get(&preset.id) != Some(&preset) {
            state.presets.insert(preset.id, preset.clone());
            state.publish(DeviceUpdateKind::Preset { preset });
        }
    }

    pub(super) fn remove_preset(&self, id: i32) {
        let mut state = self.state.write();
        if state.presets.remove(&id).is_some() {
            state.publish(DeviceUpdateKind::PresetRemoved { id });
        }
    }

    // Re-projects the dirty nodes and publishes what actually changed.
    fn flush(&self, matter: &MatterClient, dirty: &Dirty) {
        let connected = matter.is_connected();
        // Projected outside the lock; only the comparison happens under it.
        let mut fresh: Vec<DeviceState> = match dirty {
            Dirty::All => matter
                .nodes()
                .values()
                .flat_map(|node| projection::devices(node, connected))
                .collect(),
            Dirty::Nodes(nodes) => nodes
                .iter()
                .filter_map(|&node_id| matter.node(node_id))
                .flat_map(|node| projection::devices(&node, connected))
                .collect(),
        };

        let mut state = self.state.write();
        state.name(&mut fresh);
        if state.connected != connected {
            state.connected = connected;
            state.publish(DeviceUpdateKind::Connection { connected });
        }
        let fresh_ids: HashSet<DeviceId> = fresh.iter().map(|device| device.id).collect();
        let mut removed: Vec<DeviceId> = state
            .devices
            .keys()
            .filter(|id| dirty.contains(id.node_id) && !fresh_ids.contains(id))
            .copied()
            .collect();
        removed.sort_unstable();
        for id in removed {
            state.devices.remove(&id);
            state.publish(DeviceUpdateKind::Removed { id });
        }
        let mut changed: Vec<DeviceState> = fresh
            .into_iter()
            .filter(|device| state.devices.get(&device.id) != Some(device))
            .collect();
        changed.sort_by_key(|device| device.id);
        for device in changed {
            state.devices.insert(device.id, device.clone());
            state.publish(DeviceUpdateKind::Device {
                device: Box::new(device),
            });
        }
    }
}

impl HubState {
    fn name(&self, devices: &mut [DeviceState]) {
        for device in devices {
            device.name = self.names.get(&device.id).cloned();
        }
    }

    fn sorted_devices(&self) -> Vec<DeviceState> {
        let mut devices: Vec<_> = self.devices.values().cloned().collect();
        devices.sort_by_key(|device| device.id);
        devices
    }

    // Under the write lock, so `seq` and the stored state always agree with
    // what has been sent.
    fn publish(&mut self, kind: DeviceUpdateKind) {
        self.seq += 1;
        if let Some(updates) = &self.updates {
            // No receivers is fine: nobody is listening right now.
            let _ = updates.send(Arc::new(DeviceUpdate {
                seq: self.seq,
                kind,
            }));
        }
    }
}

#[derive(Debug)]
enum Dirty {
    All,
    Nodes(HashSet<NodeId>),
}

impl Dirty {
    fn add(&mut self, node_id: NodeId) {
        if let Self::Nodes(nodes) = self {
            nodes.insert(node_id);
        }
    }

    fn contains(&self, node_id: NodeId) -> bool {
        match self {
            Self::All => true,
            Self::Nodes(nodes) => nodes.contains(&node_id),
        }
    }

    fn is_empty(&self) -> bool {
        matches!(self, Self::Nodes(nodes) if nodes.is_empty())
    }
}

async fn run(hub: Arc<Hub>, matter: MatterClient, shutdown: CancellationToken) {
    let _close = CloseOnExit {
        hub: &hub,
        shutdown: &shutdown,
    };
    let mut status = matter.status();
    // Subscribed before the first projection reads the cache, so nothing
    // falls in between.
    let (_, mut updates) = matter.watch();
    let mut dirty = Dirty::All;
    let mut deadline = Some(Instant::now());

    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            update = updates.recv() => match update {
                Ok(update) => match &update.kind {
                    NodeUpdateKind::Resynced => dirty = Dirty::All,
                    NodeUpdateKind::Event(event) => {
                        if let Some(node_id) = node_of(event) {
                            dirty.add(node_id);
                        }
                    }
                },
                // Updates were skipped; the cache itself is current.
                Err(RecvError::Lagged(_)) => dirty = Dirty::All,
                Err(RecvError::Closed) => {
                    error!("Device hub: the Matter update feed closed");
                    return;
                }
            },
            // `online` depends on the connection, so every device may change.
            changed = status.changed() => {
                if changed.is_err() {
                    error!("Device hub: the Matter status feed closed");
                    return;
                }
                dirty = Dirty::All;
            }
            () = sleep_until(deadline) => {
                deadline = None;
                hub.flush(&matter, &mem::replace(&mut dirty, Dirty::Nodes(HashSet::new())));
                continue;
            }
        }
        if deadline.is_none() && !dirty.is_empty() {
            deadline = Some(Instant::now() + FLUSH_DELAY);
        }
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

fn node_of(event: &MatterEvent) -> Option<NodeId> {
    match event {
        MatterEvent::NodeAdded(node) | MatterEvent::NodeUpdated(node) => Some(node.node_id),
        MatterEvent::NodeRemoved(node_id) => Some(*node_id),
        MatterEvent::AttributeUpdated(update) => Some(update.node_id),
        MatterEvent::EndpointAdded(endpoint) | MatterEvent::EndpointRemoved(endpoint) => {
            Some(endpoint.node_id)
        }
        MatterEvent::NodeEvent(_)
        | MatterEvent::ServerInfoUpdated(_)
        | MatterEvent::ServerShutdown(_) => None,
    }
}

// Closes the update channel when the hub task ends for any reason, panics
// included (drops run while unwinding).
struct CloseOnExit<'a> {
    hub: &'a Hub,
    shutdown: &'a CancellationToken,
}

impl Drop for CloseOnExit<'_> {
    fn drop(&mut self) {
        if !self.shutdown.is_cancelled() {
            error!("Device hub stopped; device updates are no longer available");
        }
        self.hub.state.write().updates = None;
    }
}
