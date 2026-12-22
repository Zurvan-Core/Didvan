CREATE TABLE IF NOT EXISTS smart_tunnels (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    source_node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    target_node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    method TEXT NOT NULL,
    listen_port INTEGER NOT NULL,
    target_port INTEGER NOT NULL,
    transport TEXT NOT NULL DEFAULT 'tcp',
    status TEXT NOT NULL DEFAULT 'pending',
    latency_ms INTEGER,
    last_error TEXT,
    diagnostic_hint TEXT,
    config_preview TEXT NOT NULL DEFAULT '',
    last_tested_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
