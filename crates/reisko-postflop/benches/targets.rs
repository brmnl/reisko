//! Benchmarks against the speed targets of the product requirements.
//!
//! All three subgames are a single-raised pot between the button and the big
//! blind at 100 big blinds: a pot of 550 chips and 9,750 chips behind, with
//! a big blind of 100 chips. `docs/BENCHMARKS.md` states the results and the
//! hardware.

#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::{SolveOptions, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetTree, Street, TreeConfig};

/// The range of the big blind after a call of a button raise: 436 hands on
/// a flop of three ranks that the range does not hold.
const BIG_BLIND: &str = "22-99, A2s-A9s, K2s+, Q5s+, J7s+, T7s+, 96s+, 85s+, 75s+, 64s+, 54s, \
                         A2o-AJo, K8o+, Q9o+, J9o+, T9o, 98o";

/// The range of a button raise.
const BUTTON: &str = "22+, A2s+, K2s+, Q4s+, J6s+, T6s+, 96s+, 85s+, 75s+, 64s+, 53s+, A2o+, \
                      K8o+, Q9o+, J9o+, T8o+, 98o";

const POT: u32 = 550;
const STACK: u32 = 9_750;

fn range(notation: &str) -> Vec<WeightedHand> {
    notation
        .parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

/// The big blind against the button on a board, with a tree.
fn spot(cards: &str, config: &TreeConfig) -> Option<Subgame> {
    let board = Card::parse_list(cards).ok()?;
    let tree = BetTree::build(config).ok()?;
    Subgame::new(&board, &range(BIG_BLIND), &range(BUTTON), tree).ok()
}

/// A river subgame with the default tree: two bet sizes, two raise sizes,
/// an all-in and up to three raises. The target is a solve in under a
/// second on one core.
fn bench_river(c: &mut Criterion) {
    let Some(subgame) = spot(
        "Ks 7d 4c 3h 2s",
        &TreeConfig::new(Street::River, POT, STACK),
    ) else {
        return;
    };
    let mut group = c.benchmark_group("targets/river");
    group.sample_size(10);
    group.bench_function("solve_to_0.3_percent/1_thread", |b| {
        b.iter_batched(
            || Solver::new(subgame.clone(), Discount::dcfr()),
            |mut solver| black_box(solver.solve(&SolveOptions::new())),
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

/// A turn subgame with the default tree. The target is a solve in 1 to 5
/// seconds on one core within 512 MB.
fn bench_turn(c: &mut Criterion) {
    let Some(subgame) = spot("Ks 7d 4c 3h", &TreeConfig::new(Street::Turn, POT, STACK)) else {
        return;
    };
    let mut group = c.benchmark_group("targets/turn");
    group.sample_size(10);
    let mut solver = Solver::new(subgame, Discount::dcfr());
    group.bench_function("1_iteration/1_thread", |b| {
        b.iter(|| {
            solver.run(1);
            black_box(solver.iterations())
        });
    });
    group.bench_function("exploitability/1_thread", |b| {
        b.iter(|| black_box(solver.exploitability()));
    });
    group.finish();
}

/// A flop subgame with two bet sizes and an all-in, without raises. The
/// default tree with raises needs more memory than the target allows. The
/// target is a solve in about a minute on 4 to 8 cores within 2 GB.
fn bench_flop(c: &mut Criterion) {
    let config = TreeConfig::new(Street::Flop, POT, STACK).with_max_raises(0);
    let Some(subgame) = spot("Ks 7d 4c", &config) else {
        return;
    };
    let mut group = c.benchmark_group("targets/flop");
    group.sample_size(10);
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(4);
    group.bench_function("1_iteration/4_threads", |b| {
        b.iter(|| {
            solver.run(1);
            black_box(solver.iterations())
        });
    });
    group.finish();
}

criterion_group!(benches, bench_river, bench_turn, bench_flop);
criterion_main!(benches);
