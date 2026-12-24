//! Property tests for writing and checking whole packs.

#![cfg(feature = "write")]

mod common;

use std::collections::BTreeMap;

use proptest::collection::{btree_map, vec};
use proptest::prelude::*;
use reisko_store::{
    ALIGNMENT, BlockKind, ENTRY_LEN, FrequencyBlock, Header, IndexCheck, Key, Pack, PackInfo,
    PackWriter, ValueBlock, find_entry, parse_index,
};
use serde_json::json;

/// A key with a valid flop, any node and any kind.
fn any_key() -> impl Strategy<Value = Key> {
    (0u8..50, 1u8..50, 1u8..50, any::<u32>(), 1u16..=u16::MAX).prop_filter_map(
        "the cards of the flop are not ascending",
        |(first, second, third, node, kind)| {
            let second = first.checked_add(second)?;
            let third = second.checked_add(third)?;
            Key::new([first, second, third], node, BlockKind::new(kind)?).ok()
        },
    )
}

/// Blocks of any bytes under different keys.
fn any_blocks() -> impl Strategy<Value = BTreeMap<Key, Vec<u8>>> {
    btree_map(any_key(), vec(any::<u8>(), 0..40), 0..12)
}

/// A statement with some variation in every field.
fn any_info() -> impl Strategy<Value = PackInfo> {
    (
        "[0-9]\\.[0-9]\\.[0-9]",
        (1990u32..2100, 1u32..=12, 1u32..=28),
        btree_map("[a-z]{1,8}", -1e6..1e6, 0..4),
        btree_map(any_key(), 0.0..1.0, 0..4),
        "[A-Za-z0-9. -]{1,20}",
        "[a-z/.]{0,20}",
    )
        .prop_map(
            |(version, (year, month, day), settings, flops, name, job)| {
                let date = format!("{year:04}-{month:02}-{day:02}");
                let mut info = PackInfo::new(&version, &date)
                    .with_settings(json!(settings))
                    .with_license(&name)
                    .with_origin(&name, &job);
                for (key, exploitability) in flops {
                    info = info.with_exploitability(key.flop(), exploitability);
                }
                info
            },
        )
}

fn write(blocks: &BTreeMap<Key, Vec<u8>>, info: &PackInfo) -> Result<Vec<u8>, TestCaseError> {
    let mut writer = PackWriter::new();
    for (key, block) in blocks {
        writer.add(*key, block.clone()).map_err(fail)?;
    }
    writer.finish(info).map_err(fail)
}

