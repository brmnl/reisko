//! Benchmarks for the push/fold solver for several players.
//!
//! Run with `cargo bench -p reisko-pushfold --bench multiway`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_pushfold::{MultiwayGame, MultiwayOptions, StackValue};

/// Returns a game with blinds of 0.5 and 1, or `None` if it is invalid.
fn game(stacks: &[f64], stack_value: StackValue) -> Option<MultiwayGame> {
    MultiwayGame::new(stacks, 0.5, 1.0, 0.0, stack_value).ok()
}

fn bench_multiway(c: &mut Criterion) {
    let mut group = c.benchmark_group("multiway");
    group.sample_size(10);
    let options = MultiwayOptions::new();

    // Three seats with the default options: 50,000 deals and a target of one
    // percent of the blinds. The time includes drawing the deals.
    for depth in [5.0, 10.0, 20.0] {
        let Some(game) = game(&[depth; 3], StackValue::Chips) else {
            continue;
        };
        assert!(game.solve(&options).converged());
        group.bench_function(format!("solve/3_seats/chips/{depth}_big_blinds"), |b| {
            b.iter(|| black_box(&game).solve(&options));
        });
    }

    // Three seats with tournament values: three prizes.
    let tournament = StackValue::Icm {
        other_stacks: vec![],
        payouts: vec![50.0, 30.0, 20.0],
    };
    if let Some(game) = game(&[10.0; 3], tournament) {
        assert!(game.solve(&options).converged());
        group.bench_function("solve/3_seats/icm/10_big_blinds", |b| {
            b.iter(|| black_box(&game).solve(&options));
        });
    }

    // The cost of the passes alone: ten iterations and two evaluations on
    // 10,000 deals, for several numbers of seats.
    let fixed = MultiwayOptions::new()
        .with_deals(10_000)
        .with_target(-1.0)
        .with_max_iterations(10);
    for seats in [2, 3, 4, 6] {
        let Some(game) = game(&vec![10.0; seats], StackValue::Chips) else {
            continue;
        };
        group.bench_function(format!("iterations/{seats}_seats/10_on_10000_deals"), |b| {
            b.iter(|| black_box(&game).solve(&fixed));
        });
    }

    group.finish();
}

criterion_group!(benches, bench_multiway);
criterion_main!(benches);
