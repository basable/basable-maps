<!-- basable-scaffold plan=01-maps-api language=rust crates=0.12.0 template=v0.12.0 -->
# basable-maps

The world's map as files, and the API that draws it. Two things live in
this repository and deploy as one Basable project:

- **The map as files**: a crate (`crate/`), a publishing tool (`tool/`),
  the fonts, icons, looks and regions, and a site (`site/`). The tool runs
  as a Job and a CronJob and fills the bucket; no process answers a tile
  request.
- **The renderer** (`render/`, the crate `basable-maps-render`): a look's
  style and the tiles of a view drawn into a PNG on the CPU, at any size.
  No network: whoever calls it brings the tiles. `README.md` there says
  what it draws and what it refuses.
- **The API**: a basable nanoservice application. ONE Rust binary (`app/`)
  over ONE Postgres database, made of the nanoservices under
  `nanoservices/`, talking only through the generated messenger. It draws
  static map images and high-resolution prints from the tiles in the
  bucket, with the renderer. Scaffolded from the plan under
  `docs/01-maps-api/`; the plan is the design record, this tree is reality.

`README.md` says what the map is and how it is used; `docs/publishing.md`
what one publish does; `docs/platform-contract.md` the rules under `k8s/`,
`.basable/` and the workflow, with the resource budget. The design record
of the whole is the plan in the platform's repository,
`docs/todo/basable-maps-plan.md`; the first consumer's side is deappje's
`docs/01-deappje/08-map.md`.

## Read first, in this order

For the map as files: `README.md`, then `docs/publishing.md`.

For the API:

1. `docs/DIRECTIVE.md`: the constitution. Where code and Directive
   disagree, the code is wrong.
2. `routing.yaml` and `docs/architecture.md`: the map of who sends what to
   whom, and what each nanoservice owns.
3. `docs/nanoservices/<name>.md` and `nanoservices/<name>/AGENTS.md` for the
   nanoservice you are about to touch.
4. `docs/agent-tasks.md`: what is left to implement, in order.

## The rules

1. **The keys and the documents are a contract**: `crate/src/keys.rs` and
   `crate/src/manifest.rs` change by addition only. A shipped app has them
   built in. So are the regions tiles' layer name and a feature's
   properties (`level`, `id`, `name`, `color`, `country`): a shipped style
   filters and colours by them.
2. **The crate is the one implementation** of the cell arithmetic, the
   lookup and the style, on every platform. The tool, the site, the API and
   every consumer use it; nothing re-derives a cell or a style elsewhere.
   The crate's graph stays pure Rust on every target, wasm32 included: a
   dependency with a C library or a TLS stack does not go into `crate/`.
   The workspace is one, so Cargo unifies features across all of it: a
   dependency of the tool or of the application that would unify such a
   feature into a crate the library shares (`pmtiles`, `bytes`, `serde`,
   `serde_json` and what they pull in) goes into a workspace of its own.
   `bazel build //site:dist` is the proof, since it builds the crate for
   the browser.
3. **The `basable-*` crates are the API's, never the crate's.** The API is
   a nanoservice application on the platform's `basable-*` crates, by the
   owner's decision of 2026-12-24, which reverses the one of 2026-11-07
   that kept them out of this repository. `crate/` stays a pure library
   with no `basable-*` dependency, because phones and browsers build it.
   The tool stays a batch Job and never calls a provider directly:
   everything is `object_store`, over S3, plain HTTP or memory, so the
   tests run every command over stores in memory. Every step of it is
   idempotent and resumable.
4. **Nothing generated is committed** but the lockfiles. Fonts, glyphs,
   the sprite, the regions archive, the wasm and the site's `dist` come
   from the build; what they are made from (Noto Sans, Natural Earth) is
   pinned by hash in `MODULE.bazel` and not committed either. So do the
   protobuf code and the messenger, from `proto/` and `routing.yaml`.
5. **Comments say why.** Errors a caller decides on are typed enums with
   their `Display` spelled out (`crate/src/error.rs`, `app/src/config.rs`);
   ones nobody inspects are `BoxError`. No `anyhow`, no `thiserror` of our
   own.
6. **No em dashes in the copy.** What the scaffolder rendered keeps its own
   (the Directive, the framework docs, the `basable:` marker lines); what
   is written here adds none.
7. **The style is read twice**: by MapLibre on a device and by the
   renderer (`render/`) for a static image or a print. The renderer reads
   a fixed part of MapLibre's style language and refuses the rest when a
   style is compiled, so a picture never quietly differs from the live
   map. A layer type, property or expression new to `crate/src/style.rs`
   is therefore a change to both, and `render/tests/render.rs` holds every
   preset to it. The regions layer's colour stays in `match`, `%`, `get`,
   `==` and literals (`regions_fill`).

## The nanoservice rules

They bind everything under `app/`, `api/`, `crates/` and `nanoservices/`.

1. **A nanoservice never touches another nanoservice's tables**, reads
   included. Cross-nanoservice data is a messenger request answered by the
   owner. The database enforces it: one schema and one role per stateful
   nanoservice.
