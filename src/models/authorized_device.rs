use diesel::deserialize::Queryable;
use diesel::pg::Pg;
use diesel::prelude::Insertable;
use diesel::{AsChangeset, Selectable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use validator::Validate;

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

impl PatchAuthorizedDevice {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.admin.is_none() && self.enabled.is_none()
    }
}
