//! One publish over stores in memory: a planet-like source cut into
//! `world`, cells and shards the crate reads back; a second run that
//! skips what is there; the manifest from the bucket; the pointer moved
//! last; the prune; and a mirror that resumes.

use std::collections::HashMap;
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};

use basable_maps::{Archives, Cell, Current, Error, Manifest, RegionsCurrent, Shard, ShardDocument, Tiles, keys};
use basable_maps_tool::archive::Archive;
use basable_maps_tool::assets::upload;
use basable_maps_tool::bucket::{Buckets, get, head, put_json, sha256};
use basable_maps_tool::cut::{Selection, cut};
use basable_maps_tool::manifest::write_manifest;
use basable_maps_tool::measure::weigh;
use basable_maps_tool::mirror::{Progress, mirror, mirror_key};
use basable_maps_tool::prune::{prune, prune_regions};
use basable_maps_tool::publish::publish;
use bytes::Bytes;
use object_store::memory::InMemory;
use object_store::multipart::MultipartStore;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use pmtiles::{PmTilesWriter, TileCoord, TileId, TileType};

const BUILD: &str = "20261106";
const AMSTERDAM: Cell = Cell { x: 262, y: 168 };
const NEIGHBOUR: Cell = Cell { x: 263, y: 168 };
const SHARD: Shard = Shard { x: 32, y: 21 };

fn tile_text(z: u8, x: u32, y: u32) -> Vec<u8> {
    // Every fourth tile at zoom 6 is "ocean": identical content, which
    // the source stores once as runs and the cut must copy.
    if z == 6 && (x + y).is_multiple_of(4) {
        return b"ocean".to_vec();
    }
    format!("tile {z}/{x}/{y}").into_bytes()
}

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Cursor<Vec<u8>>>>);

impl Write for Buffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap().flush()
    }
}

impl Seek for Buffer {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.lock().unwrap().seek(pos)
    }
}

