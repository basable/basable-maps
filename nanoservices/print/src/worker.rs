//! Schedules are WORKERS this nanoservice owns: a ticker in its `loops()`
//! (lib.rs), which the app starts and joins on shutdown — immediate first
//! tick then one per interval, failures logged and retried next tick.
//! Never a CronJob. A tick that needs claim authority creates or nudges a
//! processing object; it never writes status itself.

use basable_core::{BoxError, Ctx};

use crate::Print;

impl Print {
    /// `sweep_expired`, every 1h. `_s` is this nanoservice's sender,
    /// for a tick that sends.
    pub async fn tick_sweep_expired<R>(&self, _ctx: &Ctx, _s: interfaces::PrintSender<'static, R>) -> Result<(), BoxError>
    where
        R: interfaces::PrintRoutes + Send + Sync + 'static,
    {
        Err(crate::unimplemented_step("print.tick_sweep_expired").into())
    }
}
