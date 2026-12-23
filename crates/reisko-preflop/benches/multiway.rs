//! Benchmarks of the multiway preflop solver.

#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_preflop::{MultiwayOptions, PreflopConfig, PreflopTree, solve_multiway};
use reisko_values::EquityModel;

/// A table with 100 big blinds per player and the default raise sizes,
/// without the all-in as an option at every decision.
fn tree(players: usize) -> Option<PreflopTree> {
    let config = PreflopConfig::new(players, 10_000, 50, 100)
        .ok()?
        .with_all_in(false);
    PreflopTree::build(&config).ok()
}

fn bench_multiway(c: &mut Criterion) {
    let model = EquityModel::new();
    let mut group = c.benchmark_group("preflop/multiway_100bb");
    group.sample_size(10);
    // A few iterations and one evaluation on a small sample: 2,000 deals
    // for three players, 500 deals for six, with one and with four threads.
    for (players, deals, iterations, threads) in [(3, 2_000, 10, 1), (6, 500, 5, 1), (6, 500, 5, 4)]
    {
        let Some(tree) = tree(players) else {
            continue;
        };
        let options = MultiwayOptions::new()
            .with_deals(deals)
            .with_target(0.0)
            .with_max_iterations(iterations)
            .with_threads(threads);
        group.bench_function(
            format!("{players}_players_{iterations}_iterations_{threads}_threads"),
            |b| {
                b.iter(|| {
                    black_box(
                        solve_multiway(&tree, &model, &options)
                            .map(|solution| solution.iterations()),
                    )
                });
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_multiway);
criterion_main!(benches);
