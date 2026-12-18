use std::collections::BTreeSet;

use crate::devices::{Color, ColorTemperature, DeviceId, DeviceKind, DeviceState};
use crate::matter::clusters::color_control::{self, ColorModeEnum};
use crate::matter::clusters::{ClusterAttribute, descriptor, level_control, on_off};
use crate::matter::device_types::DeviceType;
use crate::matter::protocol::{AttributePath, EndpointId, MatterNode};

// Pure functions from a Matter node to its devices: no I/O, no state.

// Every supported device of the node, by endpoint.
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
    let kind = device_types
        .iter()
        .find_map(|device_type| kind(device_type.device_type))?;
    // Every supported device type has OnOff; without it the endpoint isn't
    // usable (yet), e.g. during an interview.
    let on = attribute::<on_off::OnOff>(node, endpoint_id)?;
    Some(DeviceState {
        id: DeviceId {
            node_id: node.node_id,
            endpoint_id,
        },
        kind,
        online: connected && node.available,
        on,
        brightness: has::<level_control::CurrentLevel>(node, endpoint_id)
            .then(|| brightness(node, endpoint_id)),
        color_temperature: color_temperature(node, endpoint_id),
        // A light with only colour temperature still reports `ColorMode`.
        color: (has::<color_control::CurrentHue>(node, endpoint_id)
            || has::<color_control::CurrentX>(node, endpoint_id))
        .then(|| color(node, endpoint_id))
        .flatten(),
    })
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
        _ => None,
    }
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
fn has<A: ClusterAttribute>(node: &MatterNode, endpoint_id: EndpointId) -> bool {
    node.attributes
        .contains_key(&AttributePath::of::<A>(endpoint_id))
}

// A missing or malformed attribute is `None`; malformed ones are logged.
fn attribute<A: ClusterAttribute>(node: &MatterNode, endpoint_id: EndpointId) -> Option<A::Value> {
    node.attribute::<A>(endpoint_id)
        .inspect_err(|e| {
            warn!(
                "node {} endpoint {endpoint_id}: unexpected value for attribute {}/{}: {e}",
                node.node_id,
                A::CLUSTER_ID,
                A::ATTRIBUTE_ID
            );
        })
        .ok()
        .flatten()
}

// Level → 1–100 %, scaled between the device's MinLevel and MaxLevel, so the
// lowest level the device accepts is 1 %. `None` if the level is unknown.
fn brightness(node: &MatterNode, endpoint_id: EndpointId) -> Option<u8> {
    let level = attribute::<level_control::CurrentLevel>(node, endpoint_id)??;
    let min = attribute::<level_control::MinLevel>(node, endpoint_id).unwrap_or(1);
    let max = attribute::<level_control::MaxLevel>(node, endpoint_id).unwrap_or(254);
    Some(level_to_percent(level, min, max))
}

fn level_to_percent(level: u8, min: u8, max: u8) -> u8 {
    if max <= min {
        return 100;
    }
    let level = u32::from(level.clamp(min, max) - min);
    let range = u32::from(max - min);
    // 1 + round(level × 99 / range); at most 100, so it fits in a `u8`.
    u8::try_from(1 + (level * 99 + range / 2) / range).unwrap_or(100)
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

fn mireds_to_kelvin(mireds: u16) -> Option<u16> {
    let mireds = u32::from(mireds);
    if mireds == 0 {
        return None;
    }
    u16::try_from((1_000_000 + mireds / 2) / mireds).ok()
}

fn color(node: &MatterNode, endpoint_id: EndpointId) -> Option<Color> {
    Some(
        match attribute::<color_control::ColorMode>(node, endpoint_id)? {
            ColorModeEnum::CurrentHueAndCurrentSaturation => {
                let hue = attribute::<color_control::CurrentHue>(node, endpoint_id)?;
                let saturation = attribute::<color_control::CurrentSaturation>(node, endpoint_id)?;
                Color::Hs {
                    hue: scale(hue, 360),
                    saturation: u8::try_from(scale(saturation, 100)).unwrap_or(100),
                }
            }
            ColorModeEnum::CurrentXAndCurrentY => {
                let x = attribute::<color_control::CurrentX>(node, endpoint_id)?;
                let y = attribute::<color_control::CurrentY>(node, endpoint_id)?;
                Color::Xy {
                    x: cie(x),
                    y: cie(y),
                }
            }
            ColorModeEnum::ColorTemperatureMireds => Color::Temperature,
            ColorModeEnum::Other(_) => return None,
        },
    )
}

// 0–254 → 0–`to`, rounded.
fn scale(value: u8, to: u16) -> u16 {
    let value = u32::from(value.min(254));
    u16::try_from((value * u32::from(to) + 127) / 254).unwrap_or(to)
}

// Matter stores CIE coordinates × 65536; four decimals are plenty.
fn cie(value: u16) -> f64 {
    (f64::from(value) / 65536.0 * 10_000.0).round() / 10_000.0
}
