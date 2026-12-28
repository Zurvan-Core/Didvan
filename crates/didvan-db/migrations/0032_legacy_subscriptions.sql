CREATE TABLE legacy_subscriptions (
    source_id INTEGER PRIMARY KEY CHECK(source_id > 0),
    user_id TEXT NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    key_sha256 TEXT NOT NULL CHECK(length(key_sha256) = 64),
    valid_from INTEGER NOT NULL,
    valid_through INTEGER NOT NULL CHECK(valid_through >= valid_from),
    revoked_at INTEGER,
    downloads INTEGER NOT NULL DEFAULT 0 CHECK(downloads >= 0),
    last_used_at INTEGER
);
CREATE TRIGGER revoke_imported_subscription AFTER UPDATE OF sub_token ON users
WHEN OLD.sub_token IS NOT NEW.sub_token
BEGIN
    UPDATE legacy_subscriptions SET revoked_at=unixepoch()
    WHERE user_id=OLD.id AND revoked_at IS NULL;
END;
