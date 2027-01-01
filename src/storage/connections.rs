use crate::{Failure, config::Config};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use rand::{RngCore, rngs::OsRng};
use tokio::{fs, io::AsyncWriteExt};

async fn cipher(database: &str, create: bool) -> Result<Aes256Gcm, Failure> {
    let path = format!("{database}.key");
    if create && !fs::try_exists(&path).await? {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&path).await?;
        let mut key = [0u8; 32];
        OsRng.fill_bytes(&mut key);
        file.write_all(&key).await?;
        file.sync_all().await?;
    }
    Aes256Gcm::new_from_slice(&fs::read(path).await?)
        .map_err(|_| "invalid camera encryption key".into())
}

pub(crate) async fn load(
    db: &mut sqlx::SqliteConnection,
    cfg: &mut Config,
    importing: bool,
) -> Result<(), Failure> {
    let mut sources = std::collections::HashSet::new();
    for camera in cfg.camera.iter_mut().chain(&mut cfg.cameras) {
        let supplied = if camera.connection.is_some() {
            camera.connection.take()
        } else if importing {
            camera.environment_connection()
        } else {
            None
        };
        let aad = camera.id.as_bytes();
        let connection = if let Some(connection) = supplied {
            let key = cipher(&cfg.database, true).await?;
            let mut nonce = [0u8; 12];
            OsRng.fill_bytes(&mut nonce);
            let mut bytes = nonce.to_vec();
            let plain = serde_json::to_vec(&connection)?;
            bytes.extend(
                key.encrypt(Nonce::from_slice(&nonce), Payload { msg: &plain, aad })
                    .map_err(|_| "camera encryption failed")?,
            );
            sqlx::query("INSERT INTO camera_connections(camera_id,encrypted) VALUES(?,?) ON CONFLICT(camera_id) DO UPDATE SET encrypted=excluded.encrypted")
                .bind(&camera.id).bind(bytes).execute(&mut *db).await?;
            connection
        } else {
            let bytes: Vec<u8> =
                sqlx::query_scalar("SELECT encrypted FROM camera_connections WHERE camera_id=?")
                    .bind(&camera.id)
                    .fetch_optional(&mut *db)
                    .await?
                    .ok_or_else(|| format!("missing RTSP connection for {}", camera.id))?;
            let key = cipher(&cfg.database, false).await?;
            let (nonce, msg) = bytes.split_at_checked(12).ok_or("invalid camera data")?;
            let plain = key
                .decrypt(Nonce::from_slice(nonce), Payload { msg, aad })
                .map_err(|_| "cannot decrypt camera data")?;
            serde_json::from_slice(&plain)?
        };
        camera.validate(&connection.url)?;
        if !sources.insert(url::Url::parse(&connection.url)?) {
            return Err("duplicate upstream RTSP URL".into());
        }
        camera.connection = Some(connection);
    }
    Ok(())
}
