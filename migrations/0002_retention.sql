CREATE INDEX recordings_retention ON recordings(end_utc_ms, id)
WHERE status = 'complete' AND locked = 0;
