ALTER TABLE nodes ADD COLUMN rate_pct INTEGER CHECK(rate_pct BETWEEN 0 AND 1000);
ALTER TABLE inbounds ADD COLUMN rate_pct INTEGER CHECK(rate_pct BETWEEN 0 AND 1000);
ALTER TABLE users ADD COLUMN rate_pct INTEGER CHECK(rate_pct BETWEEN 0 AND 1000);
ALTER TABLE users ADD COLUMN raw_limit INTEGER CHECK(raw_limit IS NULL OR (typeof(raw_limit)='integer' AND raw_limit>0));
ALTER TABLE users ADD COLUMN raw_used INTEGER NOT NULL DEFAULT 0 CHECK(raw_used>=0);
UPDATE users SET raw_used=traffic_used_bytes;
INSERT INTO traffic_watermarks SELECT runtime_id,'raw',name,up,down FROM traffic_watermarks WHERE kind='user';
CREATE TRIGGER raw_reset AFTER UPDATE OF raw_used ON users
WHEN OLD.traffic_used_bytes=0 AND NEW.traffic_used_bytes=0 AND OLD.raw_used>0 AND NEW.raw_used=0
BEGIN
    UPDATE quota_epochs SET epoch=lower(hex(randomblob(16))),baseline=0 WHERE user_id=NEW.id;
END;
