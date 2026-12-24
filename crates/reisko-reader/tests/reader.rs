//! Tests for opening pack files and looking up decisions in them.

mod common;

use common::{
    ACTIONS, FLOPS, LATER_BLOCK, LATER_KIND, NODES, TempFile, TestResult, flop, hand, ids,
    pack_bytes, repair_checksums, value_bound, written_frequencies, written_values,
};
use reisko_cards::{Card, SuitPermutation};
use reisko_reader::{HandPlace, Lookup, PackReader, ReaderError};
use reisko_store::{
    BlockError, BlockKind, FrequencyBlock, Header, Key, Pack, PackError, PackInfo, PackWriter,
    Precision, hand_index, hands,
};

/// Writes the test pack to a file and opens it.
fn open(name: &str) -> TestResult<(TempFile, PackReader)> {
    let file = TempFile::new(name, &pack_bytes()?)?;
    let reader = PackReader::open(file.path())?;
    Ok((file, reader))
}

/// Returns the cards with the given identifiers.
fn cards<const N: usize>(ids: [u8; N]) -> TestResult<[Card; N]> {
    let mut cards = [Card::from_id(0).ok_or("card")?; N];
    for (card, id) in cards.iter_mut().zip(ids) {
        *card = Card::from_id(id).ok_or("card")?;
    }
    Ok(cards)
}

/// Returns the error of opening a file with the given bytes.
fn open_error(name: &str, bytes: &[u8]) -> TestResult<ReaderError> {
    let file = TempFile::new(name, bytes)?;
    match PackReader::open(file.path()) {
        Ok(_) => Err("the pack was opened".into()),
        Err(error) => Ok(error),
    }
}

fn assert_close(actual: &[f64], expected: &[f64], tolerance: f64) {
    assert_eq!(actual.len(), expected.len());
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() <= tolerance, "{actual:?} vs {expected:?}");
    }
}

#[test]
fn the_reader_returns_the_manifest_and_the_index() -> TestResult {
    let (_file, reader) = open("manifest")?;
    assert_eq!(reader.manifest().info(), &common::info()?);
    assert_eq!(reader.manifest().format_version(), 1);
    assert_eq!(reader.header().version(), 1);

    // Three blocks per flop and one block of a later kind.
    assert_eq!(reader.entries().len(), 3 * FLOPS.len() + 1);
    assert_eq!(reader.header().index_count(), 16);
    let first = ids(flop(FLOPS[0])?);
    let on_first = reader
        .entries()
        .iter()
        .filter(|entry| entry.key().flop() == first);
    assert_eq!(on_first.count(), 4);

    // The reader sees the pack as the full check of the bytes does.
    let bytes = pack_bytes()?;
    let pack = Pack::parse(&bytes)?;
    assert_eq!(reader.entries(), pack.entries());
    assert_eq!(reader.manifest(), pack.manifest());
    assert_eq!(reader.header(), pack.header());
    Ok(())
}

#[test]
fn every_hand_reads_back_within_the_error_of_its_block() -> TestResult {
    let (_file, reader) = open("all-hands")?;
    for codes in FLOPS {
        // The canonical flop is its own key, and its hands are in the order
        // of the block.
        let canonical = ids(flop(codes)?);
        let flop = cards(canonical)?;
        let hands = hands(canonical).ok_or("flop")?;
        for (position, hand) in hands.into_iter().enumerate() {
            let hand = cards(hand)?;
            for (node, precision) in NODES.into_iter().zip([Precision::Bits8, Precision::Bits16]) {
                let found = reader
                    .frequencies(flop, node, hand)?
                    .found()
                    .ok_or("missing")?;
                let written = written_frequencies(canonical, node, position);
                let bound = precision.frequency_error(ACTIONS) + 1e-12;
                assert_close(&found, &written, bound);
                assert_eq!(found.iter().sum::<f64>().to_bits(), 1.0_f64.to_bits());
                assert!(found.iter().all(|frequency| *frequency >= 0.0));
            }
            let found = reader
                .values(flop, NODES[0], hand)?
                .found()
                .ok_or("missing")?;
            let written = written_values(canonical, NODES[0], position);
            assert_close(&found, &written, value_bound());
        }
    }
    Ok(())
}

