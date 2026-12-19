CREATE TABLE presets (
    id integer PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
    name text UNIQUE NOT NULL
);

-- The state each device is restored to, frozen from its state at the time.
CREATE TABLE preset_devices (
    preset_id integer NOT NULL REFERENCES presets (id) ON DELETE CASCADE,
    node_id bigint NOT NULL,
    endpoint_id integer NOT NULL CHECK (endpoint_id BETWEEN 0 AND 65535),
    state jsonb NOT NULL,
    PRIMARY KEY (preset_id, node_id, endpoint_id)
);

-- Removing a node deletes its entries.
CREATE INDEX preset_devices_node_id ON preset_devices (node_id);
