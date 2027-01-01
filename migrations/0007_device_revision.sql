ALTER TABLE system_settings ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER settings_revision AFTER UPDATE OF config_toml ON system_settings
BEGIN
    UPDATE system_settings SET revision = OLD.revision + 1 WHERE id = NEW.id;
END;
