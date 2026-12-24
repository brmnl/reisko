//! Tests for writing and checking whole packs.

#![cfg(feature = "write")]

mod common;

use std::error::Error;

use common::{LATER_KIND, RAINBOW, TRIPS, key, patch_index, repair_header};
use reisko_cards::{Card, canonical_flop, canonical_flops};
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, MAX_BLOCK_LEN, Pack, PackError, PackPart,
    PackWriter, ValueBlock, crc32, hands,
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// The bytes of the small pack as version 1 of the format wrote them. A
/// change to these bytes is a change to the format or to the writer, and
/// packs that exist would no longer match.
const SMALL_PACK: &[u8] = include_bytes!("data/pack_v1.bin");

/// The positions of the parts of the small pack: 4 entries, 80 bytes of
/// blocks and a manifest of 487 bytes.
const BLOCKS: usize = 96 + 4 * 32;
const MANIFEST: usize = BLOCKS + 80;

#[test]
fn the_bytes_of_the_small_pack_are_pinned() -> TestResult {
    let pack = common::small_pack()?;
    assert_eq!(pack.len(), 791);
    assert_eq!(pack, SMALL_PACK);
    // Writing it again gives the same bytes.
    assert_eq!(common::small_pack()?, pack);
    Ok(())
}

#[test]
fn the_small_pack_has_the_layout_of_the_format() -> TestResult {
    let pack = Pack::parse(SMALL_PACK)?;
    let header = pack.header();
    assert_eq!(header.version(), 1);
    assert_eq!(header.file_len(), 791);
    assert_eq!(header.index_count(), 4);
    assert_eq!(header.blocks_offset(), 224);
    assert_eq!(header.blocks_len(), 80);
    assert_eq!(header.manifest_offset(), 304);
    assert_eq!(header.manifest_len(), 487);

    // The entries are in the order of their keys, and each block starts at
    // the next multiple of 8: 10 bytes at 224, 10 at 240, 36 at 256 and 5
    // at 296.
    let entries = pack.entries();
    let keys: Vec<Key> = entries.iter().map(reisko_store::IndexEntry::key).collect();
    assert_eq!(
        keys,
        [
            key(TRIPS, 0, 1)?,
            key(RAINBOW, 0, 1)?,
            key(RAINBOW, 0, 2)?,
            key(RAINBOW, 4, LATER_KIND)?
        ]
    );
    let places: Vec<(u64, u32)> = entries
        .iter()
        .map(|entry| (entry.offset(), entry.length()))
        .collect();
    assert_eq!(places, [(224, 10), (240, 10), (256, 36), (296, 5)]);

    // The manifest is the JSON text at the end.
    assert!(SMALL_PACK[MANIFEST..].starts_with(br#"{"format_version":1,"#));
    assert!(SMALL_PACK.ends_with(b"\"}}"));
    Ok(())
}

#[test]
fn a_written_pack_gives_back_its_blocks_and_its_manifest() -> TestResult {
    let bytes = common::small_pack()?;
    let pack = Pack::parse(&bytes)?;
    assert_eq!(pack.manifest().info(), &common::small_info());
    assert_eq!(pack.manifest().format_version(), 1);

    let mut expected = common::small_blocks()?;
    expected.sort_by_key(|(key, _)| *key);
    let found: Vec<(Key, Vec<u8>)> = pack
        .blocks()
        .map(|(key, block)| (key, block.to_vec()))
        .collect();
    assert_eq!(found, expected);
    for (key, block) in &expected {
        assert_eq!(pack.block(key), Some(block.as_slice()));
    }

    // Blocks that the pack does not hold.
    assert_eq!(pack.block(&key(RAINBOW, 1, 1)?), None);
    assert_eq!(pack.block(&key([0, 21, 47], 0, 1)?), None);
    assert_eq!(pack.block(&key(TRIPS, 0, 2)?), None);

    // The blocks of the known kinds decode to what was written.
    let block = pack.block(&key(RAINBOW, 0, 1)?).ok_or("missing block")?;
    let frequencies = FrequencyBlock::parse(block)?;
    assert_eq!(frequencies.decode()?, [0.5, 0.5, 1.0, 0.0, 0.25, 0.75]);
    let block = pack.block(&key(RAINBOW, 0, 2)?).ok_or("missing block")?;
    let values = ValueBlock::parse(block)?;
    let written = [-1.5, 2.0, 0.25, 0.0, 2.0, -1.5];
    let bound = 3.5 * values.precision().value_error();
    for (decoded, written) in values.decode()?.iter().zip(written) {
        assert!((decoded - written).abs() <= bound * 1.000_001);
    }
    // A block of a later kind is kept as it is.
    let later = pack.block(&key(RAINBOW, 4, LATER_KIND)?);
    assert_eq!(later, Some(&[1, 2, 3, 4, 5][..]));
    assert!(!BlockKind::new(LATER_KIND).ok_or("kind")?.is_known());
    Ok(())
}

#[test]
fn the_order_of_adding_blocks_does_not_matter() -> TestResult {
    let mut blocks = common::small_blocks()?;
    blocks.reverse();
    let mut writer = PackWriter::new();
    assert!(writer.is_empty());
    for (key, block) in blocks {
        writer.add(key, block)?;
    }
    assert_eq!(writer.len(), 4);
    assert_eq!(writer.finish(&common::small_info())?, SMALL_PACK);

    // A key can be used once.
    let again = key(RAINBOW, 0, 1)?;
    assert_eq!(
        writer.add(again, vec![1]),
        Err(PackError::DuplicateKey(again))
    );
    assert_eq!(writer.len(), 4);
    Ok(())
}

#[test]
fn a_pack_without_blocks_is_valid() -> TestResult {
    let bytes = PackWriter::new().finish(&common::small_info())?;
    let pack = Pack::parse(&bytes)?;
    assert_eq!(pack.entries(), []);
    assert_eq!(pack.header().blocks_len(), 0);
    assert_eq!(pack.blocks().count(), 0);
    // The hashes of no bytes.
    let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(pack.manifest().index_sha256(), empty);
    assert_eq!(pack.manifest().blocks_sha256(), empty);
    Ok(())
}

#[test]
fn an_incomplete_statement_cannot_be_written() -> TestResult {
    let mut writer = PackWriter::new();
    writer.add(key(RAINBOW, 0, 1)?, vec![1, 2, 3])?;
    let info = common::small_info().with_license("");
    assert!(matches!(
        writer.finish(&info),
        Err(PackError::InvalidManifest(_))
    ));
    Ok(())
}

#[test]
fn every_truncated_pack_is_rejected() {
    for length in 0..SMALL_PACK.len() {
        let result = Pack::parse(&SMALL_PACK[..length]);
        let expected = if length < 96 {
            PackError::Truncated {
                needed: 96,
                found: length as u64,
            }
        } else {
            PackError::Truncated {
                needed: 791,
                found: length as u64,
            }
        };
        assert_eq!(result, Err(expected), "{length}");
    }
    let mut longer = SMALL_PACK.to_vec();
    longer.extend_from_slice(&[0, 0, 0]);
    assert_eq!(Pack::parse(&longer), Err(PackError::TrailingBytes(3)));
}

#[test]
fn every_changed_bit_is_noticed() {
    for position in 0..SMALL_PACK.len() {
        for bit in 0..8 {
            let mut damaged = SMALL_PACK.to_vec();
            damaged[position] ^= 1 << bit;
            let error = Pack::parse(&damaged).err();
            assert!(error.is_some(), "byte {position}, bit {bit}");

            // The part of the pack decides which check finds the damage.
            let expected = match position {
                0..8 => Some(PackError::BadMagic),
                8..12 => None,
                12..96 => Some(PackError::HeaderChecksum),
                96..BLOCKS => Some(PackError::IndexChecksum),
                MANIFEST.. => Some(PackError::ManifestChecksum),
                _ => None,
            };
            if expected.is_some() {
                assert_eq!(error, expected, "byte {position}, bit {bit}");
            }
        }
    }
}

#[test]
fn damage_in_a_block_or_its_padding_is_found_by_position() {
    // The first block has 10 bytes at 224 and 6 bytes of padding. The last
    // block has 5 bytes at 296 and 3 bytes of padding.
    for (position, expected) in [
        (224, PackError::BlockChecksum(0)),
        (233, PackError::BlockChecksum(0)),
        (234, PackError::Padding(0)),
        (239, PackError::Padding(0)),
        (240, PackError::BlockChecksum(1)),
        (256, PackError::BlockChecksum(2)),
        (291, PackError::BlockChecksum(2)),
        (300, PackError::BlockChecksum(3)),
        (301, PackError::Padding(3)),
        (303, PackError::Padding(3)),
    ] {
        let mut damaged = SMALL_PACK.to_vec();
        damaged[position] ^= 0x40;
        assert_eq!(Pack::parse(&damaged), Err(expected), "{position}");
    }
}

#[test]
fn a_wrong_magic_number_or_version_is_rejected() {
    let mut other = SMALL_PACK.to_vec();
    other[..8].copy_from_slice(b"NOTAPACK");
    assert_eq!(Pack::parse(&other), Err(PackError::BadMagic));
    assert_eq!(
        Pack::parse(b"{\"json\": true}"),
        Err(PackError::Truncated {
            needed: 96,
            found: 14
        })
    );
    assert_eq!(Pack::parse(&[b'x'; 200]), Err(PackError::BadMagic));

    let mut later = SMALL_PACK.to_vec();
    later[8] = 2;
    repair_header(&mut later);
    assert_eq!(Pack::parse(&later), Err(PackError::UnsupportedVersion(2)));
    later[8] = 0;
    assert_eq!(Pack::parse(&later), Err(PackError::UnsupportedVersion(0)));
}

#[test]
fn blocks_outside_the_pack_and_overlapping_blocks_are_rejected() {
    // The offset of an entry is at byte 16 of its 32 bytes.
    let patched = |entry: usize, offset: u64| {
        let mut pack = SMALL_PACK.to_vec();
        patch_index(&mut pack, entry * 32 + 16, &offset.to_le_bytes());
        Pack::parse(&pack).err()
    };
    // Inside the index, inside the manifest, and beyond the end.
    assert_eq!(patched(0, 100), Some(PackError::BlockOutOfBounds(0)));
    assert_eq!(patched(3, 304), Some(PackError::BlockOutOfBounds(3)));
    assert_eq!(patched(3, 10_000), Some(PackError::BlockOutOfBounds(3)));
    assert_eq!(patched(1, u64::MAX), Some(PackError::BlockOutOfBounds(1)));
    // The second block on top of the first, and inside the first.
    assert_eq!(patched(1, 224), Some(PackError::BlockOverlap(1)));
    assert_eq!(patched(1, 230), Some(PackError::BlockOverlap(1)));
    // A gap before the third block, and a first block that starts late.
    assert_eq!(patched(2, 264), Some(PackError::BlockMisplaced(2)));
    assert_eq!(patched(0, 225), Some(PackError::BlockMisplaced(0)));
}

#[test]
fn an_index_that_is_not_sorted_is_rejected() {
    // The node of an entry is at byte 4 of its 32 bytes. The second and the
    // third entry have the node 0, and the fourth the node 4.
    let mut pack = SMALL_PACK.to_vec();
    patch_index(&mut pack, 3 * 32 + 4, &0u32.to_le_bytes());
    // The fourth key is now the flop with node 0 and the later kind, which
    // is still the largest key.
    assert_eq!(
        Pack::parse(&pack),
        Err(PackError::HashMismatch(PackPart::Index))
    );

    let mut pack = SMALL_PACK.to_vec();
    patch_index(&mut pack, 32 + 4, &9u32.to_le_bytes());
    assert_eq!(Pack::parse(&pack), Err(PackError::IndexOrder(2)));

    // A flop that is not three ascending cards.
    let mut pack = SMALL_PACK.to_vec();
    patch_index(&mut pack, 32, &[21, 0, 46]);
    assert_eq!(Pack::parse(&pack), Err(PackError::InvalidEntry(1)));
}

#[test]
fn wrong_content_hashes_are_rejected() {
    // A changed byte in the last block, with the checksums of the block,
    // the index and the header repaired: only the content hash of the
    // blocks notices. The index changed with the checksum of the block, so
    // its hash is wrong first.
    let mut pack = SMALL_PACK.to_vec();
    pack[296] = 9;
    let checksum = crc32(&pack[296..301]);
    patch_index(&mut pack, 3 * 32 + 24, &checksum.to_le_bytes());
    assert_eq!(
        Pack::parse(&pack),
        Err(PackError::HashMismatch(PackPart::Index))
    );

    // Two blocks that trade their content: the two blocks of frequencies
    // have the same length. With the checksums in the index traded as well,
    // every checksum fits, and the index has other bytes than the hash in
    // the manifest says.
    let mut pack = SMALL_PACK.to_vec();
    let (first, second) = (224..234, 240..250);
    let saved = pack[first.clone()].to_vec();
    pack.copy_within(second.clone(), first.start);
    pack[second].copy_from_slice(&saved);
    let checksums = [crc32(&pack[first]), crc32(&pack[240..250])];
    patch_index(&mut pack, 24, &checksums[0].to_le_bytes());
    patch_index(&mut pack, 32 + 24, &checksums[1].to_le_bytes());
    assert_eq!(
        Pack::parse(&pack),
        Err(PackError::HashMismatch(PackPart::Index))
    );
}

#[test]
fn the_hash_of_the_blocks_is_checked() -> TestResult {
    // A manifest that names another hash for the blocks, with its checksum
    // in the header repaired.
    let pack = Pack::parse(SMALL_PACK)?;
    let hash = pack.manifest().blocks_sha256().to_owned();
    let other = "0".repeat(64);
    let json = String::from_utf8(SMALL_PACK[MANIFEST..].to_vec())?.replace(&hash, &other);

    let mut changed = SMALL_PACK[..MANIFEST].to_vec();
    changed.extend_from_slice(json.as_bytes());
    changed[76..80].copy_from_slice(&crc32(json.as_bytes()).to_le_bytes());
    repair_header(&mut changed);
    assert_eq!(
        Pack::parse(&changed),
        Err(PackError::HashMismatch(PackPart::Blocks))
    );
    Ok(())
}

#[test]
fn a_manifest_that_is_not_valid_is_rejected() -> TestResult {
    let with_manifest = |json: &str| {
        let mut pack = SMALL_PACK[..MANIFEST].to_vec();
        pack.extend_from_slice(json.as_bytes());
        let (pack_len, json_len) = (pack.len() as u64, json.len() as u64);
        pack[16..24].copy_from_slice(&pack_len.to_le_bytes());
        pack[64..72].copy_from_slice(&json_len.to_le_bytes());
        pack[76..80].copy_from_slice(&crc32(json.as_bytes()).to_le_bytes());
        repair_header(&mut pack);
        pack
    };
    let json = String::from_utf8(SMALL_PACK[MANIFEST..].to_vec())?;
    assert!(Pack::parse(&with_manifest(&json)).is_ok());

    assert!(matches!(
        Pack::parse(&with_manifest("not json")),
        Err(PackError::InvalidManifest(_))
    ));
    assert!(matches!(
        Pack::parse(&with_manifest("")),
        Err(PackError::InvalidManifest(_))
    ));
    let no_license = json.replace("CC-BY-4.0", "");
    assert!(matches!(
        Pack::parse(&with_manifest(&no_license)),
        Err(PackError::InvalidManifest(_))
    ));
    let later = json.replace(r#""format_version":1"#, r#""format_version":3"#);
    assert_eq!(
        Pack::parse(&with_manifest(&later)),
        Err(PackError::VersionMismatch {
            header: 1,
            manifest: 3
        })
    );

    // The manifest is not signed. A manifest with another license and a
    // checksum that fits is a valid pack.
    let relicensed = json.replace("CC-BY-4.0", "CC0-1.0");
    let pack = with_manifest(&relicensed);
    assert_eq!(Pack::parse(&pack)?.manifest().info().license(), "CC0-1.0");
    Ok(())
}

#[test]
fn the_flops_of_the_fixtures_are_canonical() -> TestResult {
    for flop in [RAINBOW, TRIPS] {
        let cards = flop.map(Card::from_id);
        let [Some(first), Some(second), Some(third)] = cards else {
            return Err("not a card".into());
        };
        let (canonical, _) = canonical_flop([first, second, third]);
        assert_eq!(canonical.map(Card::id), flop);
    }
    Ok(())
}

#[test]
fn every_canonical_flop_is_a_valid_key() -> TestResult {
    let flops = canonical_flops();
    assert_eq!(flops.len(), 1_755);
    let mut keys = Vec::new();
    for flop in flops {
        let ids = flop.cards().map(Card::id);
        keys.push(key(ids, 0, 1)?);
        assert_eq!(hands(ids).map(|hands| hands.len()), Some(HANDS_PER_FLOP));
    }
    // The keys are all different.
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 1_755);
    Ok(())
}

#[test]
fn a_block_above_the_largest_size_is_not_added() -> TestResult {
    let mut writer = PackWriter::new();
    let largest = vec![0; usize::try_from(MAX_BLOCK_LEN)?];
    let mut larger = largest.clone();
    larger.push(0);
    assert_eq!(
        writer.add(key(RAINBOW, 0, 1)?, larger),
        Err(PackError::TooLarge)
    );
    assert_eq!(writer.add(key(RAINBOW, 0, 1)?, largest), Ok(()));
    Ok(())
}
