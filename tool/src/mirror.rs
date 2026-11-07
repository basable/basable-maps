//! `mirror`: a planet build copied into the private bucket as one object,
//! in parts, resumable. Cutting from our own copy puts tens of thousands
//! of range reads on our storage, not on the build's host, which asks
//! not to be hotlinked. The upload id and the parts done so far are kept
//! in a small record beside the object, so a run that died continues
//! where it was: the parts it names exist, the rest are uploaded.

use std::sync::Arc;

use object_store::{ObjectStore, ObjectStoreExt};
use object_store::multipart::PartId;
use object_store::path::Path;
use object_store::{PutPayload, PutOptions, Attributes, Attribute, AttributeValue};
use serde::{Deserialize, Serialize};

use crate::bucket::{Bucket, get, head};
use crate::{BoxError, mib};

/// 64 MiB a part: a 130 GiB build is about 2,100 parts, well under S3's
/// 10,000, and the pod holds one part. R2 wants every part but the last
/// the same size, which a fixed size gives.
pub const PART_SIZE: u64 = 64 * 1024 * 1024;

/// Where a build's copy goes.
pub fn mirror_key(build: &str) -> String {
    format!("mirror/{build}.pmtiles")
}

/// The record of an upload in progress, beside the object.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Progress {
    pub upload_id: String,
    pub size: u64,
    pub part_size: u64,
    /// The ids the store gave for the parts done, in order.
    pub parts: Vec<String>,
}

fn progress_key(key: &str) -> String {
    format!("{key}.upload.json")
}

/// Copies `source/path` to `private/key`. Returns the size.
pub async fn mirror(source: Arc<dyn ObjectStore>, path: &Path, private: Arc<dyn Bucket>, key: &str, part_size: u64) -> Result<u64, BoxError> {
    let size = source.head(path).await?.size;
    if let Some((there, _)) = head(&*private, key).await?
        && there == size
    {
        println!("mirror {key}: {} already there", mib(size));
        return Ok(size);
    }
    let location = Path::from(key);
    let record = progress_key(key);
    let mut progress = match get(&*private, &record).await? {
        Some(json) => {
            let p: Progress = serde_json::from_slice(&json)?;
            if p.size == size && p.part_size == part_size {
                println!("mirror {key}: continuing after part {}", p.parts.len());
                p
            } else {
                private.abort_multipart(&location, &p.upload_id).await.ok();
                Progress::default()
            }
        }
        None => Progress::default(),
    };
    if progress.upload_id.is_empty() {
        progress = Progress { upload_id: private.create_multipart(&location).await?, size, part_size, parts: Vec::new() };
        println!("mirror {key}: {} in {} parts", mib(size), size.div_ceil(part_size));
    }
    let count = size.div_ceil(part_size) as usize;
    while progress.parts.len() < count {
        let index = progress.parts.len();
        let start = index as u64 * part_size;
        let end = (start + part_size).min(size);
        let bytes = source.get_range(path, start..end).await?;
        if bytes.len() as u64 != end - start {
            return Err(format!("part {index}: read {} bytes, wanted {}", bytes.len(), end - start).into());
        }
        let part = private.put_part(&location, &progress.upload_id, index, PutPayload::from(bytes)).await?;
        progress.parts.push(part.content_id);
        save(&*private, &record, &progress).await?;
        if index.is_multiple_of(16) || index + 1 == count {
            println!("mirror {key}: part {}/{count}", index + 1);
        }
    }
    let parts = progress.parts.iter().map(|id| PartId { content_id: id.clone() }).collect();
    private.complete_multipart(&location, &progress.upload_id, parts).await?;
    private.delete(&Path::from(record)).await?;
    println!("mirror {key}: done, {}", mib(size));
    Ok(size)
}

async fn save(store: &dyn ObjectStore, key: &str, progress: &Progress) -> Result<(), BoxError> {
    let attributes = Attributes::from_iter([(Attribute::ContentType, AttributeValue::from("application/json"))]);
    let options = PutOptions { attributes, ..Default::default() };
    store.put_opts(&Path::from(key), PutPayload::from(serde_json::to_vec(progress)?), options).await?;
    Ok(())
}
