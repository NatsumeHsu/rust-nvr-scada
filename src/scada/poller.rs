//! Reads the points of one PLC, over and over.
use super::{
    Batch, Device, Message,
    driver::{self, Block},
    outdated,
    tag::Tag,
    utc,
    variable::Board,
};
use crate::Failure;
use serde_json::Value;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::timeout,
};
use tokio_modbus::client::Context;

/// New settings for a PLC on the same line, and where to tell that they count.
type Change = (Device, oneshot::Sender<()>);

pub struct Poller {
    /// The settings that it reads with, or is about to.
    pub device: Device,
    changes: mpsc::Sender<Change>,
    task: JoinHandle<()>,
}
impl Poller {
    pub fn start(device: Device, queue: mpsc::Sender<Message>, board: Board) -> Self {
        // One is under way at most, because the service waits for it or ends the task.
        let (changes, pending) = mpsc::channel(1);
        let first = device.clone();
        let task = tokio::spawn(async move {
            if let Err(error) = poll(first, pending, queue, board).await {
                tracing::error!(%error, "poller stopped")
            }
        });
        Self {
            device,
            changes,
            task,
        }
    }
    /// Goes on with other points through the same connection. The answer comes as
    /// soon as no reading with the old settings can follow.
    pub fn change(&mut self, device: Device) -> oneshot::Receiver<()> {
        let (done, taken) = oneshot::channel();
        self.device = device.clone();
        // Without success, nobody keeps the sender and the receiver fails at once.
        let _ = self.changes.try_send((device, done));
        taken
    }
    pub async fn end(self) -> Device {
        super::end(self.task).await;
        self.device
    }
}

async fn poll(
    mut d: Device,
    mut changes: mpsc::Receiver<Change>,
    queue: mpsc::Sender<Message>,
    board: Board,
) -> Result<(), Failure> {
    let mut connection = None;
    let mut blocks: Vec<Block> = Vec::new();
    let mut taken: Option<oneshot::Sender<()>> = None;
    loop {
        let old = std::mem::replace(&mut blocks, driver::plan(&mut d));
        let tags: Vec<Arc<Tag>> = blocks.iter().flat_map(|b| b.tags.clone()).collect();
        // What was read with other settings says nothing about the new ones.
        let old = old.iter().flat_map(|b| &b.tags).map(Arc::as_ref);
        board.forget(&d.id, outdated(old, &tags));
        queue
            .send(Message::Points(d.id.clone(), tags))
            .await
            .map_err(|_| "historian unavailable")?;
        if let Some(taken) = taken.take() {
            let _ = taken.send(());
        }
        if blocks.is_empty() {
            connection = None;
        }
        let mut due = vec![Instant::now(); blocks.len()];
        let mut failing = vec![false; blocks.len()];
        let change = loop {
            let Some((idx, &next)) = due.iter().enumerate().min_by_key(|(_, time)| *time) else {
                break changes.recv().await;
            };
            // Only between two requests, so that the connection stays usable.
            tokio::select! {
                biased;
                change = changes.recv() => break change,
                () = tokio::time::sleep_until(next.into()) => {}
            }
            let b = &blocks[idx];
            let started = Instant::now();
            let result = read_block(&d, b, &mut connection).await;
            let bad = result.iter().any(Option::is_none);
            if bad != failing[idx] {
                if bad {
                    tracing::warn!(device=%d.id,unit=b.unit,start=b.start,"Modbus data unavailable")
                } else {
                    tracing::info!(device=%d.id,unit=b.unit,start=b.start,"Modbus data restored")
                }
                failing[idx] = bad;
            }
            let lasting = b.period * 3 + Duration::from_millis(d.timeout_ms);
            let instant = Instant::now();
            for (tag, value) in b.tags.iter().zip(&result) {
                let id = format!("{}/{}", d.id, tag.id);
                board.put(id, value.clone(), Some(instant + lasting));
            }
            let batch = Batch {
                device: d.id.clone(),
                at: utc()?,
                instant,
                stale_ms: lasting.as_millis() as i64,
                samples: b.tags.iter().cloned().zip(result).collect(),
            };
            queue
                .send(Message::Batch(batch))
                .await
                .map_err(|_| "historian unavailable")?;
            due[idx] = (started + b.period).max(Instant::now());
        };
        let Some((device, done)) = change else {
            return Ok(());
        };
        d = device;
        taken = Some(done);
    }
}

async fn request(
    d: &Device,
    b: &Block,
    ctx: &mut Option<Context>,
    start: u16,
    len: u16,
) -> Result<Option<Vec<u16>>, Failure> {
    if d.serial.is_some() {
        // Leave at least 3.5 character times between RTU frames.
        let gap = if d.baud > 19200 {
            1750
        } else {
            42_000_000_u64.div_ceil(u64::from(d.baud))
        };
        tokio::time::sleep(Duration::from_micros(gap)).await;
    }
    let result = timeout(Duration::from_millis(d.timeout_ms), async {
        if ctx.is_none() {
            *ctx = Some(driver::connect(d).await?)
        }
        driver::read(
            ctx.as_mut().ok_or("connection unavailable")?,
            b.unit,
            b.table,
            start,
            len,
        )
        .await
    })
    .await;
    match result {
        Ok(Ok(data)) => Ok(data),
        other => {
            *ctx = None;
            other?
        }
    }
}

async fn read_block(d: &Device, b: &Block, ctx: &mut Option<Context>) -> Vec<Option<Value>> {
    let mut values = vec![None; b.tags.len()];
    match request(d, b, ctx, b.start, b.len).await {
        Ok(Some(data)) => {
            for (value, t) in values.iter_mut().zip(&b.tags) {
                let pos = usize::from(t.address - b.start);
                *value = data
                    .get(pos..pos + usize::from(t.width()))
                    .and_then(|slice| t.decode(slice));
            }
        }
        // Diagnose small rejected batches only. Never retry a timed-out transaction.
        Ok(None) if (2..=8).contains(&b.tags.len()) => {
            for (value, t) in values.iter_mut().zip(&b.tags) {
                match request(d, b, ctx, t.address, t.width()).await {
                    Ok(Some(data)) => *value = t.decode(&data),
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        }
        _ => {}
    }
    values
}
