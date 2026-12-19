-- The tokens can't be recovered from their hashes.
DO $$
BEGIN
    RAISE EXCEPTION 'irreversible: authorized device tokens are stored hashed';
END
$$;
