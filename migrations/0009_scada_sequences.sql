CREATE TABLE scada_sequences (
    kind TEXT PRIMARY KEY CHECK (kind IN ('plc','tag')),
    last_id INTEGER NOT NULL CHECK (last_id >= 0)
);

-- Reserve numbers already referenced by history, even for removed devices.
WITH existing AS (
    SELECT device, tag FROM tag_history
    UNION ALL SELECT device, tag FROM tag_current
    UNION ALL SELECT device, tag FROM alarms
), maxima AS (
    SELECT MAX(CASE WHEN device NOT GLOB '*[^0-9]*' THEN CAST(device AS INTEGER) END) AS plc,
           MAX(CASE WHEN tag NOT GLOB '*[^0-9]*' THEN CAST(tag AS INTEGER) END) AS tag
    FROM existing
)
INSERT INTO scada_sequences(kind,last_id)
SELECT 'plc', coalesce(plc,0) FROM maxima
UNION ALL SELECT 'tag', coalesce(tag,0) FROM maxima;
