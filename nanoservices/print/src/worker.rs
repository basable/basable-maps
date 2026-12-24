//! Schedules are WORKERS this nanoservice owns: a ticker in its `loops()`
//! (lib.rs), which the app starts and joins on shutdown — immediate first
//! tick then one per interval, failures logged and retried next tick.
//! Never a CronJob. A tick that needs claim authority creates or nudges a
//! processing object; it never writes status itself.

use basable_core::{BoxError, Ctx};
use basable_processingobject::Error;
use uuid::Uuid;

use crate::Print;

/// How many prints one tick asks to be taken down; the rest wait an hour.
const SWEEP_BATCH: i64 = 500;

impl Print {
    /// `sweep_expired`, every 1h: asks for every print older than the
    /// retention to be deleted. Only the intent: the reconciler takes the
    /// file down under its claim and the print goes once the bucket says
    /// the file is gone.
    pub async fn tick_sweep_expired<R>(&self, _ctx: &Ctx, _s: interfaces::PrintSender<'static, R>) -> Result<(), BoxError>
    where
        R: interfaces::PrintRoutes + Send + Sync + 'static,
    {
        let expired = self.sweep_expired().await?;
        if expired > 0 {
            tracing::info!(expired, "print: expired prints marked for deletion");
        }
        Ok(())
    }

    /// One sweep; how many prints it marked.
    pub async fn sweep_expired(&self) -> Result<u64, BoxError> {
        let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM print_spec WHERE created_at < clock_timestamp() - make_interval(secs => $1) ORDER BY created_at LIMIT $2")
            .bind(self.settings.retention.as_secs_f64())
            .bind(SWEEP_BATCH)
            .fetch_all(self.pool.pool())
            .await?;
        let mut marked = 0;
        for id in ids {
            match self.print_store.mark_deleted(&self.print_store.r#ref(id)).await {
                Ok(true) => marked += 1,
                // Already asked for, or gone between the query and here.
                Ok(false) | Err(Error::NotFound(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(marked)
    }
}
