use std::collections::BTreeSet;
use std::convert::identity;

use strum::IntoEnumIterator;

use crate::devices::attributes::{
    COOL_LIMITS, HEAT_LIMITS, attribute, fan_modes, has, level_range, reading, setpoint_range,
    thermostat_modes,
};
use crate::devices::capabilities::supports;
use crate::devices::units::{
    battery_percent, cie_from_matter, enhanced_hue_to_degrees, from_254, from_hundredths,
    level_to_percent, lux_from_matter, mireds_to_kelvin, open_percent, tenths_to_seconds,
};
use crate::matter::clusters::color_control::{self, ColorModeEnum};
use crate::matter::clusters::descriptor::DeviceTypeStruct;
use crate::matter::clusters::fan_control;
use crate::matter::clusters::occupancy_sensing::{self, OccupancyBitmap};
use crate::matter::clusters::on_off::{self, StartUpOnOffEnum};
use crate::matter::clusters::thermostat::{self, RelayStateBitmap};
use crate::matter::clusters::window_covering::{self, MovementStatus};
use crate::matter::clusters::{
    ClusterAttribute, boolean_state, bridged_device_basic_information, descriptor,
    illuminance_measurement, level_control, power_source, pressure_measurement,
    relative_humidity_measurement, temperature_measurement,
};
use crate::matter::device_types::DeviceType;
use crate::matter::protocol::{EndpointId, MatterNode};
use crate::models::action::ActionKind;
use crate::models::device::{
    Color, ColorTemperature, DeviceId, DeviceKind, DeviceState, DeviceSubtype, FanMode,
    PowerOnBehavior, Setpoint, ThermostatMode, ThermostatRunning,
};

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
    let is = |wanted| device_types.iter().any(|t| t.device_type == wanted);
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
        subtype: subtype(kind, &device_types),
        online: connected && node.available && reachable(node, endpoint_id),
        on: attribute::<on_off::OnOff>(node, endpoint_id),
        power_on_behavior: has::<on_off::StartUpOnOff>(node, endpoint_id).then(|| {
            attribute::<on_off::StartUpOnOff>(node, endpoint_id).and_then(power_on_behavior)
        }),
        fade_seconds: attribute::<level_control::OnOffTransitionTime>(node, endpoint_id)
            .map(tenths_to_seconds),
        brightness: reading::<level_control::CurrentLevel, _, _>(node, endpoint_id, |level| {
            level_to_percent(level, min_level, max_level)
        }),
        color_temperature: color_temperature(node, endpoint_id),
        color: color(node, endpoint_id),
        color_loop: color_loop(node, endpoint_id),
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

// Plugs and mounted relays by the heuristic of the Matter 1.4.2 Device Library
// (§ 5.1, § 5.2): mounted ones have had their own device types since 1.4, often
// next to the plug's for older clients. Before the plug types' revisions of
// 1.4.2 (4 on/off, 5 dimmable) mounted relays were declared as plugs too, so
// those could be either.
fn subtype(kind: DeviceKind, device_types: &[DeviceTypeStruct]) -> Option<DeviceSubtype> {
    let revision = |wanted: DeviceType| {
        device_types
            .iter()
            .find(|device_type| device_type.device_type == wanted)
            .map(|device_type| device_type.revision)
    };
    let listed = |device_type| revision(device_type).is_some();
    let since = |device_type, first| revision(device_type).is_some_and(|found| found >= first);
    match kind {
        DeviceKind::Relay
            if listed(DeviceType::MountedOnOffControl)
                || listed(DeviceType::MountedDimmableLoadControl) =>
        {
            Some(DeviceSubtype::Mounted)
        }
        DeviceKind::Relay
            if since(DeviceType::OnOffPlugInUnit, 4)
                || since(DeviceType::DimmablePlugInUnit, 5) =>
        {
            Some(DeviceSubtype::Plug)
        }
        DeviceKind::Thermostat if listed(DeviceType::RoomAirConditioner) => {
            Some(DeviceSubtype::AirConditioner)
        }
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

// Degrees. A colour loop turns the enhanced hue, and not every light keeps
// `CurrentHue` in step with it. Not by `EnhancedColorMode`: some lights leave it
// as it was when an ordinary hue is set.
fn hue(node: &MatterNode, endpoint_id: EndpointId) -> Option<u16> {
    if color_loop(node, endpoint_id) == Some(true)
        && let Some(hue) = attribute::<color_control::EnhancedCurrentHue>(node, endpoint_id)
    {
        return Some(enhanced_hue_to_degrees(hue));
    }
    attribute::<color_control::CurrentHue>(node, endpoint_id).map(|hue| from_254(hue, 360))
}

fn color_loop(node: &MatterNode, endpoint_id: EndpointId) -> Option<bool> {
    attribute::<color_control::ColorLoopActive>(node, endpoint_id).map(|active| active != 0)
}

fn color(node: &MatterNode, endpoint_id: EndpointId) -> Option<Color> {
    // A light with only colour temperature still reports `ColorMode`.
    if !has::<color_control::CurrentHue>(node, endpoint_id)
        && !has::<color_control::CurrentX>(node, endpoint_id)
    {
        return None;
    }
    Some(
        match attribute::<color_control::ColorMode>(node, endpoint_id)? {
            ColorModeEnum::CurrentHueAndCurrentSaturation => {
                let saturation = attribute::<color_control::CurrentSaturation>(node, endpoint_id)?;
                Color::Hs {
                    hue: hue(node, endpoint_id)?,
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
