CREATE TABLE imported_resets (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    interval_days INTEGER NOT NULL CHECK(interval_days IN (1,7,30,365)),
    next_at INTEGER NOT NULL CHECK(next_at > 0)
);
CREATE INDEX imported_due ON imported_resets(next_at);
CREATE TRIGGER replace_imported_schedule AFTER UPDATE OF reset_strategy ON users
WHEN OLD.reset_strategy <> NEW.reset_strategy
BEGIN
    DELETE FROM imported_resets WHERE user_id = NEW.id;
END;
CREATE TABLE migration_job (
    id INTEGER PRIMARY KEY CHECK(id=1),
    seed TEXT NOT NULL,
    position INTEGER NOT NULL CHECK(position>=0),
    complete INTEGER NOT NULL DEFAULT 0 CHECK(complete IN (0,1))
);
