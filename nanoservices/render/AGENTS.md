# render

Draws a look and a view into pixels from the tiles in the bucket. Owns nothing.

Rendered by the scaffold from `docs/01-maps-api/manifest.yaml`; every body is filled (`flows.md` has the steps). Not to be confused with `//render`, the `basable-maps-render` crate, which does the drawing and knows nothing of a bucket: this nanoservice reads the tiles for it.
The Directive sections that bind this nanoservice: §2 (table ownership), §6 (external-effect admission — it owns adapters), §7
(cross-nanoservice rules for every message it sends), §10 (this file and
`flows.md` must stay true).

## What it owns

| External call | System | Strategy | Irreversible |
|---|---|---|---|
| `read_range` | tiles | `idempotent` | no |

This nanoservice owns no data: it is a pure executor (no schema, no role, no
pool). Its handlers dispatch adapters `Unfenced`; the caller's re-drive is the
recovery.

## Files

| File | Responsibility |
|---|---|
| `src/lib.rs` | The `Render` struct, its `Limits` and `Assets` (the font faces and icons, read once from `RENDER_ASSETS_DIR`), its constructors (`new` for the app, `with` for a test), and its `basable_app::Component` impl (no loops). |
| `src/draw.rs` | One picture: the request checked, a slot taken, the tiles read, the renderer run off the async threads. |
| `src/bucket.rs` | Byte ranges of the bucket through the one adapter, kept in a cache bounded by bytes; the archives of a build as the crate's lookup wants them. |
| `assets/` | The Bazel rule that makes the directory of faces and icons the image carries at `/render-assets`. |
| `src/handlers.rs` | `impl RenderHandler<R>`: one `handle_<snake_message>` per handled message, each one picture with its own pixel limit. |
| `src/effects.rs` | One `Call` per external call with its strategy literal; `send` is the only dispatch path. |
| `src/provider.rs` / `src/simulator.rs` | The provider trait, the public bucket over `object_store` (a missing object is an answer, not an error), the noop; the in-memory simulator the audit and the tests drive. |
| `tests/effects_audit.rs` | One `audit!` per adapter — the audit index. Green on day one; the first thing a real provider must keep green. |
| `tests/draw.rs` | Pictures drawn from a bucket in memory holding real vector tiles: world and a cell, the cache, an ancestor for a missing tile, the limits, the refusals. |
| `flows.md` | State machines, sequences, edge cases. |

## Messages

Handles: `RenderPrintRequest` → `RenderedPrint`, `RenderStaticRequest` → `StaticImage`.
Sends: nothing.

API: `RenderService` in `api/src/services/render.rs` (RenderStatic), and the picture by its address, `GET /api/static.png`, in `api/src/images.rs`.

