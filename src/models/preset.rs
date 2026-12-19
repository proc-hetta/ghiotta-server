use std::collections::HashMap;

use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::result::QueryResult;
use diesel::{ExpressionMethods, Identifiable, QueryDsl, Selectable, SelectableHelper};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use diesel_json::Json;

use crate::devices::DeviceId;
use crate::devices::preset::{Preset, PresetEntry, PresetState};
use crate::matter::protocol::NodeId;
use crate::models::{device_columns, device_id, node_id_column};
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

/// # Errors
///
/// Returns [`diesel::result::Error::NotFound`] if no preset has this id, or
/// an error if a query fails.
pub async fn load_preset(db: &mut AsyncPgConnection, id: i32) -> QueryResult<Preset> {
    let row = presets::table
        .find(id)
        .select(PresetRow::as_select())
        .first(db)
        .await?;
    let mut devices: Vec<PresetEntry> = preset_devices::table
        .filter(preset_devices::preset_id.eq(id))
        .select(PresetDeviceRow::as_select())
        .load(db)
        .await?
        .into_iter()
        .filter_map(|row| {
            Some(PresetEntry {
                id: row.id()?,
                state: *row.state,
            })
        })
        .collect();
    devices.sort_by_key(|entry| entry.id);
    Ok(Preset {
        id: row.id,
        name: row.name,
        devices,
    })
}

// Returns the new preset's id.
/// # Errors
///
/// Returns an error if a query fails, e.g. with a unique violation when the
/// name is taken.
pub async fn create_preset(
    db: &mut AsyncPgConnection,
    name: &str,
    devices: &[PresetEntry],
) -> QueryResult<i32> {
    db.transaction(async |db| {
        let id = diesel::insert_into(presets::table)
            .values(presets::name.eq(name))
            .returning(presets::id)
            .get_result(db)
            .await?;
        insert_devices(db, id, devices).await?;
        Ok(id)
    })
    .await
}

// Renames the preset and/or replaces its devices.
/// # Errors
///
/// Returns [`diesel::result::Error::NotFound`] if no preset has this id, or
/// an error if a query fails, e.g. with a unique violation when the name is
/// taken.
pub async fn update_preset(
    db: &mut AsyncPgConnection,
    id: i32,
    name: Option<&str>,
    devices: Option<&[PresetEntry]>,
) -> QueryResult<()> {
    db.transaction(async |db| {
        // Locks the row, and fails if it doesn't exist.
        presets::table
            .find(id)
            .select(presets::id)
            .for_update()
            .first::<i32>(db)
            .await?;
        if let Some(name) = name {
            diesel::update(presets::table.find(id))
                .set(presets::name.eq(name))
                .execute(db)
                .await?;
        }
        if let Some(devices) = devices {
            diesel::delete(preset_devices::table.filter(preset_devices::preset_id.eq(id)))
                .execute(db)
                .await?;
            insert_devices(db, id, devices).await?;
        }
        Ok(())
    })
    .await
}

/// # Errors
///
/// Returns [`diesel::result::Error::NotFound`] if no preset has this id, or
/// an error if the query fails.
pub async fn delete_preset(db: &mut AsyncPgConnection, id: i32) -> QueryResult<()> {
    match diesel::delete(presets::table.find(id)).execute(db).await? {
        0 => Err(diesel::result::Error::NotFound),
        _ => Ok(()),
    }
}

/// # Errors
///
/// Returns an error if the query fails.
pub async fn delete_node_from_presets(
    db: &mut AsyncPgConnection,
    node_id: NodeId,
) -> QueryResult<()> {
    diesel::delete(
        preset_devices::table.filter(preset_devices::node_id.eq(node_id_column(node_id))),
    )
    .execute(db)
    .await
    .map(drop)
}

async fn insert_devices(
    db: &mut AsyncPgConnection,
    preset_id: i32,
    devices: &[PresetEntry],
) -> QueryResult<()> {
    let rows: Vec<PresetDeviceRow> = devices
        .iter()
        .map(|entry| PresetDeviceRow::new(preset_id, entry.id, entry.state))
        .collect();
    diesel::insert_into(preset_devices::table)
        .values(&rows)
        .execute(db)
        .await
        .map(drop)
}
