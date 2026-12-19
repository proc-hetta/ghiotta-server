pub mod boolean_state;
pub mod bridged_device_basic_information;
pub mod color_control;
pub mod descriptor;
pub mod fan_control;
pub mod identify;
pub mod illuminance_measurement;
pub mod level_control;
pub mod occupancy_sensing;
pub mod on_off;
pub mod power_source;
pub mod pressure_measurement;
pub mod relative_humidity_measurement;
pub mod temperature_measurement;
pub mod thermostat;
pub mod window_covering;

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Serialize, Serializer};

// A Matter cluster command. The struct's fields are the command's payload,
// serialized with matter.js (camelCase) field names. Commands without fields
// are empty braced structs, so they serialize as `{}` rather than `null`.
pub trait ClusterCommand: Serialize + Sync {
    const CLUSTER_ID: u32;
    // As listed in the cluster's `AcceptedCommandList`.
    const COMMAND_ID: u32;
    // matter.js command name, e.g. "moveToLevelWithOnOff".
    const NAME: &'static str;
    // `()` for status-only commands (the result is `null`).
    type Response: DeserializeOwned;
}

// Global attribute of every cluster: the ids of the commands it accepts.
pub const ACCEPTED_COMMAND_LIST_ID: u32 = 0xFFF9;

// A Matter attribute, used as a type: `node.attribute::<on_off::OnOff>(ep)`.
// IDs and value types come from the reference data model.
pub trait ClusterAttribute {
    const CLUSTER_ID: u32;
    const ATTRIBUTE_ID: u32;
    // `Option<_>` for nullable attributes.
    type Value: Serialize + DeserializeOwned + Send + Sync;
}

// Attributes a client is allowed to write.
pub trait WritableAttribute: ClusterAttribute {}

// Declares an attribute of the cluster whose `CLUSTER_ID` is in scope:
// `attribute!(Name, id, ValueType)`, plus `writable` for writable ones.
macro_rules! attribute {
    ($name:ident, $id:expr, $value:ty) => {
        #[derive(Clone, Copy, Debug)]
        pub struct $name;

        impl $crate::matter::clusters::ClusterAttribute for $name {
            const CLUSTER_ID: u32 = CLUSTER_ID;
            const ATTRIBUTE_ID: u32 = $id;
            type Value = $value;
        }
    };
    ($name:ident, $id:expr, $value:ty, writable) => {
        attribute!($name, $id, $value);

        impl $crate::matter::clusters::WritableAttribute for $name {}
    };
}

use attribute;

// Declares a status-only command of the cluster whose `CLUSTER_ID` is in
// scope: `command!(Name, id, "matterJsName")`. The struct is the payload.
macro_rules! command {
    ($name:ident, $id:expr, $js_name:literal) => {
        impl $crate::matter::clusters::ClusterCommand for $name {
            const CLUSTER_ID: u32 = CLUSTER_ID;
            const COMMAND_ID: u32 = $id;
            const NAME: &'static str = $js_name;
            type Response = ();
        }
    };
}

use command;

// A `bitflags` bitmap goes over the wire as its number, so it converts to and
// from its integer (`u8` unless given) for `#[serde(from = "u8", into =
// "u8")]`; bitflags' own serde support writes the flag names instead.
macro_rules! numeric_bitmap {
    ($name:ident) => {
        numeric_bitmap!($name, u8);
    };
    ($name:ident, $bits:ty) => {
        impl From<$name> for $bits {
            fn from(bitmap: $name) -> Self {
                bitmap.bits()
            }
        }

        impl From<$bits> for $name {
            fn from(bits: $bits) -> Self {
                Self::from_bits_retain(bits)
            }
        }
    };
}

pub(crate) use numeric_bitmap;

// Matter times on the wire. Rounded to the nearest unit and capped: 0xFFFF is
// the "null" value of nullable 16-bit fields, so tenths stop at 0xFFFE.
const MAX_TENTHS: u128 = 0xFFFE;

fn to_tenths(duration: Duration) -> u16 {
    let tenths = duration.as_millis().saturating_add(50) / 100;
    u16::try_from(tenths.min(MAX_TENTHS)).unwrap_or(u16::MAX)
}

fn tenths<S: Serializer>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u16(to_tenths(*duration))
}

#[expect(clippy::ref_option, reason = "signature required by `serialize_with`")]
fn optional_tenths<S: Serializer>(
    duration: &Option<Duration>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match duration {
        Some(duration) => serializer.serialize_some(&to_tenths(*duration)),
        None => serializer.serialize_none(),
    }
}

fn seconds<S: Serializer>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
    let seconds = duration.as_millis().saturating_add(500) / 1000;
    serializer.serialize_u16(u16::try_from(seconds).unwrap_or(u16::MAX))
}
