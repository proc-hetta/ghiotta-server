use std::collections::{BTreeSet, HashSet};
use std::convert::identity;
use std::sync::LazyLock;

use parking_lot::Mutex;
use strum::IntoEnumIterator;
use tracing::warn;

use crate::devices::actions::supports;
use crate::devices::units::{
    battery_percent, cie_from_matter, from_254, from_hundredths, level_to_percent, lux_from_matter,
    mireds_to_kelvin, open_percent,
};
use crate::devices::{
    ActionKind, Color, ColorTemperature, DeviceId, DeviceKind, DeviceState, FanMode,
    PowerOnBehavior, Setpoint, ThermostatMode, ThermostatRunning,
};
use crate::matter::clusters::color_control::{self, ColorModeEnum};
use crate::matter::clusters::fan_control::{self, FanModeSequenceEnum};
use crate::matter::clusters::occupancy_sensing::{self, OccupancyBitmap};
use crate::matter::clusters::on_off::{self, StartUpOnOffEnum};
use crate::matter::clusters::thermostat::{
    self, ControlSequenceOfOperationEnum as Sequence, RelayStateBitmap,
};
use crate::matter::clusters::window_covering::{self, MovementStatus};
use crate::matter::clusters::{
    ClusterAttribute, boolean_state, bridged_device_basic_information, descriptor,
    illuminance_measurement, level_control, power_source, pressure_measurement,
    relative_humidity_measurement, temperature_measurement,
};
use crate::matter::device_types::DeviceType;
use crate::matter::protocol::{AttributePath, EndpointId, MatterNode, NodeId};

// Pure functions from a Matter node to its devices: no I/O, no state.

// Every supported device of the node, in endpoint order.
#[must_use]
pub fn devices(node: &MatterNode, connected: bool) -> Vec<DeviceState> {
    endpoints(node)
        .into_iter()
        .filter_map(|endpoint_id| device(node, endpoint_id, connected))
        .collect()
}

// The device on one endpoint, if it is a supported kind. The device type only
// decides the kind; optional fields follow the attributes the endpoint
// actually reports, since devices don't always implement everything their
// type suggests (each optional cluster feature brings its own attributes).
#[must_use]
pub fn device(node: &MatterNode, endpoint_id: EndpointId, connected: bool) -> Option<DeviceState> {
    let device_types = attribute::<descriptor::DeviceTypeList>(node, endpoint_id)?;
    let is = |wanted: DeviceType| {
        device_types
            .iter()
            .any(|device_type| device_type.device_type == wanted)
    };
    let kind = device_types
        .iter()
        .filter_map(|device_type| kind(device_type.device_type))
        .min()?;
    let (min_level, max_level) = level_range(node, endpoint_id);
    let state_value = || attribute::<boolean_state::StateValue>(node, endpoint_id);
    let state = DeviceState {
        id: DeviceId {
            node_id: node.node_id,
            endpoint_id,
        },
        name: None,
        kind,
        online: connected && node.available && reachable(node, endpoint_id),
        on: attribute::<on_off::OnOff>(node, endpoint_id),
        power_on_behavior: has::<on_off::StartUpOnOff>(node, endpoint_id).then(|| {
            attribute::<on_off::StartUpOnOff>(node, endpoint_id).and_then(power_on_behavior)
        }),
        brightness: reading::<level_control::CurrentLevel, _, _>(node, endpoint_id, |level| {
            level_to_percent(level, min_level, max_level)
        }),
        color_temperature: color_temperature(node, endpoint_id),
        // A light with only colour temperature still reports `ColorMode`.
        color: (has::<color_control::CurrentHue>(node, endpoint_id)
            || has::<color_control::CurrentX>(node, endpoint_id))
        .then(|| color(node, endpoint_id))
        .flatten(),
        temperature: reading::<temperature_measurement::MeasuredValue, _, _>(
            node,
            endpoint_id,
            from_hundredths,
        )
        .or_else(|| {
            reading::<thermostat::LocalTemperature, _, _>(node, endpoint_id, from_hundredths)
        }),
        humidity: reading::<relative_humidity_measurement::MeasuredValue, _, _>(
            node,
            endpoint_id,
            from_hundredths,
        ),
        pressure: reading::<pressure_measurement::MeasuredValue, _, _>(node, endpoint_id, identity),
        illuminance: reading::<illuminance_measurement::MeasuredValue, _, _>(
            node,
            endpoint_id,
            lux_from_matter,
        ),
        occupied: attribute::<occupancy_sensing::Occupancy>(node, endpoint_id)
            .map(|occupancy| occupancy.contains(OccupancyBitmap::OCCUPIED)),
        contact: is(DeviceType::ContactSensor).then(state_value).flatten(),
        leak: is(DeviceType::WaterLeakDetector)
            .then(state_value)
            .flatten(),
        battery: battery(node, endpoint_id),
        position: reading::<window_covering::CurrentPositionLiftPercent100ths, _, _>(
            node,
            endpoint_id,
            open_percent,
        ),
        target_position: reading::<window_covering::TargetPositionLiftPercent100ths, _, _>(
            node,
            endpoint_id,
            open_percent,
        ),
        tilt: reading::<window_covering::CurrentPositionTiltPercent100ths, _, _>(
            node,
            endpoint_id,
            open_percent,
        ),
        moving: attribute::<window_covering::OperationalStatus>(node, endpoint_id)
            .map(|status| status.global() != MovementStatus::Stopped),
        mode: attribute::<thermostat::SystemMode>(node, endpoint_id)
            .and_then(|mode| ThermostatMode::try_from(u8::from(mode)).ok()),
        modes: has::<thermostat::SystemMode>(node, endpoint_id)
            .then(|| thermostat_modes(node, endpoint_id)),
        heating_setpoint: setpoint::<
            thermostat::OccupiedHeatingSetpoint,
            thermostat::MinHeatSetpointLimit,
            thermostat::MaxHeatSetpointLimit,
        >(node, endpoint_id, HEAT_LIMITS),
        cooling_setpoint: setpoint::<
            thermostat::OccupiedCoolingSetpoint,
            thermostat::MinCoolSetpointLimit,
            thermostat::MaxCoolSetpointLimit,
        >(node, endpoint_id, COOL_LIMITS),
        running: attribute::<thermostat::ThermostatRunningState>(node, endpoint_id)
            .map(thermostat_running),
        fan_mode: attribute::<fan_control::FanMode>(node, endpoint_id)
            .and_then(|mode| FanMode::try_from(u8::from(mode)).ok()),
        fan_modes: has::<fan_control::FanMode>(node, endpoint_id)
            .then(|| fan_modes(node, endpoint_id)),
        actions: ActionKind::iter()
            .filter(|&action| supports(node, endpoint_id, action))
            .collect(),
    };
    is_ready(&state).then_some(state)
}

