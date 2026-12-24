//! The audit index: one `audit!` per adapter in effects.rs, against the
//! simulator. Green on day one; the first thing a real provider must keep
//! green. Ack-loss probes are mandatory for irreversible adapters.

use std::sync::Arc;

use basable_effecttest::{Harness, audit};
use render::effects::*;
use render::simulator::{Fault, Simulator};

audit!(read_range, || async {
    let sim = Arc::new(Simulator::new());
    let calls = Calls::new(sim.clone());
    let landed = sim.clone();
    let definitive = sim.clone();
    let ambiguity = sim.clone();
    Harness::new(
        calls.read_range.clone(),
        || ReadRangeArgs {
            object: "tiles/20261223/world.pmtiles".into(),
            offset: 0,
            length: Some(16_384),
        },
        move || {
            let sim = landed.clone();
            async move { sim.landed_count("read_range") }
        },
        move || {
            let sim = definitive.clone();
            async move { sim.inject("read_range", Fault::Refused, 1) }
        },
    )
    .inject_ambiguity(move || {
        let sim = ambiguity.clone();
        async move { sim.inject("read_range", Fault::AckLoss, 1) }
    })
    // A convergent effect with no intent scope in its args: the only
    // possible late call is a duplicate.
    .advance_intent(|a| a)
});
