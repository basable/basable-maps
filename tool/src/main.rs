//! The command line. One small parser of its own: six commands and a
//! handful of flags do not need a dependency.
//!
//! ```text
//! basable-maps-tool measure  [--source URL|private:KEY] [--cell-zoom 9] [--top-zoom 15] [name=lon,lat ...]
//! basable-maps-tool mirror   --build YYYYMMDD [--url URL]
//! basable-maps-tool cut      --build YYYYMMDD [--source URL|private:KEY] [--bbox w,s,e,n | --shards x/y,...] [--jobs 4]
//! basable-maps-tool manifest --build YYYYMMDD
//! basable-maps-tool publish  --build YYYYMMDD
//! basable-maps-tool prune
//! basable-maps-tool assets   DIR
//! basable-maps-tool run      [--build YYYYMMDD] [--bbox ...| --shards ...] [--jobs 4] [--no-mirror] [--assets DIR] [--deploy]
//! basable-maps-tool draw     --source URL|private:KEY --center lon,lat --zoom Z --size WxH --fonts DIR --icons DIR --out FILE
//!                            [--look FILE | --preset NAME] [--ratio 1] [--dpi D] [--markers "lon,lat,#colour,icon,label;..."] [--threads N]
//!                            [--regions URL|FILE]
//! ```
//!
//! `draw` is one picture of a view, on the CPU, at any size: `--size` is
//! the view in CSS pixels as a live map would have it and `--ratio` how
//! many device pixels each becomes, so a print is a high ratio.
//!
//! `run` is one publish: the assets, mirror, cut, manifest, publish,
//! prune. With no build it takes the newest one the builds host has. On a
//! preview host (PUBLIC_HOSTNAME, filled in by the platform: a name under
//! `basable.dev`, or under `preview.basable.com` before 2026-12-29) it limits
//! itself to the Netherlands straight from the builds host, no mirror,
//! unless --bbox or --shards say otherwise. `--deploy` is what the Job in
//! k8s/ runs on every deploy: the same on preview; on live nothing, since
//! the planet is the monthly CronJob's and the first publish is started
//! by hand (README.md).

use std::collections::HashMap;
use std::sync::Arc;

use basable_maps_tool::archive::Archive;
use basable_maps_tool::assets::upload;
use basable_maps_tool::bucket::{Buckets, http_source};
use basable_maps_render::View;
use basable_maps_tool::cut::{Selection, cut};
use basable_maps_tool::draw::{Drawing, draw, parse_markers, read_fonts, read_icons};
use basable_maps_tool::manifest::write_manifest;
use basable_maps_tool::measure::{Place, measure, spike_places};
use basable_maps_tool::mirror::{PART_SIZE, mirror, mirror_key};
use basable_maps_tool::plan::{current_build, same_month, unfinished};
use basable_maps_tool::prune::prune;
use basable_maps_tool::publish::publish;
use basable_maps_tool::BoxError;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};

/// Where the daily builds are.
const BUILDS_URL: &str = "https://build.protomaps.com";

/// What preview publishes: the Netherlands, four zoom-6 tiles.
const PREVIEW_BBOX: &str = "3.3,50.7,7.3,53.6";

/// Whether `host` is a preview environment's hostname, as the platform
/// names one: `<words>.basable.dev` since 2026-12-29, and
/// `<words>.preview.basable.com` before it, which an environment that has
/// slept since then keeps until it is deployed again. Preview has no name
/// of its own (README.md, step 5), so these two are every preview host.
///
/// A host this does not know is live, and on live the CronJob cuts the
/// planet. So when the platform names its previews differently, this is
/// the line to change first: the old test, a `.preview.` anywhere in the
/// name, read the new preview name as live.
fn is_preview_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host.ends_with(".basable.dev") || host.ends_with(".preview.basable.com")
}

struct Args {
    command: String,
    flags: HashMap<String, String>,
    rest: Vec<String>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, BoxError> {
    let mut args = args.peekable();
    let command = args.next().ok_or(USAGE)?;
    let mut flags = HashMap::new();
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        if let Some(name) = arg.strip_prefix("--") {
            let value = match name {
                "latest" | "no-mirror" | "deploy" => "true".to_owned(),
                _ => args.next().ok_or_else(|| format!("--{name} takes a value"))?,
            };
            flags.insert(name.to_owned(), value);
        } else {
            rest.push(arg);
        }
    }
    Ok(Args { command, flags, rest })
}

