//! `manifest`: the top document from what is in the bucket, so it says
//! what a client will find. `world`'s size and hash come from its object,
//! the cell count from the shards the cut wrote.

use basable_maps::{Archive, Manifest, ShardDocument, keys};
use object_store::ObjectStore;

use crate::BoxError;
use crate::bucket::{get, head, list, put_json};

pub async fn write_manifest(public: &dyn ObjectStore, build: &str) -> Result<Manifest, BoxError> {
    let world_key = keys::world(build);
    let Some((bytes, Some(sha256))) = head(public, &world_key).await? else {
        return Err(format!("{world_key} is not in the bucket with its hash; cut first").into());
    };
    let prefix = format!("{}manifest/", keys::build_prefix(build));
    let mut cells = 0u64;
    for key in list(public, &prefix).await? {
        if let Some(json) = get(public, &key).await? {
            cells += ShardDocument::from_json(&json)?.cells.len() as u64;
        }
    }
    let manifest = Manifest::new(build, Archive { bytes, sha256 }, cells);
    put_json(public, &keys::manifest(build), manifest.to_json()).await?;
    println!("manifest {build}: world {} B, {cells} cells", bytes);
    Ok(manifest)
}
