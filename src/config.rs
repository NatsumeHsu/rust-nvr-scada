use serde::Deserialize;
use std::io::{Error, ErrorKind};
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    pub recording_dir: String,
    pub database: String,
    /// The only folder from which the mimic can run programs.
    pub program_dir: String,
    pub scada: crate::scada::Config,
    #[cfg(feature = "nvr")]
    pub camera: Option<crate::nvr::Camera>,
    #[cfg(feature = "nvr")]
    pub cameras: Vec<crate::nvr::Camera>,
    #[cfg(feature = "nvr")]
    pub storage: crate::nvr::archive::Policy,
}
/// What the command line says.
#[derive(Debug, Default, PartialEq)]
pub struct Options {
    /// A settings file, which replaces the settings in the database.
    pub file: Option<std::ffi::OsString>,
    /// The port of the web page, for this run only.
    pub port: Option<u16>,
}
impl Options {
    pub fn parse(
        args: impl IntoIterator<Item = std::ffi::OsString>,
    ) -> Result<Self, super::Failure> {
        const USAGE: &str = "usage: rust-nvr-scada [-p PORT] [SETTINGS.toml]";
        let mut found = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "-p" || arg == "--port" {
                let port = args
                    .next()
                    .and_then(|text| text.to_str()?.parse().ok())
                    .filter(|port| *port != 0);
                if port.is_none() {
                    return Err(format!("-p needs a port from 1 to 65535, {USAGE}").into());
                }
                found.port = port;
            } else if found.file.is_some() || arg.to_string_lossy().starts_with('-') {
                return Err(format!("unexpected {}, {USAGE}", arg.to_string_lossy()).into());
            } else {
                found.file = Some(arg);
            }
        }
        Ok(found)
    }
}
impl Default for Config {
    fn default() -> Self {
        Self {
            port: 1531,
            recording_dir: "recordings".into(),
            database: "monitor.db".into(),
            program_dir: "programs".into(),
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
        let mut cfg: Self = toml::from_str(input)?;
        cfg.scada.prepare()?;
        if cfg.recording_dir.trim().is_empty()
            || std::path::Path::new(&cfg.recording_dir)
                .file_name()
                .is_none()
        {
            return Err("invalid recording directory".into());
        }
        if cfg.program_dir.trim().is_empty() {
            return Err("invalid program directory".into());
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
        Ok(cfg)
    }
}
#[test]
fn command_line() {
    let parse = |line: &str| Options::parse(line.split_whitespace().map(Into::into));
    let options = |file: Option<&str>, port| Options {
        file: file.map(Into::into),
        port,
    };
    assert_eq!(parse("").unwrap(), options(None, None));
    assert_eq!(parse("-p 1600").unwrap(), options(None, Some(1600)));
    assert_eq!(parse("a.toml").unwrap(), options(Some("a.toml"), None));
    for line in ["a.toml -p 80", "--port 80 a.toml"] {
        assert_eq!(parse(line).unwrap(), options(Some("a.toml"), Some(80)));
    }
    for bad in [
        "-p",
        "-p 0",
        "-p 0000",
        "-p 65536",
        "-p x",
        "-x",
        "a.toml b.toml",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn validate_config() {
    assert!(Config::parse("").is_ok_and(|c| c.port == 1531));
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

static PROGRAM_DIR: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_program_dir(dir: String) -> Result<(), crate::Failure> {
    PROGRAM_DIR
        .set(dir)
        .map_err(|_| "program directory already configured".into())
}

pub fn program_dir() -> &'static str {
    PROGRAM_DIR.get().map_or("programs", String::as_str)
}

pub fn recording_dir() -> &'static str {
    RECORDING_DIR.get().map_or("recordings", String::as_str)
}
