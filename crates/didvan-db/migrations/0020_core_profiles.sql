CREATE TABLE core_profiles (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT UNIQUE NOT NULL,
    revision INTEGER NOT NULL
);
CREATE TABLE core_members (
    core_id TEXT NOT NULL REFERENCES core_profiles(id) ON DELETE CASCADE,
    inbound_id TEXT NOT NULL REFERENCES inbounds(id) ON DELETE CASCADE,
    PRIMARY KEY (core_id,inbound_id)
) WITHOUT ROWID;
CREATE TABLE core_targets (
    node_id TEXT PRIMARY KEY NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    core_id TEXT NOT NULL REFERENCES core_profiles(id) ON DELETE RESTRICT
);
