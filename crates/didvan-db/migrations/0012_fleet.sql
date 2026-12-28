CREATE TABLE node_ledgers (
    node_id TEXT PRIMARY KEY REFERENCES nodes(id) ON DELETE CASCADE,
    ledger TEXT UNIQUE NOT NULL
);
CREATE TABLE edge_inbounds (
    node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    inbound_id TEXT NOT NULL REFERENCES inbounds(id) ON DELETE CASCADE,
    PRIMARY KEY (node_id,inbound_id)
) WITHOUT ROWID;
CREATE TABLE user_allocations (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE RESTRICT,
    part INTEGER NOT NULL,
    parts INTEGER NOT NULL CHECK(parts > 0 AND part >= 0 AND part < parts),
    PRIMARY KEY(user_id,node_id)
) WITHOUT ROWID;
CREATE TABLE quota_epochs (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    epoch TEXT NOT NULL,
    baseline INTEGER NOT NULL
);
INSERT INTO quota_epochs SELECT id,lower(hex(randomblob(16))),traffic_used_bytes FROM users;
INSERT INTO user_allocations SELECT users.id,nodes.id,0,1 FROM users,nodes WHERE nodes.is_local=1;
CREATE TRIGGER init_epoch AFTER INSERT ON users
BEGIN
    INSERT INTO quota_epochs VALUES (NEW.id, lower(hex(randomblob(16))), NEW.traffic_used_bytes);
    INSERT INTO user_allocations SELECT NEW.id,id,0,1 FROM nodes WHERE is_local=1;
END;
CREATE TRIGGER init_local_allocations AFTER INSERT ON nodes WHEN NEW.is_local=1
BEGIN
    INSERT INTO user_allocations SELECT id,NEW.id,0,1 FROM users
    WHERE NOT EXISTS (SELECT 1 FROM user_allocations WHERE user_id=users.id);
END;
CREATE TRIGGER reset_epoch AFTER UPDATE OF traffic_used_bytes ON users
WHEN OLD.traffic_used_bytes>0 AND NEW.traffic_used_bytes=0
BEGIN
    UPDATE quota_epochs SET epoch=lower(hex(randomblob(16))),baseline=0 WHERE user_id=NEW.id;
END;
CREATE TABLE pending_bytes (
    ledger TEXT NOT NULL, account TEXT NOT NULL, bytes INTEGER NOT NULL,
    PRIMARY KEY(ledger,account)
) WITHOUT ROWID;
CREATE TABLE provisioning_requests (
    owner TEXT NOT NULL, operation TEXT NOT NULL, payload TEXT NOT NULL,
    user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    PRIMARY KEY (owner,operation)
) WITHOUT ROWID;
ALTER TABLE users ADD COLUMN staged INTEGER NOT NULL DEFAULT 0;
