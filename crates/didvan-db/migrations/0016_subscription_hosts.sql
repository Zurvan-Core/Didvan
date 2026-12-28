CREATE TABLE subscription_hosts (
    node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    inbound_id TEXT NOT NULL REFERENCES inbounds(id) ON DELETE CASCADE,
    hosts TEXT NOT NULL CHECK(json_valid(hosts)),
    PRIMARY KEY (node_id, inbound_id)
) WITHOUT ROWID;
