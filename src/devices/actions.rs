use std::time::Duration;

use crate::devices::attributes::{
    COOL_LIMITS, HEAT_LIMITS, attribute, fan_modes, level_range, setpoint_range, thermostat_modes,
};
use crate::devices::capabilities::supports;
use crate::devices::error::DeviceError;
use crate::devices::units::{
    celsius_to_matter, cie_to_matter, closed_100ths, kelvin_to_mireds, percent_to_level,
    seconds_to_tenths, to_254,
};
use crate::matter::MatterClient;
use crate::matter::clusters::color_control::{
    self, ColorLoopActionEnum, ColorLoopDirectionEnum, ColorLoopSet, ColorModeEnum, MoveToColor,
    MoveToColorTemperature, MoveToHueAndSaturation, UpdateFlagsBitmap,
};
use crate::matter::clusters::fan_control::{self, FanModeEnum};
use crate::matter::clusters::identify::{
    EffectIdentifierEnum, EffectVariantEnum, Identify, TriggerEffect,
};
use crate::matter::clusters::level_control::{self, MoveToLevel, MoveToLevelWithOnOff};
use crate::matter::clusters::on_off::{
    self, Off, On, OnOffControlBitmap, OnWithTimedOff, StartUpOnOffEnum, Toggle,
};
use crate::matter::clusters::thermostat::{self, SystemModeEnum};
use crate::matter::clusters::window_covering::{
    DownOrClose, GoToLiftPercentage, GoToTiltPercentage, StopMotion, UpOrOpen,
};
use crate::matter::clusters::{ClusterAttribute, ClusterCommand, WritableAttribute};
use crate::matter::protocol::{EndpointId, MatterNode};
use crate::models::action::{Action, ActionKind, IdentifyEffect};
use crate::models::device::{FanMode, PowerOnBehavior, ThermostatMode};

// Colour changes made while the light is off apply when it turns on again.
const COLOR_OPTIONS: color_control::OptionsBitmap = color_control::OptionsBitmap::EXECUTE_IF_OFF;
// Colour commands have no "device default" transition; change at once.
const COLOR_TRANSITION: Duration = Duration::ZERO;
// Seconds per turn: the default of Matter before 1.4.2, which left it to the
// device.
const COLOR_LOOP_TIME: u16 = 25;
// `OnWithTimedOff` counts tenths of a second up to 0xFFFE.
const MAX_ON_SECONDS: u16 = 6553;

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
        Action::SetFade { seconds } => send.fade(seconds).await,
        Action::SetBrightness { brightness } => send.brightness(brightness).await,
        Action::SetBrightnessOnly { brightness } => send.brightness_only(brightness).await,
        Action::SetColorTemperature { kelvin } => send.color_temperature(kelvin).await,
        Action::SetColorHs { hue, saturation } => send.color_hs(hue, saturation).await,
        Action::SetColorXy { x, y } => send.color_xy(x, y).await,
        Action::SetColorLoop { active } => send.color_loop(active).await,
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

    // The times for one direction, where the device has them, would win over
    // the common one, so they are cleared.
    async fn fade(&self, seconds: f64) -> Result<(), DeviceError> {
        let tenths = seconds_to_tenths(seconds)
            .ok_or_else(|| DeviceError::InvalidValue(String::from("seconds must be 0–6553.4")))?;
        self.write::<level_control::OnOffTransitionTime>(&tenths)
            .await?;
        self.clear::<level_control::OnTransitionTime, _>().await?;
        self.clear::<level_control::OffTransitionTime, _>().await
    }

    async fn brightness(&self, brightness: u8) -> Result<(), DeviceError> {
        let no_options = level_control::OptionsBitmap::empty();
        // The minimum level would switch the device off: the lowest brightness
        // is one step above it.
        let (min, max) = level_range(self.node, self.endpoint_id);
        let lowest = min.saturating_add(1).min(max);
        self.command(&MoveToLevelWithOnOff {
            level: self.level(brightness)?.max(lowest),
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
        self.end_color_loop().await?;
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
        self.end_color_loop().await?;
        // 360° is the same hue as 0°.
        self.hue_and_saturation(to_254(hue % 360, 360), to_254(u16::from(saturation), 100))
            .await
    }

    // Both 0–254.
    async fn hue_and_saturation(&self, hue: u8, saturation: u8) -> Result<(), DeviceError> {
        self.command(&MoveToHueAndSaturation {
            hue,
            saturation,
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
        self.end_color_loop().await?;
        self.command(&MoveToColor {
            color_x: cie_to_matter(x),
            color_y: cie_to_matter(y),
            transition_time: COLOR_TRANSITION,
            options_mask: COLOR_OPTIONS,
            options_override: COLOR_OPTIONS,
        })
        .await
    }

    async fn color_loop(&self, active: bool) -> Result<(), DeviceError> {
        if !active {
            return self
                .color_loop_set(UpdateFlagsBitmap::empty(), ColorLoopActionEnum::Deactivate)
                .await;
        }
        // The loop only turns the hue: a white light would stay white, and some
        // don't leave the colour temperature mode by themselves.
        let hue = attribute::<color_control::CurrentHue>(self.node, self.endpoint_id);
        let saturation = attribute::<color_control::CurrentSaturation>(self.node, self.endpoint_id);
        let mode = attribute::<color_control::ColorMode>(self.node, self.endpoint_id);
        let is_coloured = mode == Some(ColorModeEnum::CurrentHueAndCurrentSaturation)
            && saturation.is_some_and(|saturation| saturation > 0);
        if let Some(hue) = hue
            && !is_coloured
        {
            self.hue_and_saturation(hue, 254).await?;
        }
        self.color_loop_set(
            UpdateFlagsBitmap::UPDATE_DIRECTION | UpdateFlagsBitmap::UPDATE_TIME,
            ColorLoopActionEnum::ActivateFromEnhancedCurrentHue,
        )
        .await
    }

    // Setting a colour stops the loop, but some lights go on reporting it as
    // active unless told to end it. Not only if `ColorLoopActive` says so: a
    // loop just started may not have been reported yet.
    async fn end_color_loop(&self) -> Result<(), DeviceError> {
        if supports(self.node, self.endpoint_id, ActionKind::SetColorLoop) {
            self.color_loop(false).await?;
        }
        Ok(())
    }

    async fn color_loop_set(
        &self,
        flags: UpdateFlagsBitmap,
        action: ColorLoopActionEnum,
    ) -> Result<(), DeviceError> {
        self.command(&ColorLoopSet {
            update_flags: flags | UpdateFlagsBitmap::UPDATE_ACTION,
            action,
            direction: ColorLoopDirectionEnum::Increment,
            time: COLOR_LOOP_TIME,
            start_hue: 0,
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

    // Sets a nullable attribute to `null`, if the device has a value there.
    async fn clear<A, T>(&self) -> Result<(), DeviceError>
    where
        A: WritableAttribute<Value = Option<T>>,
    {
        match attribute::<A>(self.node, self.endpoint_id) {
            Some(Some(_)) => self.write::<A>(&None).await,
            Some(None) | None => Ok(()),
        }
    }

    async fn write<A: WritableAttribute>(&self, value: &A::Value) -> Result<(), DeviceError> {
        self.matter
            .write_attribute::<A>(self.node.node_id, self.endpoint_id, value)
            .await?;
        Ok(())
    }
}
