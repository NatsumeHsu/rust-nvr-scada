use super::{
    Device,
    tag::{Table, Tag},
};
use crate::Failure;
use std::{sync::Arc, time::Duration};
use tokio_modbus::{
    Slave,
    client::{Context, Reader, rtu, tcp},
    prelude::SlaveContext,
};
use tokio_serial::SerialPortBuilderExt;

pub struct Block {
    pub tags: Vec<Arc<Tag>>,
    pub period: Duration,
    pub start: u16,
    pub len: u16,
    pub unit: u8,
    pub table: Table,
}
pub fn plan(d: &mut Device) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    d.tags.sort_by_key(|t| {
        (
            t.unit,
            t.table,
            t.period_ms.unwrap_or(d.period_ms),
            t.address,
        )
    });
    for tag in std::mem::take(&mut d.tags) {
        let period = Duration::from_millis(tag.period_ms.unwrap_or(d.period_ms));
        let max = d.max(tag.table);
        if let Some(b) = blocks.last_mut()
            && (b.unit, b.table, b.period) == (tag.unit, tag.table, period)
        {
            let offset = u32::from(tag.address - b.start);
            let end = offset + u32::from(tag.width());
            if offset <= u32::from(b.len) + u32::from(d.max_gap) && end <= u32::from(max) {
                b.len = b.len.max(end as u16);
                b.tags.push(Arc::new(tag));
                continue;
            }
        }
        blocks.push(Block {
            start: tag.address,
            len: tag.width(),
            table: tag.table,
            unit: tag.unit,
            period,
            tags: vec![Arc::new(tag)],
        });
    }
    blocks
}

pub async fn connect(device: &Device) -> Result<Context, Failure> {
    if let Some(addr) = device.tcp {
        return Ok(tcp::connect(addr).await?);
    }
    let path = device.serial.clone().ok_or("missing serial port")?;
    let baud = device.baud;
    let parity = device.parity;
    let stops = device.stop_bits;
    let handle = tokio::runtime::Handle::current();
    let port = tokio::task::spawn_blocking(move || {
        let _entered = handle.enter();
        tokio_serial::new(path, baud)
            .parity(parity.into())
            .stop_bits(if stops == 2 {
                tokio_serial::StopBits::Two
            } else {
                tokio_serial::StopBits::One
            })
            .open_native_async()
    })
    .await??;
    Ok(rtu::attach(port))
}

pub async fn read(
    ctx: &mut Context,
    unit: u8,
    table: Table,
    start: u16,
    len: u16,
) -> Result<Option<Vec<u16>>, Failure> {
    ctx.set_slave(Slave(unit));
    let result = match table {
        Table::Holding => ctx.read_holding_registers(start, len).await?,
        Table::Input => ctx.read_input_registers(start, len).await?,
        Table::Coil => ctx
            .read_coils(start, len)
            .await?
            .map(|bits| bits.into_iter().map(u16::from).collect()),
        Table::Discrete => ctx
            .read_discrete_inputs(start, len)
            .await?
            .map(|bits| bits.into_iter().map(u16::from).collect()),
    };
    match result {
        Ok(words) if words.len() == usize::from(len) => Ok(Some(words)),
        Ok(_) => Err("unexpected Modbus response length".into()),
        Err(exception) => {
            tracing::debug!(unit, start, len, ?exception, "Modbus exception");
            Ok(None)
        }
    }
}
