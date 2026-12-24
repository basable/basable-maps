# render

Draws a look and a view into pixels from the tiles in the bucket. Owns nothing.

Design: `docs/01-maps-api/` (the manifest, and where the full plan is). Code:
`nanoservices/render/` (read its `AGENTS.md` first).

## Owns

- External call `read_range` on tiles: `idempotent`.

## Messages

- Handles: `RenderPrintRequest`, `RenderStaticRequest`.
- Sends: nothing.

## Directive sections that bind

§2 always; §6 for each adapter; §7 for each message sent; §10 for the docs.

## Done

Everything the scaffold left is filled (2026-12-25): both handlers, the
one adapter over the public bucket (`object_store`), the Connect mapping,
the picture by its address (`GET /api/static.png`, `api/src/images.rs`)
and the messages. The drawing is the `basable-maps-render` crate's
(`//render`); this nanoservice reads the tiles for it and bounds what a
picture may cost. `flows.md` in the crate has the steps and the edge
cases; `tests/draw.rs` draws real vector tiles from a bucket in memory.

Settings, from the environment: `STATIC_MAX_PIXELS` (8,388,608),
`PRINT_MAX_PIXELS` (160,000,000), `RENDER_MAX_TILES` (400),
`RENDER_CONCURRENCY` (2), `RENDER_ASSETS_DIR` (`/render-assets` in the
image: the font faces and the icons), and the bucket's variables from the
`object-storage` Secret.
