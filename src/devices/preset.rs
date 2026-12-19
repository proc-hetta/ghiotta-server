use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::devices::{Action, Color, DeviceId, DeviceState};

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Preset {
    pub id: i32,
    pub name: String,
    // Sorted by device id.
    pub devices: Vec<PresetEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PresetEntry {
    pub id: DeviceId,
    pub state: PresetState,
}

// What a device is restored to, frozen from its `DeviceState`. A device that
// was off is only switched off.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PresetState {
    pub on: bool,
    // 1–100 %.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<PresetColor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PresetColor {
    Temperature { kelvin: u16 },
    // Hue in degrees (0–360), saturation in % (0–100).
    Hs { hue: u16, saturation: u8 },
    // CIE 1931 coordinates (0–1).
    Xy { x: f64, y: f64 },
}

impl PresetState {
    #[must_use]
    pub fn freeze(device: &DeviceState) -> Self {
        if !device.on {
            return Self {
                on: false,
                brightness: None,
                color: None,
            };
        }
        let temperature = device
            .color_temperature
            .map(|temperature| PresetColor::Temperature {
                kelvin: temperature.kelvin,
            });
        let color = match device.color {
            Some(Color::Hs { hue, saturation }) => Some(PresetColor::Hs { hue, saturation }),
            Some(Color::Xy { x, y }) => Some(PresetColor::Xy { x, y }),
            // Colour temperature lights have no `color`, only the temperature.
            Some(Color::Temperature) | None => temperature,
        };
        Self {
            on: true,
            brightness: device.brightness.flatten().filter(|&b| b > 0),
            color,
        }
    }

    // In order: the colour first, which a light accepts while off, then the
    // level, which also switches it on.
    #[must_use]
    pub fn actions(&self) -> Vec<Action> {
        if !self.on {
            return vec![Action::Off];
        }
        let color = self.color.map(|color| match color {
            PresetColor::Temperature { kelvin } => Action::SetColorTemperature { kelvin },
            PresetColor::Hs { hue, saturation } => Action::SetColorHs { hue, saturation },
            PresetColor::Xy { x, y } => Action::SetColorXy { x, y },
        });
        let level = self
            .brightness
            .map_or(Action::On, |brightness| Action::SetBrightness {
                brightness,
            });
        color.into_iter().chain([level]).collect()
    }
}
