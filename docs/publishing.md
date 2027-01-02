# Publishing

One run of `basable-maps-tool run`, which the CronJob (`k8s/cronjob.yaml`)
starts every night and the deploy Job (`k8s/job.yaml`) starts on every
deploy with `--deploy`.

The nightly run publishes about once a month. It uploads the assets, then
decides (`tool/src/plan.rs`):

- A build whose whole copy is in the private bucket and which is newer
  than the current build was mirrored by an earlier run and not published
  (`prune`, the last step, deletes every copy). The run goes on with that
  build, without asking the builds host: the host has a new build every
  day, and a run that took the newest each time it was started again would
  begin the mirror and the cut anew.
- Otherwise it looks up the newest build. If the current build is of the
  same month, there is nothing to publish and the run ends. If not, or if
  nothing is published yet, it publishes the newest build.

So a publish that fails is taken up again by the Job's retries and, when
those are used up, by the next night, until it is done. The first planet
run (2027-01-01) showed why: the tool kept every leaf directory of the
build it had read, grew to the pod's 1 GiB after a third of the world and
was killed, four times, the second time on a newer build than the first.
The leaf directories kept are bounded now (`LEAF_CACHE_ENTRIES` in
`tool/src/archive.rs`). The run's memory is the thing to look at on the
first night of a month: `container_memory_working_set` of the
`publish-monthly` pod should stay flat through the cut, not climb.

## The steps

1. **The assets** (`assets /assets`): the glyph ranges, the sprite, the
   presets, the font licence and the regions archive the image carries go
   up under `fonts/`, `icons/`, `looks/` and `regions/`. A file whose object
   has the same size and hash in its metadata is left alone. A pointer
   (`current.json`) goes up after everything else. The regions' one,
   `regions/current.json`, is refused if the archive it names is not in the
   bucket with the size and hash it says, and is written with `previous`
   naming the version the bucket's pointer had; then every archive under
   `regions/` that neither names is deleted. So the archive before the
   current one stays until the archive changes again, for a browser that
   read the old pointer and is still reading that archive by range, and an
   archive whose run died before its pointer goes with the next run.
2. **The build**: the newest `YYYYMMDD.pmtiles` at `BUILDS_URL`, found by a
   HEAD for today and the days before it, a fortnight at most; `--build`
   names one instead. The nightly run takes an unfinished build before it,
   as said above.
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
   shard's 64 cells, concurrently (`--jobs`, 4 by default, and never more
   than 256 MiB of tiles in flight, so heavy cells take turns):
   - a HEAD of the cell's object. If the previous run's shard document lists
     the cell with the size and hash the object carries, the cell is skipped
     without being cut.
   - otherwise the entries of the cell's nine tile-id spans (zooms 7 to 15)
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
   the previous, everything under `mirror/`, and once more the regions
   archives neither of their pointer's versions names.

Every step is idempotent and a run may be retried: the Job's
`backoffLimit` is the retry.

## The regions

The regions archive is not cut from a planet build: it is made when the
image is built (`//regions:archive`, by `assets/src/regions`) from Natural
Earth 5.1.2's 1:10m countries and provinces, which `MODULE.bazel` pins by
hash, and travels in the image as `/assets/regions/<version>.pmtiles` with
its `current.json`. `<version>` is the first 16 hex characters of the
archive's SHA-256, so the object's name changes exactly when its bytes do,
and an image built again from the same inputs uploads nothing. It changes
when the pinned files or the tiler change, which is a commit, not a month.

What the tiler does, in order: it reads the two files into typed structs;
projects to web mercator; finds the neighbours of each region on a coarse
grid over the top zoom and numbers them so that no two neighbours share a
number (six numbers for the countries and six for the provinces, each used
equally often); then for each zoom 0 to 7 snaps every point to that zoom's
grid, drops the points that change no shape and the rings too small to
see, clips each polygon to the tiles it reaches with a buffer of 64 units,
and encodes the tile. Snapping decides per point, so the border two
neighbours share is the same line in both at every zoom: no gap opens
between two fills. The whole run takes about a second and a quarter of a
GiB of memory, and the same inputs give the same bytes on the same kind
of machine (the projection is floating point, so a Mac and the Linux
runner may differ in a point here and there, and so in the version; the
image is always built on the runner).

The archive: 10.6 MiB, 11,326 tiles (1, 4, 16, 61, 214, 692, 2,308 and
8,030 at zooms 0 to 7; a tile with no land is not stored), gzip tiles, one
layer `regions` at extent 4096. The world at zoom 0 is one tile of 49 KiB
as stored; the largest tile is a zoom-3 one, 164 KiB as stored and 364 KiB
unpacked, where the provinces first appear. The README's bucket section
has the properties of a feature.

Known limit: Natural Earth's coasts and borders are generalised for a
scale of 1:10 million. Up to about zoom 7 they are what a map of a
continent or a country wants; at the zoom of a city a filled region does
not follow the basemap's coast exactly. A later version will take the
finer levels from OpenStreetMap-derived data, under the same keys and the
same properties.

## The numbers

From spike S1 against build 20261106 (129.8 GiB, zooms 0 to 15, 1.43
billion addressed tiles of which 137 million are distinct): `world` is 43
MiB; the ocean cell is one shared tile. The cells hold every zoom the
build has above `world`, so a cut planet weighs what the build does, about
130 GiB. A zoom-9 cell at zooms 7 to 15, measured against build 20261223:
100 MiB (Amsterdam), 101 (London), 113 (Paris), 98 (New York), 196 (Tokyo),
5 (the Highlands). Zoom 15 is most of that: the same cells at zooms 7 to 14
are 35, 42, 38 and 3 MiB, and a planet cut there about 50 GiB. It is kept
because it is the basemap's full detail, which a street-level print wants;
a browser pays nothing for it, since it reads only the tiles it draws.

A planet run is a mirror of 130 GiB and 262,144 cells. Spike S5 (the Job
within a tenant's limits: scratch space, memory, a run of hours, outbound
reads) is answered by timing preview's run and estimating from it. The Job
holds a few cells or one part in memory (1 GiB is its limit) and writes
nothing to disk; `/tmp` is an empty volume of 2 GiB on a read-only root. A
cell is in memory about twice over, so the cut bounds the tiles in flight
to 256 MiB: cutting the shard over Amsterdam (64 cells, 1,967 MiB) with
four jobs peaked at 690 MiB without the bound and 452 MiB with it (the
second run assembled every cell and uploaded none, the bucket holding them
already), in the same three minutes. Without it four cells of Tokyo's
weight at once would pass the limit.

Storage is billed per GiB-month, requests per million, writes and lists
costing more than reads, deletes and download bandwidth free. A planet
publish writes about 266,000 objects and reads the bucket as many times
(the HEADs); the shards are 4,096 writes. Keeping two builds is about 260
GiB, plus the mirror of 130 GiB while it exists.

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
- `regions/current.json` names a version whose archive is there, and the
  site, with Regions set to Countries in the look editor, fills the
  countries, no two neighbours alike; set to Provinces, the provinces.

## Measuring a build

`basable-maps-tool measure --source https://build.protomaps.com/<build>.pmtiles`
weighs the six places of spike S1 at the cell zoom and top zoom given
(`--cell-zoom`, `--top-zoom`), over a few MiB of range requests, and prints
the request count. It is how the cell zoom is re-examined when a new major
version of the basemap arrives (a new tree beside the old; builds are
pinned to version 4).
