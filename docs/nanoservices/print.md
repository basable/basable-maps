# print

Drives a print from its request to a PNG in the public bucket, and takes it down when it expires.

Design: `docs/01-maps-api/` (the manifest, and where the full plan is). Code:
`nanoservices/print/` (read its `AGENTS.md` first).

## Owns

- Processing-object type `print` (key 1, `prt_…`): spec `request`, `request_hash`; status `phase`, `object_key`, `bytes`, `width_px`, `height_px`, `failure`.
- External call `put_print` on bucket: `idempotent`.
- External call `delete_print` on bucket: `idempotent`.
- Schedule `sweep_expired` every 1h.

## Messages

- Handles: `CreatePrintRequest`, `GetPrintRequest`.
- Sends: `RenderPrintRequest`.

## Directive sections that bind

§2 always; §3, §4, §5 for each processing-object type; §6 for each adapter; §7 for each message sent; §10 for the docs.

## Done

Everything the scaffold left is filled (2026-12-25): both handlers, the
reconcile pass and its teardown, the two adapters over the public bucket
(`object_store`), the hourly sweep, the Connect mapping and the messages.
`flows.md` in the crate has the lifecycle and the edge cases;
`tests/integration.rs` runs it over a database per test (set
`TEST_DATABASE_URL`), and `tests/effects_audit.rs` audits both adapters.

Settings, from the environment: `PRINT_RETENTION_HOURS` (168),
`PRINT_MAX_PIXELS` (160,000,000, the same number `render` holds itself
to), `S3_PUBLIC_URL` and the bucket's variables from the `object-storage`
Secret. A done print's address starts with `S3_PUBLIC_URL`, or with the
bucket's own name where `MAPS_URL_FOR_HOST` gives one for the host the app
answers at (`PUBLIC_BASE_URL`): `maps.basable.com` reads
`https://tiles.maps.basable.com`.
