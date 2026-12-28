CREATE TABLE IF NOT EXISTS user_traffic_history (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    bucket_hour INTEGER NOT NULL,
    bytes_up INTEGER NOT NULL DEFAULT 0,
    bytes_down INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, bucket_hour)
) WITHOUT ROWID;
