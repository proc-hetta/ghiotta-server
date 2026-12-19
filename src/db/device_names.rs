use std::collections::HashMap;

use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::result::QueryResult;
use diesel::upsert::excluded;
use diesel::{ExpressionMethods, QueryDsl, Selectable, SelectableHelper};
use diesel_async::{AsyncPgConnection, RunQueryDsl};

use crate::db::schema::smart_devices;
use crate::db::{device_columns, device_id, node_id_column};
use crate::matter::protocol::NodeId;
use crate::models::device::DeviceId;
use crate::models::device::DeviceState;

#[derive(Clone, Debug, Selectable, Queryable, Insertable)]
#[diesel(check_for_backend(Pg), table_name = smart_devices)]
pub struct DeviceNameRow {
    pub node_id: i64,
    pub endpoint_id: i32,
    pub name: String,
}

impl DeviceNameRow {
    #[must_use]
    pub fn new(id: DeviceId, name: String) -> Self {
        let (node_id, endpoint_id) = device_columns(id);
        Self {
            node_id,
            endpoint_id,
            name,
        }
    }

    #[must_use]
    pub fn id(&self) -> Option<DeviceId> {
        device_id(self.node_id, self.endpoint_id)
    }
}

// The names given to a node's devices: `name` as is for one device, as
// "name 1", "name 2", … in endpoint order for more.
#[must_use]
pub fn node_device_names(devices: &[DeviceState], name: &str) -> Vec<DeviceNameRow> {
    if let [device] = devices {
        vec![DeviceNameRow::new(device.id, String::from(name))]
    } else {
        (1..)
            .zip(devices)
            .map(|(i, device)| DeviceNameRow::new(device.id, format!("{name} {i}")))
            .collect()
    }
}

/// Every stored name, by device.
///
/// # Errors
///
/// Returns an error if the query fails.
pub async fn load_names(db: &mut AsyncPgConnection) -> QueryResult<HashMap<DeviceId, String>> {
    let rows = smart_devices::table
        .select(DeviceNameRow::as_select())
        .load(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.id()?, row.name)))
        .collect())
}

/// Inserts the names, replacing those the devices already had.
///
/// # Errors
///
/// Returns an error if the query fails, e.g. with a unique violation when a
/// name is taken by another device.
pub async fn save_names(db: &mut AsyncPgConnection, names: &[DeviceNameRow]) -> QueryResult<()> {
    diesel::insert_into(smart_devices::table)
        .values(names)
        .on_conflict((smart_devices::node_id, smart_devices::endpoint_id))
        .do_update()
        .set(smart_devices::name.eq(excluded(smart_devices::name)))
        .execute(db)
        .await
        .map(drop)
}

/// Returns how many names were deleted.
///
/// # Errors
///
/// Returns an error if the query fails.
pub async fn delete_node_names(db: &mut AsyncPgConnection, node_id: NodeId) -> QueryResult<usize> {
    diesel::delete(smart_devices::table.filter(smart_devices::node_id.eq(node_id_column(node_id))))
        .execute(db)
        .await
}
