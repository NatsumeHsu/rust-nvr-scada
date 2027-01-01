-- A record only documents that a condition was met. It needs no acknowledgement.
ALTER TABLE alarms ADD COLUMN record INTEGER NOT NULL DEFAULT 0;
CREATE TABLE scada_styles (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    styles TEXT NOT NULL CHECK (json_valid(styles))
);
