//! Benchmarks for river subgames.
//!
//! Run with `cargo bench -p reisko-postflop`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::{Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetTree, Street, TreeConfig};

fn range(notation: &str) -> Vec<WeightedHand> {
    notation
        .parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

/// A river subgame with every hand in both ranges, a pot of 1,000 chips,
/// 2,000 chips behind and the default tree.
fn full_ranges() -> Option<Subgame> {
    let board = Card::parse_list("Ks 7d 4c 3h 2s").ok()?;
    let tree = BetTree::build(&TreeConfig::new(Street::River, 1_000, 2_000)).ok()?;
    Subgame::new(&board, &range("random"), &range("random"), tree).ok()
}

fn bench_river(c: &mut Criterion) {
    let Some(subgame) = full_ranges() else {
        return;
    };
    let mut group = c.benchmark_group("river/full_ranges");
    group.sample_size(10);

    group.bench_function("10_iterations", |b| {
        b.iter(|| {
            let mut solver = Solver::new(subgame.clone(), Discount::dcfr());
            solver.run(10);
            black_box(solver.iterations())
        });
    });

    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(10);
    group.bench_function("exploitability", |b| {
        b.iter(|| black_box(solver.exploitability()));
    });

    group.finish();
}

criterion_group!(benches, bench_river);
criterion_main!(benches);
