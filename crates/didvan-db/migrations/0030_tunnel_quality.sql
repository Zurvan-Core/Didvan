CREATE TABLE tunnel_insights (
    tunnel_id TEXT PRIMARY KEY NOT NULL REFERENCES tunnels(id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    doc TEXT NOT NULL
);
CREATE TABLE tunnel_releases (
    node_id TEXT PRIMARY KEY NOT NULL REFERENCES tunnel_peers(node_id) ON DELETE CASCADE,
    seen INTEGER NOT NULL,
    doc TEXT NOT NULL
);
