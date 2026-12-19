-- Tokens are stored as their SHA-256 (of the UUID's 16 bytes), so the table
-- doesn't hold working tokens. Existing tokens keep working.
ALTER TABLE authorized_devices ADD COLUMN token_hash bytea;
UPDATE authorized_devices SET token_hash = sha256(uuid_send(token));
ALTER TABLE authorized_devices
    ALTER COLUMN token_hash SET NOT NULL,
    ADD CONSTRAINT authorized_devices_token_hash_key UNIQUE (token_hash),
    ADD CONSTRAINT authorized_devices_token_hash_check CHECK (octet_length(token_hash) = 32),
    DROP COLUMN token;
