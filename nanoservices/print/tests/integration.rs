//! Integration tests on the testkit: a database per test with every
//! migration applied. Skipped without TEST_DATABASE_URL. The nanoservice
//! runs as it does in the app: its handlers, its worker and its sweep,
//! over the bucket's simulator, with a stand-in for `render` on the other
//! side of the one message it sends.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use basable_core::{AppError, Code, Ctx};
use basable_processingobject::{Backoff, WorkerConfig};
use basable_testkit::TestDb;
use interfaces::{PrintHandler, PrintSender, source};
use print::effects::Calls;
use print::simulator::{Fault, Simulator};
use print::types::print::{object_key, phase, worker_with};
use print::{Print, Schema, Settings};

#[tokio::test]
async fn migrations_apply_and_schema_exists() {
    let Some(db) = TestDb::from_env().await else { return };
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = 'nano_print')").fetch_one(db.migrator()).await.unwrap();
    assert!(exists, "schema nano_print must exist after the migrations");
    db.finish().await;
}

/// `render`, for these tests: it answers a picture with bytes that say
/// what was asked, or with the error it was told to give next.
#[derive(Default)]
struct Renderer {
    asked: Mutex<Vec<messages::Picture>>,
    refuse: Mutex<Vec<AppError>>,
}

impl basable_messenger::Route<messages::RenderPrintRequest, Result<messages::RenderedPrint, AppError>, source::Print, Ctx> for Renderer {
    async fn route<'a>(&'a self, _ctx: &'a Ctx, msg: messages::RenderPrintRequest) -> Result<messages::RenderedPrint, AppError> {
        if let Some(e) = self.refuse.lock().unwrap().pop() {
            return Err(e);
        }
        let (width, height) = ((msg.picture.width * msg.picture.ratio).round() as u32, (msg.picture.height * msg.picture.ratio).round() as u32);
        self.asked.lock().unwrap().push(msg.picture);
        Ok(messages::RenderedPrint { png: format!("PNG {width}x{height}").into_bytes(), width, height, build: "20261223".into() })
    }
}

struct World {
    db: TestDb,
    print: &'static Print,
    renderer: &'static Renderer,
    bucket: Arc<Simulator>,
}

impl World {
    async fn new(retention: Duration) -> Option<World> {
        let db = TestDb::from_env().await?;
        let bucket = Arc::new(Simulator::new());
        let settings = Settings { retention, max_pixels: 40_000_000, public_url: "https://maps.example".into() };
        // The app leaks its components once per process; a test, once per test.
        let print: &'static Print = Box::leak(Box::new(Print::with(db.nano_pool::<Schema>().await, Calls::new(Arc::clone(&bucket)), settings).await));
        let renderer: &'static Renderer = Box::leak(Box::new(Renderer::default()));
        Some(World { db, print, renderer, bucket })
    }

