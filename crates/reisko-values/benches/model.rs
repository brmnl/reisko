//! Benchmarks of the equity model: the time for the values of one edge.

#![allow(missing_docs)]

use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_ranges::HandClass;
use reisko_values::{Edge, EquityModel, PositionValues};

/// A range with all hands, and a range that holds about a fifth of the
/// hands: every pair, every suited hand with an ace or a king, and the
/// offsuit hands of two cards from ace to ten.
fn ranges() -> (Vec<f64>, Vec<f64>) {
    let all = vec![1.0; HandClass::COUNT];
    let narrow = HandClass::all()
        .iter()
        .map(|class| {
            let (row, col) = (class.row(), class.col());
            let held = row == col || (row < col && row <= 1) || (row > col && row <= 4);
            if held { 1.0 } else { 0.0 }
        })
        .collect();
    (all, narrow)
}

fn bench_model(c: &mut Criterion) {
    let (all, narrow) = ranges();
    let model = EquityModel::new();
    // The first edge of three or more players in a process also builds
    // the table of the boards. Its time is written once.
    let three = [all.as_slice(); 3];
    if let Ok(edge) = Edge::new(100.0, 0.0, &three) {
        let start = Instant::now();
        black_box(model.values(&edge).map(|values| values.players()).ok());
        let spent = start.elapsed();
        // A benchmark may write to the terminal. A failure to write is
        // not an error of the benchmark.
        let _ = writeln!(
            std::io::stdout(),
            "the first edge of three players, with the table of the boards: {spent:.1?}"
        );
    }

    let mut group = c.benchmark_group("values/equity_model_edge");
    group.sample_size(20);
    for (name, range) in [("all_hands", &all), ("a_fifth_of_the_hands", &narrow)] {
        for players in [2, 3, 4, 6, 9] {
            let ranges = vec![range.as_slice(); players];
            let Ok(edge) = Edge::new(100.0, 0.0, &ranges) else {
                continue;
            };
            group.bench_function(format!("{players}_players_{name}"), |b| {
                b.iter(|| black_box(model.values(&edge).map(|values| values.players())));
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench_model);
criterion_main!(benches);
