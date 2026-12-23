//! Benchmarks for the quantization of frequencies and values.
//!
//! Run with `cargo bench -p reisko-store`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use reisko_store::{
    Precision, decode_frequencies, decode_values, encode_frequencies, encode_values,
};

/// The number of two-card hands.
const HANDS: u32 = 1_326;

/// The number of actions of the decision.
const ACTIONS: u32 = 3;

/// Returns the frequencies of all hands: different for every hand, with
/// some actions that are never taken.
fn frequencies() -> Vec<f64> {
    let mut frequencies = Vec::new();
    for hand in 0..HANDS {
        let weights: Vec<f64> = (0..ACTIONS)
            .map(|action| f64::from((hand * 7 + action * 13) % 10))
            .collect();
        let sum: f64 = weights.iter().sum();
        if sum > 0.0 {
            frequencies.extend(weights.iter().map(|weight| weight / sum));
        } else {
            frequencies.extend((0..ACTIONS).map(|action| f64::from(u8::from(action == 0))));
        }
    }
    frequencies
}

/// Returns one value per hand and action, spread over a range of 40.
fn values() -> Vec<f64> {
    (0..HANDS * ACTIONS)
        .map(|index| f64::from(index * 37 % 4_001) / 100.0 - 20.0)
        .collect()
}

fn bench_quantize(c: &mut Criterion) {
    let mut group = c.benchmark_group("quantize");
    group.throughput(Throughput::Elements(u64::from(HANDS)));
    let frequencies = frequencies();
    let values = values();
    let actions = ACTIONS as usize;

    for (precision, name) in [(Precision::Bits8, "8_bits"), (Precision::Bits16, "16_bits")] {
        let Ok(bytes) = encode_frequencies(&frequencies, actions, precision) else {
            continue;
        };
        assert!(decode_frequencies(&bytes, actions, precision).is_ok());
        group.bench_function(format!("frequencies/encode/{name}"), |b| {
            b.iter(|| encode_frequencies(black_box(&frequencies), actions, precision));
        });
        group.bench_function(format!("frequencies/decode/{name}"), |b| {
            b.iter(|| decode_frequencies(black_box(&bytes), actions, precision));
        });

        let Ok(bytes) = encode_values(&values, precision) else {
            continue;
        };
        assert!(decode_values(&bytes, precision).is_ok());
        group.bench_function(format!("values/encode/{name}"), |b| {
            b.iter(|| encode_values(black_box(&values), precision));
        });
        group.bench_function(format!("values/decode/{name}"), |b| {
            b.iter(|| decode_values(black_box(&bytes), precision));
        });
    }
    group.finish();
}

criterion_group!(benches, bench_quantize);
criterion_main!(benches);
