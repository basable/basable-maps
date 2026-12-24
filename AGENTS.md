# basable-maps

The world's map as files: a crate, a publishing tool, the fonts, icons,
looks and regions, a site, and the deployment of one Basable project. `README.md` says
what it is and how it is used; `docs/publishing.md` what one publish does;
`docs/platform-contract.md` the rules under `k8s/`, `.basable/` and the
workflow. The design record is the plan in the platform's repository,
`docs/todo/basable-maps-plan.md`; the first consumer's side is deappje's
`docs/01-deappje/08-map.md`.

## The rules

1. **The keys and the documents are a contract**: `crate/src/keys.rs` and
   `crate/src/manifest.rs` change by addition only. A shipped app has them
   built in. So are the regions tiles' layer name and a feature's
   properties (`level`, `id`, `name`, `color`, `country`): a shipped style
   filters and colours by them.
2. **The crate is the one implementation** of the cell arithmetic, the
   lookup and the style, on every platform. The tool, the site and every
   consumer use it; nothing re-derives a cell or a style elsewhere. The
   crate's graph stays pure Rust on every target, wasm32 included: a
   dependency with a C library or a TLS stack does not go into `crate/`,
   and a tool dependency that would unify such a feature into a crate the
   library shares goes into a workspace of its own.
3. **The tool never calls a provider directly**: everything is
   `object_store`, over S3, plain HTTP or memory, so the tests run every
   command over stores in memory. Every step is idempotent and resumable.
   None of the three crates uses the platform's `basable-*` crates, by the
   owner's decision (2026-11-07): they are the nanoservice framework, and
   this is a library, a batch Job and a static site. Do not add them.
4. **Nothing generated is committed** but the lockfiles. Fonts, glyphs,
   the sprite, the regions archive, the wasm and the site's `dist` come
   from the build; what they are made from (Noto Sans, Natural Earth) is
   pinned by hash in `MODULE.bazel` and not committed either.
5. **Comments say why.** Errors a caller decides on are typed enums with
   their `Display` spelled out (`crate/src/error.rs`); ones nobody inspects
   are `BoxError`. No `anyhow`, no `thiserror` of our own.
6. **No em dashes in the copy.**
7. **The regions layer's colour stays in a small vocabulary**: `match`,
   `%`, `get`, `==` and literals (`regions_fill` in `crate/src/style.rs`).
   The style is read by MapLibre and by a renderer of our own for print,
   which knows only that much; a new expression form there is a change to
   both.

## Build and test

Bazel only (`.bazelversion`). `bash .basable/verify.sh` is the gate:
`bazel test //...` with clippy, then `bazel build //site:dist`. Every
dependency is pinned exactly in its crate's `Cargo.toml`; the lockfiles are
regenerated with `CARGO_BAZEL_REPIN=workspace` and committed. On macOS,
select Xcode (`DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`)
so the C in `aws-lc-sys` and FreeType links against the SDK.

The golden styles (`crate/tests/golden/default.json`, and `regions.json`
for a look that fills regions) are regenerated on purpose with
`UPDATE_GOLDEN=1 cargo test -p basable-maps --test style`, and the diff is
read before it is committed.

The regions archive is built by `bazel build //regions:archive`; the two
tests in `//assets:regions_test` that read it check the real data (the
borders a person would check by eye, and every edge two regions share).
