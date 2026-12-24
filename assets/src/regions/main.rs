//! `regions <out_dir> <countries.geojson> <provinces.geojson>`: the regions
//! layer, made at build from Natural Earth's two files (MODULE.bazel pins
//! them; they are never committed). Into `<out_dir>`:
//!
//! ```text
//! <version>.pmtiles   zooms 0 to 7, one layer `regions`, gzip tiles
//! current.json        the pointer: the version, the archive's size and hash
//! ```
//!
//! the two objects the tool uploads under `regions/` (tool/src/assets.rs).
//! `<version>` is the start of the archive's SHA-256, so the name changes
//! exactly when the bytes do.
//!
//! A feature is one polygon or several with `level` (`country` or
//! `region`), `id`, `name`, `color` and, for a region, `country`. The
//! steps: read (`source`), project and number the colours (`colors`), cut
//! each zoom into tiles (`tiler`), encode (`mvt`), write the archive.
//!
//! Known limit: Natural Earth's coast and borders are drawn for a scale
//! of 1:10 million. They are right for a map of a continent or a country
//! and visibly simpler than the basemap's from about the zoom of a city.

mod colors;
mod mvt;
mod source;
mod tiler;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;
use std::time::Instant;

use basable_maps::{Archive, REGIONS_LAYER, REGIONS_MAX_ZOOM, REGIONS_MIN_ZOOM, REGIONS_PROVINCE_MIN_ZOOM, RegionLevel, RegionsCurrent, keys};
use pmtiles::{PmTilesWriter, TileCoord, TileId, TileType};
use sha2::{Digest, Sha256};

use crate::colors::Outlines;
use crate::mvt::{Layer, Value};
use crate::source::Region;
use crate::tiler::{EXTENT, Tile, Unit};

/// An error nobody inspects: the build prints it and fails.
type BoxError = Box<dyn std::error::Error>;

/// Below the top zoom, a ring smaller than this is left out: twice the
/// area, in square units, of a square two grid steps a side. That is half
/// a pixel across as drawn, an island nobody sees.
const COARSE_MIN_AREA2: i64 = 2 * (2 * tiler::COARSE_STEP as i64).pow(2);

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("regions: {e}");
        std::process::exit(1);
    }
}

