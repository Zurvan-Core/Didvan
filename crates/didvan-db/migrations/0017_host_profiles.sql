CREATE TABLE host_profiles (
    id TEXT PRIMARY KEY NOT NULL,
    inbound_id TEXT REFERENCES inbounds(id) ON DELETE SET NULL,
    legacy_node_id TEXT,
    priority INTEGER NOT NULL,
    profile TEXT NOT NULL CHECK(json_valid(profile))
);
CREATE INDEX host_inbound ON host_profiles(inbound_id);
INSERT INTO host_profiles
SELECT lower(hex(randomblob(16))), s.inbound_id, s.node_id,
       row_number() OVER (ORDER BY i.sub_sort_order,i.created_at,s.node_id,e.key),
       json_object('remark',i.tag || ' · ' || json_extract(e.value,'$.label'),
                   'addresses',json_array(json_extract(e.value,'$.address')),
                   'port',json_extract(e.value,'$.port'))
FROM subscription_hosts s JOIN inbounds i ON i.id=s.inbound_id, json_each(s.hosts) e;
DROP TABLE subscription_hosts;
CREATE TABLE host_revision(id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL);
INSERT INTO host_revision VALUES(1,0);
CREATE TRIGGER mark_missing_host AFTER UPDATE OF inbound_id ON host_profiles WHEN NEW.inbound_id IS NULL
BEGIN
    UPDATE host_revision SET version=version+1;
END;
ALTER TABLE inbound_groups ADD COLUMN is_disabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE user_inbounds ADD COLUMN direct_access INTEGER NOT NULL DEFAULT 0;
UPDATE user_inbounds AS b SET direct_access=1 WHERE enabled=1 AND NOT EXISTS (
    SELECT 1 FROM user_groups u JOIN inbound_group_members g ON u.group_id=g.group_id
    WHERE u.user_id=b.user_id AND g.inbound_id=b.inbound_id
);
ALTER TABLE nodes ADD COLUMN paused INTEGER NOT NULL DEFAULT 0;
ALTER TABLE nodes ADD COLUMN traffic_cap INTEGER NOT NULL DEFAULT 0;
ALTER TABLE nodes ADD COLUMN traffic_base INTEGER NOT NULL DEFAULT 0;
