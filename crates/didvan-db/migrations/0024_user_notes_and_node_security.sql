ALTER TABLE users ADD COLUMN note TEXT NOT NULL DEFAULT '';
ALTER TABLE nodes ADD COLUMN allowed_ips_json TEXT NOT NULL DEFAULT '[]';
CREATE TABLE notification_channels_v2 (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE,
    channel_type TEXT NOT NULL CHECK (channel_type IN ('telegram', 'discord', 'slack', 'smtp', 'email', 'webhook')),
    config_enc TEXT NOT NULL,
    events_json TEXT NOT NULL DEFAULT '["*"]',
    is_enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL
);
INSERT INTO notification_channels_v2 (id, name, channel_type, config_enc, events_json, is_enabled, created_at)
SELECT id, name, channel_type, config_enc, events_json, is_enabled, created_at FROM notification_channels;
DROP TABLE notification_channels;
ALTER TABLE notification_channels_v2 RENAME TO notification_channels;
