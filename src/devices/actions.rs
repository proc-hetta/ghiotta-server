use std::time::Duration;

use tracing::warn;

use crate::devices::project::{
    COOL_LIMITS, HEAT_LIMITS, attribute, fan_modes, has, level_range, setpoint_range,
    thermostat_modes,
};
use crate::devices::units::{
    celsius_to_matter, cie_to_matter, closed_100ths, kelvin_to_mireds, percent_to_level, to_254,
};
use crate::devices::{
    Action, ActionKind, DeviceError, FanMode, IdentifyEffect, PowerOnBehavior, ThermostatMode,
};
use crate::matter::MatterClient;
use crate::matter::clusters::color_control::{
    self, MoveToColor, MoveToColorTemperature, MoveToHueAndSaturation,
};
use crate::matter::clusters::fan_control::{self, FanModeEnum};
use crate::matter::clusters::identify::{
    self, EffectIdentifierEnum, EffectVariantEnum, Identify, TriggerEffect,
};
use crate::matter::clusters::level_control::{self, MoveToLevel, MoveToLevelWithOnOff};
use crate::matter::clusters::on_off::{
    self, Off, On, OnOffControlBitmap, OnWithTimedOff, StartUpOnOffEnum, Toggle,
};
use crate::matter::clusters::thermostat::{self, SystemModeEnum};
use crate::matter::clusters::window_covering::{
    self, DownOrClose, GoToLiftPercentage, GoToTiltPercentage, StopMotion, UpOrOpen,
};
use crate::matter::clusters::{ClusterAttribute, ClusterCommand, WritableAttribute};
use crate::matter::protocol::{EndpointId, MatterNode};

// Colour changes made while the light is off apply when it turns on again.
const COLOR_OPTIONS: color_control::OptionsBitmap = color_control::OptionsBitmap::EXECUTE_IF_OFF;
// Colour commands have no "device default" transition; change at once.
const COLOR_TRANSITION: Duration = Duration::ZERO;
// `OnWithTimedOff` counts tenths of a second up to 0xFFFE.
const MAX_ON_SECONDS: u16 = 6553;

// Whether the endpoint accepts the action's command, by its
// `AcceptedCommandList`. Without the list, by the attributes that come with
// the command's cluster feature, like the optional state fields.
pub(super) fn supports(node: &MatterNode, endpoint_id: EndpointId, action: ActionKind) -> bool {
    use window_covering::OperationalStatus as Cover;

    match action {
        ActionKind::On => accepts::<On, on_off::OnOff>(node, endpoint_id),
        ActionKind::Off => accepts::<Off, on_off::OnOff>(node, endpoint_id),
        ActionKind::Toggle => accepts::<Toggle, on_off::OnOff>(node, endpoint_id),
        ActionKind::OnFor => accepts::<OnWithTimedOff, on_off::OnTime>(node, endpoint_id),
        ActionKind::SetBrightness => {
            accepts::<MoveToLevelWithOnOff, level_control::CurrentLevel>(node, endpoint_id)
        }
        ActionKind::SetBrightnessOnly => {
            accepts::<MoveToLevel, level_control::CurrentLevel>(node, endpoint_id)
        }
        ActionKind::SetColorTemperature => accepts::<
            MoveToColorTemperature,
            color_control::ColorTemperatureMireds,
        >(node, endpoint_id),
        ActionKind::SetColorHs => {
            accepts::<MoveToHueAndSaturation, color_control::CurrentHue>(node, endpoint_id)
        }
        ActionKind::SetColorXy => {
            accepts::<MoveToColor, color_control::CurrentX>(node, endpoint_id)
        }
        ActionKind::Identify => accepts::<Identify, identify::IdentifyTime>(node, endpoint_id),
        // Optional, with no attribute of its own: only if listed.
        ActionKind::TriggerEffect => listed::<TriggerEffect>(node, endpoint_id).unwrap_or(false),
        ActionKind::Open => accepts::<UpOrOpen, Cover>(node, endpoint_id),
        ActionKind::Close => accepts::<DownOrClose, Cover>(node, endpoint_id),
        ActionKind::Stop => accepts::<StopMotion, Cover>(node, endpoint_id),
        ActionKind::SetPosition => accepts::<
            GoToLiftPercentage,
            window_covering::CurrentPositionLiftPercent100ths,
        >(node, endpoint_id),
        ActionKind::SetTilt => accepts::<
            GoToTiltPercentage,
            window_covering::CurrentPositionTiltPercent100ths,
        >(node, endpoint_id),
        // Attributes, written: no command list to check.
        ActionKind::SetPowerOnBehavior => has::<on_off::StartUpOnOff>(node, endpoint_id),
        ActionKind::SetMode => has::<thermostat::SystemMode>(node, endpoint_id),
        ActionKind::SetHeatingSetpoint => {
            has::<thermostat::OccupiedHeatingSetpoint>(node, endpoint_id)
        }
        ActionKind::SetCoolingSetpoint => {
            has::<thermostat::OccupiedCoolingSetpoint>(node, endpoint_id)
        }
        ActionKind::SetFanMode => has::<fan_control::FanMode>(node, endpoint_id),
    }
}