    fn sender(&self) -> PrintSender<'static, Renderer> {
        PrintSender::new(self.renderer)
    }

    /// The worker, with a policy that makes a test's seconds count.
    fn work(&self) -> Worker {
        let policy = WorkerConfig {
            backoff: Backoff { base: Duration::from_millis(20), max: Duration::from_millis(200) },
            poll_interval: Duration::from_millis(50),
            max_attempts: 4,
            ..print::types::print::policy()
        };
        let ctx = Ctx::background().child();
        let task = tokio::spawn(worker_with(self.renderer, self.print, policy).run(ctx.clone()));
        Worker { ctx, task }
    }

    async fn create(&self, request: messages::CreatePrintRequest) -> Result<messages::Print, AppError> {
        self.print.handle_create_print_request(&Ctx::background(), request, self.sender()).await
    }

    async fn get(&self, id: &str) -> Result<messages::Print, AppError> {
        self.print.handle_get_print_request(&Ctx::background(), messages::GetPrintRequest { id: id.to_owned() }, self.sender()).await
    }

    /// Asks until the print says what is waited for, or gives up.
    async fn until(&self, id: &str, what: impl Fn(&Result<messages::Print, AppError>) -> bool) -> Result<messages::Print, AppError> {
        for _ in 0..400 {
            let print = self.get(id).await;
            if what(&print) {
                return print;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the print never got there: {:?}", self.get(id).await.map(|p| (p.phase, p.failure)));
    }
}

struct Worker {
    ctx: Ctx,
    task: tokio::task::JoinHandle<()>,
}

impl Worker {
    async fn stop(self) {
        self.ctx.cancel();
        let _ = self.task.await;
    }
}

/// An A3 of Amsterdam at 300 dots per inch.
fn a3() -> messages::CreatePrintRequest {
    messages::CreatePrintRequest {
        look: serde_json::json!({ "preset": "dark" }),
        lon: 4.9,
        lat: 52.37,
        zoom: 13.0,
        width_mm: 297.0,
        height_mm: 420.0,
        dpi: 300.0,
        scale: 1.0,
        markers: vec![messages::Marker { lon: 4.9, lat: 52.37, color: None, icon: None, label: Some("Dam".into()) }],
        attribution: true,
    }
}

#[tokio::test]
async fn a_print_is_drawn_written_and_reported_with_its_address() {
    let Some(w) = World::new(Duration::from_secs(7 * 24 * 3600)).await else { return };
    let created = w.create(a3()).await.unwrap();
    assert!(created.id.starts_with("prt_"), "{}", created.id);
    assert_eq!(created.phase, phase::RENDERING);
    assert_eq!(created.url, None);
    assert_eq!((created.expires_at - created.created_at).num_days(), 7);

    let worker = w.work();
    let done = w.until(&created.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::DONE)).await.unwrap();
    worker.stop().await;

    let key = object_key(&created.id);
    assert_eq!(done.url.as_deref(), Some(format!("https://maps.example/{key}").as_str()));
    assert_eq!((done.width_px, done.height_px), (Some(3508), Some(4961)));
    assert_eq!(done.bytes, Some(13));
    assert_eq!(done.failure, None);
    assert_eq!(w.bucket.object(&key).as_deref(), Some(&b"PNG 3508x4961"[..]));
    // The renderer was asked for the paper's picture: 297 mm at 96 CSS
    // pixels an inch, 3.125 device pixels each, with the marker.
    let asked = w.renderer.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!((asked[0].width - 297.0 / 25.4 * 96.0).abs() < 1e-9);
    assert_eq!((asked[0].ratio, asked[0].dpi, asked[0].markers.len()), (3.125, Some(300.0), 1));
    w.db.finish().await;
}

#[tokio::test]
async fn the_same_request_is_the_same_print_and_is_drawn_once() {
    let Some(w) = World::new(Duration::from_secs(3600)).await else { return };
    let first = w.create(a3()).await.unwrap();
    let again = w.create(a3()).await.unwrap();
    assert_eq!(first.id, again.id);
    let other = w.create(messages::CreatePrintRequest { zoom: 14.0, ..a3() }).await.unwrap();
    assert_ne!(first.id, other.id);

    let worker = w.work();
    w.until(&first.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::DONE)).await.unwrap();
    w.until(&other.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::DONE)).await.unwrap();
    // Asked once more after it is done: the print that is there, at once.
    let third = w.create(a3()).await.unwrap();
    assert_eq!((third.id.as_str(), third.phase.as_str()), (first.id.as_str(), phase::DONE));
    worker.stop().await;
    assert_eq!(w.renderer.asked.lock().unwrap().len(), 2);
    assert_eq!(w.bucket.objects(), 2);
    w.db.finish().await;
}

#[tokio::test]
async fn a_request_that_cannot_be_a_print_is_refused_when_it_is_made() {
    let Some(w) = World::new(Duration::from_secs(3600)).await else { return };
    // A0 at 600 dots per inch is over this world's forty million pixels.
    let e = w.create(messages::CreatePrintRequest { width_mm: 841.0, height_mm: 1189.0, dpi: 600.0, ..a3() }).await.unwrap_err();
    assert_eq!(e.code(), Code::InvalidArgument);
    assert!(e.message().contains("more than the 40000000"), "{}", e.message());
    let e = w.create(messages::CreatePrintRequest { look: serde_json::json!({ "preset": "neon" }), ..a3() }).await.unwrap_err();
    assert_eq!(e.code(), Code::InvalidArgument);
    assert_eq!(w.get("not an id").await.unwrap_err().code(), Code::InvalidArgument);
    assert_eq!(w.get("ord_7N42dgm5tFLK9N8MT7fHC7").await.unwrap_err().code(), Code::InvalidArgument);
    assert_eq!(w.get("prt_7N42dgm5tFLK9N8MT7fHC7").await.unwrap_err().code(), Code::NotFound);
    w.db.finish().await;
}

