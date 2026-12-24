//! Benchmarks against the speed targets of the product requirements.
//!
//! The subgames are those of the module `reference` of this crate: the
//! reference game of the targets, and the subgames with the default tree
//! that were measured before it. The command `reisko bench` runs the same
//! subgames. `docs/BENCHMARKS.md` states the results and the hardware.

#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use reisko_cfr::Discount;
use reisko_postflop::reference::ReferenceSubgame;
use reisko_postflop::{SolveOptions, Solver, Storage, Subgame};

/// The targets of a solve that are measured: 0.3 percent of the pot for
/// stored data and 0.5 percent for live solves.
const TARGETS: [(&str, f64); 2] = [("0.3", 0.003), ("0.5", 0.005)];

/// Times whole solves of a subgame on one thread, to each target.
fn bench_solves(c: &mut Criterion, group: &str, subgame: &Subgame) {
    let mut group = c.benchmark_group(group);
    group.sample_size(10);
    for (name, target) in TARGETS {
        let options = SolveOptions::new().with_target(target);
        group.bench_function(format!("solve_to_{name}_percent/1_thread"), |b| {
            b.iter_batched(
                || Solver::new(subgame.clone(), Discount::dcfr()),
                |mut solver| black_box(solver.solve(&options)),
                BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

/// Times one iteration of a subgame on a number of threads. With one
/// thread, one check of the exploitability is timed too, on the solver that
/// ran the iterations.
fn bench_iteration(c: &mut Criterion, group: &str, kind: &str, subgame: Subgame, threads: usize) {
    let mut group = c.benchmark_group(group);
    group.sample_size(10);
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
    let plural = if threads == 1 { "" } else { "s" };
    group.bench_function(format!("1_iteration{kind}/{threads}_thread{plural}"), |b| {
        b.iter(|| {
            solver.run(1);
            black_box(solver.iterations())
        });
    });
    if threads == 1 {
        group.bench_function(format!("exploitability{kind}/1_thread"), |b| {
            b.iter(|| black_box(solver.exploitability()));
        });
    }
    group.finish();
}

/// The river of the reference game: the reference tree with one raise. The
/// target is a solve in under a second on one core.
fn bench_reference_river(c: &mut Criterion) {
    let Ok(subgame) = ReferenceSubgame::River.subgame() else {
        return;
    };
    bench_solves(c, "targets/reference_river", &subgame);
}

/// The turn of the reference game: the reference tree with the pot, the
/// chips behind and the ranges after a bet and a call on the flop. One
/// iteration is timed on one thread and on four, and on one thread with
/// compact storage.
fn bench_reference_turn(c: &mut Criterion) {
    let Ok(subgame) = ReferenceSubgame::Turn.subgame() else {
        return;
    };
    let group = "targets/reference_turn";
    for threads in [1, 4] {
        bench_iteration(c, group, "", subgame.clone(), threads);
    }
    let compact = subgame.with_storage(Storage::Compact);
    bench_iteration(c, group, "_compact", compact, 1);
}

/// The river subgame with the default tree: two bet sizes, two raise sizes,
/// an all-in and up to three raises.
fn bench_river(c: &mut Criterion) {
    let Ok(subgame) = ReferenceSubgame::DefaultTreeRiver.subgame() else {
        return;
    };
    bench_solves(c, "targets/river", &subgame);
}

/// The turn subgame with the default tree, the pot and the ranges of the
/// flop.
fn bench_turn(c: &mut Criterion) {
    let Ok(subgame) = ReferenceSubgame::DefaultTreeTurn.subgame() else {
        return;
    };
    bench_iteration(c, "targets/turn", "", subgame, 1);
}

/// The flop of the reference game without raises: two bet sizes and an
/// all-in, and the big blind checks first. The flop with the reference tree
/// is not here: with one raise per street it needs about 15 GB.
fn bench_reference_flop(c: &mut Criterion) {
    let Ok(subgame) = ReferenceSubgame::FlopWithoutRaises.subgame() else {
        return;
    };
    bench_iteration(c, "targets/reference_flop_no_raises", "", subgame, 4);
}

/// The flop subgame with the default tree without raises. The big blind
/// can bet first.
fn bench_flop(c: &mut Criterion) {
    let Ok(subgame) = ReferenceSubgame::DefaultTreeFlop.subgame() else {
        return;
    };
    bench_iteration(c, "targets/flop", "", subgame, 4);
}

criterion_group!(
    benches,
    bench_reference_river,
    bench_reference_turn,
    bench_reference_flop,
    bench_river,
    bench_turn,
    bench_flop
);
criterion_main!(benches);
