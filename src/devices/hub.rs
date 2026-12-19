use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Mutex, MutexGuard, broadcast};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::devices::preset::Preset;
use crate::devices::project;
use crate::devices::{DeviceId, DeviceSnapshot, DeviceState, DeviceUpdate, DeviceUpdateKind};
use crate::matter::MatterClient;
use crate::matter::cache::NodeUpdateKind;
use crate::matter::protocol::{MatterEvent, NodeId};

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
        let mut devices: Vec<_> = self.state().devices.values().cloned().collect();
        devices.sort_by_key(|device| device.id);
        devices
    }

    pub(super) fn get(&self, id: DeviceId) -> Option<DeviceState> {
        self.state().devices.get(&id).cloned()
    }

    pub(super) fn watch(&self) -> Option<(DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>)> {
        let state = self.state();
        let updates = state.updates.as_ref()?.subscribe();
        let mut devices: Vec<_> = state.devices.values().cloned().collect();
        devices.sort_by_key(|device| device.id);
        let snapshot = DeviceSnapshot {
            seq: state.seq,
            connected: state.connected,
            devices,
            presets: state.presets.values().cloned().collect(),
        };
        Some((snapshot, updates))
    }

    pub(super) fn name(&self, devices: &mut [DeviceState]) {
        let state = self.state();
        for device in devices {
            device.name = state.names.get(&device.id).cloned();
        }
    }

    pub(super) fn set_names(&self, names: impl IntoIterator<Item = (DeviceId, Option<String>)>) {
        let mut state = self.state_mut();
        for (id, name) in names {
            match &name {
                Some(name) => state.names.insert(id, name.clone()),
                None => state.names.remove(&id),
            };
            if let Some(device) = state.devices.get(&id)
                && device.name != name
            {
                let device = DeviceState {
                    name,
                    ..device.clone()
                };
                state.devices.insert(id, device.clone());
                state.publish(DeviceUpdateKind::Changed(device));
            }
        }
    }

    pub(super) fn forget_node(&self, node_id: NodeId) {
        let mut state = self.state_mut();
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
        for preset in changed {
            state.presets.insert(preset.id, preset.clone());
            state.publish(DeviceUpdateKind::PresetChanged(preset));
        }
    }

    pub(super) async fn lock_presets(&self) -> MutexGuard<'_, ()> {
        self.preset_writes.lock().await
    }

    pub(super) fn presets(&self) -> Vec<Preset> {
        self.state().presets.values().cloned().collect()
    }

    pub(super) fn preset(&self, id: i32) -> Option<Preset> {
        self.state().presets.get(&id).cloned()
    }

    pub(super) fn set_preset(&self, preset: Preset) {
        let mut state = self.state_mut();
        if state.presets.get(&preset.id) != Some(&preset) {
            state.presets.insert(preset.id, preset.clone());
            state.publish(DeviceUpdateKind::PresetChanged(preset));
        }
    }

    pub(super) fn remove_preset(&self, id: i32) {
        let mut state = self.state_mut();
        if state.presets.remove(&id).is_some() {
            state.publish(DeviceUpdateKind::PresetRemoved(id));
        }
    }

    fn state(&self) -> RwLockReadGuard<'_, HubState> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn state_mut(&self) -> RwLockWriteGuard<'_, HubState> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    // Re-projects the dirty nodes and publishes what actually changed.
    fn flush(&self, matter: &MatterClient, dirty: Dirty) {
        let connected = matter.is_connected();
        // Projected outside the lock; only the comparison happens under it.
        let (fresh, in_scope): (Vec<DeviceState>, Box<dyn Fn(NodeId) -> bool>) = match dirty {
            Dirty::All => {
                let fresh = matter
                    .nodes()
                    .values()
                    .flat_map(|node| project::devices(node, connected))
                    .collect();
                (fresh, Box::new(|_| true))
            }
            Dirty::Nodes(nodes) => {
                let fresh = nodes
                    .iter()
                    .filter_map(|&node_id| matter.node(node_id))
                    .flat_map(|node| project::devices(&node, connected))
                    .collect();
                (fresh, Box::new(move |node_id| nodes.contains(&node_id)))
            }
        };

        let mut fresh = fresh;
        let mut state = self.state_mut();
        for device in &mut fresh {
            device.name = state.names.get(&device.id).cloned();
        }
        if state.connected != connected {
            state.connected = connected;
            state.publish(DeviceUpdateKind::Connection { connected });
        }
        let fresh_ids: HashSet<DeviceId> = fresh.iter().map(|device| device.id).collect();
        let mut removed: Vec<DeviceId> = state
            .devices
            .keys()
            .filter(|id| in_scope(id.node_id) && !fresh_ids.contains(id))
            .copied()
            .collect();
        removed.sort_unstable();
        for id in removed {
            state.devices.remove(&id);
            state.publish(DeviceUpdateKind::Removed(id));
        }
        let mut changed: Vec<DeviceState> = fresh
            .into_iter()
            .filter(|device| state.devices.get(&device.id) != Some(device))
            .collect();
        changed.sort_by_key(|device| device.id);
        for device in changed {
            state.devices.insert(device.id, device.clone());
            state.publish(DeviceUpdateKind::Changed(device));
        }
    }
}

impl HubState {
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
                hub.flush(&matter, mem::replace(&mut dirty, Dirty::Nodes(HashSet::new())));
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
        self.hub.state_mut().updates = None;
    }
}