// Whether the endpoint accepts `C`, or, without a usable command list,
// reports `A`.
fn accepts<C: ClusterCommand, A: ClusterAttribute>(
    node: &MatterNode,
    endpoint_id: EndpointId,
) -> bool {
    listed::<C>(node, endpoint_id).unwrap_or_else(|| has::<A>(node, endpoint_id))
}

// Whether the endpoint's `AcceptedCommandList` has `C`; `None` without a
// usable list (a malformed one is logged).
fn listed<C: ClusterCommand>(node: &MatterNode, endpoint_id: EndpointId) -> Option<bool> {
    node.accepts::<C>(endpoint_id)
        .inspect_err(|e| {
            warn!(
                "node {} endpoint {endpoint_id}: unexpected AcceptedCommandList for cluster {}: {e}",
                node.node_id,
                C::CLUSTER_ID
            );
        })
        .ok()
        .flatten()
}

// Turns an action into the Matter command for the endpoint and sends it.
// Actions the device doesn't support are refused, the same way `actions` in
// its state leaves them out. Values outside the domain are rejected; values
// outside the device's own range are clamped to it.
pub(super) async fn perform(
    matter: &MatterClient,
    node: &MatterNode,
    endpoint_id: EndpointId,
    action: Action,
) -> Result<(), DeviceError> {
    let kind = ActionKind::from(action);
    if !supports(node, endpoint_id, kind) {
        return Err(DeviceError::Unsupported(kind));
    }
    let send = Sender {
        matter,
        node,
        endpoint_id,
    };
    // Actions with a value to check or convert have their own method.
    match action {
        Action::On => send.command(&On {}).await,
        Action::Off => send.command(&Off {}).await,
        Action::Toggle => send.command(&Toggle {}).await,
        Action::OnFor { seconds } => {
            check(
                (1..=MAX_ON_SECONDS).contains(&seconds),
                "seconds must be 1–6553",
            )?;
            send.command(&OnWithTimedOff {
                on_off_control: OnOffControlBitmap::empty(),
                on_time: Duration::from_secs(u64::from(seconds)),
                off_wait_time: Duration::ZERO,
            })
            .await
        }
        Action::SetPowerOnBehavior { power_on_behavior } => {
            send.write::<on_off::StartUpOnOff>(&start_up_on_off(power_on_behavior))
                .await
        }
        Action::SetBrightness { brightness } => send.brightness(brightness).await,
        Action::SetBrightnessOnly { brightness } => send.brightness_only(brightness).await,
        Action::SetColorTemperature { kelvin } => send.color_temperature(kelvin).await,
        Action::SetColorHs { hue, saturation } => send.color_hs(hue, saturation).await,
        Action::SetColorXy { x, y } => send.color_xy(x, y).await,
        Action::Identify { seconds } => {
            send.command(&Identify {
                identify_time: Duration::from_secs(u64::from(seconds)),
            })
            .await
        }
        Action::TriggerEffect { effect } => {
            send.command(&TriggerEffect {
                effect_identifier: effect_identifier(effect),
                effect_variant: EffectVariantEnum::Default,
            })
            .await
        }
        Action::Open => send.command(&UpOrOpen {}).await,
        Action::Close => send.command(&DownOrClose {}).await,
        Action::Stop => send.command(&StopMotion {}).await,
        Action::SetPosition { position } => {
            check(position <= 100, "position must be 0–100")?;
            send.command(&GoToLiftPercentage {
                lift_percent100ths_value: closed_100ths(position),
            })
            .await
        }
        Action::SetTilt { tilt } => {
            check(tilt <= 100, "tilt must be 0–100")?;
            send.command(&GoToTiltPercentage {
                tilt_percent100ths_value: closed_100ths(tilt),
            })
            .await
        }
        Action::SetMode { mode } => send.mode(mode).await,
        Action::SetFanMode { fan_mode } => send.fan_mode(fan_mode).await,
        Action::SetHeatingSetpoint { celsius } => {
            send.setpoint::<
                thermostat::OccupiedHeatingSetpoint,
                thermostat::MinHeatSetpointLimit,
                thermostat::MaxHeatSetpointLimit,
            >(celsius, HEAT_LIMITS)
            .await
        }
        Action::SetCoolingSetpoint { celsius } => {
            send.setpoint::<
                thermostat::OccupiedCoolingSetpoint,
                thermostat::MinCoolSetpointLimit,
                thermostat::MaxCoolSetpointLimit,
            >(celsius, COOL_LIMITS)
            .await
        }
    }
}