#[test]
fn the_suits_of_the_actual_flop_are_mapped_to_the_canonical_flop() -> TestResult {
    // A flop with three suits has one way to rename its suits to the
    // canonical flop: the three suits of the flop are fixed, and the
    // fourth is what is left. So every renaming of the canonical flop and a
    // hand must give the data of that hand.
    let (_file, reader) = open("suits")?;
    let canonical = ids(flop(FLOPS[0])?);
    let flop = cards(canonical)?;
    let hands = hands(canonical).ok_or("flop")?;
    for permutation in SuitPermutation::ALL {
        let renamed = flop.map(|card| permutation.apply(card));
        for (position, hand) in hands.iter().enumerate().step_by(5) {
            let hand = cards(*hand)?.map(|card| permutation.apply(card));
            let place = HandPlace::locate(renamed, hand)?;
            assert_eq!(place.flop(), canonical);
            assert_eq!(place.position(), position);

            let found = reader
                .frequencies(renamed, 0, hand)?
                .found()
                .ok_or("missing")?;
            let bound = Precision::Bits8.frequency_error(ACTIONS) + 1e-12;
            assert_close(&found, &written_frequencies(canonical, 0, position), bound);
            let found = reader.values(renamed, 0, hand)?.found().ok_or("missing")?;
            assert_close(
                &found,
                &written_values(canonical, 0, position),
                value_bound(),
            );
        }
    }

    // The order of the cards does not matter.
    let hand = hand("As Qd")?;
    let turned = [hand[1], hand[0]];
    let shuffled = [flop[2], flop[0], flop[1]];
    assert_eq!(
        reader.frequencies(shuffled, 0, turned)?,
        reader.frequencies(flop, 0, hand)?
    );
    Ok(())
}

#[test]
fn a_hand_on_a_flop_with_equal_suits_maps_to_an_equivalent_hand() -> TestResult {
    // On a flop with fewer than three suits, several renamings lead to the
    // canonical flop. Whichever the reader takes, the place it finds must
    // be the image of the hand under a renaming that maps the actual flop
    // onto the canonical flop.
    for codes in FLOPS {
        let canonical = ids(flop(codes)?);
        let flop = cards(canonical)?;
        let hands = hands(canonical).ok_or("flop")?;
        for permutation in SuitPermutation::ALL {
            let renamed = flop.map(|card| permutation.apply(card));
            for hand in hands.iter().step_by(11) {
                let hand = cards(*hand)?.map(|card| permutation.apply(card));
                let place = HandPlace::locate(renamed, hand)?;
                assert_eq!(place.flop(), canonical);

                let explained = SuitPermutation::ALL.into_iter().any(|back| {
                    let mut flop = renamed.map(|card| back.apply(card).id());
                    flop.sort_unstable();
                    let image = hand.map(|card| back.apply(card).id());
                    flop == canonical && hand_index(canonical, image) == Some(place.position())
                });
                assert!(explained, "{codes}: {hand:?}");
                // The same cards always give the same place.
                assert_eq!(HandPlace::locate(renamed, hand)?, place);
            }
        }
    }
    Ok(())
}

#[test]
fn what_the_pack_does_not_hold_is_not_covered() -> TestResult {
    let (_file, reader) = open("not-covered")?;
    let covered = flop(FLOPS[0])?;
    let hand = hand("As Qd")?;
    assert!(reader.frequencies(covered, 0, hand)?.is_found());

    // A decision that the pack does not hold, also next to one it holds.
    for node in [1, 4, 6, u32::MAX] {
        assert_eq!(reader.frequencies(covered, node, hand)?, Lookup::NotCovered);
        assert_eq!(reader.values(covered, node, hand)?, Lookup::NotCovered);
    }
    // The second node has frequencies and no values.
    assert!(reader.frequencies(covered, 5, hand)?.is_found());
    assert_eq!(reader.values(covered, 5, hand)?, Lookup::NotCovered);

    // Flops that the pack does not hold: one card away from a flop of the
    // pack, and the same ranks with another suit pattern.
    for codes in ["2c 7d Ah", "2c 7d Kd", "3c 7d Kh", "9s 9h 9d"] {
        let other = flop(codes)?;
        assert_eq!(
            reader.frequencies(other, 0, hand)?,
            Lookup::NotCovered,
            "{codes}"
        );
        assert_eq!(
            reader.values(other, 0, hand)?,
            Lookup::NotCovered,
            "{codes}"
        );
    }
    assert_eq!(Lookup::<Vec<f64>>::NotCovered.found(), None);
    assert!(!Lookup::<Vec<f64>>::NotCovered.is_found());
    Ok(())
}

