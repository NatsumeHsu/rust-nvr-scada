CREATE TABLE system_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    config_toml TEXT NOT NULL
);
CREATE TABLE camera_connections (
    camera_id TEXT PRIMARY KEY NOT NULL,
    encrypted BLOB NOT NULL
);
CREATE TABLE scada_layout (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    widgets TEXT NOT NULL CHECK (json_valid(widgets))
);
