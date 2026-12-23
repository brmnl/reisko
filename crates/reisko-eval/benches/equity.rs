//! Benchmarks for equity calculation.
//!
//! Run with `cargo bench -p reisko-eval --bench equity`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_cards::Card;
use reisko_eval::{EquityOptions, WeightedHand, equity};
use reisko_ranges::HandRange;

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

fn range(notation: &str) -> Vec<WeightedHand> {
    notation
        .parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn bench_equity(c: &mut Criterion) {
    let mut group = c.benchmark_group("equity");

    // Exact: two hands on the flop, 990 runouts.
    let hands = [range("AhKh"), range("QcQd")];
    let flop = cards("2h 7h 9c");
    let exact = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    assert!(equity(&hands, &flop, &[], &exact).is_ok());
    group.bench_function("exact/hand_vs_hand_flop", |b| {
        b.iter(|| equity(black_box(&hands), black_box(&flop), &[], &exact));
    });

    // Exact: two ranges on the turn.
    let ranges = [range("QQ+, AK"), range("JJ-99, AQs")];
    let turn = cards("Ks 7d 2c 5h");
    assert!(equity(&ranges, &turn, &[], &exact).is_ok());
    group.bench_function("exact/range_vs_range_turn", |b| {
        b.iter(|| equity(black_box(&ranges), black_box(&turn), &[], &exact));
    });

    // Monte Carlo: two ranges before the flop, 10,000 samples.
    let sampled = EquityOptions::new()
        .with_samples(10_000)
        .with_seed(1)
        .with_exhaustive_limit(0);
    assert!(equity(&ranges, &[], &[], &sampled).is_ok());
    group.bench_function("monte_carlo/range_vs_range_preflop_10k", |b| {
        b.iter(|| equity(black_box(&ranges), &[], &[], &sampled));
    });

    // Monte Carlo: three players, one with any two cards.
    let three = [range("AsAh"), range("KK"), range("random")];
    assert!(equity(&three, &[], &[], &sampled).is_ok());
    group.bench_function("monte_carlo/three_way_preflop_10k", |b| {
        b.iter(|| equity(black_box(&three), &[], &[], &sampled));
    });

    group.finish();
}

criterion_group!(benches, bench_equity);
criterion_main!(benches);