#[test]
fn a_block_of_a_later_kind_is_returned_as_bytes() -> TestResult {
    let (_file, reader) = open("later-kind")?;
    let first = ids(flop(FLOPS[0])?);
    let later = BlockKind::new(LATER_KIND).ok_or("kind")?;
    assert!(!later.is_known());
    let key = Key::new(first, 0, later)?;
    assert_eq!(reader.block(&key)?, Lookup::Found(LATER_BLOCK.to_vec()));
    assert_eq!(
        reader.block(&Key::new(first, 1, later)?)?,
        Lookup::NotCovered
    );

    // The blocks of the known kinds are available in the same way, for
    // decoders outside this crate.
    let place = HandPlace::locate(cards(first)?, hand("As Qd")?)?;
    let key = place.key(0, BlockKind::FREQUENCIES)?;
    let block = reader.block(&key)?.found().ok_or("missing")?;
    let decoded = FrequencyBlock::parse(&block)?.hand(place.position())?;
    let direct = reader.frequencies(cards(first)?, 0, hand("As Qd")?)?;
    assert_eq!(direct, Lookup::Found(decoded));
    Ok(())
}

#[test]
fn a_block_in_a_later_encoding_is_unsupported() -> TestResult {
    // The encoding of an entry is at byte 10 of its 32 bytes. The second
    // entry of the index is given an encoding that this reader does not
    // know, as a later version of the writer could do.
    let mut bytes = pack_bytes()?;
    bytes[96 + 32 + 10] = 9;
    repair_checksums(&mut bytes);
    let file = TempFile::new("later-encoding", &bytes)?;
    let reader = PackReader::open(file.path())?;

    let entry = reader.entries()[1];
    assert!(!entry.encoding().is_known());
    assert_eq!(reader.block(&entry.key())?, Lookup::Unsupported);
    assert_eq!(Lookup::<Vec<u8>>::Unsupported.found(), None);

    // The decoded lookups of the block say the same, and the block next to
    // it is read as before.
    let flop = cards(entry.key().flop())?;
    let hand = cards(hands(entry.key().flop()).ok_or("flop")?[0])?;
    let node = entry.key().node();
    let lookups = [
        reader.frequencies(flop, node, hand)?,
        reader.values(flop, node, hand)?,
    ];
    let unsupported = lookups
        .iter()
        .filter(|lookup| **lookup == Lookup::Unsupported);
    assert_eq!(unsupported.count(), 1);
    assert!(reader.block(&reader.entries()[0].key())?.is_found());
    assert!(reader.block(&reader.entries()[2].key())?.is_found());
    Ok(())
}

#[test]
fn cards_that_are_not_five_different_cards_are_rejected() -> TestResult {
    let (_file, reader) = open("invalid-cards")?;
    let covered = flop(FLOPS[0])?;
    for (flop_codes, hand_codes) in [
        ("2c 7d Kh", "2c As"),
        ("2c 7d Kh", "As Kh"),
        ("2c 7d Kh", "As As"),
        ("2c 2c Kh", "As Qd"),
        ("Kh 7d Kh", "As Qd"),
    ] {
        let (flop, hand) = (flop(flop_codes)?, hand(hand_codes)?);
        assert!(matches!(
            reader.frequencies(flop, 0, hand),
            Err(ReaderError::InvalidCards)
        ));
        assert!(matches!(
            reader.values(flop, 0, hand),
            Err(ReaderError::InvalidCards)
        ));
        assert!(matches!(
            HandPlace::locate(flop, hand),
            Err(ReaderError::InvalidCards)
        ));
    }
    assert!(reader.frequencies(covered, 0, hand("As Qd")?)?.is_found());
    Ok(())
}

