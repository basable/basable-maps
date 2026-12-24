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

## TODO, in order

- [ ] `handle_create_print_request` in `src/handlers.rs`.
- [ ] `handle_get_print_request` in `src/handlers.rs`.
- [ ] `print`: the reconcile pass in `types/print/reconciler.rs`; the worker policy.
- [ ] `send` for `put_print` in `effects.rs`, the real client in `provider.rs`; the audit stays green.
- [ ] `send` for `delete_print` in `effects.rs`, the real client in `provider.rs`; the audit stays green.
- [ ] `tick_sweep_expired` in `worker.rs`.
- [ ] `PrintService` field mapping in `api/src/services/print.rs` and the messages in `proto/print/v1/print.proto`.
- [ ] The message structs in `crates/messages/src/lib.rs`.
- [ ] `flows.md` and this file kept true.
