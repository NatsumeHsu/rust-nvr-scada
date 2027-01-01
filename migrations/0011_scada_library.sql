CREATE TABLE scada_images (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    mime TEXT NOT NULL,
    data BLOB NOT NULL
);
-- Named sets of points that trend charts share.
CREATE TABLE scada_groups (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    groups TEXT NOT NULL CHECK (json_valid(groups))
);
CREATE INDEX alarm_time ON alarms(raised_ms);
