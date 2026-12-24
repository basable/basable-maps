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