fn run(args: Vec<String>) -> Result<(), BoxError> {
    let [out_dir, countries, provinces] = args.as_slice() else {
        return Err("usage: regions <out_dir> <countries.geojson> <provinces.geojson>".into());
    };
    let started = Instant::now();
    let (mut regions, country_ids) = source::countries(&fs::read(countries)?)?;
    let countries = regions.len();
    regions.extend(source::provinces(&fs::read(provinces)?, &country_ids)?);
    println!("regions: {countries} countries and {} provinces read in {:.1} s", regions.len() - countries, started.elapsed().as_secs_f64());
    let built = build(regions)?;
    for level in &built.levels {
        println!("regions: {}: {} ids, {} pairs of neighbours, {} colour numbers", level.level.as_str(), level.ids, level.pairs, level.colors);
    }
    for zoom in &built.zooms {
        println!("regions: zoom {}: {} tiles, {} bytes before gzip, the largest {}", zoom.zoom, zoom.tiles, zoom.bytes, zoom.largest);
    }
    let pointer = write(Path::new(out_dir), &built)?;
    println!(
        "regions: {} written, {} bytes, {} tiles, {} colour numbers, in {:.1} s",
        keys::regions_archive(&pointer.version),
        pointer.archive.bytes,
        built.tiles.len(),
        pointer.colors,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// A region as the tiles carry it: the properties of its feature, the
/// same in every tile, and its polygons on the unit square.
struct Shape {
    level: RegionLevel,
    properties: Vec<(&'static str, Value)>,
    polygons: Vec<Vec<Vec<Unit>>>,
}

/// What the colouring of one level came to, for the log and the pointer.
struct LevelReport {
    level: RegionLevel,
    ids: usize,
    pairs: usize,
    colors: u32,
}

/// What one zoom came to, for the log.
struct ZoomReport {
    zoom: u8,
    tiles: usize,
    bytes: usize,
    largest: usize,
}

/// Every tile of the archive, in the archive's order, uncompressed.
struct Built {
    tiles: Vec<(TileCoord, Vec<u8>)>,
    levels: Vec<LevelReport>,
    zooms: Vec<ZoomReport>,
}

impl Built {
    /// How many colour numbers a palette needs for both levels.
    fn colors(&self) -> u32 {
        self.levels.iter().map(|level| level.colors).max().unwrap_or(0)
    }
}

fn build(regions: Vec<Region>) -> Result<Built, BoxError> {
    // Projected once; the degrees are not needed again.
    let projected: Vec<(Region, Vec<Vec<Vec<Unit>>>)> = regions
        .into_iter()
        .map(|mut region| {
            let polygons = std::mem::take(&mut region.polygons)
                .into_iter()
                .map(|polygon| polygon.into_iter().map(|ring| ring.into_iter().map(tiler::project).collect()).collect())
                .collect();
            (region, polygons)
        })
        .collect();

    let mut levels = Vec::new();
    let mut numbers: BTreeMap<(&'static str, String), u32> = BTreeMap::new();
    for level in [RegionLevel::Country, RegionLevel::Region] {
        let (report, by_id) = number(&projected, level);
        for (id, number) in by_id {
            numbers.insert((level.as_str(), id), number);
        }
        levels.push(report);
    }

    let shapes: Vec<Shape> = projected
        .into_iter()
        .map(|(region, polygons)| {
            let number = numbers[&(region.level.as_str(), region.id.clone())];
            let mut properties = vec![
                ("level", Value::Text(region.level.as_str().to_owned())),
                ("id", Value::Text(region.id)),
                ("name", Value::Text(region.name)),
                ("color", Value::Integer(i64::from(number))),
            ];
            if let Some(country) = region.country {
                properties.push(("country", Value::Text(country)));
            }
            Shape { level: region.level, properties, polygons }
        })
        .collect();

    let mut tiles = Vec::new();
    let mut zooms = Vec::new();
    for zoom in REGIONS_MIN_ZOOM..=REGIONS_MAX_ZOOM {
        let of_zoom = tiles_of_zoom(&shapes, zoom)?;
        zooms.push(ZoomReport {
            zoom,
            tiles: of_zoom.len(),
            bytes: of_zoom.iter().map(|(_, bytes)| bytes.len()).sum(),
            largest: of_zoom.iter().map(|(_, bytes)| bytes.len()).max().unwrap_or(0),
        });
        tiles.extend(of_zoom);
    }
    Ok(Built { tiles, levels, zooms })
}

/// The colour numbers of one level, by id. Features that share an id are
/// one region here and get one number: a country and the far-off bits
/// Natural Earth draws apart under its code are one pick, so one colour.
fn number(projected: &[(Region, Vec<Vec<Vec<Unit>>>)], level: RegionLevel) -> (LevelReport, Vec<(String, u32)>) {
    let of_level = || projected.iter().filter(move |(region, _)| region.level == level);
    let mut ids: Vec<&str> = of_level().map(|(region, _)| region.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    // Neighbours are told on the top zoom's grid, the finest there is.
    let mut outlines = Outlines::new(EXTENT << REGIONS_MAX_ZOOM);
    for (region, polygons) in of_level() {
        let index = ids.binary_search(&region.id.as_str()).expect("every id of the level is listed") as u32;
        for ring in polygons.iter().flatten() {
            outlines.ring(index, &tiler::snap(ring, REGIONS_MAX_ZOOM, 1));
        }
    }
    let neighbours = outlines.neighbours(ids.len());
    let numbers = colors::color(&neighbours);
    let report = LevelReport {
        level,
        ids: ids.len(),
        pairs: neighbours.iter().map(Vec::len).sum::<usize>() / 2,
        colors: colors::count(&numbers),
    };
    (report, ids.into_iter().map(str::to_owned).zip(numbers).collect())
}

/// The tiles of one zoom, in the archive's order (by tile id), each
/// uncompressed. A tile with no land is not there.
fn tiles_of_zoom(shapes: &[Shape], zoom: u8) -> Result<Vec<(TileCoord, Vec<u8>)>, BoxError> {
    let step = tiler::step(zoom, REGIONS_MAX_ZOOM);
    let min_area2 = if zoom >= REGIONS_MAX_ZOOM { 1 } else { COARSE_MIN_AREA2 };
    let mut layers: BTreeMap<Tile, Layer> = BTreeMap::new();
    for shape in shapes {
        if shape.level == RegionLevel::Region && zoom < REGIONS_PROVINCE_MIN_ZOOM {
            continue;
        }
        // Every polygon of the region that reaches a tile is one feature
        // there, so a pick or a hover finds the region once per tile.
        for (tile, rings) in tiler::tiles_of(&shape.polygons, zoom, step, min_area2) {
            layers.entry(tile).or_insert_with(|| Layer::new(REGIONS_LAYER, EXTENT as u32)).polygon(&shape.properties, &rings);
        }
    }
    let mut tiles = Vec::with_capacity(layers.len());
    for ((x, y), layer) in layers {
        if layer.feature_count() > 0 {
            tiles.push((TileCoord::new(zoom, x, y)?, layer.into_tile()));
        }
    }
    // The archive wants its tiles by id, which runs along a Hilbert curve.
    tiles.sort_by_key(|(coord, _)| TileId::from(*coord).value());
    Ok(tiles)
}

/// The archive and its pointer into `out_dir`, named as the bucket's keys
/// name them.
fn write(out_dir: &Path, built: &Built) -> Result<RegionsCurrent, BoxError> {
    fs::create_dir_all(out_dir)?;
    // Under a name of its own first: the real one is the hash of the
    // finished bytes.
    let part = out_dir.join("regions.part");
    let mut writer = PmTilesWriter::new(TileType::Mvt)
        .min_zoom(REGIONS_MIN_ZOOM)
        .max_zoom(REGIONS_MAX_ZOOM)
        .bounds(-180.0, -85.051_129, 180.0, 85.051_129)
        .center(0.0, 20.0)
        .center_zoom(1)
        .metadata(metadata())
        .create(File::create(&part)?)?;
    for (coord, bytes) in &built.tiles {
        writer.add_tile(*coord, bytes)?;
    }
    writer.finalize()?;
    let bytes = fs::read(&part)?;
    let pointer = RegionsCurrent::new(Archive { bytes: bytes.len() as u64, sha256: hex(&Sha256::digest(&bytes)) }, built.colors());
    fs::rename(&part, out_dir.join(file_name(&keys::regions_archive(&pointer.version))))?;
    fs::write(out_dir.join(file_name(&keys::regions_current())), pointer.to_json() + "\n")?;
    Ok(pointer)
}

// A key's last part: the directory is the key's prefix.
fn file_name(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// The archive's metadata: what a viewer of PMTiles files shows, and the
/// `vector_layers` the format asks of a vector archive.
fn metadata() -> String {
    serde_json::json!({
        "name": "basable-maps regions",
        "description": "Countries and provinces as polygons, each with a colour number no neighbour shares.",
        "attribution": basable_maps::regions::REGIONS_DATA,
        "vector_layers": [{
            "id": REGIONS_LAYER,
            "minzoom": REGIONS_MIN_ZOOM,
            "maxzoom": REGIONS_MAX_ZOOM,
            "fields": { "level": "String", "id": "String", "name": "String", "color": "Number", "country": "String" }
        }]
    })
    .to_string()
}

/// Lower-case hex, for the archive's hash.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use basable_maps::RegionTiles;

    use super::*;
    use crate::mvt::{Point, area2, read};
    use crate::tiler::BUFFER;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
    }

    fn region(level: RegionLevel, id: &str, country: Option<&str>, polygons: Vec<Vec<Vec<[f64; 2]>>>) -> Region {
        Region { level, id: id.to_owned(), name: format!("Name of {id}"), country: country.map(str::to_owned), polygons }
    }

    /// Two countries side by side around Greenwich, an island of the
    /// first far away under the same id, and the first one's two halves.
    fn small_world() -> Vec<Region> {
        vec![
            region(RegionLevel::Country, "AA", None, vec![vec![square(-10.0, 0.0, 0.0, 10.0)]]),
            region(RegionLevel::Country, "BB", None, vec![vec![square(0.0, 0.0, 10.0, 10.0)]]),
            region(RegionLevel::Country, "AA", None, vec![vec![square(100.0, -30.0, 101.0, -29.0)]]),
            region(RegionLevel::Region, "AA-N", Some("AA"), vec![vec![square(-10.0, 5.0, 0.0, 10.0)]]),
            region(RegionLevel::Region, "AA-S", Some("AA"), vec![vec![square(-10.0, 0.0, 0.0, 5.0)]]),
        ]
    }

    fn features(built: &Built, z: u8, x: u32, y: u32) -> Vec<read::Feature> {
        let coord = TileCoord::new(z, x, y).unwrap();
        let (_, bytes) = built.tiles.iter().find(|(c, _)| *c == coord).unwrap_or_else(|| panic!("no tile {z}/{x}/{y}"));
        let mut layers = read::tile(bytes);
        assert_eq!(layers.len(), 1);
        let layer = layers.remove(0);
        assert_eq!((layer.name.as_str(), layer.extent, layer.version), (REGIONS_LAYER, 4096, 2));
        layer.features
    }

    #[test]
    fn a_small_world_becomes_tiles_with_the_properties_a_style_reads() {
        let built = build(small_world()).unwrap();
        // Countries from zoom 0: the three features, two ids.
        let world = features(&built, 0, 0, 0);
        assert_eq!(world.iter().map(|f| f.text("id")).collect::<Vec<_>>(), ["AA", "BB", "AA"]);
        assert!(world.iter().all(|f| f.text("level") == "country" && !f.properties.contains_key("country")));
        assert_eq!(world[0].text("name"), "Name of AA");
        // The neighbours differ; the far island is its country's colour.
        assert_ne!(world[0].integer("color"), world[1].integer("color"));
        assert_eq!(world[0].integer("color"), world[2].integer("color"));
        // Provinces from zoom 3 and not before, each naming its country.
        for (coord, bytes) in built.tiles.iter().filter(|(coord, _)| coord.z() < 3) {
            assert!(read::tile(bytes)[0].features.iter().all(|f| f.text("level") == "country"), "{coord:?}");
        }
        // 3/3/3 is the tile north-west of 0,0 at zoom 3: longitude -45 to 0, latitude 0 to 41.
        let north_west = features(&built, 3, 3, 3);
        let provinces: Vec<&read::Feature> = north_west.iter().filter(|f| f.text("level") == "region").collect();
        assert_eq!(provinces.iter().map(|f| f.text("id")).collect::<Vec<_>>(), ["AA-N", "AA-S"]);
        assert!(provinces.iter().all(|f| f.text("country") == "AA"));
        assert_ne!(provinces[0].integer("color"), provinces[1].integer("color"));
        // The reports say what was coloured.
        assert_eq!((built.levels[0].ids, built.levels[0].pairs, built.levels[0].colors), (2, 1, 2));
        assert_eq!((built.levels[1].ids, built.levels[1].pairs), (2, 1));
        assert_eq!(built.zooms.len(), 8);
        // Every tile has land in it, and they are in the archive's order.
        let ids: Vec<u64> = built.tiles.iter().map(|(coord, _)| TileId::from(*coord).value()).collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        // The same world gives the same bytes.
        let again = build(small_world()).unwrap();
        assert!(built.tiles == again.tiles);
    }

    #[test]
    fn the_archive_is_named_by_its_hash_and_the_crate_reads_it_back() {
        let built = build(small_world()).unwrap();
        let dir = std::env::temp_dir().join(format!("basable-maps-regions-{}", std::process::id()));
        let pointer = write(&dir, &built).unwrap();
        let mut names: Vec<String> = fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, [format!("{}.pmtiles", pointer.version), "current.json".to_owned()]);
        let archive = fs::read(dir.join(&names[0])).unwrap();
        assert_eq!(pointer.archive.bytes, archive.len() as u64);
        assert_eq!(pointer.archive.sha256, hex(&Sha256::digest(&archive)));
        assert_eq!(pointer.version, pointer.archive.sha256[..16]);
        assert_eq!(pointer.colors, built.colors());
        assert_eq!(RegionsCurrent::from_json(&fs::read(dir.join("current.json")).unwrap()).unwrap(), pointer);
        // Through the crate's reader: what was encoded comes back, and
        // the stored tile is gzip.
        let regions = RegionTiles::open(File::open(dir.join(&names[0])).unwrap()).unwrap();
        let (coord, bytes) = &built.tiles[0];
        assert_eq!(regions.tile_decompressed(coord.z(), coord.x(), coord.y()).unwrap().unwrap(), bytes);
        assert_eq!(&regions.tile(0, 0, 0).unwrap().unwrap()[..2], [0x1f, 0x8b]);
        // The middle of the Pacific has no tile at the top zoom.
        assert_eq!(regions.tile(7, 5, 60).unwrap(), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The archive Bazel built from the real files (`//regions:archive`),
    /// when the test is run by Bazel; under cargo there is none and the
    /// checks on the real data are skipped.
    fn real_archive() -> Option<(RegionsCurrent, RegionTiles<File>)> {
        let dir = std::path::PathBuf::from(std::env::var_os("REGIONS_ARCHIVE")?);
        let pointer = RegionsCurrent::from_json(&fs::read(dir.join("current.json")).unwrap()).unwrap();
        let path = dir.join(format!("{}.pmtiles", pointer.version));
        let bytes = fs::read(&path).unwrap();
        assert_eq!(pointer.archive.bytes, bytes.len() as u64);
        assert_eq!(pointer.archive.sha256, hex(&Sha256::digest(&bytes)));
        Some((pointer, RegionTiles::open(File::open(path).unwrap()).unwrap()))
    }

    fn real_features(regions: &RegionTiles<File>, z: u8, x: u32, y: u32) -> Vec<read::Feature> {
        match regions.tile_decompressed(z, x, y).unwrap() {
            Some(bytes) => read::tile(&bytes).remove(0).features,
            None => Vec::new(),
        }
    }

    /// Every region's colour number by level and id, read from the tiles
    /// of the top zoom, where even the smallest country is still there. A
    /// region is in many tiles and must say the same number in each.
    fn real_colors(regions: &RegionTiles<File>, top: u8) -> HashMap<(String, String), i64> {
        let mut colors = HashMap::new();
        for x in 0..1u32 << top {
            for y in 0..1u32 << top {
                for feature in real_features(regions, top, x, y) {
                    let key = (feature.text("level").to_owned(), feature.text("id").to_owned());
                    let number = feature.integer("color");
                    assert_eq!(*colors.entry(key).or_insert(number), number, "{top}/{x}/{y}: {} has two numbers", feature.text("id"));
                }
            }
        }
        colors
    }

    #[test]
    fn the_real_neighbours_differ() {
        let Some((pointer, regions)) = real_archive() else { return };
        assert!(pointer.colors <= 6, "{} colour numbers", pointer.colors);
        assert_eq!(pointer.source, "Natural Earth 5.1.2");
        let colors = real_colors(&regions, pointer.zooms.max);
        assert!(colors.values().all(|number| (0..i64::from(pointer.colors)).contains(number)));
        let of = |level: &str, id: &str| *colors.get(&(level.to_owned(), id.to_owned())).unwrap_or_else(|| panic!("no {level} {id}"));
        let countries = colors.keys().filter(|(level, _)| level == "country").count();
        assert!(countries > 240, "{countries} countries");
        assert!(colors.len() - countries > 4000, "{} provinces", colors.len() - countries);
        // Borders on the ground, a few of the best known, and three
        // countries that lie inside another.
        let borders = [
            ("NL", "BE"), ("NL", "DE"), ("BE", "DE"), ("FR", "ES"), ("US", "CA"), ("US", "MX"),
            ("FR", "DE"), ("FR", "CH"), ("FR", "IT"), ("DE", "CH"), ("DE", "AT"), ("CH", "IT"), ("CH", "AT"), ("IT", "AT"),
            ("BR", "AR"), ("BR", "PY"), ("BR", "UY"), ("BR", "BO"), ("AR", "PY"), ("AR", "UY"), ("AR", "BO"), ("PY", "BO"),
            ("RU", "CN"), ("CN", "IN"), ("IN", "PK"), ("ZA", "LS"), ("IT", "SM"), ("IT", "VA"),
        ];
        for (a, b) in borders {
            assert_ne!(of("country", a), of("country", b), "{a} and {b}");
        }
        // The Dutch provinces that touch.
        let touching = [
            ("NL-GR", "NL-FR"), ("NL-GR", "NL-DR"), ("NL-FR", "NL-DR"), ("NL-FR", "NL-OV"), ("NL-FR", "NL-FL"), ("NL-DR", "NL-OV"),
            ("NL-OV", "NL-FL"), ("NL-OV", "NL-GE"), ("NL-FL", "NL-GE"), ("NL-FL", "NL-NH"), ("NL-GE", "NL-UT"), ("NL-GE", "NL-NB"),
            ("NL-GE", "NL-LI"), ("NL-GE", "NL-ZH"), ("NL-UT", "NL-NH"), ("NL-UT", "NL-ZH"), ("NL-NH", "NL-ZH"), ("NL-ZH", "NL-ZE"),
            ("NL-ZH", "NL-NB"), ("NL-ZE", "NL-NB"), ("NL-NB", "NL-LI"),
        ];
        for (a, b) in touching {
            assert_ne!(of("region", a), of("region", b), "{a} and {b}");
        }
        // For whoever reads the log: the numbers themselves.
        let line = |level: &str, ids: &[&str]| ids.iter().map(|id| format!("{id} {}", of(level, id))).collect::<Vec<_>>().join(", ");
        println!("countries: {}", line("country", &["NL", "BE", "DE", "FR", "ES", "US", "CA", "MX"]));
        println!("provinces: {}", line("region", &["NL-GR", "NL-FR", "NL-DR", "NL-OV", "NL-FL", "NL-GE", "NL-UT", "NL-NH", "NL-ZH", "NL-ZE", "NL-NB", "NL-LI"]));
        // Each number is used about as often as the others.
        for level in ["country", "region"] {
            let mut uses = [0usize; 6];
            for ((_, _), number) in colors.iter().filter(|((l, _), _)| l == level) {
                uses[*number as usize] += 1;
            }
            println!("{level}: regions per number {uses:?}");
            let (least, most) = (uses.iter().min().unwrap(), uses.iter().max().unwrap());
            assert!(most - least <= most / 4, "{level}: {uses:?}");
        }
    }

    /// The whole archive checked from its tiles alone, as a renderer sees
    /// them: wherever two regions of a level share an edge inside a
    /// top-zoom tile they have different colour numbers, and every ring
    /// is wound as the format asks.
    #[test]
    fn no_edge_in_the_real_tiles_has_one_colour_on_both_sides() {
        let Some((pointer, regions)) = real_archive() else { return };
        assert_eq!((pointer.zooms.min, pointer.zooms.max), (0, 7));
        let top = pointer.zooms.max;
        let on_frame = |a: Point, b: Point| (0..2).any(|axis| a[axis] == b[axis] && (a[axis] == -BUFFER || a[axis] == EXTENT + BUFFER));
        let (mut tiles, mut shared, mut levels) = (0, 0u64, BTreeSet::new());
        for x in 0..1u32 << top {
            for y in 0..1u32 << top {
                let features = real_features(&regions, top, x, y);
                if features.is_empty() {
                    continue;
                }
                tiles += 1;
                // Each edge, as its two ends in order, with who is on it.
                let mut edges: HashMap<(Point, Point), Vec<usize>> = HashMap::new();
                for (index, feature) in features.iter().enumerate() {
                    levels.insert(feature.text("level").to_owned());
                    assert!(area2(&feature.rings[0]) > 0, "{top}/{x}/{y}: {} starts with a hole", feature.text("id"));
                    for ring in &feature.rings {
                        assert!(ring.len() >= 3 && area2(ring) != 0, "{top}/{x}/{y}: a ring of {} encloses nothing", feature.text("id"));
                        assert!(ring.iter().all(|p| (-BUFFER..=EXTENT + BUFFER).contains(&p[0]) && (-BUFFER..=EXTENT + BUFFER).contains(&p[1])));
                        for (i, a) in ring.iter().enumerate() {
                            let b = ring[(i + 1) % ring.len()];
                            if !on_frame(*a, b) {
                                edges.entry((*a.min(&b), *a.max(&b))).or_default().push(index);
                            }
                        }
                    }
                }
                for on_edge in edges.values() {
                    for (i, a) in on_edge.iter().enumerate() {
                        for b in &on_edge[i + 1..] {
                            let (a, b) = (&features[*a], &features[*b]);
                            if a.text("level") == b.text("level") && a.text("id") != b.text("id") {
                                shared += 1;
                                assert_ne!(a.integer("color"), b.integer("color"), "{top}/{x}/{y}: {} and {} share an edge", a.text("id"), b.text("id"));
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), ["country", "region"]);
        // The land is about a third of the tiles, and borders are long.
        assert!(tiles > 3000, "{tiles} tiles at the top zoom");
        assert!(shared > 100_000, "{shared} shared edges");
        // Above the top zoom there is nothing: a renderer overzooms.
        assert_eq!(regions.tile(top + 1, 0, 0).unwrap(), None);
    }
}
