//! `prune`: every build but the current and the previous goes, and so
//! does the private copy. Storage is billed by the GiB-month; the previous
//! build stays one cycle for a client that read the old pointer. The
//! regions archives follow the same rule under their own pointer.

use basable_maps::{Current, RegionsCurrent, keys};
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};

use crate::BoxError;
use crate::bucket::{Buckets, delete_prefix, get, list, list_prefixes};

/// What went: the builds deleted, how many objects of the mirror, and the
/// regions archives.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub builds: Vec<String>,
    pub mirror_objects: usize,
    pub regions: Vec<String>,
}

pub async fn prune(buckets: &Buckets) -> Result<Pruned, BoxError> {
    let current = match get(&*buckets.public, &keys::current()).await? {
        Some(json) => Current::from_json(&json)?,
        None => return Err("no current.json; nothing is published, so nothing is pruned".into()),
    };
    let keep = |build: &str| build == current.build || Some(build) == current.previous.as_deref();
    let mut pruned = Pruned::default();
    for prefix in list_prefixes(&*buckets.public, &format!("{}/", keys::PREFIX)).await? {
        let build = prefix.rsplit('/').next().unwrap_or(&prefix).to_owned();
        if keep(&build) {
            continue;
        }
        let objects = delete_prefix(&*buckets.public, &keys::build_prefix(&build)).await?;
        println!("prune: build {build} deleted, {objects} objects");
        pruned.builds.push(build);
    }
    pruned.mirror_objects = delete_prefix(&*buckets.private, "mirror/").await?;
    if pruned.mirror_objects > 0 {
        println!("prune: the private copy deleted, {} objects", pruned.mirror_objects);
    }
    pruned.regions = prune_regions(&*buckets.public).await?;
    Ok(pruned)
}

/// Every regions archive but the one `regions/current.json` names and
/// the one it names as `previous` goes; the keys deleted come back. The
/// previous one stays until the archive changes again, for a browser
/// that read the old pointer and is still reading that archive by range.
///
/// `assets` runs this right after it moves the pointer, which is the only
/// moment an archive can become old; `prune` runs it too, so that command
/// leaves the whole bucket tidy. With no pointer nothing is known to be
/// old (an upload may be between its archive and its pointer), so
/// nothing goes. Only archives are touched: whatever else is added under
/// `regions/` later is not this function's to delete.
pub async fn prune_regions(public: &dyn ObjectStore) -> Result<Vec<String>, BoxError> {
    let current = match get(public, &keys::regions_current()).await? {
        Some(json) => RegionsCurrent::from_json(&json)?,
        None => return Ok(Vec::new()),
    };
    let kept = [Some(keys::regions_archive(&current.version)), current.previous.as_deref().map(keys::regions_archive)];
    let mut pruned = Vec::new();
    for key in list(public, &format!("{}/", keys::REGIONS_PREFIX)).await? {
        if !key.ends_with(".pmtiles") || kept.iter().flatten().any(|keep| *keep == key) {
            continue;
        }
        public.delete(&Path::from(key.as_str())).await?;
        println!("prune: regions archive {key} deleted");
        pruned.push(key);
    }
    Ok(pruned)
}
