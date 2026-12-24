# Adding a crate dependency

One Cargo workspace and one `crates` hub hold two sets of crates, and each
set declares its dependencies its own way.

## The nanoservice application (`app/`, `api/`, `crates/`, `nanoservices/`)

1. Add it to `[workspace.dependencies]` in the root `Cargo.toml` with a
   version. For these crates that list is the ONLY place versions live.
2. Reference it from the crate that uses it: `name = { workspace = true }`
   in that crate's `Cargo.toml`.
3. Nothing else: BUILD files use `all_crate_deps()`, and both
   `.basable/verify.sh` and the CI export `CARGO_BAZEL_REPIN=workspace`, so
   every build repins `Cargo.lock` and `Cargo.Bazel.lock`; commit both.
   Locally, `.basable/verify.sh` does it, or on its own:
   `CARGO_BAZEL_REPIN=workspace bazel mod tidy`.

Rules: never `openssl` (rustls everywhere), never a crate that needs a
system library (the image is distroless), never a second async runtime, and
never `tokio::sync::Mutex` or `RefCell` in a nanoservice crate (the clippy
aspect refuses them; `std::sync::Mutex`, atomics or `DashMap`, never held
across an `.await`).

## The map's own crates (`crate/`, `tool/`, `assets/`)

Each pins every dependency exactly (`"=1.2.3"`) in its own `Cargo.toml`,
with a comment saying what it is for; they name nothing through
`[workspace.dependencies]`. `crate/` ships inside apps, so its graph moves
on purpose only. The repin is the same step 3.

## What the two sets share

Cargo resolves one version per major for the whole workspace and unifies
features across it. Two things follow:

- Where both sets name a crate (`tokio`, `serde`, `serde_json`, `bytes`,
  `futures-util`), the exact pin in the map's crates decides the version
  the application gets too. A framework release that needs a newer one
  shows as a failed repin; move the pin on purpose.
- A feature the application turns on reaches the library's graph. The
  crate must stay pure Rust on every target, wasm32 included (`AGENTS.md`,
  rule 2): after adding a dependency, `bazel build //site:dist` is the
  check, since it builds the crate for the browser. A dependency that
  would break it goes into a workspace of its own. The `basable-*` crates
  never go into `crate/` (rule 3).
