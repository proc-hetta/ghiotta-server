use diesel::{Selectable, AsChangeset};
use diesel::prelude::Insertable;
use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use validator::Validate;
use uuid::Uuid;

use crate::schema::authorized_devices;

#[derive(Clone, Debug, Serialize, Selectable, Queryable, JsonSchema)]
#[diesel(check_for_backend(Pg))]
pub struct AuthorizedDevice {
    pub id: i32,
    pub name: String,
    pub admin: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, Insertable, Validate, JsonSchema)]
#[diesel(check_for_backend(Pg), table_name=authorized_devices)]
pub struct NewAuthorizedDevice {
    #[validate(length(min = 5, max = 30))]
    pub name: String,
    pub admin: bool,
    pub token: Uuid,
}

#[derive(Clone, Debug, Deserialize, AsChangeset, Validate, JsonSchema)]
#[diesel(check_for_backend(Pg), table_name=authorized_devices)]
pub struct PatchAuthorizedDevice {
    #[validate(length(min = 5, max = 30))]
    pub name: Option<String>,
    pub admin: Option<bool>,
    pub enabled: Option<bool>,
}