#[test]
fn many_threads_read_at_once() -> TestResult {
    let (_file, reader) = open("threads")?;
    let mut flops = Vec::new();
    for codes in FLOPS {
        let canonical = ids(flop(codes)?);
        flops.push((
            canonical,
            cards(canonical)?,
            hands(canonical).ok_or("flop")?,
        ));
    }

    // Each thread walks through the flops and the hands with its own
    // stride, so the threads ask for different blocks at the same time.
    let failures = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8usize)
            .map(|thread| {
                let (reader, flops) = (&reader, &flops);
                scope.spawn(move || {
                    let mut failures = 0;
                    for step in 0..600usize {
                        let (canonical, flop, hands) = &flops[(thread + step) % flops.len()];
                        let position = (thread * 97 + step * 131) % hands.len();
                        let Ok(hand) = cards(hands[position]) else {
                            return usize::MAX;
                        };
                        let node = NODES[step % 2];
                        let precision = [Precision::Bits8, Precision::Bits16][step % 2];
                        let bound = precision.frequency_error(ACTIONS) + 1e-12;
                        let written = written_frequencies(*canonical, node, position);
                        let found = reader.frequencies(*flop, node, hand);
                        let matches = matches!(&found, Ok(Lookup::Found(found))
                            if found.iter().zip(&written).all(|(a, e)| (a - e).abs() <= bound));
                        let values = reader.values(*flop, NODES[0], hand);
                        let written = written_values(*canonical, NODES[0], position);
                        let values_match = matches!(&values, Ok(Lookup::Found(found))
                            if found.iter().zip(&written).all(|(a, e)| (a - e).abs() <= value_bound()));
                        if !(matches && values_match) {
                            failures += 1;
                        }
                    }
                    failures
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap_or(usize::MAX))
            .collect::<Vec<usize>>()
    });
    assert_eq!(failures, [0; 8]);
    Ok(())
}

#[test]
fn a_file_that_is_not_a_pack_is_rejected() -> TestResult {
    // No file, and a directory.
    let missing = std::env::temp_dir().join("reisko-reader-no-such-file.pack");
    assert!(matches!(
        PackReader::open(&missing),
        Err(ReaderError::Io(_))
    ));
    assert!(matches!(
        PackReader::open(std::env::temp_dir()),
        Err(ReaderError::Io(_) | ReaderError::Pack(_))
    ));

    // An empty file, a short file and a file with other content.
    for (name, bytes) in [("empty", &b""[..]), ("short", &b"REISKOPK"[..])] {
        let found = bytes.len() as u64;
        assert!(matches!(
            open_error(name, bytes)?,
            ReaderError::Pack(PackError::Truncated { needed: 96, found: f }) if f == found
        ));
    }
    let text = "This is a text file and not a pack. ".repeat(10);
    assert!(matches!(
        open_error("text", text.as_bytes())?,
        ReaderError::Pack(PackError::BadMagic)
    ));
    Ok(())
}

#[test]
fn a_truncated_or_extended_pack_is_rejected() -> TestResult {
    let bytes = pack_bytes()?;
    let total = bytes.len() as u64;
    let header = Header::parse(&bytes)?;
    let blocks = usize::try_from(header.blocks_offset())?;
    let manifest = usize::try_from(header.manifest_offset())?;
    for length in [
        96,
        97,
        blocks - 1,
        blocks,
        blocks + 1_000,
        manifest,
        bytes.len() - 1,
    ] {
        let error = open_error(&format!("cut-{length}"), &bytes[..length])?;
        assert!(
            matches!(
                error,
                ReaderError::Pack(PackError::Truncated { needed, found })
                    if needed == total && found == length as u64
            ),
            "{length}: {error}"
        );
    }
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0; 7]);
    assert!(matches!(
        open_error("longer", &longer)?,
        ReaderError::Pack(PackError::TrailingBytes(7))
    ));
    Ok(())
}

