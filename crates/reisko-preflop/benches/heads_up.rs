//! Benchmarks of the heads-up preflop solver.

#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_preflop::{PreflopConfig, PreflopTree, SolveOptions, solve_heads_up};
use reisko_values::EquityModel;

/// Two players with 100 big blinds and the default raise sizes.
fn tree() -> Option<PreflopTree> {
    PreflopTree::build(&PreflopConfig::new(2, 10_000, 50, 100).ok()?).ok()
}

fn bench_heads_up(c: &mut Criterion) {
    let Some(tree) = tree() else {
        return;
    };
    let model = EquityModel::new();
    let mut group = c.benchmark_group("preflop/heads_up_100bb");
    group.sample_size(10);
    group.bench_function("solve_to_0.001_bb", |b| {
        b.iter(|| {
            black_box(
                solve_heads_up(&tree, &model, &SolveOptions::new())
                    .map(|solution| solution.iterations()),
            )
        });
    });
    let fixed = SolveOptions::new()
        .with_target(0.0)
        .with_max_iterations(100);
    group.bench_function("100_iterations", |b| {
        b.iter(|| {
            black_box(solve_heads_up(&tree, &model, &fixed).map(|solution| solution.iterations()))
        });
    });
    group.finish();
}

criterion_group!(benches, bench_heads_up);
criterion_main!(benches);
