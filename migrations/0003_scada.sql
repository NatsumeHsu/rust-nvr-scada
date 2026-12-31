CREATE TABLE tag_current (
 device TEXT NOT NULL, tag TEXT NOT NULL, utc_ms INTEGER NOT NULL,
 value_json TEXT, quality TEXT NOT NULL, stale_at INTEGER NOT NULL,
 PRIMARY KEY(device,tag)
);
CREATE TABLE tag_history (
 id INTEGER PRIMARY KEY, device TEXT NOT NULL, tag TEXT NOT NULL,
 utc_ms INTEGER NOT NULL, value_json TEXT, quality TEXT NOT NULL
);
CREATE INDEX history_window ON tag_history(device,tag,utc_ms);
CREATE INDEX history_expiry ON tag_history(utc_ms);
CREATE TABLE alarms (
 id INTEGER PRIMARY KEY AUTOINCREMENT, device TEXT NOT NULL, tag TEXT NOT NULL,
 level TEXT NOT NULL, raised_ms INTEGER NOT NULL, raised_value TEXT NOT NULL,
 cleared_ms INTEGER, ack_ms INTEGER
);
CREATE UNIQUE INDEX alarm_active ON alarms(device,tag,level) WHERE cleared_ms IS NULL;
