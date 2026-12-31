use serde::Deserialize;
use std::io::{Error, ErrorKind};
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    pub database: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8080,
            database: "monitor.db".into(),
        }
    }
}
impl Config {
    pub fn parse(input: &str) -> Result<Self, super::Failure> {
        let cfg: Self = toml::from_str(input)?;
        if cfg.port == 0 || cfg.database.trim().is_empty() || cfg.database == ":memory:" {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "expected nonzero port and persistent database path",
            )
            .into());
        }
        Ok(cfg)
    }
}
#[test]
fn validate_config() {
    assert!(Config::parse("").is_ok());
    for bad in ["port=0", "database=''", "ports=80", "port=65536"] {
        assert!(Config::parse(bad).is_err());
    }
}
