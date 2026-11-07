# Publishing

One run of `basable-maps-tool run`, which the CronJob (`k8s/cronjob.yaml`)
starts monthly and the deploy Job (`k8s/job.yaml`) starts on every deploy
with `--deploy`.

## The steps

1. **The assets** (`assets /assets`): the glyph ranges, the sprite, the
   presets and the font licence the image carries go up under `fonts/`,
   `icons/` and `looks/`. A file whose object has the same size and hash in
   its metadata is left alone.
2. **The build**: the newest `YYYYMMDD.pmtiles` at `BUILDS_URL`, found by a
   HEAD for today and the days before it, a fortnight at most; `--build`
   names one instead.
3. **The mirror** (`mirror`): the build copied into the private bucket as
   one object under `mirror/<build>.pmtiles`, in 64 MiB parts, each read by
   range from the builds host and uploaded as a part. The upload id and the
   parts done are kept beside the object in `mirror/<build>.pmtiles.upload.json`,
   so a run that died continues after the last part it recorded; a copy that
   is already there at the right size is not made again. Cutting from our
   own copy puts the tens of thousands of range reads on our storage, not on
   the builds host, which asks not to be hotlinked. A preview run skips the
   mirror (`--no-mirror`) and reads its few cells from the host.
4. **The cut** (`cut`): `world` first (every tile of zooms 0 to 6, with the
   build's own metadata), then shard by shard (4,096 zoom-6 tiles, row by
   row; a bounding box or a list of shards limits a run). For each of a
   shard's 64 cells, concurrently (`--jobs`, 4 by default):
   - a HEAD of the cell's object. If the previous run's shard document lists
     the cell with the size and hash the object carries, the cell is skipped
     without being cut.
   - otherwise the entries of the cell's eight tile-id spans (zooms 7 to 14)
     are read from the source's directories (the root once, the leaves as
     they are touched and kept), the tiles fetched in a few coalesced range
     reads, and the archive assembled in memory through pmtiles' stream
     writer, which stores identical tiles once. The tiles are copied as
     stored (gzip); the archive's directories are gzip.
   - its SHA-256 goes into the object's metadata. If the object is there with
     that size and hash, nothing is uploaded.
   - a cell with no entries at all is left out; in the planet every cell has
     at least the shared ocean tile, so every cell has an archive.

   After the 64 cells the shard document is written, if it changed.
5. **The manifest** (`manifest`): from what is in the bucket. `world`'s size
   and hash from its object, the cell count from the shards.
6. **The pointer** (`publish`): `current.json` with the build and, as
   `previous`, the build it replaces. Last, so a client never reads a build
   that is not complete.
7. **The prune** (`prune`): every build under `tiles/` but the current and
   the previous, and everything under `mirror/`.

Every step is idempotent and a run may be retried: the Job's
`backoffLimit` is the retry.

## The numbers

From spike S1 against build 20261106 (129.8 GiB, zooms 0 to 15, 1.43
billion addressed tiles of which 137 million are distinct): `world` is 43
MiB; a zoom-9 cell at zooms 7 to 14 is 35 MiB (Amsterdam), 42 (London), 38
(Paris); the ocean cell is one shared tile. The planet below zoom 15 is
about 50 GiB by the measured cells' share.

A planet run is a mirror of 130 GiB and 262,144 cells. Spike S5 (the Job
within a tenant's limits: scratch space, memory, a run of hours, outbound
reads) is answered by timing preview's run and estimating from it. The Job
holds one cell or one part in memory (1 GiB is its limit) and writes
nothing to disk; `/tmp` is an empty volume of 2 GiB on a read-only root.

Storage is billed per GiB-month, requests per million, writes and lists
costing more than reads, deletes and download bandwidth free. A planet
publish writes about 266,000 objects and reads the bucket as many times
(the HEADs); the shards are 4,096 writes. Keeping two builds is about 100
GiB plus the mirror while it exists.

## What to check on preview (spikes S4 and S5)

- The site at the preview hostname draws the Netherlands at zoom 6 and
  Amsterdam at zoom 12, with labels (the glyphs) and, at zoom 14, icons
  (the sprite). The browser's network panel shows no host but the page's
  own and the bucket's.
- A range read of a cell through the bucket's hostname answers 206 with
  `Content-Range`, from a page on another origin (the platform's rule).
- A glyph range under a stack name with spaces (`fonts/Noto Sans Regular/
  0-255.pbf`) is served at its percent-encoded path.
- The Job's duration and memory for the four shards, in `get_logs` and
  `query_metrics`, scaled to 4,096 shards.
- `tiles/<build>/manifest.json` says `cells` for the four shards, and
  `tiles/current.json` names the build.
- A second deploy's Job logs every cell as skipped and uploads nothing.

## Measuring a build

`basable-maps-tool measure --source https://build.protomaps.com/<build>.pmtiles`
weighs the six places of spike S1 at the cell zoom and top zoom given
(`--cell-zoom`, `--top-zoom`), over a few MiB of range requests, and prints
the request count. It is how the cell zoom is re-examined when a new major
version of the basemap arrives (a new tree beside the old; builds are
pinned to version 4).
