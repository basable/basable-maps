//! The buckets: S3 through the platform's `object-storage` Secret, which
//! the Job reads with `envFrom` (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`,
//! `AWS_ENDPOINT_URL_S3`, `AWS_REGION`, `S3_BUCKET`, `S3_PUBLIC_BUCKET`);
//! `object_store` reads the `AWS_*` names itself. Path-style addressing, as
//! the platform asks. The tests bring a store in memory instead.

use std::sync::Arc;

use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt};
use object_store::aws::AmazonS3Builder;
use object_store::http::HttpBuilder;
use object_store::multipart::MultipartStore;
use object_store::path::Path;
use object_store::{Attribute, AttributeValue, Attributes, GetOptions, ObjectStore, ObjectStoreExt, PutOptions, PutPayload};
use sha2::{Digest, Sha256};

use crate::{BoxError, hex};

/// A bucket: an object store with multipart uploads, which the mirror
/// needs for a copy of 130 GiB.
pub trait Bucket: ObjectStore + MultipartStore {}

impl<T: ObjectStore + MultipartStore> Bucket for T {}

/// The two buckets of the environment.
pub struct Buckets {
    /// The private one: the mirrored build, nothing a browser reads.
    pub private: Arc<dyn Bucket>,
    /// The public one: everything under `tiles/`.
    pub public: Arc<dyn Bucket>,
}

impl Buckets {
    /// From the platform's variables.
    pub fn from_env() -> Result<Buckets, BoxError> {
        let bucket = |var: &str| -> Result<Arc<dyn Bucket>, BoxError> {
            let name = std::env::var(var).map_err(|_| format!("{var} is not set; the object-storage Secret provides it"))?;
            let store = AmazonS3Builder::from_env().with_bucket_name(name).build()?;
            Ok(Arc::new(store))
        };
        Ok(Buckets { private: bucket("S3_BUCKET")?, public: bucket("S3_PUBLIC_BUCKET")? })
    }
}

/// A plain HTTP source for a planet build: `https://build.protomaps.com/
/// 20261106.pmtiles` becomes the store at the host and the path after it.
pub fn http_source(url: &str) -> Result<(Arc<dyn ObjectStore>, Path), BoxError> {
    let (base, name) = url.rsplit_once('/').ok_or("a build URL names a file")?;
    if !base.starts_with("https://") && !base.starts_with("http://") {
        return Err(format!("{url} is not an http(s) URL").into());
    }
    // Plain http is for a stand-in on localhost; the builds host is https.
    let options = object_store::ClientOptions::new().with_allow_http(true);
    let store = HttpBuilder::new().with_url(base).with_client_options(options).build()?;
    Ok((Arc::new(store), Path::from(name)))
}

/// The user metadata key carrying an archive's hash, so a HEAD says what
/// an object holds without a download.
pub const SHA256_META: &str = "sha256";

