# 01: the maps API

The plan the nanoservice application in this repository was scaffolded
from. `manifest.yaml` is what the platform's scaffolder rendered: change it
first, then call `scaffold_nanoservice` (`docs/adding-a-nanoservice.md`).

What it declares: an API that draws static map images and high-resolution
prints from the tiles this repository publishes. One Rust binary, one
Postgres, a static site, no login. Two nanoservices:

- **`print`** owns the `print` processing object (`prt_...`) and the bucket
  object of each print. It takes a request, has it drawn, puts the PNG into
  the public bucket, and takes it down when it expires (`sweep_expired`,
  hourly). API: `PrintService` (`CreatePrint`, `GetPrint`).
- **`render`** owns nothing. It draws a look and a view into pixels from
  the tiles in the bucket, for `print` (`RenderPrintRequest`) and for a
  static image answered at once (`RenderStaticRequest`). API:
  `RenderService` (`RenderStatic`).

The full design, with the reasons, is in the platform's repository:
`docs/todo/basable-maps-plan.md`. This directory holds the manifest only;
`docs/architecture.md` and `docs/nanoservices/` describe the tree as it is.

## Open calls

1. **Who may ask for a print.** Anyone may today: there is no login, and
   what bounds a caller is what a picture may cost (the pixel limits, two
   pictures at a time, one drawing per distinct request). If prints should
   be for paying sites only, the smallest step is a shared key: an
   optional `PRINT_KEYS` in the `app-secrets` Secret, checked by `print`
   on `CreatePrint`, with static images staying open.
2. **How long a print is kept.** Seven days (`PRINT_RETENTION_HOURS`).
3. **The publishing tool as a nanoservice.** It stays a Job and a CronJob,
   which the Directive would have as a processing object with a schedule.
   It works and is tested as it is; moving it is a change for its own
   sake until something needs it.
