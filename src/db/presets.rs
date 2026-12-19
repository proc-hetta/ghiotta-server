use diesel::deserialize::Queryable;
use diesel::dsl::{exists, not};
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::result::QueryResult;
use diesel::{
    Associations, BelongingToDsl, ExpressionMethods, GroupedBy, Identifiable, QueryDsl, Selectable,
    SelectableHelper,
};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use diesel_json::Json;

use crate::db::schema::{preset_devices, presets};
use crate::db::{device_columns, device_id, node_id_column};
use crate::matter::protocol::NodeId;
use crate::models::device::DeviceId;
use crate::models::preset::{Preset, PresetEntry, PresetState};

#[derive(Clone, Debug, Selectable, Queryable, Identifiable)]
#[diesel(check_for_backend(Pg), table_name = presets)]
pub struct PresetRow {
    pub id: i32,
    pub name: String,
}

impl PresetRow {
    // Devices sorted by id; rows with an invalid endpoint are skipped.
    fn into_preset(self, devices: Vec<PresetDeviceRow>) -> Preset {
        let mut devices: Vec<PresetEntry> = devices
            .into_iter()
            .filter_map(|row| {
                Some(PresetEntry {
                    id: row.id()?,
                    state: *row.state,
                })
            })
            .collect();
        devices.sort_by_key(|entry| entry.id);
        Preset {
            id: self.id,
            name: self.name,
            devices,
        }
    }
}

#[derive(Clone, Debug, Insertable)]
#[diesel(check_for_backend(Pg), table_name = presets)]
pub struct NewPresetRow<'a> {
    pub name: &'a str,
}

#[derive(Clone, Debug, Selectable, Queryable, Insertable, Identifiable, Associations)]
#[diesel(check_for_backend(Pg), table_name = preset_devices)]
#[diesel(primary_key(preset_id, node_id, endpoint_id))]
#[diesel(belongs_to(PresetRow, foreign_key = preset_id))]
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

/// Every preset with its devices, sorted by id.
///
/// # Errors
///
/// Returns an error if a query fails.
pub async fn load_presets(db: &mut AsyncPgConnection) -> QueryResult<Vec<Preset>> {
    let rows = presets::table
        .select(PresetRow::as_select())
        .order(presets::id)
        .load(db)
        .await?;
    let devices = PresetDeviceRow::belonging_to(&rows)
        .select(PresetDeviceRow::as_select())
        .load(db)
        .await?
        .grouped_by(&rows);
    Ok(rows
        .into_iter()
        .zip(devices)
        .map(|(row, devices)| row.into_preset(devices))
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
    let devices = PresetDeviceRow::belonging_to(&row)
        .select(PresetDeviceRow::as_select())
        .load(db)
        .await?;
    Ok(row.into_preset(devices))
}

/// Returns the new preset's id.
///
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
            .values(NewPresetRow { name })
            .returning(presets::id)
            .get_result(db)
            .await?;
        insert_devices(db, id, devices).await?;
        Ok(id)
    })
    .await
}

/// Renames the preset and/or replaces its devices.
///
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

/// Deletes the presets left without devices too. Returns how many preset
/// entries and presets were deleted.
///
/// # Errors
///
/// Returns an error if the query fails.
pub async fn delete_node_from_presets(
    db: &mut AsyncPgConnection,
    node_id: NodeId,
) -> QueryResult<usize> {
    let preset_ids: Vec<i32> = diesel::delete(
        preset_devices::table.filter(preset_devices::node_id.eq(node_id_column(node_id))),
    )
    .returning(preset_devices::preset_id)
    .get_results(db)
    .await?;
    let remaining = preset_devices::table.filter(preset_devices::preset_id.eq(presets::id));
    let emptied = diesel::delete(
        presets::table
            .filter(presets::id.eq_any(&preset_ids))
            .filter(not(exists(remaining))),
    )
    .execute(db)
    .await?;
    Ok(preset_ids.len() + emptied)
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
