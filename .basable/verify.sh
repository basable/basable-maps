# The verify build the platform runs on every AI turn (bash .basable/verify.sh
# on the git host's runner, from a fresh checkout of the verify branch).
# It must leave the tree built and tested; whatever it changes (MODULE.bazel.lock,
# Cargo.lock, Cargo.Bazel.lock) is committed and merged.
#
# The line below names the image the platform's runner runs this script in:
# the one the workflow builds in, so a build that verifies here is a build
# that deploys. Keep the two the same image. A runner without Docker, and a
# laptop, run the script as they are.
# basable-container: docker.io/library/debian:13.7@sha256:913f6706df59a68922d1dd08f78c2476560a8d367897200a6005b00e5f67c2d5
set -euo pipefail
# The container is bare, so the machine's side of the build is installed
# first, from the list the workflow installs from.
command -v bazel >/dev/null 2>&1 || bash .basable/toolchain.sh
# crate_universe repins Cargo.lock and Cargo.Bazel.lock from the Cargo.toml
# files, as the CI does, so a crate added to a Cargo.toml reaches both locks.
export CARGO_BAZEL_REPIN=workspace
bazel mod tidy
# Builds every target, the images included (built, not pushed: the deploy
# workflow builds and pushes them with --config=ci), and runs the tests: the
# crate's (the fixture world, the golden style), the tool's (one publish
# over stores in memory), the nanoservices' (the integration suites when
# TEST_DATABASE_URL is set), the buf lint, with clippy as a gate. One
# configuration only: a second one, such as `bazel build --config=ci //:push`
# after this, compiles the whole graph again, every crate included. On the
# platform's runner this builds with --config=ci (the runner's ~/.bazelrc),
# so the verified build's cache serves the deploy; on a laptop, in the faster
# default configuration.
bazel test //...
# The site as the workflow uploads it (MapLibre plus the crate's wasm
# build), so a page that does not assemble fails here and not at deploy.
bazel build //site:dist
