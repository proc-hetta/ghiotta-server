use std::time::Duration;

use tracing::warn;

use crate::devices::project::{
    COOL_LIMITS, HEAT_LIMITS, attribute, fan_modes, has, level_range, setpoint_range,
    thermostat_modes,
};
use crate::devices::units::{
    celsius_to_matter, cie_to_matter, closed_100ths, kelvin_to_mireds, percent_to_level, to_254,
};
use crate::devices::{Action, ActionKind, DeviceError, FanMode, ThermostatMode};
use crate::matter::MatterClient;
use crate::matter::clusters::color_control::{
    self, MoveToColor, MoveToColorTemperature, MoveToHueAndSaturation,
};
use crate::matter::clusters::fan_control::{self, FanModeEnum};
use crate::matter::clusters::identify::{self, Identify};
use crate::matter::clusters::level_control::{self, MoveToLevelWithOnOff};
use crate::matter::clusters::on_off::{self, Off, On, Toggle};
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

// Whether the endpoint accepts the action's command, by its
// `AcceptedCommandList`. Without the list, by the attributes that come with
// the command's cluster feature, like the optional state fields.
pub(super) fn supports(node: &MatterNode, endpoint_id: EndpointId, action: ActionKind) -> bool {
    let has_cover = has::<window_covering::OperationalStatus>(node, endpoint_id);
    match action {
        ActionKind::On => accepts::<On>(node, endpoint_id, has::<on_off::OnOff>(node, endpoint_id)),
        ActionKind::Off => {
            accepts::<Off>(node, endpoint_id, has::<on_off::OnOff>(node, endpoint_id))
        }
        ActionKind::Toggle => {
            accepts::<Toggle>(node, endpoint_id, has::<on_off::OnOff>(node, endpoint_id))
        }
        ActionKind::SetBrightness => accepts::<MoveToLevelWithOnOff>(
            node,
            endpoint_id,
            has::<level_control::CurrentLevel>(node, endpoint_id),
        ),
        ActionKind::SetColorTemperature => accepts::<MoveToColorTemperature>(
            node,
            endpoint_id,
            has::<color_control::ColorTemperatureMireds>(node, endpoint_id),
        ),
        ActionKind::SetColorHs => accepts::<MoveToHueAndSaturation>(
            node,
            endpoint_id,
            has::<color_control::CurrentHue>(node, endpoint_id),
        ),
        ActionKind::SetColorXy => accepts::<MoveToColor>(
            node,
            endpoint_id,
            has::<color_control::CurrentX>(node, endpoint_id),
        ),
        ActionKind::Identify => accepts::<Identify>(
            node,
            endpoint_id,
            has::<identify::IdentifyTime>(node, endpoint_id),
        ),
        ActionKind::Open => accepts::<UpOrOpen>(node, endpoint_id, has_cover),
        ActionKind::Close => accepts::<DownOrClose>(node, endpoint_id, has_cover),
        ActionKind::Stop => accepts::<StopMotion>(node, endpoint_id, has_cover),
        ActionKind::SetPosition => accepts::<GoToLiftPercentage>(
            node,
            endpoint_id,
            has::<window_covering::CurrentPositionLiftPercent100ths>(node, endpoint_id),
        ),
        ActionKind::SetTilt => accepts::<GoToTiltPercentage>(
            node,
            endpoint_id,
            has::<window_covering::CurrentPositionTiltPercent100ths>(node, endpoint_id),
        ),
        // Attributes, written: no command list to check.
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

fn accepts<C: ClusterCommand>(node: &MatterNode, endpoint_id: EndpointId, fallback: bool) -> bool {
    match node.accepts::<C>(endpoint_id) {
        Ok(accepted) => accepted.unwrap_or(fallback),
        Err(e) => {
            warn!(
                "node {} endpoint {endpoint_id}: unexpected AcceptedCommandList for cluster {}: {e}",
                node.node_id,
                C::CLUSTER_ID
            );
            fallback
        }
    }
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
        Action::SetBrightness { brightness } => send.brightness(brightness).await,
        Action::SetColorTemperature { kelvin } => send.color_temperature(kelvin).await,
        Action::SetColorHs { hue, saturation } => send.color_hs(hue, saturation).await,
        Action::SetColorXy { x, y } => send.color_xy(x, y).await,
        Action::Identify { seconds } => {
            send.command(&Identify {
                identify_time: Duration::from_secs(u64::from(seconds)),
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
        check((1..=100).contains(&brightness), "brightness must be 1–100")?;
        let (min, max) = level_range(self.node, self.endpoint_id);
        let no_options = level_control::OptionsBitmap::empty();
        self.command(&MoveToLevelWithOnOff {
            level: percent_to_level(brightness, min, max),
            transition_time: None,
            options_mask: no_options,
            options_override: no_options,
        })
        .await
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
