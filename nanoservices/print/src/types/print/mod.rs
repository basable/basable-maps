//! Processing-object type `print` (key 1, `prt_…`) of
//! nanoservice `print`: the declaration, the adapter, the reconciler
//! and its worker.

mod adapter;
mod reconciler;
#[path = "type.rs"]
mod type_decl;

pub use adapter::Adapter;
pub use reconciler::{Reconciler, object_key, policy, worker, worker_with};
pub use type_decl::{PUBLIC_ID_PREFIX, Spec, Status, TYPE_KEY, decl, phase};

/// The typed store of this type over the nanoservice's pool.
pub type Store =
    basable_processingobject::TypedStore<Spec, Status, basable_processingobject::Postgres<Adapter>>;
