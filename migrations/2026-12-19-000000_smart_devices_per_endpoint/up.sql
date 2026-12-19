-- Names belong to devices, i.e. endpoints, so the channels of a multi-channel
-- relay can have their own. Existing names were per node: they go to
-- endpoint 1, the usual first application endpoint.
ALTER TABLE smart_devices ADD COLUMN endpoint_id integer NOT NULL DEFAULT 1;
ALTER TABLE smart_devices ALTER COLUMN endpoint_id DROP DEFAULT;
ALTER TABLE smart_devices
    ADD CONSTRAINT smart_devices_endpoint_id_check CHECK (endpoint_id BETWEEN 0 AND 65535);
ALTER TABLE smart_devices DROP CONSTRAINT smart_devices_pkey;
ALTER TABLE smart_devices ADD PRIMARY KEY (node_id, endpoint_id);
