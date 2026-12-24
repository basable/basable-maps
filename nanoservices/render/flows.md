# render flows

`render` owns nothing and has no lifecycle: it answers two messages with
one picture each. `src/draw.rs` is the whole of it.

## One picture

1. **Check what the caller can fix, before anything is read**: the look
   (a document `basable-maps` resolves), the view (`View::check`), the
   pixels against the limit of the message (`STATIC_MAX_PIXELS` for
   `RenderStaticRequest`, `PRINT_MAX_PIXELS` for `RenderPrintRequest`),
   the markers, and how many tiles the view needs (`RENDER_MAX_TILES`).
2. **Take a slot** (`RENDER_CONCURRENCY`), waiting at most twenty seconds.
3. **Read**: `tiles/current.json` (believed for a minute), then the tiles
   the view wants through the crate's lookup, each a byte range of
   `world` or of a cell, read through the one adapter (`read_range`) and
   kept (`bucket.rs`). A tile the build lacks is answered by its nearest
   ancestor. A look that fills regions also reads `regions/current.json`
   and the regions archive it names.
4. **Draw** off the async threads (`spawn_blocking`), with the font faces
   and icons read at boot, on as many threads as the pod has cores.

## Edge cases

| # | Trigger | Code path | Behaviour |
|---|---|---|---|
| 1 | A look that names no preset, a colour that is not one, a view with no pixels, a marker off the map | step 1 | `InvalidArgument` with the reason; the bucket is not asked. |
| 2 | More pixels than the message's limit | step 1 | `InvalidArgument` naming both numbers. A print's own limit is checked by `print` when the request is made, with the same number. |
| 3 | Every slot taken for twenty seconds | step 2 | `ResourceExhausted`. `print` retries; a static image's caller asks again. |
| 4 | No build published, or the bucket out of reach | step 3 | `Unavailable`. Nothing is cached of a failed read. |
| 5 | A cell the build has no archive for | `bucket::open` answers `None` | The lookup tries the next cell that could hold the tile, then the tile's ancestors down to `world`. |
| 6 | The pointer moves to a new build | `POINTER_TTL` | Pictures use the build before for at most a minute; its ranges stay in the cache under their own keys and age out. |
| 7 | The look fills regions and no regions archive is published | `fetch_regions` | `Unavailable`, saying so. |
| 8 | The font faces could not be read at boot | `Assets::from_env` logs it | A picture with labels is `FailedPrecondition`; one without draws. |
| 9 | A name in a script the faces lack | the renderer | The label is left out whole, as the live map leaves it out. |
