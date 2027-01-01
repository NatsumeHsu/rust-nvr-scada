use serde::Deserialize;
use std::io::{Error, ErrorKind};
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    pub recording_dir: String,
    pub database: String,
    pub scada: crate::scada::Config,
    #[cfg(feature = "nvr")]
    pub camera: Option<crate::nvr::Camera>,
    #[cfg(feature = "nvr")]
    pub cameras: Vec<crate::nvr::Camera>,
    #[cfg(feature = "nvr")]
    pub storage: crate::nvr::archive::Policy,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8080,
            recording_dir: "recordings".into(),
            database: "monitor.db".into(),
            scada: Default::default(),
            #[cfg(feature = "nvr")]
            camera: None,
            #[cfg(feature = "nvr")]
            cameras: Vec::new(),
            #[cfg(feature = "nvr")]
            storage: Default::default(),
        }
    }
}
impl Config {
    pub fn parse(input: &str) -> Result<Self, super::Failure> {
        let cfg: Self = toml::from_str(input)?;
        if cfg.recording_dir.trim().is_empty()
            || std::path::Path::new(&cfg.recording_dir)
                .file_name()
                .is_none()
        {
            return Err("invalid recording directory".into());
        }
        if cfg.port == 0 || cfg.database.trim().is_empty() || cfg.database == ":memory:" {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "expected nonzero port and persistent database path",
            )
            .into());
        }
        #[cfg(feature = "nvr")]
        {
            let mut ids = std::collections::HashSet::new();
            for c in cfg.camera.iter().chain(cfg.cameras.iter()) {
                c.check()?;
                if !ids.insert(c.id.to_ascii_lowercase()) || ids.len() > 64 {
                    return Err("expected at most 64 unique camera IDs".into());
                }
            }
            cfg.storage.check()?;
            for (id, _) in cfg.scada.video_links() {
                if !cfg.camera.iter().chain(&cfg.cameras).any(|c| c.id == id) {
                    return Err(format!("unknown alarm camera {id}").into());
                }
            }
        }
        #[cfg(not(feature = "nvr"))]
        if cfg.scada.video_links().next().is_some() {
            return Err("alarm cameras require --features nvr".into());
        }
        cfg.scada.check()?;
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

#[cfg(all(test, feature = "nvr"))]
#[test]
fn multi_config() {
    let input = "[[cameras]]\nid='one'\nallowed_ip='127.0.0.1'\nenv_prefix='ONE'\n";
    assert!(
        Config::parse(&format!(
            "{input}{}",
            input.replace("one", "two").replace("ONE", "TWO")
        ))
        .is_ok()
    );
    assert!(Config::parse(&input.repeat(2)).is_err());
    for bad in ["quota_bytes=0", "retention_days=-1", "retention_days=0"] {
        assert!(Config::parse(&format!("[storage]\n{bad}")).is_err());
    }
}

#[test]
fn integrated_config_requires_matching_camera() {
    let example = include_str!("../config/integrated.toml");
    assert_eq!(Config::parse(example).is_ok(), cfg!(feature = "nvr"));
    let unknown = example.replace("camera_id = \"gate\"", "camera_id = \"missing\"");
    assert!(Config::parse(&unknown).is_err());
}

static RECORDING_DIR: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_recording_dir(dir: String) -> Result<(), crate::Failure> {
    RECORDING_DIR
        .set(dir)
        .map_err(|_| "recording directory already configured".into())
}

pub fn recording_dir() -> &'static str {
    RECORDING_DIR.get().map_or("recordings", String::as_str)
}