// Without its main attribute the endpoint isn't usable (yet), e.g. during an
// interview.
fn is_ready(state: &DeviceState) -> bool {
    match state.kind {
        DeviceKind::Light | DeviceKind::Relay => state.on.is_some(),
        DeviceKind::Cover => state.moving.is_some(),
        DeviceKind::Thermostat => state.modes.is_some(),
        DeviceKind::Fan => state.fan_modes.is_some(),
        DeviceKind::Sensor => {
            state.temperature.is_some()
                || state.humidity.is_some()
                || state.pressure.is_some()
                || state.illuminance.is_some()
                || state.occupied.is_some()
                || state.contact.is_some()
                || state.leak.is_some()
        }
    }
}

fn kind(device_type: DeviceType) -> Option<DeviceKind> {
    match device_type {
        DeviceType::OnOffLight
        | DeviceType::DimmableLight
        | DeviceType::ColorTemperatureLight
        | DeviceType::ExtendedColorLight => Some(DeviceKind::Light),
        DeviceType::OnOffPlugInUnit
        | DeviceType::DimmablePlugInUnit
        | DeviceType::MountedOnOffControl
        | DeviceType::MountedDimmableLoadControl => Some(DeviceKind::Relay),
        DeviceType::WindowCovering => Some(DeviceKind::Cover),
        DeviceType::Thermostat | DeviceType::RoomAirConditioner => Some(DeviceKind::Thermostat),
        DeviceType::Fan => Some(DeviceKind::Fan),
        DeviceType::ContactSensor
        | DeviceType::WaterLeakDetector
        | DeviceType::LightSensor
        | DeviceType::OccupancySensor
        | DeviceType::TemperatureSensor
        | DeviceType::PressureSensor
        | DeviceType::HumiditySensor => Some(DeviceKind::Sensor),
        _ => None,
    }
}

// Whether a device behind a bridge can be reached, by the `Reachable` of its
// bridged node: its own endpoint, or for a composed device the endpoint whose
// parts include it. True for devices not behind a bridge.
pub(super) fn reachable(node: &MatterNode, endpoint_id: EndpointId) -> bool {
    let reachable =
        |endpoint_id| attribute::<bridged_device_basic_information::Reachable>(node, endpoint_id);
    reachable(endpoint_id)
        .or_else(|| {
            endpoints(node)
                .into_iter()
                .filter(|&parent| {
                    attribute::<descriptor::PartsList>(node, parent)
                        .is_some_and(|parts| parts.contains(&endpoint_id))
                })
                .find_map(reachable)
        })
        .unwrap_or(true)
}

