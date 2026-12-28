ALTER TABLE outbounds ADD COLUMN node_ids_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE routing_rules ADD COLUMN node_ids_json TEXT NOT NULL DEFAULT '[]';
