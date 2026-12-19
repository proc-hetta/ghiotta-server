use std::collections::HashMap;

use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::result::QueryResult;
use diesel::{Identifiable, QueryDsl, Selectable, SelectableHelper};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use diesel_json::Json;

use crate::devices::DeviceId;
use crate::devices::preset::{Preset, PresetEntry, PresetState};
use crate::models::{device_columns, device_id};
use crate::schema::{preset_devices, presets};

#[derive(Clone, Debug, Selectable, Queryable, Identifiable)]
#[diesel(check_for_backend(Pg), table_name = presets)]
pub struct PresetRow {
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
pub struct PresetDeviceRow {
    pub preset_id: i32,
    pub node_id: i64,
    pub endpoint_id: i32,
    pub state: Json<PresetState>,
}

impl PresetDeviceRow {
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

// Every preset with its devices, sorted by id.
/// # Errors
///
/// Returns an error if a query fails.
pub async fn load_presets(db: &mut AsyncPgConnection) -> QueryResult<Vec<Preset>> {
    let rows = presets::table
        .select(PresetRow::as_select())
        .order(presets::id)
        .load(db)
        .await?;
    let mut entries: HashMap<i32, Vec<PresetEntry>> = HashMap::new();
    for row in preset_devices::table
        .select(PresetDeviceRow::as_select())
        .load(db)
        .await?
    {
        if let Some(id) = row.id() {
            entries.entry(row.preset_id).or_default().push(PresetEntry {
                id,
                state: *row.state,
            });
        }
    }
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut devices = entries.remove(&row.id).unwrap_or_default();
            devices.sort_by_key(|entry| entry.id);
            Preset {
                id: row.id,
                name: row.name,
                devices,
            }
        })
        .collect())
}
