//! The adapter: a dumb column mapper between `Spec`/`Status` and the
//! `print_spec` / `print_status` tables. Five callbacks
//! plus the optional finalize, every one database-only over the restricted
//! `Tx`; every column present in BOTH `write_spec` and `read_rows`, so a
//! column can never be silently lost. Never touches envelope columns.
//! Errors are `sqlx::Error`: a column mapper fails no other way, and the
//! framework wraps them.

use basable_processingobject::{Adapter as AdapterTrait, Object, Ref, Row, Tx};
use uuid::Uuid;

use super::{Spec, Status};

pub struct Adapter;

impl AdapterTrait<Spec, Status> for Adapter {
    async fn insert_spec(&self, tx: &mut Tx<'_>, r: &Ref, spec: &Spec) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO print_spec (id, request, request_hash) VALUES ($1, $2, $3)")
            .bind(r.id)
            .bind(&spec.request)
            .bind(&spec.request_hash)
            .execute(tx)
            .await?;
        Ok(())
    }

    async fn insert_status(&self, tx: &mut Tx<'_>, r: &Ref, status: &Status) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO print_status (id, phase, object_key, bytes, width_px, height_px, failure) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(r.id)
            .bind(&status.phase)
            .bind(&status.object_key)
            .bind(status.bytes)
            .bind(status.width_px)
            .bind(status.height_px)
            .bind(&status.failure)
            .execute(tx)
            .await?;
        Ok(())
    }

    async fn read_rows(&self, tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<Row<Spec, Status>>, sqlx::Error> {
        // Batched by contract: one query for the whole claim batch.
        let rows = sqlx::query(
            "SELECT s.id, s.request, s.request_hash, t.phase, t.object_key, t.bytes, t.width_px, t.height_px, t.failure \
             FROM print_spec s JOIN print_status t ON t.id = s.id WHERE s.id = ANY($1)",
        )
        .bind(ids)
        .fetch_all(tx)
        .await?;
        rows.into_iter()
            .map(|row| {
                use sqlx::Row as _;
                Ok(Row {
                    id: row.try_get("id")?,
                    spec: Spec {
                        request: row.try_get("request")?,
                        request_hash: row.try_get("request_hash")?,
                    },
                    status: Status {
                        phase: row.try_get("phase")?,
                        object_key: row.try_get("object_key")?,
                        bytes: row.try_get("bytes")?,
                        width_px: row.try_get("width_px")?,
                        height_px: row.try_get("height_px")?,
                        failure: row.try_get("failure")?,
                    },
                })
            })
            .collect()
    }

    async fn write_spec(&self, tx: &mut Tx<'_>, r: &Ref, spec: &Spec) -> Result<(), sqlx::Error> {
        // No mutable spec columns yet: only the timestamp moves.
        sqlx::query("UPDATE print_spec SET updated_at = clock_timestamp() WHERE id = $1")
            .bind(r.id)
            .execute(tx)
            .await?;
        let _ = spec;
        Ok(())
    }

    async fn write_status(&self, tx: &mut Tx<'_>, r: &Ref, status: &Status) -> Result<(), sqlx::Error> {
        // The whole row, unconditionally: single provenance (invariant 3).
        sqlx::query("UPDATE print_status SET updated_at = clock_timestamp(), phase = $2, object_key = $3, bytes = $4, width_px = $5, height_px = $6, failure = $7 WHERE id = $1")
            .bind(r.id)
            .bind(&status.phase)
            .bind(&status.object_key)
            .bind(status.bytes)
            .bind(status.width_px)
            .bind(status.height_px)
            .bind(&status.failure)
            .execute(tx)
            .await?;
        Ok(())
    }

    async fn finalize_delete(&self, _tx: &mut Tx<'_>, _obj: &Object<Spec, Status>) -> Result<(), sqlx::Error> {
        // Optional teardown evidence, run atomically with the envelope DELETE.
        Ok(())
    }
}
