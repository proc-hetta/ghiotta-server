use crate::devices::attributes::{has, log_malformed};
use crate::matter::clusters::color_control::{
    self, ColorLoopSet, MoveToColor, MoveToColorTemperature, MoveToHueAndSaturation,
};
use crate::matter::clusters::fan_control;
use crate::matter::clusters::identify::{self, Identify, TriggerEffect};
use crate::matter::clusters::level_control::{self, MoveToLevel, MoveToLevelWithOnOff};
use crate::matter::clusters::on_off::{self, Off, On, OnWithTimedOff, Toggle};
use crate::matter::clusters::thermostat;
use crate::matter::clusters::window_covering::{
    self, DownOrClose, GoToLiftPercentage, GoToTiltPercentage, StopMotion, UpOrOpen,
};
use crate::matter::clusters::{ACCEPTED_COMMAND_LIST_ID, ClusterAttribute, ClusterCommand};
use crate::matter::protocol::{AttributePath, EndpointId, MatterNode};
use crate::models::action::ActionKind;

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
        ActionKind::SetColorLoop => {
            accepts::<ColorLoopSet, color_control::ColorLoopActive>(node, endpoint_id)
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
        ActionKind::SetFade => has::<level_control::OnOffTransitionTime>(node, endpoint_id),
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
    let path = AttributePath::new(endpoint_id, C::CLUSTER_ID, ACCEPTED_COMMAND_LIST_ID);
    node.accepts::<C>(endpoint_id)
        .inspect_err(|e| log_malformed(node, path, e))
        .ok()
        .flatten()
}