// Endpoints are the ones with a Descriptor, which every endpoint has.
fn endpoints(node: &MatterNode) -> BTreeSet<EndpointId> {
    node.attributes
        .keys()
        .filter(|path| {
            path.cluster_id == descriptor::DeviceTypeList::CLUSTER_ID
                && path.attribute_id == descriptor::DeviceTypeList::ATTRIBUTE_ID
        })
        .map(|path| path.endpoint_id)
        .collect()
}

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
fn reading<A, T, U>(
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

// The endpoint's own power source, or the node's on the root endpoint.
#[expect(
    clippy::option_option,
    reason = "absent and unknown differ, as in `DeviceState`"
)]
fn battery(node: &MatterNode, endpoint_id: EndpointId) -> Option<Option<u8>> {
    [endpoint_id, EndpointId(0)]
        .into_iter()
        .find_map(|endpoint_id| {
            reading::<power_source::BatPercentRemaining, _, _>(node, endpoint_id, battery_percent)
        })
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

fn setpoint<S, Min, Max>(
    node: &MatterNode,
    endpoint_id: EndpointId,
    defaults: (i16, i16),
) -> Option<Setpoint>
where
    S: ClusterAttribute<Value = i16>,
    Min: ClusterAttribute<Value = i16>,
    Max: ClusterAttribute<Value = i16>,
{
    let celsius = attribute::<S>(node, endpoint_id)?;
    let (min, max) = setpoint_range::<Min, Max>(node, endpoint_id, defaults);
    Some(Setpoint {
        celsius: from_hundredths(celsius),
        min: from_hundredths(min),
        max: from_hundredths(max),
    })
}

// `None` for a value we don't know (or a malformed one).
fn power_on_behavior(start_up: Option<StartUpOnOffEnum>) -> Option<PowerOnBehavior> {
    match start_up {
        None => Some(PowerOnBehavior::Previous),
        Some(StartUpOnOffEnum::Off) => Some(PowerOnBehavior::Off),
        Some(StartUpOnOffEnum::On) => Some(PowerOnBehavior::On),
        Some(StartUpOnOffEnum::Toggle) => Some(PowerOnBehavior::Toggle),
        Some(StartUpOnOffEnum::Other(_)) => None,
    }
}

// Heating or cooling wins over the fan, which usually runs with them.
fn thermostat_running(state: RelayStateBitmap) -> ThermostatRunning {
    if state.intersects(RelayStateBitmap::HEAT | RelayStateBitmap::HEAT_STAGE_2) {
        ThermostatRunning::Heating
    } else if state.intersects(RelayStateBitmap::COOL | RelayStateBitmap::COOL_STAGE_2) {
        ThermostatRunning::Cooling
    } else if state.intersects(
        RelayStateBitmap::FAN | RelayStateBitmap::FAN_STAGE_2 | RelayStateBitmap::FAN_STAGE_3,
    ) {
        ThermostatRunning::Fan
    } else {
        ThermostatRunning::Idle
    }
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

fn color_temperature(node: &MatterNode, endpoint_id: EndpointId) -> Option<ColorTemperature> {
    let mireds = attribute::<color_control::ColorTemperatureMireds>(node, endpoint_id)?;
    let min_mireds = attribute::<color_control::ColorTempPhysicalMinMireds>(node, endpoint_id)?;
    let max_mireds = attribute::<color_control::ColorTempPhysicalMaxMireds>(node, endpoint_id)?;
    Some(ColorTemperature {
        kelvin: mireds_to_kelvin(mireds)?,
        // More mireds is warmer, i.e. fewer kelvin.
        min_kelvin: mireds_to_kelvin(max_mireds)?,
        max_kelvin: mireds_to_kelvin(min_mireds)?,
    })
}

fn color(node: &MatterNode, endpoint_id: EndpointId) -> Option<Color> {
    Some(
        match attribute::<color_control::ColorMode>(node, endpoint_id)? {
            ColorModeEnum::CurrentHueAndCurrentSaturation => {
                let hue = attribute::<color_control::CurrentHue>(node, endpoint_id)?;
                let saturation = attribute::<color_control::CurrentSaturation>(node, endpoint_id)?;
                Color::Hs {
                    hue: from_254(hue, 360),
                    saturation: u8::try_from(from_254(saturation, 100)).unwrap_or(100),
                }
            }
            ColorModeEnum::CurrentXAndCurrentY => {
                let x = attribute::<color_control::CurrentX>(node, endpoint_id)?;
                let y = attribute::<color_control::CurrentY>(node, endpoint_id)?;
                Color::Xy {
                    x: cie_from_matter(x),
                    y: cie_from_matter(y),
                }
            }
            ColorModeEnum::ColorTemperatureMireds => Color::Temperature,
            ColorModeEnum::Other(_) => return None,
        },
    )
}
