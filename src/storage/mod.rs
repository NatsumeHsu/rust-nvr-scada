use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
pub async fn open(path: &str) -> Result<SqlitePool, super::Failure> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

#[cfg(feature = "nvr")]
pub(crate) mod connections;

use crate::{Failure, config::Config};

// Polling and station selection belong to the PLC, including on legacy imports.
fn plc_settings(input: &str) -> Result<String, Failure> {
    let mut doc = toml::from_str::<toml::Table>(input)?;
    let mut changed = false;
    if let Some(devices) = doc
        .get_mut("scada")
        .and_then(|s| s.get_mut("devices"))
        .and_then(toml::Value::as_array_mut)
    {
        for device in devices {
            let Some(table) = device.as_table_mut() else {
                continue;
            };
            if !table.contains_key("unit") {
                table.insert("unit".into(), 1.into());
                changed = true;
            }
            if let Some(tags) = table.get_mut("tags").and_then(toml::Value::as_array_mut) {
                for tag in tags.iter_mut().filter_map(toml::Value::as_table_mut) {
                    changed |= tag.remove("unit").is_some();
                    changed |= tag.remove("period_ms").is_some();
                }
            }
        }
    }
    if changed {
        Ok(toml::to_string(&doc)?)
    } else {
        Ok(input.to_owned())
    }
}

/// The settings as they are stored now, without the connections of the cameras.
pub async fn current(db: &mut sqlx::SqliteConnection) -> Result<Config, Failure> {
    let text: String = sqlx::query_scalar("SELECT config_toml FROM system_settings WHERE id=1")
        .fetch_one(db)
        .await?;
    Config::parse(&text)
}

pub async fn startup(path: Option<std::ffi::OsString>) -> Result<(SqlitePool, Config), Failure> {
    let explicit = path.is_some();
    let input = match path {
        Some(file) => tokio::fs::read_to_string(file).await?,
        None if tokio::fs::try_exists("config/local.toml").await? => {
            tokio::fs::read_to_string("config/local.toml").await?
        }
        None => "recording_dir = \"recordings\"\ndatabase = \"monitor.db\"\n".to_owned(),
    };
    let input = plc_settings(&input)?;
    let initial = Config::parse(&input)?;
    let pool = open(&initial.database).await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let existing: Option<String> =
        sqlx::query_scalar("SELECT config_toml FROM system_settings WHERE id=1")
            .fetch_optional(&mut *tx)
            .await?;
    let importing = explicit || existing.is_none();
    let cfg = match existing {
        Some(stored) if !importing => {
            let migrated = plc_settings(&stored)?;
            let parsed = Config::parse(&migrated)?;
            if migrated != stored {
                sqlx::query("UPDATE system_settings SET config_toml=? WHERE id=1")
                    .bind(migrated)
                    .execute(&mut *tx)
                    .await?;
            }
            parsed
        }
        stored => {
            if stored.is_some() {
                tracing::warn!("the settings file replaces all settings in the database");
            }
            sqlx::query("INSERT INTO system_settings(id,config_toml) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET config_toml=excluded.config_toml")
                .bind(toml::to_string(&toml::from_str::<toml::Table>(&input)?)?).execute(&mut *tx).await?;
            initial
        }
    };
    #[cfg(feature = "nvr")]
    let cfg = {
        let mut cfg = cfg;
        connections::load(&mut tx, &mut cfg, importing).await?;
        cfg
    };
    for (kind, highest) in cfg.scada.highest_ids() {
        sqlx::query("UPDATE scada_sequences SET last_id=? WHERE kind=? AND last_id<?")
            .bind(highest)
            .bind(kind)
            .bind(highest)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok((pool, cfg))
}

#[cfg(test)]
#[tokio::test]
async fn the_old_default_port_is_forgotten() -> Result<(), Failure> {
    let dir = tempfile::tempdir()?;
    let db = open(dir.path().join("t.db").to_str().ok_or("path")?).await?;
    for (before, after) in [
        ("port = 8080\ndatabase = \"a\"\n", "database = \"a\"\n"),
        (
            "database = \"a\"\nport = 8080\n\n[scada]\n",
            "database = \"a\"\n\n[scada]\n",
        ),
        ("port = 1600\n", "port = 1600\n"),
    ] {
        sqlx::query("INSERT INTO system_settings(id,config_toml) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET config_toml=excluded.config_toml")
            .bind(before)
            .execute(&db)
            .await?;
        sqlx::raw_sql(include_str!("../../migrations/0012_default_port.sql"))
            .execute(&db)
            .await?;
        let stored: String = sqlx::query_scalar("SELECT config_toml FROM system_settings")
            .fetch_one(&db)
            .await?;
        assert_eq!(stored, after);
    }
    Ok(())
}
