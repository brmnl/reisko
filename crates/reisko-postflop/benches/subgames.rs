//! Benchmarks for river, turn and flop subgames.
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
use reisko_tree::{BetSizes, BetTree, Street, TreeConfig};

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

/// A turn subgame with a strong range against a medium range, a pot of
/// 1,000 chips, 2,000 chips behind, one bet size and one raise.
fn turn_ranges() -> Option<Subgame> {
    let board = Card::parse_list("Ks 7d 4c 3h").ok()?;
    let config = TreeConfig::new(Street::Turn, 1_000, 2_000)
        .with_sizes(&BetSizes::new(&[0.75], &[1.0]))
        .with_max_raises(1);
    let tree = BetTree::build(&config).ok()?;
    Subgame::new(
        &board,
        &range("TT+, AQs+, AKo, KQs, 76s"),
        &range("JJ-66, AJs+, KQ, QJs, JTs, 65s"),
        tree,
    )
    .ok()
}

fn bench_turn(c: &mut Criterion) {
    let Some(subgame) = turn_ranges() else {
        return;
    };
    let mut group = c.benchmark_group("turn/narrow_ranges");
    group.sample_size(10);

    group.bench_function("5_iterations", |b| {
        b.iter(|| {
            let mut solver = Solver::new(subgame.clone(), Discount::dcfr());
            solver.run(5);
            black_box(solver.iterations())
        });
    });

    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(5);
    group.bench_function("exploitability", |b| {
        b.iter(|| black_box(solver.exploitability()));
    });

    group.finish();
}

/// A flop subgame with a strong range against a medium range, a pot of
/// 1,000 chips, 5,000 chips behind, two bet sizes and no raises.
fn flop_ranges() -> Option<Subgame> {
    let board = Card::parse_list("Ks 7d 4c").ok()?;
    let config = TreeConfig::new(Street::Flop, 1_000, 5_000)
        .with_sizes(&BetSizes::new(&[0.33, 0.75], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    let tree = BetTree::build(&config).ok()?;
    Subgame::new(
        &board,
        &range("TT+, AQs+, AKo, KQs, 76s"),
        &range("JJ-66, AJs+, KQ, QJs, JTs, 65s"),
        tree,
    )
    .ok()
}

fn bench_flop(c: &mut Criterion) {
    let Some(subgame) = flop_ranges() else {
        return;
    };
    let mut group = c.benchmark_group("flop/narrow_ranges_two_sizes");
    group.sample_size(10);

    for threads in [1, 4] {
        let mut solver = Solver::new(subgame.clone(), Discount::dcfr()).with_threads(threads);
        group.bench_function(format!("1_iteration/{threads}_threads"), |b| {
            b.iter(|| {
                solver.run(1);
                black_box(solver.iterations())
            });
        });
    }

    group.finish();
}

/// A flop of three spades with ranges that treat all suits alike, a pot of
/// 1,000 chips, 5,000 chips behind, one bet size and no raises.
fn monotone_flop() -> Option<Subgame> {
    let board = Card::parse_list("Ks 7s 4s").ok()?;
    let config = TreeConfig::new(Street::Flop, 1_000, 5_000)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    let tree = BetTree::build(&config).ok()?;
    Subgame::new(
        &board,
        &range("TT+, AQs+, AKo, KQs, 76s"),
        &range("JJ-66, AJs+, KQ, QJs, JTs, 65s"),
        tree,
    )
    .ok()
}

/// One iteration on a monotone flop with and without suit isomorphism.
fn bench_isomorphism(c: &mut Criterion) {
    let Some(subgame) = monotone_flop() else {
        return;
    };
    let mut group = c.benchmark_group("flop/monotone_one_size");
    group.sample_size(10);

    for (name, isomorphism) in [("with_isomorphism", true), ("without_isomorphism", false)] {
        let subgame = subgame.clone().with_isomorphism(isomorphism);
        let mut solver = Solver::new(subgame, Discount::dcfr());
        group.bench_function(format!("1_iteration/{name}"), |b| {
            b.iter(|| {
                solver.run(1);
                black_box(solver.iterations())
            });
        });
    }

    group.finish();
}

/// A flop of three spades with wide ranges that treat all suits alike, a
/// pot of 1,000 chips, 5,000 chips behind, one bet size and no raises.
///
/// With suit isomorphism the 49 turn cards are solved as 23 branches: 10
/// spades with 22 river cards each and 13 cards of another suit with 35
/// each. So the branches differ in size. Without it there are 49 branches
/// with 48 river cards each.
fn wide_monotone_flop() -> Option<Subgame> {
    let board = Card::parse_list("Ks 7s 4s").ok()?;
    let config = TreeConfig::new(Street::Flop, 1_000, 5_000)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    let tree = BetTree::build(&config).ok()?;
    Subgame::new(
        &board,
        &range("22+, A2s+, K9s+, Q9s+, J9s+, T8s+, 97s+, 86s+, 75s+, 65s, ATo+, KJo+"),
        &range("22+, A2s+, K5s+, Q8s+, J8s+, T8s+, 97s+, 86s+, 76s, A8o+, KTo+, QJo"),
        tree,
    )
    .ok()
}

/// One iteration of a flop on one, two and four threads, with and without
/// suit isomorphism. The speedup from one thread to four is the time on
/// one thread divided by the time on four.
fn bench_threads(c: &mut Criterion) {
    let Some(subgame) = wide_monotone_flop() else {
        return;
    };
    let mut group = c.benchmark_group("flop/monotone_wide_ranges");
    group.sample_size(10);

    for (name, isomorphism) in [("with_isomorphism", true), ("without_isomorphism", false)] {
        for threads in [1, 2, 4] {
            let subgame = subgame.clone().with_isomorphism(isomorphism);
            let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
            group.bench_function(format!("1_iteration/{name}/{threads}_threads"), |b| {
                b.iter(|| {
                    solver.run(1);
                    black_box(solver.iterations())
                });
            });
        }
    }

    group.finish();
}

criterion_group!(
    benches,
    bench_river,
    bench_turn,
    bench_flop,
    bench_isomorphism,
    bench_threads
);
criterion_main!(benches);
