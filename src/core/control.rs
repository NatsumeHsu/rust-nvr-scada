//! Starts what the device settings describe, and changes over to other settings
//! while the service runs.
use crate::{Failure, config::Config, scada, storage};
use sqlx::SqlitePool;
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::sync::{Mutex as Turn, watch};

/// How long a page waits until its change counts. Closing a recording takes time.
const PATIENCE: Duration = Duration::from_secs(8);

struct Parts {
    // Keep both halves of a change and its result in the same order.
    changes: Turn<()>,
    db: SqlitePool,
    // Both are gone as soon as the service ends.
    scada: Turn<Option<scada::Service>>,
    #[cfg(feature = "nvr")]
    recorder: Turn<Option<crate::nvr::Recorder>>,
    problem: Mutex<Option<String>>,
    /// Every change that is under way holds one more reference.
    working: Arc<()>,
    applied: watch::Sender<i64>,
}

/// All devices of the running service.
#[derive(Clone)]
pub struct Control(Arc<Parts>);

#[cfg(feature = "nvr")]
type Recording = (Vec<crate::nvr::Camera>, crate::nvr::archive::Policy);
#[cfg(feature = "nvr")]
fn recording(cfg: &mut Config) -> Recording {
    let mut policy = std::mem::take(&mut cfg.storage);
    // Events also need what was recorded before they began.
    let before = cfg.scada.video_links().map(|(_, ms)| ms + 5000).max();
    policy.guard_ms = before.unwrap_or(0);
    let cameras = cfg.camera.take().into_iter();
    (
        cameras.chain(std::mem::take(&mut cfg.cameras)).collect(),
        policy,
    )
}

impl Control {
    pub async fn start(db: SqlitePool, cfg: Config) -> Result<Self, Failure> {
        #[cfg(feature = "nvr")]
        let (cfg, recorder) = {
            let mut cfg = cfg;
            let (cameras, policy) = recording(&mut cfg);
            let mut recorder = crate::nvr::Recorder::new(db.clone());
            recorder.apply(cameras, policy).await?;
            (cfg, recorder)
        };
        let scada = scada::start(cfg.scada, db.clone()).await?;
        // Another number than the last run had, for screens that stayed open.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
        Ok(Self(Arc::new(Parts {
            changes: Turn::new(()),
            db,
            scada: Turn::new(Some(scada)),
            #[cfg(feature = "nvr")]
            recorder: Turn::new(Some(recorder)),
            problem: Mutex::default(),
            working: Arc::default(),
            applied: watch::Sender::new(now.as_millis().try_into()?),
        })))
    }

    #[cfg(feature = "nvr")]
    pub async fn streams(&self) -> crate::web::live::Streams {
        let recorder = self.0.recorder.lock().await;
        recorder.as_ref().map(|r| r.streams()).unwrap_or_default()
    }

    /// Changes with every change of the settings that counts.
    pub fn applied(&self) -> watch::Receiver<i64> {
        self.0.applied.subscribe()
    }
    /// Whether a change is under way, and why the last one failed.
    pub fn state(&self) -> (bool, Option<String>) {
        (
            Arc::strong_count(&self.0.working) > 1,
            self.problem().clone(),
        )
    }
    fn problem(&self) -> MutexGuard<'_, Option<String>> {
        let problem = self.0.problem.lock();
        problem.unwrap_or_else(PoisonError::into_inner)
    }

    /// Applies the stored settings. Devices that stay the same go on without a break.
    pub async fn apply(&self) {
        let (this, working) = (self.clone(), self.0.working.clone());
        let work = tokio::spawn(async move {
            let _turn = this.0.changes.lock().await;
            #[cfg(feature = "nvr")]
            let (points, cameras) = tokio::join!(this.points(), this.cameras());
            #[cfg(not(feature = "nvr"))]
            let (points, cameras) = (this.points().await, Ok::<(), Failure>(()));
            let problem = points.and(cameras).err().map(|e| e.to_string());
            match &problem {
                Some(problem) => tracing::error!(%problem, "settings not applied"),
                None => tracing::info!("settings applied"),
            }
            *this.problem() = problem;
            drop(working);
            this.0.applied.send_modify(|n| *n += 1);
        });
        if let Ok(Err(error)) = tokio::time::timeout(PATIENCE, work).await {
            *self.problem() = Some(error.to_string());
        }
    }

    // Each of these reads the settings when it is its turn, so the last change wins.
    async fn points(&self) -> Result<(), Failure> {
        let mut scada = self.0.scada.lock().await;
        let cfg = storage::current(&mut *self.0.db.acquire().await?).await?;
        match &mut *scada {
            Some(scada) => scada.apply(cfg.scada).await,
            None => Ok(()),
        }
    }
    #[cfg(feature = "nvr")]
    async fn cameras(&self) -> Result<(), Failure> {
        let mut recorder = self.0.recorder.lock().await;
        let mut cfg = {
            let mut db = self.0.db.begin().await?;
            let mut cfg = storage::current(&mut db).await?;
            storage::connections::load(&mut db, &mut cfg, false).await?;
            cfg
        };
        let (cameras, policy) = recording(&mut cfg);
        match &mut *recorder {
            Some(recorder) => recorder.apply(cameras, policy).await,
            None => Ok(()),
        }
    }
    /// Takes over new values of parameters, and nothing else.
    pub async fn values(&self) -> Result<(), Failure> {
        let scada = self.0.scada.lock().await;
        let cfg = storage::current(&mut *self.0.db.acquire().await?).await?;
        if let Some(scada) = &*scada {
            scada.set(&cfg.scada);
        }
        Ok(())
    }

    /// Ends everything, after the changes that are under way.
    pub async fn shutdown(&self) -> Result<(), Failure> {
        let _turn = self.0.changes.lock().await;
        #[cfg(feature = "nvr")]
        if let Some(recorder) = self.0.recorder.lock().await.take() {
            recorder.shutdown().await?;
        }
        if let Some(scada) = self.0.scada.lock().await.take() {
            scada.shutdown().await?;
        }
        Ok(())
    }
}