fn start_up_on_off(behavior: PowerOnBehavior) -> Option<StartUpOnOffEnum> {
    match behavior {
        PowerOnBehavior::Off => Some(StartUpOnOffEnum::Off),
        PowerOnBehavior::On => Some(StartUpOnOffEnum::On),
        PowerOnBehavior::Toggle => Some(StartUpOnOffEnum::Toggle),
        PowerOnBehavior::Previous => None,
    }
}

fn effect_identifier(effect: IdentifyEffect) -> EffectIdentifierEnum {
    match effect {
        IdentifyEffect::Blink => EffectIdentifierEnum::Blink,
        IdentifyEffect::Breathe => EffectIdentifierEnum::Breathe,
        IdentifyEffect::Okay => EffectIdentifierEnum::Okay,
        IdentifyEffect::ChannelChange => EffectIdentifierEnum::ChannelChange,
        IdentifyEffect::Finish => EffectIdentifierEnum::FinishEffect,
        IdentifyEffect::Stop => EffectIdentifierEnum::StopEffect,
    }
}

fn check(valid: bool, message: &str) -> Result<(), DeviceError> {
    if valid {
        Ok(())
    } else {
        Err(DeviceError::InvalidValue(String::from(message)))
    }
}

struct Sender<'a> {
    matter: &'a MatterClient,
    node: &'a MatterNode,
    endpoint_id: EndpointId,
}

