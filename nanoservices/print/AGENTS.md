# print

Drives a print from its request to a PNG in the public bucket, and takes it down when it expires.

Rendered by the scaffold from `docs/01-maps-api/manifest.yaml`; every body is filled (`flows.md` has the lifecycle).
The Directive sections that bind this nanoservice: §2 (table ownership), §3–§5
(the invariants, the author obligations, the adapter and outcome contract — it
owns processing-object types), §6 (external-effect admission — it owns adapters), §7
(cross-nanoservice rules for every message it sends), §10 (this file and
`flows.md` must stay true).

## What it owns

| Processing-object type | Key | Prefix | Spec fields | Status fields |
|---|---|---|---|---|
| `print` | 1 | `prt` | `request` (immutable), `request_hash` (immutable) | `phase`, `object_key`, `bytes`, `width_px`, `height_px`, `failure` |

| External call | System | Strategy | Irreversible |
|---|---|---|---|
| `put_print` | bucket | `idempotent` | no |
| `delete_print` | bucket | `idempotent` | no |

## Files

| File | Responsibility |
|---|---|
| `src/lib.rs` | The `Print` struct, its `Settings` (retention, pixel limit, the bucket's public address, from the environment), its constructors (`new` for the app, `with` for a test), the schema marker, and its `basable_app::Component` impl: `loops()` lists the worker and the sweep. |
| `src/picture.rs` | A request turned into the picture it asks for (the paper decides the pixels, the scale the view) or refused with the reason, and the picture's identity: the hash that is the print's name and id. |
| `src/handlers.rs` | `impl PrintHandler<R>`: one `handle_<snake_message>` per handled message. Intent only — `create` / `update_spec` / `mark_deleted` / `nudge`; never a status write. |
| `src/types/<type>/type.rs` | The `ProcessingObjectType` declaration: spec/status structs, `TYPE_KEY`, `PUBLIC_ID_PREFIX`. |
| `src/types/<type>/adapter.rs` | The dumb column mapper: every column in BOTH `write_spec` and `read_rows`. |
| `src/types/<type>/reconciler.rs` | The level-triggered pass and the worker policy (identical on every replica). |
| `src/effects.rs` | One `Call` per external call with its strategy literal; `send` is the only dispatch path. |
| `src/provider.rs` / `src/simulator.rs` | The provider trait, the public bucket over `object_store` (a delete answers only after a HEAD says the object is gone), the noop; the in-memory simulator the audit and the tests drive. |
| `tests/effects_audit.rs` | One `audit!` per adapter — the audit index. Green on day one; the first thing a real provider must keep green. |
| `src/worker.rs` | The ticker workers (`sweep_expired` every 1h), listed in this nanoservice's `loops()` (`src/lib.rs`), started by the app and joined on shutdown. |
| `tests/integration.rs` | The nanoservice as the app runs it, on a database per test: handlers, worker and sweep over the simulator, with a stand-in for `render`. |
| `flows.md` | State machines, sequences, edge cases. |

## Messages

Handles: `CreatePrintRequest` → `Print`, `GetPrintRequest` → `Print`.
Sends: `RenderPrintRequest`.

API: `PrintService` in `api/src/services/print.rs` (CreatePrint, GetPrint).

