CREATE TABLE access_profiles(
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT UNIQUE NOT NULL,
    permissions TEXT NOT NULL CHECK(json_valid(permissions))
);
CREATE TABLE operator_profiles(
    admin_id TEXT PRIMARY KEY NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL REFERENCES access_profiles(id) ON DELETE RESTRICT
);
CREATE TABLE next_plans(
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    apply_now INTEGER NOT NULL DEFAULT 0,
    preset_id TEXT NOT NULL REFERENCES plan_presets(id) ON DELETE RESTRICT
);