#[test]
fn damage_outside_the_blocks_is_found_when_the_pack_is_opened() -> TestResult {
    // A small pack, so that every byte outside its block can be tried.
    let mut writer = PackWriter::new();
    let key = Key::new([0, 21, 46], 0, BlockKind::FREQUENCIES)?;
    writer.add(
        key,
        FrequencyBlock::encode(&[0.5, 0.5], 2, Precision::Bits8)?,
    )?;
    let bytes = writer.finish(&common::info()?)?;
    let header = Header::parse(&bytes)?;
    let blocks = usize::try_from(header.blocks_offset())?;
    let manifest = usize::try_from(header.manifest_offset())?;
    assert!(
        TempFile::new("damage-none", &bytes)
            .is_ok_and(|file| PackReader::open(file.path()).is_ok())
    );

    for position in (0..blocks).chain(manifest..bytes.len()) {
        let mut damaged = bytes.clone();
        damaged[position] ^= 0x04;
        let error = open_error(&format!("damage-{position}"), &damaged)?;
        let expected = match position {
            0..8 => matches!(error, ReaderError::Pack(PackError::BadMagic)),
            8..12 => matches!(error, ReaderError::Pack(PackError::UnsupportedVersion(_))),
            12..96 => matches!(error, ReaderError::Pack(PackError::HeaderChecksum)),
            // The index is checked entry by entry as it is read, and its
            // checksum at the end. Damage that breaks a rule of the index
            // is reported as that rule. Damage to the checksum of the block
            // in the entry, at bytes 24 to 27, breaks no rule.
            _ if position < blocks && (24..28).contains(&(position - 96)) => {
                matches!(error, ReaderError::Pack(PackError::IndexChecksum))
            }
            _ if position < blocks => matches!(
                error,
                ReaderError::Pack(
                    PackError::IndexChecksum
                        | PackError::InvalidEntry(0)
                        | PackError::BlockOutOfBounds(0)
                        | PackError::BlockOverlap(0)
                        | PackError::BlockMisplaced(0)
                )
            ),
            _ => matches!(error, ReaderError::Pack(PackError::ManifestChecksum)),
        };
        assert!(expected, "{position}: {error}");
    }
    Ok(())
}

#[test]
fn damage_in_a_block_is_found_when_the_block_is_read() -> TestResult {
    let mut bytes = pack_bytes()?;
    let pack = Pack::parse(&bytes)?;
    let entries = pack.entries().to_vec();
    // One byte in the second block, which holds the values of the first
    // decision on the first flop.
    let damaged = entries[1];
    let position = usize::try_from(damaged.offset())? + 1_000;
    bytes[position] ^= 0x80;
    let file = TempFile::new("block-damage", &bytes)?;

    // The pack opens, because opening does not read the blocks.
    let reader = PackReader::open(file.path())?;
    assert!(matches!(
        reader.block(&damaged.key()),
        Err(ReaderError::Pack(PackError::BlockChecksum(1)))
    ));
    let flop = cards(damaged.key().flop())?;
    let hand = cards(hands(damaged.key().flop()).ok_or("flop")?[0])?;
    let node = damaged.key().node();
    let lookups = [
        reader.frequencies(flop, node, hand).map(|_| ()),
        reader.values(flop, node, hand).map(|_| ()),
    ];
    let failed = lookups
        .iter()
        .filter(|lookup| matches!(lookup, Err(ReaderError::Pack(PackError::BlockChecksum(1)))));
    assert_eq!(failed.count(), 1);

    // Every other block is read as before.
    for entry in entries.iter().filter(|entry| entry.key() != damaged.key()) {
        assert!(reader.block(&entry.key())?.is_found());
    }
    Ok(())
}

#[test]
fn a_block_that_does_not_decode_is_an_error() -> TestResult {
    // Blocks with valid checksums whose content is not what their kind
    // says: bytes that are not a block of frequencies, a block with a
    // single hand, and frequencies stored as values.
    let rainbow = [0, 21, 46];
    let mut writer = PackWriter::new();
    writer.add(Key::new(rainbow, 0, BlockKind::FREQUENCIES)?, vec![1, 2, 3])?;
    let one_hand = FrequencyBlock::encode(&[0.5, 0.5], 2, Precision::Bits8)?;
    writer.add(
        Key::new(rainbow, 1, BlockKind::FREQUENCIES)?,
        one_hand.clone(),
    )?;
    writer.add(Key::new(rainbow, 1, BlockKind::VALUES)?, one_hand)?;
    let info = PackInfo::new("0.1.0", "2026-12-23")
        .with_license("CC0-1.0")
        .with_origin("test", "");
    let file = TempFile::new("bad-blocks", &writer.finish(&info)?)?;
    let reader = PackReader::open(file.path())?;

    let flop = cards(rainbow)?;
    let first = cards(hands(rainbow).ok_or("flop")?[0])?;
    let last = hand("As Ah")?;
    assert!(matches!(
        reader.frequencies(flop, 0, first),
        Err(ReaderError::Block(BlockError::Length { .. }))
    ));
    // The block has one hand, and a flop has 1,176: no hand is answered
    // from it, also not the first one.
    for held in [first, last] {
        assert!(matches!(
            reader.frequencies(flop, 1, held),
            Err(ReaderError::Hands(1))
        ));
    }
    assert!(matches!(
        reader.block(&Key::new(rainbow, 1, BlockKind::FREQUENCIES)?),
        Err(ReaderError::Hands(1))
    ));
    assert!(matches!(
        reader.values(flop, 1, first),
        Err(ReaderError::Block(_))
    ));
    Ok(())
}

