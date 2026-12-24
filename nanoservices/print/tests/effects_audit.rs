//! The audit index: one `audit!` per adapter in effects.rs, against the
//! simulator. Green on day one; the first thing a real provider must keep
//! green. Ack-loss probes are mandatory for irreversible adapters.

use std::sync::Arc;

use basable_effecttest::{Harness, audit};
use print::effects::*;
use print::simulator::{Fault, Simulator};

audit!(put_print, || async {
    let sim = Arc::new(Simulator::new());
    let calls = Calls::new(sim.clone());
    let landed = sim.clone();
    let definitive = sim.clone();
    let ambiguity = sim.clone();
    Harness::new(
        calls.put_print.clone(),
        || PutPrintArgs {
            key: "prints/prt_audit.png".into(),
            png: bytes::Bytes::from_static(b"\x89PNG"),
        },
        move || {
            let sim = landed.clone();
            async move { sim.landed_count("put_print") }
        },
        move || {
            let sim = definitive.clone();
            async move { sim.inject("put_print", Fault::Refused, 1) }
        },
    )
    .inject_ambiguity(move || {
        let sim = ambiguity.clone();
        async move { sim.inject("put_print", Fault::AckLoss, 1) }
    })
    // A convergent effect with no intent scope in its args: the only
    // possible late call is a duplicate.
    .advance_intent(|a| a)
});

audit!(delete_print, || async {
    let sim = Arc::new(Simulator::new());
    let calls = Calls::new(sim.clone());
    let landed = sim.clone();
    let definitive = sim.clone();
    let ambiguity = sim.clone();
    Harness::new(
        calls.delete_print.clone(),
        || DeletePrintArgs {
            key: "prints/prt_audit.png".into(),
        },
        move || {
            let sim = landed.clone();
            async move { sim.landed_count("delete_print") }
        },
        move || {
            let sim = definitive.clone();
            async move { sim.inject("delete_print", Fault::Refused, 1) }
        },
    )
    .inject_ambiguity(move || {
        let sim = ambiguity.clone();
        async move { sim.inject("delete_print", Fault::AckLoss, 1) }
    })
    // A convergent effect with no intent scope in its args: the only
    // possible late call is a duplicate.
    .advance_intent(|a| a)
});
