CREATE TABLE recordings (
  id INTEGER PRIMARY KEY,
  camera_id TEXT NOT NULL,
  start_utc_ms INTEGER NOT NULL,
  end_utc_ms INTEGER CHECK(end_utc_ms >= start_utc_ms),
  codec TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  size_bytes INTEGER NOT NULL DEFAULT 0 CHECK(size_bytes >= 0),
  status TEXT NOT NULL CHECK(status IN ('writing','complete','quarantined')),
  locked INTEGER NOT NULL DEFAULT 0 CHECK(locked IN (0,1)),
  CHECK(status != 'complete' OR end_utc_ms IS NOT NULL)
);
CREATE INDEX recordings_timeline ON recordings(camera_id,start_utc_ms);
CREATE TABLE recording_events (
  recording_id INTEGER NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  event_id TEXT NOT NULL,
  PRIMARY KEY(recording_id,event_id)
);
