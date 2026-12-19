use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::models::action::Action;
use crate::models::device::{Color, DeviceId, DeviceKind, DeviceState, FanMode, ThermostatMode};

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Preset {
    pub id: i32,
    pub name: String,
    /// Sorted by device id.
    pub devices: Vec<PresetEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PresetEntry {
    pub id: DeviceId,
    pub state: PresetState,
}

/// What a device is restored to, frozen from its `DeviceState`; the fields
/// are those of its kind. A light or relay that was off is only switched off.
#[skip_serializing_none]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PresetState {
    /// Lights and relays.
    pub on: Option<bool>,
    /// 1–100 %.
    pub brightness: Option<u8>,
    pub color: Option<PresetColor>,
    /// Covers, % open.
    pub position: Option<u8>,
    pub tilt: Option<u8>,
    /// Thermostats; setpoints in °C. `on` too for those that have it (air
    /// conditioners, some fans). Fans have only `fan_mode`.
    pub mode: Option<ThermostatMode>,
    pub heating_setpoint: Option<f64>,
    pub cooling_setpoint: Option<f64>,
    pub fan_mode: Option<FanMode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PresetColor {
    Temperature {
        kelvin: u16,
    },
    /// Hue in degrees (0–360), saturation in % (0–100).
    Hs {
        hue: u16,
        saturation: u8,
    },
    /// CIE 1931 coordinates (0–1).
    Xy {
        x: f64,
        y: f64,
    },
}

impl PresetState {
    // `None` for a device with nothing to restore: a sensor, or a cover that
    // doesn't know its position.
    #[must_use]
    pub fn freeze(device: &DeviceState) -> Option<Self> {
        let state = match device.kind {
            DeviceKind::Light | DeviceKind::Relay if device.on? => Self {
                on: Some(true),
                brightness: device.brightness.flatten().filter(|&b| b > 0),
                color: light_color(device),
                ..Self::default()
            },
            DeviceKind::Light | DeviceKind::Relay => Self {
                on: Some(false),
                ..Self::default()
            },
            DeviceKind::Cover => Self {
                position: device.position.flatten(),
                tilt: device.tilt.flatten(),
                ..Self::default()
            },
            DeviceKind::Thermostat | DeviceKind::Fan if device.on == Some(false) => Self {
                on: Some(false),
                ..Self::default()
            },
            DeviceKind::Thermostat => Self {
                on: device.on,
                mode: Some(device.mode?),
                heating_setpoint: device.heating_setpoint.map(|setpoint| setpoint.celsius),
                cooling_setpoint: device.cooling_setpoint.map(|setpoint| setpoint.celsius),
                fan_mode: device.fan_mode,
                ..Self::default()
            },
            DeviceKind::Fan => Self {
                on: device.on,
                fan_mode: Some(device.fan_mode?),
                ..Self::default()
            },
            DeviceKind::Sensor => return None,
        };
        (state != Self::default()).then_some(state)
    }

    // In order: a light's colour first, which it accepts while off, then the
    // level, which also switches it on; a thermostat's setpoints before its
    // mode.
    #[must_use]
    pub fn actions(&self) -> Vec<Action> {
        if self.on == Some(false) {
            return vec![Action::Off];
        }
        let color = self.color.map(|color| match color {
            PresetColor::Temperature { kelvin } => Action::SetColorTemperature { kelvin },
            PresetColor::Hs { hue, saturation } => Action::SetColorHs { hue, saturation },
            PresetColor::Xy { x, y } => Action::SetColorXy { x, y },
        });
        let level = self.on.map(|_| {
            self.brightness
                .map_or(Action::On, |brightness| Action::SetBrightness {
                    brightness,
                })
        });
        color
            .into_iter()
            .chain(level)
            .chain(
                self.position
                    .map(|position| Action::SetPosition { position }),
            )
            .chain(self.tilt.map(|tilt| Action::SetTilt { tilt }))
            .chain(
                self.heating_setpoint
                    .map(|celsius| Action::SetHeatingSetpoint { celsius }),
            )
            .chain(
                self.cooling_setpoint
                    .map(|celsius| Action::SetCoolingSetpoint { celsius }),
            )
            .chain(self.mode.map(|mode| Action::SetMode { mode }))
            .chain(
                self.fan_mode
                    .map(|fan_mode| Action::SetFanMode { fan_mode }),
            )
            .collect()
    }
}

// Colour temperature lights have no `color`, only the temperature.
fn light_color(device: &DeviceState) -> Option<PresetColor> {
    match device.color {
        Some(Color::Hs { hue, saturation }) => Some(PresetColor::Hs { hue, saturation }),
        Some(Color::Xy { x, y }) => Some(PresetColor::Xy { x, y }),
        Some(Color::Temperature) | None => {
            device
                .color_temperature
                .map(|temperature| PresetColor::Temperature {
                    kelvin: temperature.kelvin,
                })
        }
    }
}
