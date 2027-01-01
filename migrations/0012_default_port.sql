-- The web page moved from port 8080 to the new default. Earlier versions stored
-- the old one without being asked. Any other port was chosen on purpose and stays.
UPDATE system_settings
SET config_toml = substr(replace(char(10) || config_toml, char(10) || 'port = 8080' || char(10), char(10)), 2)
WHERE instr(char(10) || config_toml, char(10) || 'port = 8080' || char(10)) > 0;