#[test]
fn a_file_that_only_claims_a_large_index_is_refused_at_its_first_entry() -> TestResult {
    // A header for 33 million entries, which are 1 GiB, and a file of that
    // length without content. The reader does not read the index to its
    // end before it refuses the file: the first entry is not valid.
    let header = Header::new(1 << 25, 0, b"{}")?;
    let path =
        std::env::temp_dir().join(format!("reisko-reader-claimed-{}.pack", std::process::id()));
    let file = std::fs::File::create(&path)?;
    std::io::Write::write_all(&mut &file, &header.to_bytes())?;
    file.set_len(header.file_len())?;
    drop(file);
    let result = PackReader::open(&path);
    std::fs::remove_file(&path)?;
    assert!(matches!(
        result,
        Err(ReaderError::Pack(PackError::InvalidEntry(0)))
    ));
    Ok(())
}

#[test]
fn a_reader_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<PackReader>();
    shared::<Lookup<Vec<f64>>>();
    shared::<HandPlace>();
}

#[test]
fn errors_have_messages() -> TestResult {
    let missing = std::env::temp_dir().join("reisko-reader-no-such-file.pack");
    let Err(error) = PackReader::open(&missing) else {
        return Err("the file exists".into());
    };
    assert!(error.to_string().starts_with("the pack cannot be read: "));
    assert_eq!(
        ReaderError::from(PackError::BadMagic).to_string(),
        "the input is not a pack: wrong magic number"
    );
    assert_eq!(
        ReaderError::from(BlockError::NoSuchHand(3)).to_string(),
        "a block of the pack is not valid: the block has no hand 3"
    );
    assert_eq!(
        ReaderError::InvalidCards.to_string(),
        "the flop and the hand are not five different cards"
    );
    Ok(())
}

/// The value that the test below writes for a hand, a column and a side.
fn written_turn_value(position: usize, column: usize) -> f64 {
    let step = u16::try_from((position * 13 + column * 7) % 1_000).unwrap_or(0);
    f64::from(step) / 10.0 - 40.0
}

