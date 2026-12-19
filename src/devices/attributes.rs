use std::collections::HashSet;
use std::sync::LazyLock;

use parking_lot::Mutex;
use tracing::warn;

use crate::matter::clusters::fan_control::{self, FanModeSequenceEnum};
use crate::matter::clusters::thermostat::{self, ControlSequenceOfOperationEnum as Sequence};
use crate::matter::clusters::{ClusterAttribute, level_control};
use crate::matter::protocol::{AttributePath, EndpointId, MatterNode, NodeId};
use crate::models::device::{FanMode, ThermostatMode};

// Reading a node's attributes, shared by the projection and the actions.

// Whether the endpoint reports the attribute at all, even as `null`.
pub(super) fn has<A: ClusterAttribute>(node: &MatterNode, endpoint_id: EndpointId) -> bool {
    node.attributes
        .contains_key(&AttributePath::of::<A>(endpoint_id))
}

// A missing or malformed attribute is `None`; malformed ones are logged.
pub(super) fn attribute<A: ClusterAttribute>(
    node: &MatterNode,
    endpoint_id: EndpointId,
) -> Option<A::Value> {
    node.attribute::<A>(endpoint_id)
        .inspect_err(|e| log_malformed(node, AttributePath::of::<A>(endpoint_id), e))
        .ok()
        .flatten()
}

// The malformed values logged so far. Devices are projected again on every
// report of their node, so each is logged once, not every time.
static LOGGED_MALFORMED: LazyLock<Mutex<HashSet<(NodeId, AttributePath)>>> =
    LazyLock::new(Mutex::default);

pub(super) fn log_malformed(node: &MatterNode, path: AttributePath, e: &serde_json::Error) {
    if LOGGED_MALFORMED.lock().insert((node.node_id, path)) {
        warn!(
            "node {}: unexpected value for attribute {path}: {e}",
            node.node_id
        );
    }
}

// A nullable attribute, converted: `None` if the endpoint doesn't report it,
// `Some(None)` if it does but the value is unknown (or malformed).
#[expect(
    clippy::option_option,
    reason = "absent and unknown differ, as in `DeviceState`"
)]
pub(super) fn reading<A, T, U>(
    node: &MatterNode,
    endpoint_id: EndpointId,
    convert: impl FnOnce(T) -> U,
) -> Option<Option<U>>
where
    A: ClusterAttribute<Value = Option<T>>,
{
    has::<A>(node, endpoint_id).then(|| attribute::<A>(node, endpoint_id).flatten().map(convert))
}

// The device's MinLevel and MaxLevel, or the Matter defaults 1 and 254.
pub(super) fn level_range(node: &MatterNode, endpoint_id: EndpointId) -> (u8, u8) {
    (
        attribute::<level_control::MinLevel>(node, endpoint_id).unwrap_or(1),
        attribute::<level_control::MaxLevel>(node, endpoint_id).unwrap_or(254),
    )
}

// Setpoint limits when the thermostat doesn't report them: the Matter
// defaults, in hundredths of a degree.
pub(super) const HEAT_LIMITS: (i16, i16) = (700, 3000);
pub(super) const COOL_LIMITS: (i16, i16) = (1600, 3200);

// The thermostat's setpoint limits, or `defaults`.
pub(super) fn setpoint_range<Min, Max>(
    node: &MatterNode,
    endpoint_id: EndpointId,
    defaults: (i16, i16),
) -> (i16, i16)
where
    Min: ClusterAttribute<Value = i16>,
    Max: ClusterAttribute<Value = i16>,
{
    (
        attribute::<Min>(node, endpoint_id).unwrap_or(defaults.0),
        attribute::<Max>(node, endpoint_id).unwrap_or(defaults.1),
    )
}

// The modes `set_fan_mode` accepts, by the fan's mode sequence; off and high
// are mandatory, so they are all an unknown sequence gets.
pub(super) fn fan_modes(node: &MatterNode, endpoint_id: EndpointId) -> Vec<FanMode> {
    use FanMode::{Auto, High, Low, Medium, Off};
    match attribute::<fan_control::FanModeSequence>(node, endpoint_id) {
        Some(FanModeSequenceEnum::OffLowMedHigh) => vec![Off, Low, Medium, High],
        Some(FanModeSequenceEnum::OffLowHigh) => vec![Off, Low, High],
        Some(FanModeSequenceEnum::OffLowMedHighAuto) => vec![Off, Low, Medium, High, Auto],
        Some(FanModeSequenceEnum::OffLowHighAuto) => vec![Off, Low, High, Auto],
        Some(FanModeSequenceEnum::OffHighAuto) => vec![Off, High, Auto],
        Some(FanModeSequenceEnum::OffHigh | FanModeSequenceEnum::Other(_)) | None => {
            vec![Off, High]
        }
    }
}

// The modes `set_mode` accepts, by the thermostat's control sequence, or by
// the setpoints it has when the sequence is unknown. Auto needs both and the
// AutoMode feature, which brings `MinSetpointDeadBand`.
pub(super) fn thermostat_modes(node: &MatterNode, endpoint_id: EndpointId) -> Vec<ThermostatMode> {
    let (heat, cool) = match attribute::<thermostat::ControlSequenceOfOperation>(node, endpoint_id)
    {
        Some(Sequence::CoolingOnly | Sequence::CoolingWithReheat) => (false, true),
        Some(Sequence::HeatingOnly | Sequence::HeatingWithReheat) => (true, false),
        Some(Sequence::CoolingAndHeating | Sequence::CoolingAndHeatingWithReheat) => (true, true),
        Some(Sequence::Other(_)) | None => (
            has::<thermostat::OccupiedHeatingSetpoint>(node, endpoint_id),
            has::<thermostat::OccupiedCoolingSetpoint>(node, endpoint_id),
        ),
    };
    let auto = heat && cool && has::<thermostat::MinSetpointDeadBand>(node, endpoint_id);
    [
        (true, ThermostatMode::Off),
        (heat, ThermostatMode::Heat),
        (cool, ThermostatMode::Cool),
        (auto, ThermostatMode::Auto),
    ]
    .into_iter()
    .filter_map(|(offered, mode)| offered.then_some(mode))
    .collect()
}