#[tokio::test]
async fn a_busy_renderer_and_a_lost_answer_are_tried_again() {
    let Some(w) = World::new(Duration::from_secs(3600)).await else { return };
    // The renderer is busy once, and the bucket's answer to the first
    // write is lost after the write landed.
    w.renderer.refuse.lock().unwrap().push(AppError::resource_exhausted("the renderer is busy"));
    w.bucket.inject("put_print", Fault::AckLoss, 1);
    let created = w.create(a3()).await.unwrap();
    let worker = w.work();
    let done = w.until(&created.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::DONE)).await.unwrap();
    worker.stop().await;
    assert!(done.url.is_some());
    // Drawn twice (the first drawing's write was not known to have
    // landed), one file.
    assert_eq!(w.renderer.asked.lock().unwrap().len(), 2);
    assert_eq!(w.bucket.objects(), 1);
    w.db.finish().await;
}

#[tokio::test]
async fn a_print_the_renderer_refuses_fails_and_says_why() {
    let Some(w) = World::new(Duration::from_secs(3600)).await else { return };
    w.renderer.refuse.lock().unwrap().push(AppError::invalid_argument("the view needs 900 tiles, more than the 400 one picture may"));
    let created = w.create(a3()).await.unwrap();
    let worker = w.work();
    let failed = w.until(&created.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::FAILED)).await.unwrap();
    assert_eq!(failed.failure.as_deref(), Some("the view needs 900 tiles, more than the 400 one picture may"));
    assert_eq!((failed.url, w.bucket.objects()), (None, 0));

    // A renderer that keeps failing for no reason of the request's: the
    // worker gives up after its attempts, and the print says failed too.
    for _ in 0..8 {
        w.renderer.refuse.lock().unwrap().push(AppError::internal("the drawing stopped"));
    }
    let stuck = w.create(messages::CreatePrintRequest { zoom: 12.0, ..a3() }).await.unwrap();
    let failed = w.until(&stuck.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::FAILED)).await.unwrap();
    worker.stop().await;
    assert!(failed.failure.unwrap().contains("the drawing stopped"));
    w.db.finish().await;
}

#[tokio::test]
async fn an_expired_print_is_taken_down_and_leaves_once_its_file_is_gone() {
    // Kept for no time at all: the first sweep finds it expired.
    let Some(w) = World::new(Duration::from_millis(1)).await else { return };
    let created = w.create(a3()).await.unwrap();
    let key = object_key(&created.id);
    let worker = w.work();
    w.until(&created.id, |p| p.as_ref().is_ok_and(|p| p.phase == phase::DONE)).await.unwrap();
    assert!(w.bucket.object(&key).is_some());

    // The bucket loses its answer to the first delete: the print stays
    // until a delete is known to have landed.
    w.bucket.inject("delete_print", Fault::AckLoss, 1);
    assert_eq!(w.print.sweep_expired().await.unwrap(), 1);
    assert_eq!(w.print.sweep_expired().await.unwrap(), 0, "asked for once");
    let gone = w.until(&created.id, |p| p.as_ref().is_err_and(|e| e.code() == Code::NotFound)).await;
    worker.stop().await;
    assert!(gone.is_err());
    assert!(w.bucket.object(&key).is_none());
    assert_eq!(w.bucket.objects(), 0);
    // And the same request is a new print now.
    let again = w.create(a3()).await.unwrap();
    assert_eq!((again.id.as_str(), again.phase.as_str()), (created.id.as_str(), phase::RENDERING));
    w.db.finish().await;
}
