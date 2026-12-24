use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use strum::{EnumDiscriminants, EnumIter};

use crate::models::device::{FanMode, PowerOnBehavior, ThermostatMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IdentifyEffect {
    Blink,
    Breathe,
    // Confirms an action, e.g. a green flash.
    Okay,
    ChannelChange,
    // Ends the current effect after its current cycle.
    Finish,
    // Ends the current effect at once.
    Stop,
}

/// What a client asks a device to do, in the API's units. `ActionKind` is
/// the same list without the values, named like the `action` tag.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, EnumDiscriminants)]
#[serde(tag = "action", rename_all = "snake_case")]
#[strum_discriminants(name(ActionKind), derive(Serialize, JsonSchema, EnumIter))]
#[strum_discriminants(serde(rename_all = "snake_case"))]
pub enum Action {
    On,
    Off,
    Toggle,
    // Switches the device on, and off again after at least `seconds`.
    OnFor {
        #[schemars(range(min = 1, max = 6553))]
        seconds: u16,
    },
    // One of `off`, `on`, `toggle`, `previous`.
    SetPowerOnBehavior {
        power_on_behavior: PowerOnBehavior,
    },
    // How long `on`, `off`, `toggle` and brightness changes take to fade; to
    // the tenth of a second.
    SetFade {
        #[schemars(range(min = 0.0, max = 6553.4))]
        seconds: f64,
    },
    // Also switches the device on.
    SetBrightness {
        #[schemars(range(min = 1, max = 100))]
        brightness: u8,
    },
    // Doesn't switch the device on or off: a light that is off shows it when
    // it next turns on.
    SetBrightnessOnly {
        #[schemars(range(min = 1, max = 100))]
        brightness: u8,
    },
    // Clamped to the light's range.
    SetColorTemperature {
        kelvin: u16,
    },
    SetColorHs {
        #[schemars(range(max = 360))]
        hue: u16,
        #[schemars(range(max = 100))]
        saturation: u8,
    },
    SetColorXy {
        #[schemars(range(min = 0.0, max = 1.0))]
        x: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        y: f64,
    },
    // Cycles through all the hues until stopped, or until another colour is
    // set. A light showing white is given full saturation first, and one that
    // is off cycles once it turns on. Stopping brings back the hue from before
    // the loop, but not the white.
    SetColorLoop {
        active: bool,
    },
    // Zero stops identifying.
    Identify {
        seconds: u16,
    },
    // A visual effect, e.g. to find a light.
    TriggerEffect {
        effect: IdentifyEffect,
    },
    Open,
    Close,
    Stop,
    // % open.
    SetPosition {
        #[schemars(range(max = 100))]
        position: u8,
    },
    // % open.
    SetTilt {
        #[schemars(range(max = 100))]
        tilt: u8,
    },
    // One of the thermostat's `modes`.
    SetMode {
        mode: ThermostatMode,
    },
    // °C, clamped to the thermostat's range.
    SetHeatingSetpoint {
        celsius: f64,
    },
    SetCoolingSetpoint {
        celsius: f64,
    },
    // One of the device's `fan_modes`.
    SetFanMode {
        fan_mode: FanMode,
    },
}
