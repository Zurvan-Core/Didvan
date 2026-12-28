CREATE TABLE IF NOT EXISTS local_excluded_inbounds (
    inbound_id TEXT PRIMARY KEY NOT NULL REFERENCES inbounds(id) ON DELETE CASCADE
);
