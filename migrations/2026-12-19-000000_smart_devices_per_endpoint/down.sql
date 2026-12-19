-- Back to one name per node: keep each node's lowest endpoint.
DELETE FROM smart_devices AS d
WHERE EXISTS (
    SELECT 1 FROM smart_devices AS o
    WHERE o.node_id = d.node_id AND o.endpoint_id < d.endpoint_id
);
ALTER TABLE smart_devices DROP CONSTRAINT smart_devices_pkey;
ALTER TABLE smart_devices DROP COLUMN endpoint_id;
ALTER TABLE smart_devices ADD PRIMARY KEY (node_id);