/// A planet-like source: every tile of zooms 0 to 6 (enough entries for
/// leaf directories), then zooms 7 to 11 under two cells. Gzip tiles and
/// gzip directories, as the builds have.
fn source_archive() -> Bytes {
    let mut tiles: Vec<(u8, u32, u32)> = Vec::new();
    for z in 0..=6u8 {
        let n = 1u32 << z;
        for y in 0..n {
            for x in 0..n {
                tiles.push((z, x, y));
            }
        }
    }
    for cell in [AMSTERDAM, NEIGHBOUR] {
        for z in 7..=11u8 {
            let span = basable_maps::cell::span_at(9, cell.x, cell.y, z).unwrap();
            for id in span.first..=span.last {
                let c = TileCoord::from(TileId::new(id).unwrap());
                tiles.push((c.z(), c.x(), c.y()));
            }
        }
    }
    let mut ids: Vec<(u64, u8, u32, u32)> = tiles.into_iter().map(|(z, x, y)| (basable_maps::cell::tile_id(z, x, y).unwrap(), z, x, y)).collect();
    ids.sort();
    ids.dedup();
    let out = Buffer::default();
    let mut writer = PmTilesWriter::new(TileType::Mvt)
        .min_zoom(0)
        .max_zoom(11)
        .metadata(r#"{"name":"fixture planet","vector_layers":[],"attribution":"test"}"#)
        .create(out.clone())
        .unwrap();
    for (_, z, x, y) in ids {
        writer.add_tile(TileCoord::new(z, x, y).unwrap(), &tile_text(z, x, y)).unwrap();
    }
    writer.finalize().unwrap();
    let cursor = std::mem::take(&mut *out.0.lock().unwrap());
    Bytes::from(cursor.into_inner())
}

async fn stores() -> (Arc<Archive>, Buckets) {
    let source = Arc::new(InMemory::new());
    source.put(&Path::from("20261106.pmtiles"), PutPayload::from(source_archive())).await.unwrap();
    let archive = Archive::open(source as Arc<dyn ObjectStore>, Path::from("20261106.pmtiles")).await.unwrap();
    assert!(archive.header.tile_entries > 4_000, "the fixture is big enough for leaf directories");
    let buckets = Buckets { private: Arc::new(InMemory::new()), public: Arc::new(InMemory::new()) };
    (Arc::new(archive), buckets)
}

/// The bucket's archives as the crate reads them: a copy of each object.
struct FromBucket {
    objects: HashMap<String, Bytes>,
}

impl Archives for FromBucket {
    type Backend = Bytes;

    fn world(&self) -> Result<Bytes, Error> {
        Ok(self.objects[&keys::world(BUILD)].clone())
    }

    fn cell(&self, cell: Cell) -> Result<Option<Bytes>, Error> {
        Ok(self.objects.get(&keys::cell(BUILD, cell)).cloned())
    }
}

async fn snapshot(store: &dyn ObjectStore) -> HashMap<String, Bytes> {
    let mut objects = HashMap::new();
    for key in basable_maps_tool::bucket::list(store, "tiles/").await.unwrap() {
        objects.insert(key.clone(), get(store, &key).await.unwrap().unwrap());
    }
    objects
}

#[tokio::test]
async fn a_cut_produces_what_the_crate_reads_back_and_a_second_run_skips_it() {
    let (source, buckets) = stores().await;
    let public: Arc<dyn ObjectStore> = Arc::clone(&buckets.public) as Arc<dyn ObjectStore>;

    // Two cells hold tiles of their own; the 16 cells under their zoom-7
    // ancestor each hold that ancestor, as a cell in the ocean holds the
    // one ocean tile, so 16 cells are cut.
    let report = cut(Arc::clone(&source), Arc::clone(&public), BUILD, &Selection::Shards(vec![SHARD]), 4).await.unwrap();
    assert_eq!(report.cells_cut, 16);
    assert_eq!(report.cells_empty, 48);
    assert_eq!(report.shards_written, 1);
    assert!(report.bytes_uploaded > 0);

    // The shard lists the two cells with the objects' sizes and hashes.
    let shard = ShardDocument::from_json(&get(&*public, &keys::shard(BUILD, SHARD)).await.unwrap().unwrap()).unwrap();
    assert_eq!(shard.cells.len(), 16);
    assert!(shard.cell(AMSTERDAM.x, AMSTERDAM.y).unwrap().bytes > shard.cell(260, 171).unwrap().bytes);
    for entry in &shard.cells {
        let (size, hash) = head(&*public, &keys::cell(BUILD, Cell { x: entry.x, y: entry.y })).await.unwrap().unwrap();
        assert_eq!((size, hash), (entry.bytes, Some(entry.sha256.clone())));
    }

    // The crate reads every tile back from the bucket's archives.
    let tiles = Tiles::open(FromBucket { objects: snapshot(&*public).await }).unwrap();
    assert_eq!(tiles.tile_decompressed(0, 0, 0).unwrap().unwrap(), tile_text(0, 0, 0));
    assert_eq!(tiles.tile_decompressed(6, 32, 21).unwrap().unwrap(), tile_text(6, 32, 21));
    assert_eq!(tiles.tile_decompressed(6, 0, 0).unwrap().unwrap(), b"ocean".to_vec());
    assert_eq!(tiles.tile_decompressed(7, 65, 42).unwrap().unwrap(), tile_text(7, 65, 42));
    assert_eq!(tiles.tile_decompressed(9, 263, 168).unwrap().unwrap(), tile_text(9, 263, 168));
    assert_eq!(tiles.tile_decompressed(11, 1051, 673).unwrap().unwrap(), tile_text(11, 1051, 673));
    assert_eq!(tiles.tile_decompressed(9, 0, 0).unwrap(), None);
    // The cell's bytes are the source's: the stored (gzip) tile is identical.
    assert_eq!(tiles.tile(11, 1051, 673).unwrap().unwrap(), source.tile(11, 1051, 673).await.unwrap().unwrap());

    // The second run cuts nothing and uploads nothing: the shard listed
    // the cells and the bucket still holds them as listed.
    let again = cut(Arc::clone(&source), Arc::clone(&public), BUILD, &Selection::Shards(vec![SHARD]), 4).await.unwrap();
    assert_eq!(again.cells_cut, 0);
    assert_eq!(again.cells_skipped, 16);
    assert_eq!(again.bytes_uploaded, 0);
    assert_eq!(again.shards_written, 0);

    // A cell deleted from the bucket is cut again; one whose shard line is
    // missing but whose object is there is hashed and skipped.
    public.delete(&Path::from(keys::cell(BUILD, AMSTERDAM))).await.unwrap();
    public.delete(&Path::from(keys::shard(BUILD, SHARD))).await.unwrap();
    let third = cut(Arc::clone(&source), Arc::clone(&public), BUILD, &Selection::Shards(vec![SHARD]), 4).await.unwrap();
    assert_eq!((third.cells_cut, third.cells_skipped, third.shards_written), (1, 15, 1));
    assert_eq!(snapshot(&*public).await.len(), 1 + 16 + 1);

    // The manifest from what is in the bucket.
    let manifest = write_manifest(&*public, BUILD).await.unwrap();
    assert_eq!(manifest.cells, 16);
    let (world_size, world_hash) = head(&*public, &keys::world(BUILD)).await.unwrap().unwrap();
    assert_eq!((manifest.world.bytes, Some(manifest.world.sha256.clone())), (world_size, world_hash));
    assert_eq!(Manifest::from_json(&get(&*public, &keys::manifest(BUILD)).await.unwrap().unwrap()).unwrap(), manifest);

    // The source weighed the way the cut saw it.
    let (bytes, count) = weigh(&source, 9, AMSTERDAM.x, AMSTERDAM.y, 7, 11).await.unwrap();
    assert_eq!(count, 1 + 1 + 1 + 4 + 16);
    assert!(bytes > 0);
}

#[tokio::test]
async fn publish_moves_the_pointer_last_and_prune_keeps_two_builds() {
    let (source, buckets) = stores().await;
    let public: Arc<dyn ObjectStore> = Arc::clone(&buckets.public) as Arc<dyn ObjectStore>;

    // No manifest, no publish.
    assert!(publish(&*public, BUILD).await.is_err());
    assert_eq!(get(&*public, &keys::current()).await.unwrap(), None);

    cut(Arc::clone(&source), Arc::clone(&public), BUILD, &Selection::Shards(vec![SHARD]), 2).await.unwrap();
    write_manifest(&*public, BUILD).await.unwrap();
    let current = publish(&*public, BUILD).await.unwrap();
    assert_eq!(current, Current { build: BUILD.into(), previous: None });
    assert_eq!(Current::from_json(&get(&*public, &keys::current()).await.unwrap().unwrap()).unwrap(), current);

    // Two more builds: the oldest goes, the previous stays, the mirror goes.
    for build in ["20261206", "20270106"] {
        put_json(&*public, &keys::world(build), "x".into()).await.unwrap();
        put_json(&*public, &keys::manifest(build), "{}".into()).await.unwrap();
        publish(&*public, build).await.unwrap();
    }
    let current = Current::from_json(&get(&*public, &keys::current()).await.unwrap().unwrap()).unwrap();
    assert_eq!(current, Current { build: "20270106".into(), previous: Some("20261206".into()) });
    // Publishing the current build again keeps its previous.
    assert_eq!(publish(&*public, "20270106").await.unwrap(), current);

    put_json(&*buckets.private, &mirror_key("20270106"), "copy".into()).await.unwrap();
    let pruned = prune(&buckets).await.unwrap();
    assert_eq!(pruned.builds, [BUILD]);
    assert_eq!(pruned.mirror_objects, 1);
    assert_eq!(get(&*public, &keys::world(BUILD)).await.unwrap(), None);
    assert!(get(&*public, &keys::world("20261206")).await.unwrap().is_some());
    assert!(get(&*public, &keys::world("20270106")).await.unwrap().is_some());
    assert_eq!(get(&*buckets.private, &mirror_key("20270106")).await.unwrap(), None);
}

#[tokio::test]
async fn a_mirror_copies_in_parts_and_resumes() {
    let archive = source_archive();
    let source = Arc::new(InMemory::new());
    source.put(&Path::from("20261106.pmtiles"), PutPayload::from(archive.clone())).await.unwrap();
    let source: Arc<dyn ObjectStore> = source;
    let path = Path::from("20261106.pmtiles");
    let private = Arc::new(InMemory::new());
    let key = mirror_key(BUILD);
    let part = 4096u64;
    assert!(archive.len() as u64 > 3 * part);

    let size = mirror(Arc::clone(&source), &path, private.clone(), &key, part).await.unwrap();
    assert_eq!(size, archive.len() as u64);
    assert_eq!(get(&*private, &key).await.unwrap().unwrap(), archive);
    assert_eq!(get(&*private, &format!("{key}.upload.json")).await.unwrap(), None);

    // The same again: already there, nothing uploaded.
    assert_eq!(mirror(Arc::clone(&source), &path, private.clone(), &key, part).await.unwrap(), size);

    // A run that died after two parts left its record; the next completes it.
    private.delete(&Path::from(key.as_str())).await.unwrap();
    let location = Path::from(key.as_str());
    let upload_id = private.create_multipart(&location).await.unwrap();
    let mut parts = Vec::new();
    for index in 0..2 {
        let bytes = archive.slice((index * part as usize)..((index + 1) * part as usize));
        parts.push(private.put_part(&location, &upload_id, index, PutPayload::from(bytes)).await.unwrap().content_id);
    }
    let progress = Progress { upload_id, size, part_size: part, parts };
    put_json(&*private, &format!("{key}.upload.json"), serde_json::to_string(&progress).unwrap()).await.unwrap();
    assert_eq!(mirror(Arc::clone(&source), &path, private.clone(), &key, part).await.unwrap(), size);
    assert_eq!(get(&*private, &key).await.unwrap().unwrap(), archive);
}

#[tokio::test]
async fn the_assets_go_up_once() {
    let dir = std::env::temp_dir().join(format!("basable-maps-assets-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("fonts/Noto Sans Regular")).unwrap();
    std::fs::create_dir_all(dir.join("looks")).unwrap();
    std::fs::write(dir.join("fonts/Noto Sans Regular/0-255.pbf"), b"glyphs").unwrap();
    std::fs::write(dir.join("looks/light.json"), b"{}").unwrap();
    let public = InMemory::new();
    let first = basable_maps_tool::assets::upload(&public, &dir).await.unwrap();
    assert_eq!((first.files, first.skipped), (2, 0));
    assert_eq!(get(&public, "fonts/Noto Sans Regular/0-255.pbf").await.unwrap().unwrap(), Bytes::from_static(b"glyphs"));
    assert_eq!(get(&public, "looks/light.json").await.unwrap().unwrap(), Bytes::from_static(b"{}"));
    let again = basable_maps_tool::assets::upload(&public, &dir).await.unwrap();
    assert_eq!((again.files, again.skipped), (0, 2));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The assets as an image carries them when its regions archive holds
/// `contents`: `regions/<version>.pmtiles` and the pointer the build made,
/// which knows nothing of the bucket.
fn regions_assets(name: &str, contents: &[u8]) -> (std::path::PathBuf, RegionsCurrent) {
    let dir = std::env::temp_dir().join(format!("basable-maps-regions-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("regions")).unwrap();
    let pointer = RegionsCurrent::new(basable_maps::Archive { bytes: contents.len() as u64, sha256: sha256(contents) }, 6);
    std::fs::write(dir.join(keys::regions_archive(&pointer.version)), contents).unwrap();
    std::fs::write(dir.join(keys::regions_current()), pointer.to_json() + "\n").unwrap();
    (dir, pointer)
}

/// Contents whose archive sorts before the pointer's key, or after it: a
/// version is hex, so it can start with a digit or with `d` to `f`, and an
/// upload in key order would send one of the two after its pointer.
fn contents_sorting(after_pointer: bool, skip: usize) -> Vec<u8> {
    (0..)
        .map(|i| format!("archive {i}").into_bytes())
        .filter(|contents| (keys::regions_archive(&sha256(contents)[..16]) > keys::regions_current()) == after_pointer)
        .nth(skip)
        .unwrap()
}

async fn regions_pointer(public: &InMemory) -> RegionsCurrent {
    RegionsCurrent::from_json(&get(public, &keys::regions_current()).await.unwrap().unwrap()).unwrap()
}

#[tokio::test]
async fn the_regions_pointer_goes_up_after_its_archive_and_the_one_before_stays_a_cycle() {
    let public = InMemory::new();
    // No pointer, nothing known to be old.
    put_json(&public, "regions/0000000000000000.pmtiles", "an upload on its way".into()).await.unwrap();
    assert!(prune_regions(&public).await.unwrap().is_empty());
    public.delete(&Path::from("regions/0000000000000000.pmtiles")).await.unwrap();

    // The first archive, one that sorts after `regions/current.json`: it
    // is in the bucket before the pointer, or the pointer is refused.
    let (dir_a, a) = regions_assets("a", &contents_sorting(true, 0));
    let first = upload(&public, &dir_a).await.unwrap();
    assert_eq!((first.files, first.skipped, first.pruned.len()), (2, 0, 0));
    assert_eq!(regions_pointer(&public).await, a);
    assert_eq!(a.previous, None);
    let (size, hash) = head(&public, &keys::regions_archive(&a.version)).await.unwrap().unwrap();
    assert_eq!((size, hash), (a.archive.bytes, Some(a.archive.sha256.clone())));
    // The same image again: nothing goes up, nothing goes.
    let again = upload(&public, &dir_a).await.unwrap();
    assert_eq!((again.files, again.skipped, again.pruned.len()), (0, 2, 0));

    // A new archive: the pointer names it and the one before, which stays
    // for a browser still reading it by range.
    let (dir_b, b) = regions_assets("b", &contents_sorting(false, 0));
    let second = upload(&public, &dir_b).await.unwrap();
    assert_eq!((second.files, second.skipped, second.pruned.len()), (2, 0, 0));
    let current = regions_pointer(&public).await;
    assert_eq!(current, RegionsCurrent { previous: Some(a.version.clone()), ..b.clone() });
    assert!(get(&public, &keys::regions_archive(&a.version)).await.unwrap().is_some());
    // Uploading it again keeps the previous it has.
    let again = upload(&public, &dir_b).await.unwrap();
    assert_eq!((again.files, again.skipped), (0, 2));
    assert_eq!(regions_pointer(&public).await, current);

    // A third: the first one goes, and so does an archive no pointer ever
    // named (a run that died before its pointer). Anything else under
    // regions/ is not an archive and stays.
    put_json(&public, "regions/ffffffffffffffff.pmtiles", "orphan".into()).await.unwrap();
    put_json(&public, "regions/notes.json", "{}".into()).await.unwrap();
    let (dir_c, c) = regions_assets("c", &contents_sorting(true, 1));
    let third = upload(&public, &dir_c).await.unwrap();
    assert_eq!((third.files, third.skipped), (2, 0));
    let mut gone = third.pruned.clone();
    gone.sort();
    let mut expected = vec![keys::regions_archive(&a.version), "regions/ffffffffffffffff.pmtiles".to_owned()];
    expected.sort();
    assert_eq!(gone, expected);
    assert_eq!(regions_pointer(&public).await, RegionsCurrent { previous: Some(b.version.clone()), ..c.clone() });
    let mut left = basable_maps_tool::bucket::list(&public, "regions/").await.unwrap();
    left.sort();
    let mut expected = vec![keys::regions_archive(&b.version), keys::regions_archive(&c.version), keys::regions_current(), "regions/notes.json".to_owned()];
    expected.sort();
    assert_eq!(left, expected);

    // A pointer whose archive is not in the bucket is refused, and the
    // bucket's pointer stays as it was.
    let (dir_d, d) = regions_assets("d", &contents_sorting(false, 1));
    std::fs::remove_file(dir_d.join(keys::regions_archive(&d.version))).unwrap();
    assert!(upload(&public, &dir_d).await.is_err());
    assert_eq!(regions_pointer(&public).await.version, c.version);

    // `prune` leaves the regions as tidy as the upload does.
    let buckets = Buckets { private: Arc::new(InMemory::new()), public: Arc::new(public) };
    put_json(&*buckets.public, &keys::current(), Current { build: BUILD.into(), previous: None }.to_json()).await.unwrap();
    put_json(&*buckets.public, "regions/eeeeeeeeeeeeeeee.pmtiles", "orphan".into()).await.unwrap();
    assert_eq!(prune(&buckets).await.unwrap().regions, ["regions/eeeeeeeeeeeeeeee.pmtiles"]);

    for dir in [dir_a, dir_b, dir_c, dir_d] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}
