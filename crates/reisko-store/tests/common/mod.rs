//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use reisko_store::{
    BlockKind, FrequencyBlock, Key, PackError, PackInfo, PackWriter, Precision, ValueBlock, crc32,
};
use serde_json::json;

/// The flop 2c 7d Kh, which is canonical.
pub(crate) const RAINBOW: [u8; 3] = [0, 21, 46];

/// The flop 2c 2d 2h, which is canonical.
pub(crate) const TRIPS: [u8; 3] = [0, 1, 2];

/// The result of a helper that can fail in several ways.
pub(crate) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// A block kind that this version of the crate does not know.
pub(crate) const LATER_KIND: u16 = 700;

pub(crate) fn key(flop: [u8; 3], node: u32, kind: u16) -> Result<Key, PackError> {
    Key::new(
        flop,
        node,
        BlockKind::new(kind).ok_or(PackError::InvalidKey)?,
    )
}

/// The statement of the producer of the small pack.
pub(crate) fn small_info() -> PackInfo {
    PackInfo::new("0.1.0", "2026-12-23")
        .with_settings(json!({"stack": 100, "rake": 0.05, "bets": [0.33, 0.75]}))
        .with_exploitability(RAINBOW, 0.0031)
        .with_exploitability(TRIPS, 0.002)
        .with_license("CC-BY-4.0")
        .with_origin("Example Lab", "jobs/button-vs-big-blind.json")
}

/// The blocks of the small pack, in an order that is not the order of their
/// keys: two decisions on one flop, one on another, and one block of a kind
/// from a later version.
pub(crate) fn small_blocks() -> TestResult<Vec<(Key, Vec<u8>)>> {
    Ok(vec![
        (
            key(TRIPS, 0, 1)?,
            FrequencyBlock::encode(&[0.1, 0.2, 0.7], 3, Precision::Bits16)?,
        ),
        (key(RAINBOW, 4, LATER_KIND)?, vec![1, 2, 3, 4, 5]),
        (
            key(RAINBOW, 0, 2)?,
            ValueBlock::encode(&[-1.5, 2.0, 0.25, 0.0, 2.0, -1.5], 2, Precision::Bits16)?,
        ),
        (
            key(RAINBOW, 0, 1)?,
            FrequencyBlock::encode(&[0.5, 0.5, 1.0, 0.0, 0.25, 0.75], 2, Precision::Bits8)?,
        ),
    ])
}

/// The bytes of the small pack.
pub(crate) fn small_pack() -> TestResult<Vec<u8>> {
    let mut writer = PackWriter::new();
    for (key, block) in small_blocks()? {
        writer.add(key, block)?;
    }
    Ok(writer.finish(&small_info())?)
}

/// Sets some bytes of the index of a pack and repairs the checksum of the
/// index and of the header, so that only the change itself is wrong.
pub(crate) fn patch_index(pack: &mut [u8], position: usize, bytes: &[u8]) {
    let count = usize::from(pack[32]);
    let index = 96..96 + 32 * count;
    pack[index.start + position..][..bytes.len()].copy_from_slice(bytes);
    let checksum = crc32(&pack[index]);
    pack[72..76].copy_from_slice(&checksum.to_le_bytes());
    repair_header(pack);
}

/// Sets the checksum of the header of a pack from its bytes.
pub(crate) fn repair_header(pack: &mut [u8]) {
    let checksum = crc32(&pack[..92]);
    pack[92..96].copy_from_slice(&checksum.to_le_bytes());
}
