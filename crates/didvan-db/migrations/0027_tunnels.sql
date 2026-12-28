CREATE TABLE tunnel_peers (
    node_id TEXT PRIMARY KEY NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    cert TEXT NOT NULL UNIQUE,
    reports TEXT NOT NULL,
    seen INTEGER NOT NULL
);
CREATE TABLE tunnels (
    id TEXT PRIMARY KEY NOT NULL,
    ingress TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    exit_node TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    doc TEXT NOT NULL,
    CHECK (ingress <> exit_node)
);
CREATE INDEX tunnels_ingress ON tunnels(ingress);
CREATE INDEX tunnels_exit ON tunnels(exit_node);
