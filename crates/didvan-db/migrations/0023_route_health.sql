ALTER TABLE nodes ADD COLUMN last_snapshot_at INTEGER;
CREATE TABLE route_samples (
    run TEXT NOT NULL,
    network TEXT NOT NULL,
    revision TEXT NOT NULL,
    host TEXT NOT NULL,
    observed INTEGER NOT NULL,
    passed INTEGER NOT NULL,
    targets INTEGER NOT NULL,
    latency INTEGER,
    down_bps INTEGER,
    up_bps INTEGER,
    failure TEXT,
    PRIMARY KEY (network,run,revision,host)
);
CREATE INDEX route_window ON route_samples(observed,network,host);
CREATE INDEX rollout_window ON route_samples(revision,network,observed);
CREATE TABLE probe_runs(
    id TEXT PRIMARY KEY NOT NULL,
    network TEXT NOT NULL,
    expected TEXT NOT NULL,
    expires INTEGER NOT NULL
);
