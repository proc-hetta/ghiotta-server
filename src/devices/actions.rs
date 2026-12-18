use std::time::Duration;

use crate::devices::project::{attribute, has};
use crate::devices::units::{cie_to_matter, kelvin_to_mireds, percent_to_level, to_254};
use crate::devices::{Action, ActionKind, DeviceError};
use crate::matter::MatterClient;
use crate::matter::clusters::ClusterCommand;
use crate::matter::clusters::color_control::{
    self, MoveToColor, MoveToColorTemperature, MoveToHueAndSaturation,
};
use crate::matter::clusters::identify::{self, Identify};
use crate::matter::clusters::level_control::{self, MoveToLevelWithOnOff};
use crate::matter::clusters::on_off::{self, Off, On, Toggle};
use crate::matter::protocol::{EndpointId, MatterNode};

// Colour changes made while the light is off apply when it turns on again.
const COLOR_OPTIONS: color_control::OptionsBitmap = color_control::OptionsBitmap::EXECUTE_IF_OFF;
// Colour commands have no "device default" transition; change at once.
const COLOR_TRANSITION: Duration = Duration::ZERO;

// Whether the endpoint accepts the action's command, by its
// `AcceptedCommandList`. Without the list, by the attributes that come with
// the command's cluster feature, like the optional state fields.
pub(super) fn supports(node: &MatterNode, endpoint_id: EndpointId, action: ActionKind) -> bool {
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
    match action {
        Action::On => send.command(&On {}).await,
        Action::Off => send.command(&Off {}).await,
        Action::Toggle => send.command(&Toggle {}).await,
        Action::SetBrightness { brightness } => {
            check((1..=100).contains(&brightness), "brightness must be 1–100")?;
            let min = attribute::<level_control::MinLevel>(node, endpoint_id).unwrap_or(1);
            let max = attribute::<level_control::MaxLevel>(node, endpoint_id).unwrap_or(254);
            let no_options = level_control::OptionsBitmap::empty();
            send.command(&MoveToLevelWithOnOff {
                level: percent_to_level(brightness, min, max),
                transition_time: None,
                options_mask: no_options,
                options_override: no_options,
            })
            .await
        }
        Action::SetColorTemperature { kelvin } => {
            let mireds = kelvin_to_mireds(kelvin).ok_or_else(|| {
                DeviceError::InvalidValue(String::from("kelvin must be above 15"))
            })?;
            send.command(&MoveToColorTemperature {
                color_temperature_mireds: clamp_mireds(node, endpoint_id, mireds),
                transition_time: COLOR_TRANSITION,
                options_mask: COLOR_OPTIONS,
                options_override: COLOR_OPTIONS,
            })
            .await
        }
        Action::SetColorHs { hue, saturation } => {
            check(hue <= 360, "hue must be 0–360")?;
            check(saturation <= 100, "saturation must be 0–100")?;
            send.command(&MoveToHueAndSaturation {
                // 360° is the same hue as 0°.
                hue: to_254(hue % 360, 360),
                saturation: to_254(u16::from(saturation), 100),
                transition_time: COLOR_TRANSITION,
                options_mask: COLOR_OPTIONS,
                options_override: COLOR_OPTIONS,
            })
            .await
        }
        Action::SetColorXy { x, y } => {
            let unit = 0.0..=1.0;
            check(
                unit.contains(&x) && unit.contains(&y),
                "x and y must be 0–1",
            )?;
            send.command(&MoveToColor {
                color_x: cie_to_matter(x),
                color_y: cie_to_matter(y),
                transition_time: COLOR_TRANSITION,
                options_mask: COLOR_OPTIONS,
                options_override: COLOR_OPTIONS,
            })
            .await
        }
        Action::Identify { seconds } => {
            send.command(&Identify {
                identify_time: Duration::from_secs(u64::from(seconds)),
            })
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

// Into the light's physical range, when it reports one.
fn clamp_mireds(node: &MatterNode, endpoint_id: EndpointId, mireds: u16) -> u16 {
    let min = attribute::<color_control::ColorTempPhysicalMinMireds>(node, endpoint_id);
    let max = attribute::<color_control::ColorTempPhysicalMaxMireds>(node, endpoint_id);
    let mireds = min.map_or(mireds, |min| mireds.max(min));
    max.map_or(mireds, |max| mireds.min(max))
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
}
