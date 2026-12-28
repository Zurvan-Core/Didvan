ALTER TABLE users ADD COLUMN device_limit INTEGER NOT NULL DEFAULT 0;
CREATE TABLE subscription_devices(
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    digest TEXT NOT NULL,
    last_seen TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(user_id,digest)
) WITHOUT ROWID;
CREATE TABLE subscription_fetches(
    seq INTEGER PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    format TEXT NOT NULL,
    client TEXT NOT NULL
);
CREATE INDEX recent_fetches ON subscription_fetches(user_id,seq);
CREATE TABLE node_samples(
    node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    bucket INTEGER NOT NULL,
    traffic INTEGER NOT NULL,
    connections INTEGER NOT NULL,
    agent TEXT,
    core TEXT,
    PRIMARY KEY(node_id,bucket)
) WITHOUT ROWID;
