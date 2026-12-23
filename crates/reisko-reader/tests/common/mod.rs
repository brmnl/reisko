//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use reisko_cards::{Card, canonical_flop};
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, PackInfo, PackWriter, Precision, ValueBlock,
    crc32,
};
use serde_json::json;

/// The result of a test or a helper that can fail in several ways.
pub(crate) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The number of actions of every decision of the test pack.
pub(crate) const ACTIONS: usize = 3;

/// The decision nodes of the test pack. The second has frequencies only.
pub(crate) const NODES: [u32; 2] = [0, 5];

/// The flops of the test pack: three different suits, two suits, one suit,
/// a pair and three of a kind. The pack holds their canonical flops.
pub(crate) const FLOPS: [&str; 5] = ["2c 7d Kh", "5c 9c Jd", "Qc Kc Ac", "8c 8d 3h", "6c 6d 6h"];

/// A block kind that this version of the reader does not know.
pub(crate) const LATER_KIND: u16 = 700;

/// The content of the block of a later kind.
pub(crate) const LATER_BLOCK: [u8; 5] = [1, 2, 3, 4, 5];

/// Parses three cards.
pub(crate) fn flop(codes: &str) -> TestResult<[Card; 3]> {
    let cards = Card::parse_list(codes)?;
    Ok([cards[0], cards[1], cards[2]])
}

/// Parses two cards.
pub(crate) fn hand(codes: &str) -> TestResult<[Card; 2]> {
    let cards = Card::parse_list(codes)?;
    Ok([cards[0], cards[1]])
}

/// Returns the card identifiers of the canonical flop of a flop, as a
/// writer of packs puts them into a key.
pub(crate) fn ids(flop: [Card; 3]) -> [u8; 3] {
    canonical_flop(flop).0.map(Card::id)
}

/// The frequencies that the test pack holds for a hand at a decision: one
/// per action, different from hand to hand, from flop to flop and from
/// node to node.
pub(crate) fn written_frequencies(flop: [u8; 3], node: u32, position: usize) -> Vec<f64> {
    let seed = position + usize::from(flop[1]) + 3 * usize::try_from(node).unwrap_or(0);
    let weights: Vec<f64> = (0..ACTIONS)
        .map(|action| f64::from(u8::try_from((seed + action * action) % 7).unwrap_or(0)))
        .collect();
    let sum: f64 = weights.iter().sum();
    if sum > 0.0 {
        weights.iter().map(|weight| weight / sum).collect()
    } else {
        // All weights are 0 for some hands: such a hand takes the first
        // action.
        (0..ACTIONS)
            .map(|action| if action == 0 { 1.0 } else { 0.0 })
            .collect()
    }
}

/// The values that the test pack holds for a hand at a decision: one per
/// action, in a range of about 60.
pub(crate) fn written_values(flop: [u8; 3], node: u32, position: usize) -> Vec<f64> {
    let seed = position * 7 + usize::from(flop[2]) + usize::try_from(node).unwrap_or(0);
    (0..ACTIONS)
        .map(|action| {
            let step = u16::try_from((seed + action * 131) % 1_201).unwrap_or(0);
            f64::from(step) / 20.0 - 30.0
        })
        .collect()
}

/// The largest error of a decoded value of the test pack: half a step of
/// the 16 bits over a range of at most 60.05, with room for rounding.
pub(crate) fn value_bound() -> f64 {
    60.05 * Precision::Bits16.value_error() * 1.000_001
}

/// The statement of the producer of the test pack.
pub(crate) fn info() -> TestResult<PackInfo> {
    let mut info = PackInfo::new("0.1.0", "2026-12-23")
        .with_settings(json!({"stack": 100, "rake": 0.05}))
        .with_license("CC-BY-4.0")
        .with_origin("Example Lab", "jobs/button-vs-big-blind.json");
    for codes in FLOPS {
        info = info.with_exploitability(ids(flop(codes)?), 0.003);
    }
    Ok(info)
}

/// The bytes of the test pack: for every flop, frequencies with 8 bits and
/// values with 16 bits at the first node, frequencies with 16 bits at the
/// second node, and for the first flop one block of a later kind.
pub(crate) fn pack_bytes() -> TestResult<Vec<u8>> {
    let mut writer = PackWriter::new();
    for codes in FLOPS {
        let flop = ids(flop(codes)?);
        for (node, precision) in NODES.into_iter().zip([Precision::Bits8, Precision::Bits16]) {
            let frequencies: Vec<f64> = (0..HANDS_PER_FLOP)
                .flat_map(|position| written_frequencies(flop, node, position))
                .collect();
            let block = FrequencyBlock::encode(&frequencies, ACTIONS, precision)?;
            writer.add(Key::new(flop, node, BlockKind::FREQUENCIES)?, block)?;
        }
        let values: Vec<f64> = (0..HANDS_PER_FLOP)
            .flat_map(|position| written_values(flop, NODES[0], position))
            .collect();
        let block = ValueBlock::encode(&values, ACTIONS, Precision::Bits16)?;
        writer.add(Key::new(flop, NODES[0], BlockKind::VALUES)?, block)?;
    }
    let later = BlockKind::new(LATER_KIND).ok_or("0 is not a kind")?;
    let first = ids(flop(FLOPS[0])?);
    writer.add(Key::new(first, NODES[0], later)?, LATER_BLOCK.to_vec())?;
    Ok(writer.finish(&info()?)?)
}

/// A file in the directory for temporary files that is removed when the
/// value is dropped.
pub(crate) struct TempFile {
    path: PathBuf,
}

impl TempFile {
    /// Writes the bytes to a new file. The name must be different for every
    /// test, because tests run at the same time.
    pub(crate) fn new(name: &str, bytes: &[u8]) -> TestResult<TempFile> {
        let file = format!("reisko-reader-{}-{name}.pack", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, bytes)?;
        Ok(TempFile { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Sets the checksum of the index in the header of a pack from its bytes,
/// and then the checksum of the header, so that a change to the index is
/// the only thing that is wrong.
pub(crate) fn repair_checksums(pack: &mut [u8]) {
    let count = usize::from(u16::from_le_bytes([pack[32], pack[33]]));
    let checksum = crc32(&pack[96..96 + 32 * count]);
    pack[72..76].copy_from_slice(&checksum.to_le_bytes());
    let checksum = crc32(&pack[..92]);
    pack[92..96].copy_from_slice(&checksum.to_le_bytes());
}
