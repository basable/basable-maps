//! `publish`: `current.json` moved to a build, last. A client that read
//! the old pointer finishes on the old build, which `prune` keeps for one
//! more cycle as `previous`.

use basable_maps::{Current, keys};
use object_store::ObjectStore;

use crate::BoxError;
use crate::bucket::{get, head, put_json};

pub async fn publish(public: &dyn ObjectStore, build: &str) -> Result<Current, BoxError> {
    if head(public, &keys::manifest(build)).await?.is_none() {
        return Err(format!("{} is not in the bucket; manifest first", keys::manifest(build)).into());
    }
    let before = match get(public, &keys::current()).await? {
        Some(json) => Some(Current::from_json(&json)?),
        None => None,
    };
    let previous = match before {
        Some(c) if c.build == build => c.previous,
        Some(c) => Some(c.build),
        None => None,
    };
    let current = Current { build: build.to_owned(), previous };
    put_json(public, &keys::current(), current.to_json()).await?;
    println!("publish: current is {build}, previous {}", current.previous.as_deref().unwrap_or("none"));
    Ok(current)
}