#[test]
fn the_values_at_the_start_of_the_turn_are_looked_up_for_a_hand_and_a_turn_card() -> TestResult {
    use reisko_store::{HANDS_PER_FLOP, TURN_CARDS, TURN_VALUE_COLUMNS, ValueBlock, turn_index};

    // A pack with the values after one line of one flop, and nothing else.
    let canonical = flop(FLOPS[0])?;
    let stored = ids(canonical);
    let values: Vec<f64> = (0..HANDS_PER_FLOP)
        .flat_map(|position| {
            (0..TURN_VALUE_COLUMNS).map(move |column| written_turn_value(position, column))
        })
        .collect();
    let block = ValueBlock::encode(&values, TURN_VALUE_COLUMNS, Precision::Bits16)?;
    let mut writer = PackWriter::new();
    writer.add(Key::new(stored, 7, BlockKind::TURN_VALUES)?, block)?;
    // A block of the kind with the shape of another kind.
    let narrow = ValueBlock::encode(&vec![0.0; HANDS_PER_FLOP * 3], 3, Precision::Bits16)?;
    writer.add(Key::new(stored, 8, BlockKind::TURN_VALUES)?, narrow)?;
    let info = PackInfo::new("0.1.0", "2026-12-24")
        .with_license("CC-BY-4.0")
        .with_origin("Example Lab", "job.json")
        .with_exploitability(stored, 0.003);
    let file = TempFile::new("turn-values", &writer.finish(&info)?)?;
    let reader = PackReader::open(file.path())?;
    let bound = 100.0 * Precision::Bits16.value_error() * 1.000_001;

    // On the canonical flop: the two values of the hand for the turn card,
    // for the player out of position and for the player in position.
    let all = hands(stored).ok_or("the hands of the flop")?;
    let mut looked_up = 0;
    for (position, held) in all.iter().enumerate().step_by(37) {
        let held = cards(*held)?;
        for turn in (0..52).filter_map(Card::from_id).step_by(5) {
            if canonical.contains(&turn) || held.contains(&turn) {
                continue;
            }
            let column = turn_index(stored, turn.id()).ok_or("a turn card")?;
            let found = reader.turn_values(canonical, 7, turn, held)?;
            let Lookup::Found([first, second]) = found else {
                return Err("the pack holds the values".into());
            };
            assert!((first - written_turn_value(position, column)).abs() <= bound);
            let other = written_turn_value(position, TURN_CARDS + column);
            assert!((second - other).abs() <= bound);
            assert!((first - second).abs() > 1e-6);
            looked_up += 1;
        }
    }
    assert!(looked_up > 200, "{looked_up}");

    // With other suits: the flop, the hand and the turn card are renamed
    // together, and the lookup gives the values of the canonical cards.
    let renamed = |card: Card, permutation: &SuitPermutation| permutation.apply(card);
    let held = hand("Ah Qd")?;
    let turn: Card = "9s".parse()?;
    let expected = reader.turn_values(canonical, 7, turn, held)?;
    assert!(expected.is_found());
    let mut renamings = 0;
    for permutation in SuitPermutation::ALL {
        let actual = canonical.map(|card| renamed(card, &permutation));
        let found = reader.turn_values(
            actual,
            7,
            renamed(turn, &permutation),
            held.map(|card| renamed(card, &permutation)),
        )?;
        assert_eq!(found, expected);
        renamings += 1;
    }
    assert_eq!(renamings, 24);

    // What the pack does not hold, and cards that do not fit.
    assert_eq!(
        reader.turn_values(canonical, 9, turn, held)?,
        Lookup::NotCovered
    );
    let on_the_flop = reader.turn_values(canonical, 7, canonical[0], held);
    assert!(matches!(on_the_flop, Err(ReaderError::InvalidCards)));
    let in_the_hand = reader.turn_values(canonical, 7, held[0], held);
    assert!(matches!(in_the_hand, Err(ReaderError::InvalidCards)));
    // A block of the kind with another number of values for a hand.
    let narrow = reader.turn_values(canonical, 8, turn, held);
    assert!(
        matches!(narrow, Err(ReaderError::TurnValues(3))),
        "{narrow:?}"
    );
    let key = Key::new(stored, 8, BlockKind::TURN_VALUES)?;
    assert!(matches!(
        reader.block(&key),
        Err(ReaderError::TurnValues(3))
    ));
    assert_eq!(
        ReaderError::TurnValues(3).to_string(),
        "a block of values at the start of the turn has 3 values for a hand, and the kind has 98"
    );

    // Several hands with one read give what the single lookups give.
    let several = [hand("Ah Qd")?, hand("3c 3s")?, hand("Td 9d")?];
    let Lookup::Found(together) = reader.turn_values_of(canonical, 7, turn, &several)? else {
        return Err("the pack holds the values".into());
    };
    assert_eq!(together.len(), 3);
    for (held, pair) in several.iter().zip(&together) {
        assert_eq!(
            reader.turn_values(canonical, 7, turn, *held)?,
            Lookup::Found(*pair)
        );
    }
    assert_ne!(together[0], together[1]);
    let none = reader.turn_values_of(canonical, 7, turn, &[])?;
    assert_eq!(none, Lookup::Found(Vec::new()));
    let with_the_turn = [hand("Ah Qd")?, [turn, canonical[0]]];
    let invalid = reader.turn_values_of(canonical, 7, turn, &with_the_turn);
    assert!(matches!(invalid, Err(ReaderError::InvalidCards)));
    Ok(())
}
