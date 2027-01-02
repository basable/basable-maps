//! Which build a scheduled run takes, and whether it has anything to do.
//!
//! The CronJob starts `run` every night. Most nights there is nothing to
//! publish: the current build is of the same month as the newest one the
//! builds host has. The first night that is not so, the run mirrors the
//! newest build and cuts it, which is hours. A run that dies on the way is
//! started again, by the Job's retries and by the next night, and must go
//! on with the build it had: the host publishes a build a day, so "the
//! newest" has moved by then, and a run that followed it would mirror 130
//! GiB and cut the world from the start, every time. The first planet run
//! did exactly that once (2027-01-01: seven hours on 20261231, then all
//! over again on 20270101).
//!
//! What says a build is unfinished is its copy in the private bucket:
//! `prune`, the last step of a publish, deletes every copy, so one that is
//! there and newer than the current build was mirrored and not published.

use basable_maps::{Current, keys};
use object_store::ObjectStore;

use crate::BoxError;
use crate::bucket::{get, list};
use crate::mirror::mirror_key;

/// The build `current.json` names, or `None` when nothing is published.
pub async fn current_build(public: &dyn ObjectStore) -> Result<Option<String>, BoxError> {
    match get(public, &keys::current()).await? {
        Some(json) => Ok(Some(Current::from_json(&json)?.build)),
        None => Ok(None),
    }
}

/// The newest build whose whole copy is in the private bucket and which
/// is newer than `current`. A copy still being uploaded is no object yet,
/// so it is not found here, and its build is the newest's to replace.
pub async fn unfinished(private: &dyn ObjectStore, current: Option<&str>) -> Result<Option<String>, BoxError> {
    let mut newest: Option<String> = None;
    for key in list(private, "mirror/").await? {
        let Some(build) = key.strip_prefix("mirror/").and_then(|name| name.strip_suffix(".pmtiles")) else { continue };
        // A name the tool did not write is not a build to go on with.
        if !is_build(build) || mirror_key(build) != key {
            continue;
        }
        if current.is_some_and(|c| build <= c) || newest.as_deref().is_some_and(|n| build <= n) {
            continue;
        }
        newest = Some(build.to_owned());
    }
    Ok(newest)
}

/// A build's name: `YYYYMMDD`, which also sorts by date as text.
pub fn is_build(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_digit())
}

/// Whether two builds are of the same month.
pub fn same_month(a: &str, b: &str) -> bool {
    is_build(a) && is_build(b) && a[..6] == b[..6]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bucket::put_json;
    use object_store::memory::InMemory;

    #[tokio::test]
    async fn an_unfinished_build_is_the_newest_whole_copy_past_the_current_one() {
        let private = InMemory::new();
        assert_eq!(unfinished(&private, None).await.unwrap(), None);
        // What the first planet run left: two whole copies, a day apart.
        put_json(&private, "mirror/20261231.pmtiles", "x".into()).await.unwrap();
        put_json(&private, "mirror/20270101.pmtiles", "x".into()).await.unwrap();
        assert_eq!(unfinished(&private, None).await.unwrap().as_deref(), Some("20270101"));
        assert_eq!(unfinished(&private, Some("20261203")).await.unwrap().as_deref(), Some("20270101"));
        // Published since: it is the current build, and nothing is left.
        assert_eq!(unfinished(&private, Some("20270101")).await.unwrap(), None);
        assert_eq!(unfinished(&private, Some("20270115")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_copy_still_being_uploaded_is_not_a_build_to_go_on_with() {
        let private = InMemory::new();
        // The record of an upload in progress, and a stray name.
        put_json(&private, "mirror/20270102.pmtiles.upload.json", "{}".into()).await.unwrap();
        put_json(&private, "mirror/notes.pmtiles", "x".into()).await.unwrap();
        put_json(&private, "mirror/old/20270103.pmtiles", "x".into()).await.unwrap();
        assert_eq!(unfinished(&private, None).await.unwrap(), None);
    }

    #[tokio::test]
    async fn the_current_build_is_read_from_the_pointer() {
        let public = InMemory::new();
        assert_eq!(current_build(&public).await.unwrap(), None);
        let current = Current { build: "20270101".into(), previous: None };
        put_json(&public, &keys::current(), current.to_json()).await.unwrap();
        assert_eq!(current_build(&public).await.unwrap().as_deref(), Some("20270101"));
    }

    #[test]
    fn builds_of_one_month_are_told_by_their_names() {
        assert!(same_month("20270101", "20270131"));
        assert!(!same_month("20270131", "20270201"));
        assert!(!same_month("20261231", "20270101"));
        assert!(!same_month("2027", "20270101"));
        assert!(is_build("20270101") && !is_build("2027010a") && !is_build("202701011"));
    }
}
