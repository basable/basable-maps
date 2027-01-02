//! The publishing tool's commands; main.rs is the command line around them.
//!
//! Every command works over `object_store`: the buckets are S3 through the
//! platform's `AWS_*` variables, a planet build is plain HTTP by range
//! request, and the tests run the same code over a store in memory.

pub mod archive;
pub mod assets;
pub mod bucket;
pub mod cut;
pub mod draw;
pub mod manifest;
pub mod measure;
pub mod mirror;
pub mod plan;
pub mod prune;
pub mod publish;

/// An error nobody inspects: the command prints it and exits non-zero.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Lower-case hex, for the hashes in the manifest.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

/// A size for a log line: MiB with one decimal, or bytes when small.
pub fn mib(bytes: u64) -> String {
    if bytes < 1 << 20 {
        format!("{bytes} B")
    } else {
        format!("{:.1} MiB", bytes as f64 / (1u64 << 20) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_lower_case_and_padded() {
        assert_eq!(hex(&[0, 1, 0xab, 0xff]), "0001abff");
        assert_eq!(mib(512), "512 B");
        assert_eq!(mib(35 * (1 << 20) + (1 << 19)), "35.5 MiB");
    }
}
