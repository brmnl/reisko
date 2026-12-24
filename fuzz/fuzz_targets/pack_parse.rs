//! Fuzz target for the parser of packs.
//!
//! Any bytes must give a pack or an error, never a panic. A pack that is
//! accepted must read the same when its blocks are written again, and its
//! blocks of known kinds must decode or fail without a panic.

#![no_main]

use libfuzzer_sys::fuzz_target;
use reisko_store::{
    BlockKind, FrequencyBlock, Header, IndexCheck, Pack, PackWriter, ValueBlock, parse_index,
};

fuzz_target!(|data: &[u8]| {
    // The parts that a reader of a file checks on their own.
    if let Ok(header) = Header::parse(data) {
        let index = usize::try_from(header.index_len())
            .ok()
            .and_then(|length| data.get(96..96usize.checked_add(length)?));
        if let Some(index) = index {
            // The check in parts accepts an index exactly when the check of
            // the whole does, and gives the same entries.
            let whole = parse_index(&header, index);
            let part = 32 * (1 + usize::from(data.first().copied().unwrap_or(0) % 7));
            let mut check = IndexCheck::new(&header);
            let pushed = index.chunks(part).try_for_each(|part| check.push(part));
            let in_parts = pushed.and_then(|()| check.finish());
            assert_eq!(whole.is_ok(), in_parts.is_ok());
            if let (Ok(whole), Ok(in_parts)) = (whole, in_parts) {
                assert_eq!(whole, in_parts);
            }
        }
    }

    let Ok(pack) = Pack::parse(data) else {
        return;
    };
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        if key.kind() == BlockKind::FREQUENCIES {
            if let Ok(block) = FrequencyBlock::parse(block) {
                let _ = block.decode();
            }
        } else if key.kind() == BlockKind::VALUES || key.kind() == BlockKind::TURN_VALUES {
            if let Ok(block) = ValueBlock::parse(block) {
                let _ = block.decode();
            }
        }
        assert!(writer.add(key, block.to_vec()).is_ok());
    }

    // The container has one layout for a set of blocks, so the parts before
    // the manifest come out as they went in. The manifest can differ in its
    // spacing.
    let written = writer
        .finish(pack.manifest().info())
        .expect("a parsed pack can be written");
    let again = Pack::parse(&written).expect("a written pack can be parsed");
    assert_eq!(again.entries(), pack.entries());
    assert_eq!(again.manifest(), pack.manifest());
    let blocks_end = usize::try_from(pack.header().manifest_offset()).expect("inside the input");
    assert_eq!(written[96..blocks_end], data[96..blocks_end]);
});