/// Turns an error into a failed test case.
fn fail(error: impl std::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

proptest! {
    #[test]
    fn a_pack_gives_back_what_was_written(blocks in any_blocks(), info in any_info()) {
        let bytes = write(&blocks, &info)?;
        let pack = Pack::parse(&bytes).map_err(fail)?;

        prop_assert_eq!(pack.manifest().info(), &info);
        let found: BTreeMap<Key, Vec<u8>> =
            pack.blocks().map(|(key, block)| (key, block.to_vec())).collect();
        prop_assert_eq!(&found, &blocks);
        for (key, block) in &blocks {
            prop_assert_eq!(pack.block(key), Some(block.as_slice()));
        }

        // The layout: every block at a multiple of 8, in the order of the
        // keys, inside the part with the blocks.
        let header = pack.header();
        prop_assert_eq!(header.file_len(), bytes.len() as u64);
        let mut end = header.blocks_offset();
        for entry in pack.entries() {
            prop_assert_eq!(entry.offset() % ALIGNMENT, 0);
            prop_assert!(entry.offset() >= end);
            prop_assert!(entry.offset() - end < ALIGNMENT);
            end = entry.end();
        }
        prop_assert!(end <= header.manifest_offset());
    }

    #[test]
    fn the_same_content_gives_the_same_bytes(blocks in any_blocks(), info in any_info()) {
        let bytes = write(&blocks, &info)?;
        prop_assert_eq!(&write(&blocks, &info)?, &bytes);

        // Blocks that are added in the opposite order.
        let mut writer = PackWriter::new();
        for (key, block) in blocks.iter().rev() {
            writer.add(*key, block.clone()).map_err(fail)?;
        }
        prop_assert_eq!(&writer.finish(&info).map_err(fail)?, &bytes);

        // A pack that is read and written again.
        let pack = Pack::parse(&bytes).map_err(fail)?;
        let mut writer = PackWriter::new();
        for (key, block) in pack.blocks() {
            writer.add(key, block.to_vec()).map_err(fail)?;
        }
        prop_assert_eq!(&writer.finish(pack.manifest().info()).map_err(fail)?, &bytes);
    }

    #[test]
    fn the_parts_of_a_pack_can_be_read_one_by_one(blocks in any_blocks(), info in any_info()) {
        // What a reader of a file does: the header, then the index, then
        // one block.
        let bytes = write(&blocks, &info)?;
        let header = Header::parse(&bytes[..96]).map_err(fail)?;
        let blocks_offset = usize::try_from(header.blocks_offset()).map_err(fail)?;
        let entries = parse_index(&header, &bytes[96..blocks_offset]).map_err(fail)?;
        prop_assert_eq!(entries.len(), blocks.len());
        for (key, block) in &blocks {
            let entry = find_entry(&entries, key).ok_or_else(|| fail("missing entry"))?;
            let offset = usize::try_from(entry.offset()).map_err(fail)?;
            let stored = &bytes[offset..offset + block.len()];
            prop_assert!(entry.matches(stored));
            prop_assert_eq!(stored, block.as_slice());
        }
    }

    #[test]
    fn an_index_in_parts_is_accepted_exactly_when_the_whole_is(
        blocks in any_blocks(),
        info in any_info(),
        part in 1usize..6,
        change in proptest::option::of((any::<prop::sample::Index>(), 1u8..=255)),
    ) {
        let bytes = write(&blocks, &info)?;
        let header = Header::parse(&bytes).map_err(fail)?;
        let end = 96 + usize::try_from(header.index_len()).map_err(fail)?;
        let mut index = bytes[96..end].to_vec();
        // Most cases change one byte of the index and repair its checksum,
        // so that the rules of the entries decide.
        let header = match change {
            Some((place, flip)) if !index.is_empty() => {
                let place = place.index(index.len());
                index[place] ^= flip;
                header.with_index(&index)
            }
            _ => header,
        };
        let whole = parse_index(&header, &index);
        let mut check = IndexCheck::new(&header);
        let mut in_parts = Ok(());
        for entries in index.chunks(part * ENTRY_LEN) {
            in_parts = check.push(entries);
            if in_parts.is_err() {
                break;
            }
        }
        let in_parts = in_parts.and_then(|()| check.finish());
        match (&whole, &in_parts) {
            (Ok(whole), Ok(in_parts)) => prop_assert_eq!(whole, in_parts),
            // The same rule is found, by the same entry.
            (Err(whole), Err(in_parts)) => prop_assert_eq!(whole, in_parts),
            _ => prop_assert!(false, "{:?} and {:?}", whole, in_parts),
        }
    }

    #[test]
    fn a_changed_byte_is_noticed(
        blocks in any_blocks(),
        info in any_info(),
        position in any::<prop::sample::Index>(),
        change in 1u8..=255,
    ) {
        let mut bytes = write(&blocks, &info)?;
        let position = position.index(bytes.len());
        bytes[position] ^= change;
        prop_assert!(Pack::parse(&bytes).is_err(), "byte {} changed", position);
    }

    #[test]
    fn a_cut_or_extended_pack_is_rejected(
        blocks in any_blocks(),
        info in any_info(),
        cut in any::<prop::sample::Index>(),
        extra in vec(any::<u8>(), 1..20),
    ) {
        let bytes = write(&blocks, &info)?;
        let cut = cut.index(bytes.len());
        prop_assert!(Pack::parse(&bytes[..cut]).is_err());
        let mut longer = bytes;
        longer.extend_from_slice(&extra);
        prop_assert!(Pack::parse(&longer).is_err());
    }

    #[test]
    fn any_bytes_are_a_pack_or_an_error(bytes in vec(any::<u8>(), 0..300)) {
        // No input makes the parser panic.
        if let Ok(pack) = Pack::parse(&bytes) {
            prop_assert_eq!(pack.header().file_len(), bytes.len() as u64);
        }
    }

    #[test]
    fn bytes_after_a_valid_header_are_a_pack_or_an_error(
        blocks in any_blocks(),
        info in any_info(),
        noise in vec(any::<u8>(), 0..200),
        from in any::<prop::sample::Index>(),
    ) {
        // A valid start with other bytes after it reaches the checks behind
        // the header.
        let mut bytes = write(&blocks, &info)?;
        let from = 96 + from.index(bytes.len() - 95);
        for (byte, noise) in bytes.iter_mut().skip(from).zip(&noise) {
            *byte = *noise;
        }
        let _ = Pack::parse(&bytes);
    }

    #[test]
    fn blocks_of_the_known_kinds_survive_a_pack(
        frequencies in vec(0.01..1.0, 3 * 6),
        values in vec(-50.0..50.0, 3 * 6),
        info in any_info(),
    ) {
        // Six hands with three actions: each hand is scaled to sum to one.
        let frequencies: Vec<f64> = frequencies
            .chunks(3)
            .flat_map(|hand| {
                let sum: f64 = hand.iter().sum();
                hand.iter().map(move |frequency| frequency / sum)
            })
            .collect();
        let precision = reisko_store::Precision::Bits16;
        let key = |kind| Key::new(common::RAINBOW, 3, kind).map_err(fail);
        let mut writer = PackWriter::new();
        let block = FrequencyBlock::encode(&frequencies, 3, precision).map_err(fail)?;
        writer.add(key(BlockKind::FREQUENCIES)?, block).map_err(fail)?;
        let block = ValueBlock::encode(&values, 3, precision).map_err(fail)?;
        writer.add(key(BlockKind::VALUES)?, block).map_err(fail)?;
        let bytes = writer.finish(&info).map_err(fail)?;

        let pack = Pack::parse(&bytes).map_err(fail)?;
        let block = pack.block(&key(BlockKind::FREQUENCIES)?).ok_or_else(|| fail("missing"))?;
        let decoded = FrequencyBlock::parse(block).map_err(fail)?.decode().map_err(fail)?;
        let bound = precision.frequency_error(3) + 1e-12;
        for (decoded, written) in decoded.iter().zip(&frequencies) {
            prop_assert!((decoded - written).abs() <= bound);
        }
        let block = pack.block(&key(BlockKind::VALUES)?).ok_or_else(|| fail("missing"))?;
        let decoded = ValueBlock::parse(block).map_err(fail)?.decode().map_err(fail)?;
        let bound = 100.0 * precision.value_error() + 1e-9;
        for (decoded, written) in decoded.iter().zip(&values) {
            prop_assert!((decoded - written).abs() <= bound);
        }
    }
}
