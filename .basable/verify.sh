# The verify build the platform runs on every AI turn (bash .basable/verify.sh
# on the git host's runner, from a fresh checkout). It must leave the tree
# built and tested; whatever it changes (MODULE.bazel.lock, Cargo.lock,
# Cargo.Bazel.lock) is committed and merged.
set -euo pipefail
command -v bazel >/dev/null 2>&1 || npm install -g @bazel/bazelisk
# crate_universe repins Cargo.lock and Cargo.Bazel.lock from the Cargo.toml
# files, as the CI does, so a crate added to a Cargo.toml reaches both locks.
export CARGO_BAZEL_REPIN=workspace
bazel mod tidy
# Every target, the image included (built, not pushed), and the tests: the
# crate's (the fixture world, the golden style), the tool's (one publish
# over stores in memory), with clippy as a gate. One configuration only: a
# second one would compile the whole graph again.
bazel test //...
# The site as the workflow uploads it, so a page that does not assemble
# fails here and not at deploy.
bazel build //site:dist
