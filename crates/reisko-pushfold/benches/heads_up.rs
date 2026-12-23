//! Benchmarks for the heads-up push/fold solver.
//!
//! Run with `cargo bench -p reisko-pushfold --bench heads_up`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_pushfold::{HeadsUpGame, SolveOptions, StackValue};

/// Returns a game with blinds of 0.5 and 1, or `None` if it is invalid.
fn game(stacks: [f64; 2], stack_value: StackValue) -> Option<HeadsUpGame> {
    HeadsUpGame::new(stacks, 0.5, 1.0, 0.0, stack_value).ok()
}

fn bench_heads_up(c: &mut Criterion) {
    let mut group = c.benchmark_group("heads_up");
    group.sample_size(20);
    let options = SolveOptions::new();

    // Full solves with the default options, in chips.
    for depth in [2.0, 10.0, 25.0] {
        let Some(game) = game([depth, depth], StackValue::Chips) else {
            continue;
        };
        assert!(game.solve(&options).converged());
        group.bench_function(format!("solve/chips/{depth}_big_blinds"), |b| {
            b.iter(|| black_box(&game).solve(&options));
        });
    }

    // A full solve with tournament values: three players and three prizes.
    let tournament = StackValue::Icm {
        other_stacks: vec![10.0],
        payouts: vec![50.0, 30.0, 20.0],
    };
    if let Some(game) = game([10.0, 10.0], tournament) {
        assert!(game.solve(&options).converged());
        group.bench_function("solve/icm/10_big_blinds", |b| {
            b.iter(|| black_box(&game).solve(&options));
        });
    }

    // The cost of the iterations alone: the target is never reached.
    if let Some(game) = game([10.0, 10.0], StackValue::Chips) {
        let fixed = SolveOptions::new()
            .with_target(-1.0)
            .with_max_iterations(1_000);
        group.bench_function("iterations/1000", |b| {
            b.iter(|| black_box(&game).solve(&fixed));
        });
    }

    group.finish();
}

criterion_group!(benches, bench_heads_up);
criterion_main!(benches);
