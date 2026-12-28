CREATE TABLE traffic_watermarks (
    runtime_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    up INTEGER NOT NULL,
    down INTEGER NOT NULL,
    PRIMARY KEY (runtime_id, kind, name)
) WITHOUT ROWID;

CREATE TABLE pending_revocations (username TEXT PRIMARY KEY NOT NULL);

CREATE TRIGGER revoke_on_delete AFTER DELETE ON users
BEGIN
    INSERT OR IGNORE INTO pending_revocations VALUES (OLD.username);
END;

CREATE TRIGGER revoke_on_disable AFTER UPDATE OF status ON users
WHEN NEW.status NOT IN ('active', 'on_hold')
BEGIN
    INSERT OR IGNORE INTO pending_revocations VALUES (NEW.username);
END;
