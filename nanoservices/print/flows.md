# print flows

## `print` lifecycle

A print's `status.phase` says where it stands, in the words the API
reports: `rendering`, `done`, `failed`.

```mermaid
stateDiagram-v2
    [*] --> rendering: CreatePrint (the id is the request's hash)
    rendering --> done: render drew it, put_print landed
    rendering --> rendering: render busy or bucket away (retry, backing off)
    rendering --> failed: render refused the request itself
    done --> deleting: sweep_expired (older than the retention)
    failed --> deleting: sweep_expired
    rendering --> deleting: sweep_expired
    deleting --> [*]: delete_print answered, so the bucket said the file is gone
```

The reconcile pass, level by level (`types/print/reconciler.rs`):

1. Deleting: delete the file by the key the id gives (not the status's:
   a file whose write landed and whose status did not is taken down too).
   `delete_print` answers only after a HEAD said the object is not there;
   only then `Outcome::delete()`. Anything else is a retry.
2. `done` or `failed`: at rest, `converged`. The spec never changes.
3. Otherwise: send `RenderPrintRequest` with the stored picture; write the
   PNG with `put_print` under the claim; write the whole status (`done`,
   the key, the bytes, the pixels) with the completion.

## Sequences

Create (`handlers.rs`): the request is checked and turned into the
picture it asks for (`picture.rs`: the paper decides the pixels, the scale
the view), the picture's hash is the spec's `request_hash`, the envelope's
name and, cut to sixteen bytes, the id. `create` with an id that exists
adopts the print that is there, so a second ask and a retried create both
answer with the first one's print.

Get: the public id decoded, the object read, reported with its address
(`S3_PUBLIC_URL` and the key) once it is done.

Sweep (`worker.rs`, hourly): `mark_deleted` for every print whose spec is
older than `PRINT_RETENTION_HOURS`, five hundred a tick. Intent only; the
reconciler does the rest under its claim.

## Edge cases

| # | Trigger | Code path | Behaviour |
|---|---|---|---|
| 1 | The same request twice, at once or later | `handle_create_print_request`, `create` by id | One print, drawn once; the second caller gets it in whatever phase it is. |
| 2 | The bucket's answer to the write is lost after the write landed | `DispatchError::Ambiguous` in the pass | Retry: the picture is drawn again and the same bytes written under the same key. One file. |
| 3 | The renderer is busy, the tiles cannot be read | `send_render_print_request` errs with a code that is not the request's fault | Retry with backoff, up to eight attempts; then the envelope is Blocked and the print is reported `failed` with the last error. |
| 4 | The renderer refuses the request itself (too many tiles for one picture) | codes `InvalidArgument`, `OutOfRange`, `FailedPrecondition` | `failed` with the renderer's words in `failure`; at rest, no retry. |
| 5 | A request larger than `PRINT_MAX_PIXELS`, or with a look that is not one | `picture.rs` | Refused when it is made (`InvalidArgument`); no print exists. |
| 6 | The print expired and is asked for again while its teardown runs | `Error::Deleting` from `create` | `FailedPrecondition`: ask again in a minute. Once it is gone the same request is a new print. |
| 7 | The bucket's answer to the delete is lost | `DispatchError::Ambiguous` in `reconcile_deleting` | Retry; the print stays until a delete answered after its HEAD. |
| 8 | A print's write landed, its status write did not, and it expires | `reconcile_deleting` uses `object_key(external_id)` | The file is deleted all the same. |
| 9 | No bucket configured (a laptop) | `NoopProvider` | Every `put_print` is refused definitively: the print is Blocked and reported `failed`. |