/// What is there under a key: its size and the hash it was uploaded
/// with, or `None` when nothing is.
pub async fn head(store: &dyn ObjectStore, key: &str) -> Result<Option<(u64, Option<String>)>, BoxError> {
    let options = GetOptions { head: true, ..Default::default() };
    match store.get_opts(&Path::from(key), options).await {
        Ok(result) => {
            let hash = result
                .attributes
                .get(&Attribute::Metadata(SHA256_META.into()))
                .map(|v| v.as_ref().to_owned());
            Ok(Some((result.meta.size, hash)))
        }
        Err(object_store::Error::NotFound { .. }) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The SHA-256 of some bytes, lower-case hex.
pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Writes an object with its hash in the metadata and a content type by
/// its extension: an archive, a glyph range, a sprite.
pub async fn put_archive(store: &dyn ObjectStore, key: &str, bytes: Bytes, sha256: &str) -> Result<(), BoxError> {
    let content_type = match key.rsplit('.').next() {
        Some("png") => "image/png",
        Some("pbf") => "application/x-protobuf",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    };
    let attributes = Attributes::from_iter([
        (Attribute::ContentType, AttributeValue::from(content_type)),
        (Attribute::Metadata(SHA256_META.into()), AttributeValue::from(sha256.to_owned())),
    ]);
    let options = PutOptions { attributes, ..Default::default() };
    store.put_opts(&Path::from(key), PutPayload::from(bytes), options).await?;
    Ok(())
}

/// Writes a JSON document, its hash in the metadata like an archive's.
pub async fn put_json(store: &dyn ObjectStore, key: &str, json: String) -> Result<(), BoxError> {
    let hash = sha256(json.as_bytes());
    let attributes = Attributes::from_iter([
        (Attribute::ContentType, AttributeValue::from("application/json")),
        (Attribute::Metadata(SHA256_META.into()), AttributeValue::from(hash)),
    ]);
    let options = PutOptions { attributes, ..Default::default() };
    store.put_opts(&Path::from(key), PutPayload::from(json), options).await?;
    Ok(())
}

/// Reads a whole object, or `None` when there is none.
pub async fn get(store: &dyn ObjectStore, key: &str) -> Result<Option<Bytes>, BoxError> {
    match store.get(&Path::from(key)).await {
        Ok(result) => Ok(Some(result.bytes().await?)),
        Err(object_store::Error::NotFound { .. }) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Every key under a prefix.
pub async fn list(store: &dyn ObjectStore, prefix: &str) -> Result<Vec<String>, BoxError> {
    let prefix = Path::from(prefix);
    let keys: Vec<String> = store.list(Some(&prefix)).map_ok(|m| m.location.to_string()).try_collect().await?;
    Ok(keys)
}

/// The "directories" directly under a prefix, as S3 lists them.
pub async fn list_prefixes(store: &dyn ObjectStore, prefix: &str) -> Result<Vec<String>, BoxError> {
    let result = store.list_with_delimiter(Some(&Path::from(prefix))).await?;
    Ok(result.common_prefixes.into_iter().map(|p| p.to_string()).collect())
}

/// Deletes everything under a prefix; how many objects went.
pub async fn delete_prefix(store: &dyn ObjectStore, prefix: &str) -> Result<usize, BoxError> {
    let prefix = Path::from(prefix);
    let locations = store.list(Some(&prefix)).map_ok(|m| m.location).boxed();
    let deleted: Vec<Path> = store.delete_stream(locations).try_collect().await?;
    Ok(deleted.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use object_store::memory::InMemory;

    #[tokio::test]
    async fn an_archive_is_put_with_its_hash_and_headed_back() {
        let store = InMemory::new();
        assert_eq!(head(&store, "tiles/x").await.unwrap(), None);
        let bytes = Bytes::from_static(b"PMTiles...");
        let hash = sha256(&bytes);
        put_archive(&store, "tiles/x", bytes.clone(), &hash).await.unwrap();
        assert_eq!(head(&store, "tiles/x").await.unwrap(), Some((10, Some(hash))));
        assert_eq!(get(&store, "tiles/x").await.unwrap(), Some(bytes));
        put_json(&store, "tiles/a/b.json", "{}".into()).await.unwrap();
        put_json(&store, "tiles/a/c.json", "{}".into()).await.unwrap();
        assert_eq!(list(&store, "tiles/a/").await.unwrap(), ["tiles/a/b.json", "tiles/a/c.json"]);
        assert_eq!(list_prefixes(&store, "tiles/").await.unwrap(), ["tiles/a"]);
        assert_eq!(delete_prefix(&store, "tiles/a/").await.unwrap(), 2);
        assert_eq!(list(&store, "tiles/").await.unwrap(), ["tiles/x"]);
    }

    #[test]
    fn a_build_url_splits_into_host_and_file() {
        let (_, path) = http_source("https://build.protomaps.com/20261106.pmtiles").unwrap();
        assert_eq!(path.as_ref(), "20261106.pmtiles");
        assert!(http_source("ftp://x/y").is_err());
    }
}
