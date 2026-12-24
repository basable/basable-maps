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

## TODO, in order

- [ ] `handle_render_print_request` in `src/handlers.rs`.
- [ ] `handle_render_static_request` in `src/handlers.rs`.
- [ ] `send` for `read_range` in `effects.rs`, the real client in `provider.rs`; the audit stays green.
- [ ] `RenderService` field mapping in `api/src/services/render.rs` and the messages in `proto/render/v1/render.proto`.
- [ ] The message structs in `crates/messages/src/lib.rs`.
- [ ] `flows.md` and this file kept true.
