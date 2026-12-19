use std::collections::HashMap;

use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::result::QueryResult;
use diesel::upsert::excluded;
use diesel::{ExpressionMethods, QueryDsl, Selectable, SelectableHelper};
use diesel_async::{AsyncPgConnection, RunQueryDsl};

use crate::devices::DeviceId;
use crate::matter::protocol::{EndpointId, NodeId};
use crate::schema::smart_devices;

// A device's name. Matter node ids are `u64`; the `bigint` column holds the
// same 64 bits as an `i64`, so ids above `i64::MAX` (e.g. test nodes) fit.
#[derive(Clone, Debug, Selectable, Queryable, Insertable)]
#[diesel(check_for_backend(Pg), table_name = smart_devices)]
pub struct SmartDevice {
    pub node_id: i64,
    pub endpoint_id: i32,
    pub name: String,
}

impl SmartDevice {
    #[must_use]
    pub fn new(id: DeviceId, name: String) -> Self {
        Self {
            node_id: node_id_column(id.node_id),
            endpoint_id: i32::from(id.endpoint_id.0),
            name,
        }
    }

    // `None` for an endpoint outside 0–65535, which the table doesn't allow.
    #[must_use]
    pub fn id(&self) -> Option<DeviceId> {
        Some(DeviceId {
            node_id: NodeId(self.node_id.cast_unsigned()),
            endpoint_id: EndpointId(u16::try_from(self.endpoint_id).ok()?),
        })
    }
}

// Every stored name, by device.
/// # Errors
///
/// Returns an error if the query fails.
pub async fn load_names(db: &mut AsyncPgConnection) -> QueryResult<HashMap<DeviceId, String>> {
    let rows = smart_devices::table
        .select(SmartDevice::as_select())
        .load(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.id()?, row.name)))
        .collect())
}

// Inserts the names, replacing those the devices already had.
/// # Errors
///
/// Returns an error if the query fails, e.g. with a unique violation when a
/// name is taken by another device.
pub async fn save_names(db: &mut AsyncPgConnection, names: &[SmartDevice]) -> QueryResult<()> {
    diesel::insert_into(smart_devices::table)
        .values(names)
        .on_conflict((smart_devices::node_id, smart_devices::endpoint_id))
        .do_update()
        .set(smart_devices::name.eq(excluded(smart_devices::name)))
        .execute(db)
        .await
        .map(drop)
}

/// # Errors
///
/// Returns an error if the query fails.
pub async fn name_exists(db: &mut AsyncPgConnection, name: &str) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        smart_devices::table.filter(smart_devices::name.eq(name)),
    ))
    .get_result(db)
    .await
}

/// # Errors
///
/// Returns an error if the query fails.
pub async fn delete_node_names(db: &mut AsyncPgConnection, node_id: NodeId) -> QueryResult<()> {
    diesel::delete(smart_devices::table.filter(smart_devices::node_id.eq(node_id_column(node_id))))
        .execute(db)
        .await
        .map(drop)
}

#[must_use]
pub fn node_id_column(node_id: NodeId) -> i64 {
    node_id.0.cast_signed()
}
