use std::{sync::Arc, time::Duration};

use vulkano::{
    device::Device,
    query::{QueryPool, QueryPoolCreateInfo, QueryResultFlags, QueryType},
    sync::PipelineStage,
};

use crate::{Commands, Result};

pub(crate) struct GpuTimer {
    pool: Arc<QueryPool>,
    ns_per_tick: f64,
    mask: u64,
    pending: bool,
}

impl GpuTimer {
    pub(crate) fn new(device: &Arc<Device>, queue_family: u32) -> Result<Option<Self>> {
        let physical = device.physical_device();
        let Some(bits) =
            physical.queue_family_properties()[queue_family as usize].timestamp_valid_bits
        else {
            return Ok(None);
        };

        let mut info = QueryPoolCreateInfo::query_type(QueryType::Timestamp);
        info.query_count = 2;
        let pool = QueryPool::new(device.clone(), info)?;
        Ok(Some(Self {
            pool,
            ns_per_tick: f64::from(physical.properties().timestamp_period),
            mask: u64::MAX >> (64 - bits),
            pending: false,
        }))
    }

    pub(crate) fn read(&mut self) -> Result<Option<Duration>> {
        if !std::mem::take(&mut self.pending) {
            return Ok(None);
        }

        let mut ticks = [0u64; 2];
        if !self
            .pool
            .get_results(0..2, &mut ticks, QueryResultFlags::empty())?
        {
            return Ok(None);
        }

        let elapsed = ticks[1].wrapping_sub(ticks[0]) & self.mask;
        Ok(Some(Duration::from_secs_f64(
            elapsed as f64 * self.ns_per_tick / 1e9,
        )))
    }

    pub(crate) fn begin(&self, commands: &mut Commands) -> Result<()> {
        // Presentation::prepare has retired the previous use of this pool.
        unsafe {
            commands.reset_query_pool(self.pool.clone(), 0..2)?;
            commands.write_timestamp(self.pool.clone(), 0, PipelineStage::TopOfPipe)?;
        }
        Ok(())
    }

    pub(crate) fn end(&self, commands: &mut Commands) -> Result<()> {
        unsafe { commands.write_timestamp(self.pool.clone(), 1, PipelineStage::BottomOfPipe) }?;
        Ok(())
    }

    pub(crate) fn submitted(&mut self) {
        self.pending = true;
    }
}
