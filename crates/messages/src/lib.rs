//! The messages nanoservices exchange. Every `message:` named in
//! `routing.yaml` is a struct here — the messenger codegen references them by
//! name, so a missing one is a build error naming it.
//!
//! Rules: a message carries the SENDER's generation when it hands derived
//! state to another nanoservice (the Directive §7); it names things by the
//! caller's seam (a name, never an id the receiver mints); only derived
//! state crosses. Keep them plain data: no methods that reach a database.

#![allow(unused_imports)]

use serde::{Deserialize, Serialize};
use uuid::Uuid;

// basable:messages-modules-begin — the ledger's snapshot types, when a nanoservice owns the ledger
// basable:messages-modules-end

// basable:messages-begin — declare one struct per message in routing.yaml.

/// `CreatePrintRequest` — answered with `Print` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePrintRequest {
    // TODO: the fields.
}

/// `GetPrintRequest` — answered with `Print` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GetPrintRequest {
    // TODO: the fields.
}

/// `RenderPrintRequest` — answered with `RenderedPrint` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderPrintRequest {
    // TODO: the fields.
}

/// `RenderStaticRequest` — answered with `StaticImage` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderStaticRequest {
    // TODO: the fields.
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Print {
    // TODO: the fields.
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderedPrint {
    // TODO: the fields.
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticImage {
    // TODO: the fields.
}
// basable:messages-end
