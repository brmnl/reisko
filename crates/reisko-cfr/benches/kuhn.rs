//! Benchmarks for the CFR solver on Kuhn poker.
//!
//! Run with `cargo bench -p reisko-cfr`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_cfr::games::KuhnPoker;
use reisko_cfr::{Discount, GameTree, Limits, Solver};

fn bench_kuhn(c: &mut Criterion) {
    let mut group = c.benchmark_group("kuhn");

    group.bench_function("build_tree", |b| {
        b.iter(|| GameTree::build(black_box(&KuhnPoker), Limits::new()));
    });

    let Ok(tree) = GameTree::build(&KuhnPoker, Limits::new()) else {
        return;
    };
    for (name, discount) in [
        ("dcfr", Discount::dcfr()),
        ("cfr", Discount::cfr()),
        ("cfr_plus", Discount::cfr_plus()),
    ] {
        group.bench_function(format!("1000_iterations/{name}"), |b| {
            b.iter(|| {
                let mut solver = Solver::new(tree.clone(), discount);
                solver.run(1_000);
                black_box(solver.exploitability())
            });
        });
    }

    let uniform = tree.uniform_strategy();
    group.bench_function("exploitability", |b| {
        b.iter(|| tree.exploitability(black_box(&uniform)));
    });

    group.finish();
}

criterion_group!(benches, bench_kuhn);
criterion_main!(benches);
