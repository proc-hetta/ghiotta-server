use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::{Identifiable, Selectable};
use diesel_json::Json;

use crate::devices::DeviceId;
use crate::devices::preset::PresetState;
use crate::models::{device_columns, device_id};
use crate::schema::{preset_devices, presets};

#[derive(Clone, Debug, Selectable, Queryable, Identifiable)]
#[diesel(check_for_backend(Pg), table_name = presets)]
pub struct Preset {
    pub id: i32,
    pub name: String,
}

#[derive(Clone, Debug, Insertable)]
#[diesel(check_for_backend(Pg), table_name = presets)]
pub struct NewPreset {
    pub name: String,
}

#[derive(Clone, Debug, Selectable, Queryable, Insertable)]
#[diesel(check_for_backend(Pg), table_name = preset_devices)]
pub struct PresetDevice {
    pub preset_id: i32,
    pub node_id: i64,
    pub endpoint_id: i32,
    pub state: Json<PresetState>,
}

impl PresetDevice {
    #[must_use]
    pub fn new(preset_id: i32, id: DeviceId, state: PresetState) -> Self {
        let (node_id, endpoint_id) = device_columns(id);
        Self {
            preset_id,
            node_id,
            endpoint_id,
            state: Json(state),
        }
    }

    #[must_use]
    pub fn id(&self) -> Option<DeviceId> {
        device_id(self.node_id, self.endpoint_id)
    }
}