impl Sender<'_> {
    async fn command<C: ClusterCommand<Response = ()>>(
        &self,
        command: &C,
    ) -> Result<(), DeviceError> {
        self.matter
            .invoke(self.node.node_id, self.endpoint_id, command)
            .await?;
        Ok(())
    }

    async fn brightness(&self, brightness: u8) -> Result<(), DeviceError> {
        let no_options = level_control::OptionsBitmap::empty();
        self.command(&MoveToLevelWithOnOff {
            level: self.level(brightness)?,
            transition_time: None,
            options_mask: no_options,
            options_override: no_options,
        })
        .await
    }

    // Applied while the device is off too, without switching it on.
    async fn brightness_only(&self, brightness: u8) -> Result<(), DeviceError> {
        let if_off = level_control::OptionsBitmap::EXECUTE_IF_OFF;
        self.command(&MoveToLevel {
            level: self.level(brightness)?,
            transition_time: None,
            options_mask: if_off,
            options_override: if_off,
        })
        .await
    }

    // 1–100 % → the device's level.
    fn level(&self, brightness: u8) -> Result<u8, DeviceError> {
        check((1..=100).contains(&brightness), "brightness must be 1–100")?;
        let (min, max) = level_range(self.node, self.endpoint_id);
        Ok(percent_to_level(brightness, min, max))
    }

    // Clamped into the light's physical range, when it reports one.
    async fn color_temperature(&self, kelvin: u16) -> Result<(), DeviceError> {
        let mireds = kelvin_to_mireds(kelvin)
            .ok_or_else(|| DeviceError::InvalidValue(String::from("kelvin must be above 15")))?;
        let min =
            attribute::<color_control::ColorTempPhysicalMinMireds>(self.node, self.endpoint_id);
        let max =
            attribute::<color_control::ColorTempPhysicalMaxMireds>(self.node, self.endpoint_id);
        let mireds = min.map_or(mireds, |min| mireds.max(min));
        self.command(&MoveToColorTemperature {
            color_temperature_mireds: max.map_or(mireds, |max| mireds.min(max)),
            transition_time: COLOR_TRANSITION,
            options_mask: COLOR_OPTIONS,
            options_override: COLOR_OPTIONS,
        })
        .await
    }

    async fn color_hs(&self, hue: u16, saturation: u8) -> Result<(), DeviceError> {
        check(hue <= 360, "hue must be 0–360")?;
        check(saturation <= 100, "saturation must be 0–100")?;
        self.command(&MoveToHueAndSaturation {
            // 360° is the same hue as 0°.
            hue: to_254(hue % 360, 360),
            saturation: to_254(u16::from(saturation), 100),
            transition_time: COLOR_TRANSITION,
            options_mask: COLOR_OPTIONS,
            options_override: COLOR_OPTIONS,
        })
        .await
    }

    async fn color_xy(&self, x: f64, y: f64) -> Result<(), DeviceError> {
        let unit = 0.0..=1.0;
        check(
            unit.contains(&x) && unit.contains(&y),
            "x and y must be 0–1",
        )?;
        self.command(&MoveToColor {
            color_x: cie_to_matter(x),
            color_y: cie_to_matter(y),
            transition_time: COLOR_TRANSITION,
            options_mask: COLOR_OPTIONS,
            options_override: COLOR_OPTIONS,
        })
        .await
    }

    async fn mode(&self, mode: ThermostatMode) -> Result<(), DeviceError> {
        check(
            thermostat_modes(self.node, self.endpoint_id).contains(&mode),
            "the thermostat doesn't offer this mode",
        )?;
        self.write::<thermostat::SystemMode>(&SystemModeEnum::from(u8::from(mode)))
            .await
    }

    async fn fan_mode(&self, fan_mode: FanMode) -> Result<(), DeviceError> {
        check(
            fan_modes(self.node, self.endpoint_id).contains(&fan_mode),
            "the device doesn't offer this fan mode",
        )?;
        self.write::<fan_control::FanMode>(&FanModeEnum::from(u8::from(fan_mode)))
            .await
    }

    // °C, clamped into the thermostat's range.
    async fn setpoint<S, Min, Max>(
        &self,
        celsius: f64,
        defaults: (i16, i16),
    ) -> Result<(), DeviceError>
    where
        S: WritableAttribute<Value = i16>,
        Min: ClusterAttribute<Value = i16>,
        Max: ClusterAttribute<Value = i16>,
    {
        let value = celsius_to_matter(celsius)
            .ok_or_else(|| DeviceError::InvalidValue(String::from("temperature out of range")))?;
        let (min, max) = setpoint_range::<Min, Max>(self.node, self.endpoint_id, defaults);
        // Not `clamp`, which panics if a device reports min > max.
        self.write::<S>(&value.max(min).min(max)).await
    }

    async fn write<A: WritableAttribute>(&self, value: &A::Value) -> Result<(), DeviceError> {
        self.matter
            .write_attribute::<A>(self.node.node_id, self.endpoint_id, value)
            .await?;
        Ok(())
    }
}
