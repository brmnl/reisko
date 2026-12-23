//! Benchmarks for lookups in a pack file.
//!
//! Run with `cargo bench -p reisko-reader`.

// The criterion macros generate public items without documentation.
#![allow(missing_docs)]

use std::hint::black_box;
use std::path::PathBuf;

use criterion::{Criterion, criterion_group, criterion_main};
use reisko_cards::{Card, canonical_flops};
use reisko_reader::PackReader;
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, PackInfo, PackWriter, Precision, ValueBlock,
};

/// The number of flops, decisions per flop and actions per decision of the
/// pack: 200 flops with 8 decisions each, which is 3,200 blocks and about
/// 17 MB.
const FLOPS: usize = 200;
const NODES: u32 = 8;
const ACTIONS: u32 = 3;

/// Writes the pack to a file in the directory for temporary files and
/// returns its path, or `None` if that fails.
fn write_pack() -> Option<PathBuf> {
    let hands = u32::try_from(HANDS_PER_FLOP).ok()?;
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new("0.1.0", "2026-12-23")
        .with_license("CC0-1.0")
        .with_origin("benchmark", "");
    for flop in canonical_flops().into_iter().take(FLOPS) {
        let flop = flop.cards().map(Card::id);
        info = info.with_exploitability(flop, 0.003);
        for node in 0..NODES {
            let mut frequencies = Vec::new();
            let mut values = Vec::new();
            for hand in 0..hands {
                let weights: Vec<f64> = (0..ACTIONS)
                    .map(|action| f64::from((hand + node * 7 + action * 13) % 10 + 1))
                    .collect();
                let sum: f64 = weights.iter().sum();
                frequencies.extend(weights.iter().map(|weight| weight / sum));
                values.extend((0..ACTIONS).map(|action| f64::from(hand * 3 + action) / 40.0));
            }
            let key = |kind| Key::new(flop, node, kind).ok();
            let block = FrequencyBlock::encode(&frequencies, 3, Precision::Bits8).ok()?;
            writer.add(key(BlockKind::FREQUENCIES)?, block).ok()?;
            let block = ValueBlock::encode(&values, 3, Precision::Bits16).ok()?;
            writer.add(key(BlockKind::VALUES)?, block).ok()?;
        }
    }
    let path = std::env::temp_dir().join(format!("reisko-bench-{}.pack", std::process::id()));
    std::fs::write(&path, writer.finish(&info).ok()?).ok()?;
    Some(path)
}

fn bench_lookup(c: &mut Criterion) {
    let Some(path) = write_pack() else {
        return;
    };
    let Ok(reader) = PackReader::open(&path) else {
        return;
    };
    let mut group = c.benchmark_group("lookup");

    // One decision point: a flop in the middle of the pack, with other
    // suits than the canonical flop, and a hand.
    let flops = canonical_flops();
    let canonical = flops[FLOPS / 2].cards();
    let swap = |card: Card| {
        Card::new(
            card.rank(),
            reisko_cards::Suit::ALL[3 - usize::from(card.suit().index())],
        )
    };
    let flop = canonical.map(swap);
    let hand = Card::all()
        .rev()
        .filter(|card| !flop.contains(card))
        .take(2)
        .collect::<Vec<Card>>();
    let hand = [hand[0], hand[1]];
    assert!(
        reader
            .frequencies(flop, 3, hand)
            .is_ok_and(|found| found.is_found())
    );
    assert!(
        reader
            .values(flop, 3, hand)
            .is_ok_and(|found| found.is_found())
    );

    group.bench_function("frequencies", |b| {
        b.iter(|| reader.frequencies(black_box(flop), 3, black_box(hand)));
    });
    group.bench_function("values", |b| {
        b.iter(|| reader.values(black_box(flop), 3, black_box(hand)));
    });
    group.bench_function("frequencies_and_values", |b| {
        b.iter(|| {
            (
                reader.frequencies(black_box(flop), 3, black_box(hand)),
                reader.values(black_box(flop), 3, black_box(hand)),
            )
        });
    });
    // A decision that the pack does not hold.
    group.bench_function("not_covered", |b| {
        b.iter(|| reader.frequencies(black_box(flop), 99, black_box(hand)));
    });
    // Opening the pack: header, index and manifest.
    group.bench_function("open", |b| {
        b.iter(|| PackReader::open(black_box(&path)).is_ok());
    });
    group.finish();

    drop(reader);
    let _ = std::fs::remove_file(&path);
}

criterion_group!(benches, bench_lookup);
criterion_main!(benches);
