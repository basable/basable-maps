//! `prune`: every build but the current and the previous goes, and so
//! does the private copy. Storage is billed by the GiB-month; the previous
//! build stays one cycle for a client that read the old pointer.

use basable_maps::{Current, keys};

use crate::BoxError;
use crate::bucket::{Buckets, delete_prefix, get, list_prefixes};

/// What went: the builds deleted, and how many objects of the mirror.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub builds: Vec<String>,
    pub mirror_objects: usize,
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
    Ok(pruned)
}
