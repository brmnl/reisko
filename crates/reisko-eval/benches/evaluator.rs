//! Benchmarks for the hand evaluator.
//!
//! Run with `cargo bench -p reisko-eval`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use reisko_cards::{Card, Deck};
use reisko_eval::{evaluate, evaluate_unchecked};

/// The number of hands evaluated per iteration.
const HANDS: u64 = 1_000;

/// Returns reproducible hands of `size` cards, each from a seeded shuffle.
fn hands(size: usize) -> Vec<Vec<Card>> {
    (0..HANDS)
        .map(|seed| Deck::shuffled_seeded(seed).cards()[..size].to_vec())
        .collect()
}

fn bench_evaluator(c: &mut Criterion) {
    let mut group = c.benchmark_group("evaluate");
    group.throughput(Throughput::Elements(HANDS));
    for size in [5, 6, 7] {
        let hands = hands(size);
        group.bench_function(format!("unchecked/{size}_cards"), |b| {
            b.iter(|| {
                for hand in &hands {
                    black_box(evaluate_unchecked(black_box(hand)));
                }
            });
        });
        group.bench_function(format!("checked/{size}_cards"), |b| {
            b.iter(|| {
                for hand in &hands {
                    black_box(evaluate(black_box(hand)).ok());
                }
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_evaluator);
criterion_main!(benches);
