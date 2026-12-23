//! Benchmarks for the Independent Chip Model.
//!
//! Run with `cargo bench -p reisko-pushfold`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_pushfold::icm;

/// Nine stacks in big blinds, all different.
const STACKS: [f64; 9] = [42.0, 35.5, 28.0, 21.0, 17.5, 12.0, 9.0, 6.5, 3.0];

/// Nine payouts in percent of the prize pool.
const PAYOUTS: [f64; 9] = [30.0, 20.0, 14.0, 10.0, 8.0, 6.0, 5.0, 4.0, 3.0];

fn bench_icm(c: &mut Criterion) {
    let mut group = c.benchmark_group("icm");

    // Every place is paid. This is the most work for a number of players.
    for players in [2, 3, 6, 9] {
        let stacks = &STACKS[..players];
        let payouts = &PAYOUTS[..players];
        assert!(icm(stacks, payouts).is_ok());
        group.bench_function(format!("{players}_players/all_paid"), |b| {
            b.iter(|| icm(black_box(stacks), black_box(payouts)));
        });
    }

    // Nine players and three paid places, as at a final table.
    let payouts = [50.0, 30.0, 20.0];
    assert!(icm(&STACKS, &payouts).is_ok());
    group.bench_function("9_players/3_paid", |b| {
        b.iter(|| icm(black_box(&STACKS), black_box(&payouts)));
    });

    group.finish();
}

criterion_group!(benches, bench_icm);
criterion_main!(benches);
