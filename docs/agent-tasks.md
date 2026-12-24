# Agent tasks

The scaffold's list is done (2026-12-25): the messages, the proto fields
and their mapping, both nanoservices' handlers, adapters, reconciler and
sweep, with their tests. `regex_search unimplemented_step` finds only the
rule in `AGENTS.md`.

What is left is not code that is missing but things only a deployment
shows, and choices that are the owner's. In order:

1. Deploy to preview and look: the app's image on Linux, `/api/` through
   the platform's route (the app answers its Connect services under
   `/api/` and at the root, since the route sends the prefix along), the
   bucket through the `object-storage` Secret, a print's address under
   `S3_PUBLIC_URL`.
2. Who may ask for a print. Today anyone may, bounded by what a picture
   may cost. A key for prints is one optional Secret away
   (`docs/01-maps-api/README.md`, open calls).
3. The finer region levels (municipalities), which need another source
   than Natural Earth (`README.md`, the known limit).
4. A vector output (PDF or SVG) beside the PNG, for a printer that wants
   one.
