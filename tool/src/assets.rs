//! `assets`: the fonts, the icons and the looks into the public bucket
//! under `fonts/`, `icons/` and `looks/`, beside `tiles/`, so that one
//! address serves everything a map needs. The image carries them at
//! /assets (tool/BUILD.bazel); a file whose object is there with the same
//! size and hash is left alone.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use object_store::ObjectStore;

use crate::bucket::{head, put_archive, put_json, sha256};
use crate::{BoxError, mib};

/// What went up, for the log and the tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Uploaded {
    pub files: u64,
    pub skipped: u64,
    pub bytes: u64,
}

/// Every file under `dir`, keyed by its path relative to `dir`.
pub async fn upload(public: &dyn ObjectStore, dir: &Path) -> Result<Uploaded, BoxError> {
    let mut report = Uploaded::default();
    for path in files_under(dir)? {
        let key = path
            .strip_prefix(dir)?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let bytes = Bytes::from(std::fs::read(&path)?);
        let hash = sha256(&bytes);
        if head(public, &key).await? == Some((bytes.len() as u64, Some(hash.clone()))) {
            report.skipped += 1;
            continue;
        }
        report.files += 1;
        report.bytes += bytes.len() as u64;
        if key.ends_with(".json") {
            put_json(public, &key, String::from_utf8(bytes.to_vec())?).await?;
        } else {
            put_archive(public, &key, bytes, &hash).await?;
        }
    }
    println!("assets: {} files uploaded ({}), {} already there", report.files, mib(report.bytes), report.skipped);
    Ok(report)
}

fn files_under(dir: &Path) -> Result<Vec<PathBuf>, BoxError> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}