const USAGE: &str = "usage: basable-maps-tool measure|mirror|cut|manifest|publish|prune|assets|run|draw [flags]; see src/main.rs";

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio");
    if let Err(e) = runtime.block_on(run(std::env::args().skip(1))) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

async fn run(args: impl Iterator<Item = String>) -> Result<(), BoxError> {
    let args = parse(args)?;
    let build = args.flags.get("build").cloned();
    let builds_url = std::env::var("BUILDS_URL").unwrap_or_else(|_| BUILDS_URL.to_owned());
    match args.command.as_str() {
        "measure" => {
            let (store, path) = source(&args, build.as_deref())?;
            let archive = Archive::open(store, path).await?;
            let cell_zoom = flag(&args, "cell-zoom", basable_maps::CELL_ZOOM)?;
            let top_zoom = flag(&args, "top-zoom", basable_maps::CELL_MAX_ZOOM)?;
            let places = if args.rest.is_empty() {
                spike_places()
            } else {
                args.rest.iter().map(|p| Place::parse(p)).collect::<Result<_, _>>()?
            };
            measure(&archive, cell_zoom, top_zoom, &places).await
        }
        "mirror" => {
            let build = build.ok_or("--build YYYYMMDD")?;
            let url = args.flags.get("url").cloned().unwrap_or_else(|| build_url(&builds_url, &build));
            let (store, path) = http_source(&url)?;
            let buckets = Buckets::from_env()?;
            mirror(store, &path, buckets.private, &mirror_key(&build), PART_SIZE).await?;
            Ok(())
        }
        "cut" => {
            let build = build.ok_or("--build YYYYMMDD")?;
            let (store, path) = source(&args, Some(&build))?;
            let buckets = Buckets::from_env()?;
            let archive = Arc::new(Archive::open(store, path).await?);
            let public = Arc::clone(&buckets.public) as Arc<dyn ObjectStore>;
            cut(archive, public, &build, &selection(&args)?, flag(&args, "jobs", 4)?).await?;
            Ok(())
        }
        "manifest" => {
            let build = build.ok_or("--build YYYYMMDD")?;
            write_manifest(&*Buckets::from_env()?.public, &build).await?;
            Ok(())
        }
        "publish" => {
            let build = build.ok_or("--build YYYYMMDD")?;
            publish(&*Buckets::from_env()?.public, &build).await?;
            Ok(())
        }
        "prune" => {
            prune(&Buckets::from_env()?).await?;
            Ok(())
        }
        "assets" => {
            let dir = args.rest.first().ok_or("assets DIR")?;
            upload(&*Buckets::from_env()?.public, std::path::Path::new(dir)).await?;
            Ok(())
        }
        "draw" => {
            let (store, path) = source(&args, build.as_deref())?;
            let archive = Arc::new(Archive::open(store, path).await?);
            let look = match (args.flags.get("look"), args.flags.get("preset")) {
                (Some(file), _) => basable_maps::Look::from_json(&std::fs::read_to_string(file)?)?,
                (None, Some(name)) => basable_maps::Look::preset(name),
                (None, None) => basable_maps::Look::default(),
            };
            let (lon, lat) = pair(&args, "center", ',')?;
            let (width, height) = pair(&args, "size", 'x')?;
            let view = View { lon, lat, zoom: flag(&args, "zoom", 12.0)?, width, height, ratio: flag(&args, "ratio", 1.0)? };
            let markers = parse_markers(args.flags.get("markers").map(String::as_str).unwrap_or(""))?;
            let fonts = read_fonts(std::path::Path::new(args.flags.get("fonts").ok_or("--fonts DIR, holding <stack name>.ttf")?))?;
            let icons = read_icons(std::path::Path::new(args.flags.get("icons").ok_or("--icons DIR, holding <name>.svg")?))?;
            let out = args.flags.get("out").ok_or("--out FILE")?;
            let dpi = match args.flags.get("dpi") {
                Some(d) => Some(d.parse::<f64>().map_err(|e| format!("--dpi: {e}"))?),
                None => None,
            };
            let threads = flag(&args, "threads", std::thread::available_parallelism().map(usize::from).unwrap_or(1))?;
            let drawing = Drawing { look: &look, view, markers: &markers, dpi, threads };
            let started = std::time::Instant::now();
            let mut file = std::io::BufWriter::new(std::fs::File::create(out)?);
            let regions = match args.flags.get("regions") {
                Some(spec) if spec.starts_with("http://") || spec.starts_with("https://") => {
                    let (store, path) = http_source(spec)?;
                    Some(Arc::new(Archive::open(store, path).await?))
                }
                // A file, as the build leaves it under bazel-bin/regions/out.
                Some(file) => {
                    let store = object_store::memory::InMemory::new();
                    store.put(&Path::from("regions.pmtiles"), std::fs::read(file)?.into()).await?;
                    Some(Arc::new(Archive::open(Arc::new(store), Path::from("regions.pmtiles")).await?))
                }
                None => None,
            };
            let report = draw(Arc::clone(&archive), regions, &drawing, &fonts, &icons, &mut file).await?;
            std::io::Write::flush(&mut file)?;
            let traffic = archive.traffic();
            println!(
                "draw: {} by {} pixels, {} shapes, {} labels, {:.1} s, {} requests ({}) to {out}",
                report.width,
                report.height,
                report.features,
                report.labels,
                started.elapsed().as_secs_f64(),
                traffic.requests,
                basable_maps_tool::mib(traffic.bytes)
            );
            Ok(())
        }
        "run" => {
            let mut args = args;
            // The environment, from the hostname the platform fills in: a
            // preview publishes the Netherlands straight from the builds
            // host; live publishes the planet from its mirror, and nothing
            // at deploy. `--deploy` publishes the newest build every time
            // (on preview); without it this is the CronJob's nightly run,
            // which goes on with a build an earlier run left unfinished,
            // and otherwise publishes the newest build only when it is of
            // a later month than the current one (src/plan.rs).
            let host = std::env::var("PUBLIC_HOSTNAME").unwrap_or_default();
            let preview = is_preview_host(&host);
            if args.flags.contains_key("deploy") && !preview {
                println!("run --deploy on {host:?}: not a preview host, so nothing to do here; the CronJob publishes the planet");
                return Ok(());
            }
            if preview && !args.flags.contains_key("bbox") && !args.flags.contains_key("shards") {
                args.flags.insert("no-mirror".into(), "true".into());
                args.flags.insert("bbox".into(), PREVIEW_BBOX.to_owned());
            }
            let args = args;
            let buckets = Buckets::from_env()?;
            if let Some(dir) = args.flags.get("assets") {
                upload(&*buckets.public, std::path::Path::new(dir)).await?;
            }
            let scheduled = !args.flags.contains_key("deploy");
            let no_mirror = args.flags.contains_key("no-mirror");
            // Whether the build's whole copy is known to be in the private
            // bucket already, so the builds host is not asked for it.
            let mut mirrored = false;
            let build = match build {
                Some(b) => b,
                None => {
                    let current = if scheduled { current_build(&*buckets.public).await? } else { None };
                    let left = if scheduled && !no_mirror { unfinished(&*buckets.private, current.as_deref()).await? } else { None };
                    match left {
                        Some(b) => {
                            println!("build {b}: an earlier run mirrored it and did not publish it, so this run goes on with it");
                            mirrored = true;
                            b
                        }
                        None => {
                            let latest = latest_build(&builds_url).await?;
                            if let Some(current) = current.filter(|c| same_month(c, &latest)) {
                                println!("current build {current} is of the same month as the newest, {latest}: nothing to publish");
                                return Ok(());
                            }
                            latest
                        }
                    }
                }
            };
            let url = build_url(&builds_url, &build);
            let (store, path): (Arc<dyn ObjectStore>, Path) = if no_mirror {
                // Preview's few cells straight from the host: a mirror of
                // 130 GiB for a handful of cells is the wrong trade.
                http_source(&url)?
            } else if mirrored {
                (Arc::clone(&buckets.private) as Arc<dyn ObjectStore>, Path::from(mirror_key(&build)))
            } else {
                let (http, path) = http_source(&url)?;
                let key = mirror_key(&build);
                mirror(http, &path, Arc::clone(&buckets.private), &key, PART_SIZE).await?;
                (Arc::clone(&buckets.private) as Arc<dyn ObjectStore>, Path::from(key))
            };
            let archive = Arc::new(Archive::open(store, path).await?);
            let public = Arc::clone(&buckets.public) as Arc<dyn ObjectStore>;
            cut(archive, public, &build, &selection(&args)?, flag(&args, "jobs", 4)?).await?;
            write_manifest(&*buckets.public, &build).await?;
            publish(&*buckets.public, &build).await?;
            prune(&buckets).await?;
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn flag<T: std::str::FromStr>(args: &Args, name: &str, default: T) -> Result<T, BoxError>
where
    T::Err: std::fmt::Display,
{
    match args.flags.get(name) {
        Some(v) => v.parse().map_err(|e| format!("--{name}: {e}").into()),
        None => Ok(default),
    }
}

/// A flag of two numbers: `--center lon,lat`, `--size 600x400`.
fn pair(args: &Args, name: &str, separator: char) -> Result<(f64, f64), BoxError> {
    let text = args.flags.get(name).ok_or_else(|| format!("--{name} a{separator}b"))?;
    let (a, b) = text.split_once(separator).ok_or_else(|| format!("--{name} a{separator}b"))?;
    Ok((a.trim().parse().map_err(|e| format!("--{name}: {e}"))?, b.trim().parse().map_err(|e| format!("--{name}: {e}"))?))
}

fn selection(args: &Args) -> Result<Selection, BoxError> {
    match (args.flags.get("bbox"), args.flags.get("shards")) {
        (Some(b), None) => Selection::parse_bbox(b),
        (None, Some(s)) => Selection::parse_shards(s),
        (None, None) => Ok(Selection::All),
        (Some(_), Some(_)) => Err("--bbox or --shards, not both".into()),
    }
}

fn build_url(builds_url: &str, build: &str) -> String {
    format!("{}/{build}.pmtiles", builds_url.trim_end_matches('/'))
}

/// `--source`: an http(s) URL, or `private:<key>` for an object in the
/// private bucket. Without it, the build's mirrored copy.
fn source(args: &Args, build: Option<&str>) -> Result<(Arc<dyn ObjectStore>, Path), BoxError> {
    let spec = match args.flags.get("source") {
        Some(s) => s.clone(),
        None => match build {
            Some(b) => format!("private:{}", mirror_key(b)),
            None => return Err("--source URL, or --build for its mirrored copy".into()),
        },
    };
    if let Some(key) = spec.strip_prefix("private:") {
        let buckets = Buckets::from_env()?;
        return Ok((Arc::clone(&buckets.private) as Arc<dyn ObjectStore>, Path::from(key)));
    }
    http_source(&spec)
}

/// The newest build the host has: today's, or the first found going back
/// a fortnight. Builds are named `YYYYMMDD.pmtiles`.
async fn latest_build(builds_url: &str) -> Result<String, BoxError> {
    let today = days_since_epoch(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs());
    for back in 0..14 {
        let build = civil(today - back);
        let (store, path) = http_source(&build_url(builds_url, &build))?;
        if store.head(&path).await.is_ok() {
            println!("latest build: {build}");
            return Ok(build);
        }
    }
    Err("no build in the last fortnight at the builds host".into())
}

fn days_since_epoch(secs: u64) -> i64 {
    (secs / 86_400) as i64
}

/// `YYYYMMDD` of a day count since 1970-01-01 (Howard Hinnant's civil-from-days).
fn civil(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil(0), "19700101");
        assert_eq!(civil(20_763), "20261106");
        assert_eq!(civil(days_since_epoch(1_762_473_600)), "20251107");
    }

    #[test]
    fn a_preview_host_is_told_by_its_domain() {
        // The platform's names for a preview, new and old.
        assert!(is_preview_host("abandon-above-tray.basable.dev"));
        assert!(is_preview_host("Abandon-Above-Tray.Basable.Dev."));
        assert!(is_preview_host("abandon-above-tray.preview.basable.com"));
        // Live's, new and old, and the name of its own.
        assert!(!is_preview_host("abandon-above-tray.basable.live"));
        assert!(!is_preview_host("abandon-above-tray.live.basable.com"));
        assert!(!is_preview_host("maps.basable.com"));
        // Not a name under the preview domain, and no name at all.
        assert!(!is_preview_host("basable.dev"));
        assert!(!is_preview_host("preview.example.com"));
        assert!(!is_preview_host(""));
    }

    #[test]
    fn flags_and_the_rest_part_ways() {
        let a = parse(["cut", "--build", "20261106", "--shards", "32/21", "x"].map(String::from).into_iter()).unwrap();
        assert_eq!(a.command, "cut");
        assert_eq!(a.flags["build"], "20261106");
        assert_eq!(a.rest, ["x"]);
        assert_eq!(flag(&a, "jobs", 4).unwrap(), 4);
        assert!(matches!(selection(&a).unwrap(), Selection::Shards(_)));
        let a = parse(["run", "--latest"].map(String::from).into_iter()).unwrap();
        assert_eq!(a.flags["latest"], "true");
        assert!(parse(["cut", "--build"].map(String::from).into_iter()).is_err());
    }
}
