//! Fuzz target for the range notation parser.
//!
//! Parsing must never panic. Whatever parses must stay within the 1,326
//! possible hands, and its canonical notation must parse back to the same
//! hands and weights.

#![no_main]

use libfuzzer_sys::fuzz_target;
use reisko_ranges::{HandClass, HandRange};

fuzz_target!(|text: &str| {
    let _ = text.parse::<HandClass>();

    let Ok(range) = text.parse::<HandRange>() else {
        return;
    };
    assert!(range.len() <= 1326);
    assert_eq!(range.combos().len(), range.weights().len());

    let notation = range.to_string();
    if range.is_empty() {
        return;
    }
    let parsed: HandRange = notation
        .parse()
        .expect("the canonical notation of a range must parse");
    // Weights are written with four decimals, so hands whose weight rounds to
    // zero drop out and the other weights agree to that precision.
    for (combo, weight) in parsed.iter() {
        assert!((range.weight(combo) - weight).abs() < 1e-4);
    }
    for (combo, weight) in range.iter() {
        if weight >= 1e-4 {
            assert!((parsed.weight(combo) - weight).abs() < 1e-4);
        }
    }
});
