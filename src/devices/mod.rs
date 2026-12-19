mod actions;
mod attributes;
mod capabilities;
pub mod error;
pub mod event_stream;
mod hub;
pub mod projection;
mod units;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use futures::future::join_all;
use tokio::sync::{MutexGuard, broadcast};
use tokio_util::sync::CancellationToken;

use crate::devices::error::DeviceError;
use crate::matter::MatterClient;
use crate::matter::protocol::{MatterNode, NodeId};
use crate::models::action::Action;
use crate::models::device::{DeviceId, DeviceState};
use crate::models::device_event::{DeviceSnapshot, DeviceUpdate};
use crate::models::preset::{Preset, PresetEntry, PresetState};

// What routes use to reach devices: a cheap `Clone` handle to the device hub,
// whose task keeps every device current from the Matter node cache.
#[derive(Clone)]
pub struct Devices {
    matter: MatterClient,
    hub: Arc<hub::Hub>,
}

impl Devices {
    // `names` and `presets` are the stored ones.
    #[must_use]
    pub fn spawn(
        matter: MatterClient,
        names: HashMap<DeviceId, String>,
        presets: Vec<Preset>,
        shutdown: CancellationToken,
    ) -> Self {
        let hub = hub::Hub::spawn(matter.clone(), names, presets, shutdown);
        Self { matter, hub }
    }

    // The devices of a node that may not have reached the hub yet, e.g. one
    // just commissioned, with their names; in endpoint order.
    #[must_use]
    pub fn devices_of(&self, node: &MatterNode) -> Vec<DeviceState> {
        let mut devices = projection::devices(node, self.matter.is_connected());
        self.hub.name(&mut devices);
        devices
    }

    // Records changed names; devices that exist are published again with
    // their new name.
    pub fn set_names(&self, names: impl IntoIterator<Item = (DeviceId, String)>) {
        self.hub.set_names(names);
    }

    // Forgets the names of a removed node, and takes its devices out of the
    // presets.
    pub fn forget_node(&self, node_id: NodeId) {
        self.hub.forget_node(node_id);
    }

    // The nodes that have names or devices in presets.
    #[must_use]
    pub fn remembered_nodes(&self) -> BTreeSet<NodeId> {
        self.hub.remembered_nodes()
    }

    #[must_use]
    pub fn presets(&self) -> Vec<Preset> {
        self.hub.presets()
    }

    /// # Errors
    ///
    /// Returns [`DeviceError::PresetNotFound`] if no preset has this id.
    pub fn preset(&self, id: i32) -> Result<Preset, DeviceError> {
        self.hub.preset(id).ok_or(DeviceError::PresetNotFound(id))
    }

    // Held while a preset change is saved and then recorded here, so
    // concurrent changes reach the hub in the order they were saved. Removing
    // a node holds it too, as it changes presets.
    pub async fn lock_presets(&self) -> MutexGuard<'_, ()> {
        self.hub.lock_presets().await
    }

    /// The current state of the devices, to save in a preset; each device
    /// once, sorted.
    ///
    /// # Errors
    ///
    /// [`DeviceError::NotFound`] for an unknown device,
    /// [`DeviceError::Offline`] for one whose state may be stale,
    /// [`DeviceError::NotRestorable`] for a sensor.
    pub fn freeze(&self, ids: &[DeviceId]) -> Result<Vec<PresetEntry>, DeviceError> {
        let ids: BTreeSet<DeviceId> = ids.iter().copied().collect();
        ids.into_iter()
            .map(|id| {
                let device = self.get(id)?;
                if !device.online {
                    return Err(DeviceError::Offline(id));
                }
                let state = PresetState::freeze(&device).ok_or(DeviceError::NotRestorable(id))?;
                Ok(PresetEntry { id, state })
            })
            .collect()
    }

    // Restores every device of the preset at once; each device's actions go
    // in order and stop at the first failure.
    pub async fn apply(&self, preset: &Preset) -> Vec<(DeviceId, Result<(), DeviceError>)> {
        join_all(preset.devices.iter().map(|entry| async move {
            for action in entry.state.actions() {
                if let Err(e) = self.perform(entry.id, action).await {
                    return (entry.id, Err(e));
                }
            }
            (entry.id, Ok(()))
        }))
        .await
    }

    // Records a created or changed preset, after it is saved.
    pub fn set_preset(&self, preset: Preset) {
        self.hub.set_preset(preset);
    }

    pub fn remove_preset(&self, id: i32) {
        self.hub.remove_preset(id);
    }

    #[must_use]
    pub fn all(&self) -> Vec<DeviceState> {
        self.hub.all()
    }

    /// # Errors
    ///
    /// Returns [`DeviceError::NotFound`] if no supported device has this id.
    pub fn get(&self, id: DeviceId) -> Result<DeviceState, DeviceError> {
        self.hub.get(id).ok_or(DeviceError::NotFound(id))
    }

    /// The snapshot holds everything up to its `seq`; the receiver gets every
    /// update after it.
    ///
    /// # Errors
    ///
    /// Returns [`DeviceError::Unavailable`] if the hub has stopped.
    pub fn watch(
        &self,
    ) -> Result<(DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>), DeviceError> {
        self.hub.watch().ok_or(DeviceError::Unavailable)
    }

    /// Returns once the device has accepted the command; the new state follows
    /// through the attribute reports.
    ///
    /// # Errors
    ///
    /// [`DeviceError::NotFound`] for an unknown device,
    /// [`DeviceError::Unsupported`] or [`DeviceError::InvalidValue`] for an
    /// action it can't perform, [`DeviceError::Matter`] if sending fails.
    pub async fn perform(&self, id: DeviceId, action: Action) -> Result<(), DeviceError> {
        let node = self
            .matter
            .node(id.node_id)
            .filter(|node| projection::device(node, id.endpoint_id, false).is_some())
            .ok_or(DeviceError::NotFound(id))?;
        // Refused at once: the bridge already says it can't reach the device.
        if !projection::reachable(&node, id.endpoint_id) {
            return Err(DeviceError::Unreachable(id));
        }
        actions::perform(&self.matter, &node, id.endpoint_id, action).await
    }
}
