ALTER TABLE alarms ADD COLUMN camera_id TEXT;
ALTER TABLE alarms ADD COLUMN video_from_ms INTEGER;
ALTER TABLE alarms ADD COLUMN video_to_ms INTEGER;
CREATE INDEX alarm_video_window ON alarms(camera_id, video_to_ms, video_from_ms)
    WHERE camera_id IS NOT NULL;
CREATE INDEX event_clips ON recording_events(event_id, recording_id);

-- Attach already finalized segments in the transaction that raises the alarm.
CREATE TRIGGER alarm_video AFTER INSERT ON alarms WHEN NEW.camera_id IS NOT NULL
BEGIN
    INSERT OR IGNORE INTO recording_events(recording_id,event_id)
    SELECT id,'alarm:' || NEW.id FROM recordings
    WHERE camera_id=NEW.camera_id AND status='complete'
      AND start_utc_ms<NEW.video_to_ms AND end_utc_ms>NEW.video_from_ms;
END;

-- Normal finalization and startup recovery can happen after the alarm clears.
CREATE TRIGGER alarm_video_closed AFTER UPDATE OF status ON recordings
WHEN NEW.status='complete' AND OLD.status!='complete'
BEGIN
    INSERT OR IGNORE INTO recording_events(recording_id,event_id)
    SELECT NEW.id,'alarm:' || id FROM alarms
    WHERE camera_id=NEW.camera_id AND video_to_ms>NEW.start_utc_ms
      AND video_from_ms<NEW.end_utc_ms;
END;

CREATE TRIGGER alarm_video_rebuilt AFTER INSERT ON recordings WHEN NEW.status='complete'
BEGIN
    INSERT OR IGNORE INTO recording_events(recording_id,event_id)
    SELECT NEW.id,'alarm:' || id FROM alarms
    WHERE camera_id=NEW.camera_id AND video_to_ms>NEW.start_utc_ms
      AND video_from_ms<NEW.end_utc_ms;
END;

CREATE TRIGGER protect_alarm_clip AFTER INSERT ON recording_events
WHEN NEW.event_id LIKE 'alarm:%'
BEGIN
    UPDATE recordings SET locked=1 WHERE id=NEW.recording_id;
END;
