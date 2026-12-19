// @generated automatically by Diesel CLI.

diesel::table! {
    authorized_devices (id) {
        id -> Int4,
        name -> Text,
        admin -> Bool,
        token -> Uuid,
        enabled -> Bool,
    }
}

diesel::table! {
    smart_devices (node_id, endpoint_id) {
        node_id -> Int8,
        name -> Text,
        endpoint_id -> Int4,
    }
}

diesel::allow_tables_to_appear_in_same_query!(authorized_devices, smart_devices,);
