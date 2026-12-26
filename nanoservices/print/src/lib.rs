//! `print`: Drives a print from its request to a PNG in the public bucket, and takes it down when it expires.
//!
//! Read `AGENTS.md` in this directory and `docs/DIRECTIVE.md` before editing.
//! What this nanoservice owns is what it is: 1 processing-object
//! type(s), 0 plain table(s), 2 external call(s).
//!
//! A print is a picture too large to answer in a response. Its request is
//! its identity: the same look, view, paper and markers are the same
//! print, so asking twice costs one drawing. `render` draws it; this
//! nanoservice owns its lifecycle and its file.

use std::time::Duration;

use basable_db::{NanoPool, Nanoservice, Stateful};

pub mod effects;
pub mod handlers;
mod picture;
pub mod provider;
pub mod simulator;
pub mod types;
pub mod worker;

/// The schema marker: this nanoservice owns `nano_print` and gets a
/// pool bound to it (`SET ROLE nano_print`). A cross-schema query
/// from that pool is a Postgres permission error.
pub struct Schema;
impl Nanoservice for Schema {
    const NAME: &'static str = "print";
}
impl Stateful for Schema {}

/// What a deployment decides about prints. The same on every replica.
#[derive(Debug, Clone)]
pub struct Settings {
    /// How long a print's file is kept (`PRINT_RETENTION_HOURS`): long
    /// enough to fetch it and send it to a printer, short enough that
    /// nobody's map of where they live stays around.
    pub retention: Duration,
    /// The most pixels a print may have (`PRINT_MAX_PIXELS`), the same
    /// number `render` holds itself to: a request over it is refused when
    /// it is made, not after it has waited its turn.
    pub max_pixels: u64,
    /// The public address of the bucket, which a done print's address
    /// starts with: `S3_PUBLIC_URL` as the platform names the bucket, or
    /// the bucket's own name where `MAPS_URL_FOR_HOST` gives one for the
    /// host this environment answers at (`PUBLIC_BASE_URL`).
    pub public_url: String,
}

/// The bucket's public address for the host the app answers at. `named` is
/// `MAPS_URL_FOR_HOST`: `host=address` pairs, several by a comma, naming a
/// bucket that has an address of its own (one that reaches it without the
/// platform's gateway). A host it does not name gets `bucket`, the
/// platform's name for the bucket, so preview needs no entry.
pub fn public_address(base_url: &str, named: &str, bucket: &str) -> String {
    let host = base_url.split_once("://").map_or(base_url, |(_, rest)| rest);
    let host = host.split(['/', ':']).next().unwrap_or_default();
    named
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, address)| !host.is_empty() && name.trim().eq_ignore_ascii_case(host) && !address.trim().is_empty())
        .map_or(bucket, |(_, address)| address)
        .trim()
        .trim_end_matches('/')
        .to_owned()
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { retention: Duration::from_secs(7 * 24 * 3600), max_pixels: 160_000_000, public_url: String::new() }
    }
}

impl Settings {
    pub fn from_env() -> Settings {
        let d = Settings::default();
        let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok()).filter(|v| *v > 0);
        Settings {
            retention: number("PRINT_RETENTION_HOURS").map(|h| Duration::from_secs(h * 3600)).unwrap_or(d.retention),
            max_pixels: number("PRINT_MAX_PIXELS").unwrap_or(d.max_pixels),
            public_url: public_address(
                &std::env::var("PUBLIC_BASE_URL").unwrap_or_default(),
                &std::env::var("MAPS_URL_FOR_HOST").unwrap_or_default(),
                &std::env::var("S3_PUBLIC_URL").unwrap_or_default(),
            ),
        }
    }
}

/// The component. One value per process, shared by every handler and worker
/// (`&self` everywhere; in-memory state, if any, behind `std::sync::Mutex`
/// or atomics and never held across an `.await`).
pub struct Print {
    pub(crate) pool: NanoPool<Schema>,
    pub(crate) calls: effects::Calls,
    pub(crate) print_store: types::print::Store,
    pub(crate) settings: Settings,
}

impl Print {
    /// Builds the component. Called once from `app/src/main.rs`.
    /// Binding a type's store checks its migration ran; a missing one is a
    /// boot failure, which is the right time to find out.
    pub async fn new(_app: &basable_app::App, pool: NanoPool<Schema>) -> Self {
        // Production wires the bucket; tests wire the simulator.
        Print::with(pool, effects::Calls::from_env(), Settings::from_env()).await
    }

    /// The component over the given adapters and settings.
    pub async fn with(pool: NanoPool<Schema>, calls: effects::Calls, settings: Settings) -> Self {
        Self {
            pool: pool.clone(),
            calls,
            print_store: types::print::Store::bind(&pool, types::print::decl()).await.expect("print: bind type print (the migration must have run)"),
            settings,
        }
    }

    /// The store of the `print` type, for a test that drives it.
    pub fn print_store(&self) -> &types::print::Store {
        &self.print_store
    }
}

impl<R> basable_app::Component<R> for Print
where
    R: interfaces::PrintRoutes + Send + Sync + 'static,
{
    /// Every loop this nanoservice runs: a worker per processing-object
    /// type, then its schedules. The app starts every component's loops
    /// (`app/src/main.rs`: `.components(router)`) and joins them on
    /// shutdown, so a type or a schedule this nanoservice gains is added
    /// here and nowhere else.
    fn loops(&'static self, router: &'static R) -> basable_app::Loops {
        let sender = interfaces::PrintSender::new(router);
        basable_app::Loops::new()
            .worker(types::print::worker(router, self))
            .ticker(basable_app::Ticker::new("sweep_expired", std::time::Duration::from_secs(3600), move |ctx| Box::pin(self.tick_sweep_expired(ctx, sender))))
    }
}

#[cfg(test)]
mod tests {
    use super::public_address;

    const NAMED: &str = "maps.basable.com=https://tiles.maps.basable.com/";
    const BUCKET: &str = "https://one-two-three.public.s3.live.basable.com/";

    #[test]
    fn a_named_host_reads_the_buckets_own_address() {
        assert_eq!(public_address("https://maps.basable.com", NAMED, BUCKET), "https://tiles.maps.basable.com");
        assert_eq!(public_address("https://Maps.Basable.com:443/api/", NAMED, BUCKET), "https://tiles.maps.basable.com");
        assert_eq!(public_address("https://b.example", "a.example=https://x.example, b.example = https://y.example", BUCKET), "https://y.example");
    }

    #[test]
    fn any_other_host_keeps_the_platforms_name_for_the_bucket() {
        let bucket = "https://one-two-three.public.s3.live.basable.com";
        assert_eq!(public_address("https://one-two-three.live.basable.com", NAMED, BUCKET), bucket);
        assert_eq!(public_address("https://one-two-three.preview.basable.com", NAMED, BUCKET), bucket);
        assert_eq!(public_address("https://maps.basable.com", "", BUCKET), bucket);
        assert_eq!(public_address("https://maps.basable.com", "maps.basable.com=", BUCKET), bucket);
        assert_eq!(public_address("", "=https://x.example", BUCKET), bucket);
    }
}
