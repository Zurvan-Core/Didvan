CREATE TABLE tunnel_proposals (
    id TEXT PRIMARY KEY NOT NULL,
    node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    ingress INTEGER NOT NULL,
    name TEXT NOT NULL,
    doc TEXT NOT NULL,
    created INTEGER NOT NULL
);
CREATE INDEX tunnel_proposals_node ON tunnel_proposals(node_id);
CREATE TABLE tunnel_cli_history (
    id TEXT PRIMARY KEY NOT NULL,
    ingress TEXT NOT NULL,
    exit_node TEXT NOT NULL,
    created INTEGER NOT NULL
);
