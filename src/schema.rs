// @generated automatically by Diesel CLI.

diesel::table! {
    authorized_devices (id) {
        id -> Int4,
        name -> Text,
        admin -> Bool,
        enabled -> Bool,
        token_hash -> Bytea,
    }
}

diesel::table! {
    preset_devices (preset_id, node_id, endpoint_id) {
        preset_id -> Int4,
        node_id -> Int8,
        endpoint_id -> Int4,
        state -> Jsonb,
    }
}

diesel::table! {
    presets (id) {
        id -> Int4,
        name -> Text,
    }
}

diesel::table! {
    smart_devices (node_id, endpoint_id) {
        node_id -> Int8,
        name -> Text,
        endpoint_id -> Int4,
    }
}

diesel::joinable!(preset_devices -> presets (preset_id));

diesel::allow_tables_to_appear_in_same_query!(
    authorized_devices,
    preset_devices,
    presets,
    smart_devices,
);
