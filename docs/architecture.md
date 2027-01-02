# Architecture

The API: one binary, one Postgres, 2 nanoservices. This file is the
map; `routing.yaml` is the topology the build enforces; the plan under
`docs/01-maps-api/` is the design record it was rendered from. The map as
files (the crate, the publishing tool, the site) is beside it in this
repository and described in `README.md` and `docs/publishing.md`; the last
section here says how the two deploy together.

## Nanoservices and what they own

### `print`

Drives a print from its request to a PNG in the public bucket, and takes it down when it expires.

- Processing-object types (a lifecycle each, with spec + status tables, an
  adapter, a reconciler and a worker): `print` (`prt_…`).
- External systems: `bucket` (put_print: idempotent, delete_print: idempotent).
- Schedules (ticker workers): `sweep_expired` every 1h.
- Handles: `CreatePrintRequest` → `Print`, `GetPrintRequest` → `Print`.
- Sends: `RenderPrintRequest`.
- API: `PrintService` (CreatePrint, GetPrint).

### `render`

Draws a look and a view into pixels from the tiles in the bucket. Owns nothing.

- External systems: `tiles` (read_range: idempotent).
- Handles: `RenderPrintRequest` → `RenderedPrint`, `RenderStaticRequest` → `StaticImage`.
- API: `RenderService` (RenderStatic).

## Topology

| Message | Response | Sent by | Handled by |
|---|---|---|---|
| `CreatePrintRequest` | `Print` |  | `print`  |
| `GetPrintRequest` | `Print` |  | `print`  |
| `RenderPrintRequest` | `RenderedPrint` | `print`  | `render`  |
| `RenderStaticRequest` | `StaticImage` |  | `render`  |

`api` sends every API method's request; it handles nothing.

## Deployment shape

- `app/`: the binary, `replicas: 1` (the frameworks are safe on several; the environment's memory has room for one pod of the size drawing needs), every nanoservice in it.
- `site/`: the page, MapLibre and the crate's wasm build, assembled by `//site:dist`, uploaded by the workflow as the `static` artifact and served at `/` from the environment's public bucket (no image, no pod).
- `tool/`: the publishing tool, its own image, run as a Job on every deploy (`k8s/job.yaml`) and as a nightly CronJob that publishes once a month (`k8s/cronjob.yaml`). It fills the bucket the `render` nanoservice reads; the two never call each other.
- `k8s/postgres/`: one CNPG cluster, 1 instance(s), a schema and a role per stateful nanoservice (`nano_print`).
- `k8s/network.yaml`: a NetworkPolicy per workload for every connection between the pods above, on both sides (the environment refuses the rest); a pod you add gets its rules here.
- `k8s/httproute.yaml`: `/api/` → app; `/` is the platform's own route to the bucket, never claimed here.

See `docs/platform-contract.md` for the rules the platform enforces on this
tree and the budget the pods share, and `docs/ci.md` for the workflow.