2. **Every cross-nanoservice call goes through the messenger**, declared in
   `routing.yaml`. Editing that file is how messages and nanoservices are
   added; the build then names the `handle_<snake_message>` /
   `send_<snake_message>` methods that are missing. Never call another
   nanoservice's functions.
3. **Every external call is an `externaleffect` adapter** with a strategy
   literal (`effects.rs`), audited in `tests/effects_audit.rs`. A raw
   provider call in a handler or reconciler fails review. Reading the
   tiles and writing a print are such calls.
4. **A nanoservice's character is whatever it owns.** Adding a lifecycle
   means adding a processing-object type (spec table, status table, adapter,
   reconciler, worker), not changing a label. Adding plain data means a
   table and a migration. An amount owed, held or moved is a position in
   the ledger one nanoservice owns, booked from snapshots, never a balance
   column.
5. **Never hand-write a skeleton.** A new nanoservice, type, table, adapter
   or migration header comes from `scaffold_nanoservice` after the plan's
   `manifest.yaml` declares it; you fill the bodies. BUILD files use
   `all_crate_deps()` and globs, so a new file needs no BUILD edit.
6. **The skeleton compiles and deploys as rendered.** `unimplemented_step(..)`
   returns `Unimplemented` instead of panicking; `regex_search
   unimplemented_step` lists what is left; `#[ignore = "implement first"]`
   tests are templates to un-ignore.
7. **Errors are typed enums or `basable_core::BoxError`, hand-written.** An
   error a caller decides on is an enum with its `Display` and `Error` impls
   spelled out (`app/src/config.rs` is the model); one nobody inspects is
   `BoxError`, which `?` converts anything into. A repository or adapter
   returns `sqlx::Error` as it comes; a handler turns a failure into the
   caller's `AppError`. No `anyhow`, no `thiserror`.

## Build and test

Bazel only (`.bazelversion` pins it). `bash .basable/verify.sh` is what the
platform's verify build runs on every AI turn (the crate repin, `bazel mod
tidy`, `bazel test //...`, the images without push, then `bazel build
//site:dist`); keep it the gate. `bazel test //...` runs the crate's and
the tool's tests, the nanoservices' unit tests, the buf lint, the clippy
aspect with every warning an error and, with `TEST_DATABASE_URL` set, the
integration suites on a per-test database (without it they skip).

One Cargo workspace and one `crates` hub hold both sets of crates. The
map's crates (`crate/`, `render/`, `tool/`, `assets/`) pin every dependency exactly in
their own `Cargo.toml`; the application's crates name theirs through
`[workspace.dependencies]` in the root `Cargo.toml`
(`docs/adding-a-dependency.md`). The lockfiles are regenerated with
`CARGO_BAZEL_REPIN=workspace` (`.basable/verify.sh` and the CI export it)
and committed. Protobuf and the messenger are generated at build.

On macOS, Bazel compiles and links the C inside crates such as `aws-lc-sys`
and FreeType with the developer directory `xcode-select -p` names. With
only the Command Line Tools selected the link can fail against a newer
SDK: select Xcode (`sudo xcode-select -s /Applications/Xcode.app`) or
export `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer` before
building.

The golden styles (`crate/tests/golden/default.json`, and `regions.json`
for a look that fills regions) are regenerated on purpose with
`UPDATE_GOLDEN=1 cargo test -p basable-maps --test style`, and the diff is
read before it is committed.

The regions archive is built by `bazel build //regions:archive`; the two
tests in `//assets:regions_test` that read it check the real data (the
borders a person would check by eye, and every edge two regions share).

## Deploy

The platform deploys the `rendered-manifests` artifact the one workflow
under `.github/workflows/` uploads, in apply waves: the network rules, the
CNPG operator and the cluster (-2; the gate waits for the Cluster's `Ready`
condition), the migration Job and the publish Job (0), then the app and
the HTTPRoute (1). The monthly publish is a CronJob beside them. Three
images, each kept as a literal path under `k8s/` and pinned by the workflow
to the digest it pushed: the app's
(`registry.basable.com/project-placeholder/basable-maps`), the migrations'
(`-dbmate`) and the publishing tool's (`-tool`). The site is no image: the
same run uploads `//site:dist` as the `static` artifact and the platform
serves it at `/` from the environment's public bucket (`objectStorage: {}`
in `.basable/config.yaml`), switching the moment the upload lands, before
the manifests are applied. The HTTPRoute therefore never claims `/`.
`docs/platform-contract.md` has the rules that must hold and the budget
the pods share.

## Nanoservices

| Nanoservice | Owns | Description |
|---|---|---|
| `print` | 1 processing-object type(s), 0 table(s), 0 config type(s), 1 external system(s) | Drives a print from its request to a PNG in the public bucket, and takes it down when it expires. |
| `render` | 0 processing-object type(s), 0 table(s), 0 config type(s), 1 external system(s) | Draws a look and a view into pixels from the tiles in the bucket. Owns nothing. |
