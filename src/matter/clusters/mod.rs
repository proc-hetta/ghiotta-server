pub mod color_control;
pub mod descriptor;
pub mod level_control;
pub mod on_off;

use serde::Serialize;
use serde::de::DeserializeOwned;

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
