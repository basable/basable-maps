//! `assets`: the fonts, the icons, the looks and the regions archive into
//! the public bucket under `fonts/`, `icons/`, `looks/` and `regions/`,
//! beside `tiles/`, so that one address serves everything a map needs.
//! The image carries them at /assets (tool/BUILD.bazel); a file whose
//! object is there with the same size and hash is left alone.
//!
//! A pointer (`current.json`) goes up after everything else, so what it
//! names is in the bucket before any client is told of it. The regions'
//! pointer is not copied as built: the build cannot know what the bucket
//! held before, so the version it replaces is written into it here, and
//! the archives neither names are removed once it is up.

use std::path::{Path, PathBuf};

use basable_maps::{RegionsCurrent, keys};
use bytes::Bytes;
use object_store::ObjectStore;

use crate::bucket::{get, head, put_archive, put_json, sha256};
use crate::prune::prune_regions;
use crate::{BoxError, mib};

/// What went up, for the log and the tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Uploaded {
    pub files: u64,
    pub skipped: u64,
    pub bytes: u64,
    /// The regions archives removed: the ones neither pointer names any more.
    pub pruned: Vec<String>,
}

/// Every file under `dir`, keyed by its path relative to `dir`.
pub async fn upload(public: &dyn ObjectStore, dir: &Path) -> Result<Uploaded, BoxError> {
    let mut report = Uploaded::default();
    let (pointers, files): (Vec<_>, Vec<_>) = files_under(dir)?.into_iter().partition(|(key, _)| is_pointer(key));
    let mut regions = false;
    for (key, path) in files.into_iter().chain(pointers) {
        let mut bytes = Bytes::from(std::fs::read(&path)?);
        if key == keys::regions_current() {
            bytes = Bytes::from(regions_pointer(public, &bytes).await?.to_json());
            regions = true;
        }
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
    // After the pointer, never before: until it is up, the archive it
    // replaces is still the current one.
    if regions {
        report.pruned = prune_regions(public).await?;
    }
    println!("assets: {} files uploaded ({}), {} already there", report.files, mib(report.bytes), report.skipped);
    Ok(report)
}

/// A file that says which of the others is in use.
fn is_pointer(key: &str) -> bool {
    key == "current.json" || key.ends_with("/current.json")
}

/// The regions pointer as it goes up: the one the build made, with
/// `previous` naming the version the bucket's pointer had until now, the
/// way `publish` writes the tiles' pointer. Uploading the same version
/// again keeps the `previous` that is there, so a second run changes
/// nothing. Refused when the archive it names is not in the bucket as the
/// pointer describes it.
async fn regions_pointer(public: &dyn ObjectStore, built: &[u8]) -> Result<RegionsCurrent, BoxError> {
    let mut pointer = RegionsCurrent::from_json(built)?;
    let archive = keys::regions_archive(&pointer.version);
    if head(public, &archive).await? != Some((pointer.archive.bytes, Some(pointer.archive.sha256.clone()))) {
        return Err(format!("{archive} is not in the bucket as {} describes it; the archive first", keys::regions_current()).into());
    }
    let before = match get(public, &keys::regions_current()).await? {
        Some(json) => Some(RegionsCurrent::from_json(&json)?),
        None => None,
    };
    pointer.previous = match before {
        Some(b) if b.version == pointer.version => b.previous,
        Some(b) => Some(b.version),
        None => None,
    };
    Ok(pointer)
}

// Every file under `dir` with its key, in the keys' order.
fn files_under(dir: &Path) -> Result<Vec<(String, PathBuf)>, BoxError> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let key = path
                    .strip_prefix(dir)?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((key, path));
            }
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_is_a_current_json_wherever_it_is() {
        assert!(is_pointer("regions/current.json"));
        assert!(is_pointer("current.json"));
        assert!(!is_pointer("looks/light.json"));
        assert!(!is_pointer("regions/0123456789abcdef.pmtiles"));
        assert!(!is_pointer("regions/not-current.json"));
    }
}
