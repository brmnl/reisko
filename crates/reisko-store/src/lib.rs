//! Storage of strategy data for the Reisko GTO Solver.
//!
//! Strategy data is stored in packs. A pack holds the flop decisions of one
//! situation, is immutable and carries a manifest. This crate defines the
//! pack format and the quantization of the numbers in it.
//!
//! This crate is pure: it does no I/O, uses no randomness, does not read
//! the clock and has no global state. Bytes go in and bytes come out, and
//! the same input always gives the same bytes.
//!
//! # Features
//!
//! - Without features, the crate has what a reader of packs needs: the
//!   header, the index, the blocks, the checksum and the quantization. It
//!   depends on `thiserror` only.
//! - `manifest` adds the typed manifest, [`Manifest`] and [`PackInfo`],
//!   read from and written as JSON with `serde` and `serde_json`.
//! - `write` adds [`PackWriter`], and [`Pack`] for checking a whole pack
//!   with its content hashes, which use `sha2`. It includes `manifest`.
//!
//! # Quantization
//!
//! Each stored number takes 8 or 16 bits, chosen with a [`Precision`].
//!
//! - [`encode_frequencies`] stores the frequencies of each hand as whole
//!   steps of 1/256 or 1/65,536 that sum to one. The decoded frequencies are
//!   never negative and sum to one exactly.
//! - [`encode_values`] stores values as steps between the smallest and the
//!   largest value of a block, with one offset and one scale per block.
//!
//! Each encoding has a largest error, stated as a formula:
//! [`Precision::frequency_error`] and [`Precision::value_error`].
//!
//! # Pack format, version 1
//!
//! All numbers are little-endian. All positions count bytes from the start
//! of the pack. A pack has four parts in this order, without gaps:
//!
//! | Part | Position | Length |
//! |---|---|---|
//! | Header | 0 | 96 |
//! | Index | 96 | 32 per block |
//! | Blocks | after the index | a multiple of 8 |
//! | Manifest | after the blocks | to the end of the pack |
//!
//! ## Header
//!
//! | Position | Bytes | Content |
//! |---|---|---|
//! | 0 | 8 | Magic number: the ASCII text `REISKOPK` |
//! | 8 | 4 | Format version: 1 |
//! | 12 | 4 | Length of the header: 96 |
//! | 16 | 8 | Length of the pack |
//! | 24 | 8 | Position of the index: 96 |
//! | 32 | 8 | Number of entries of the index |
//! | 40 | 8 | Position of the blocks |
//! | 48 | 8 | Length of the blocks, with their padding |
//! | 56 | 8 | Position of the manifest |
//! | 64 | 8 | Length of the manifest |
//! | 72 | 4 | CRC-32 of the index |
//! | 76 | 4 | CRC-32 of the manifest |
//! | 80 | 12 | Reserved: 0 |
//! | 92 | 4 | CRC-32 of the bytes 0 to 91 of the header |
//!
//! ## Index
//!
//! One entry per block, sorted by key in strictly ascending order, so that
//! a block is found by binary search. A key is a flop, a node and a kind,
//! compared in this order. See [`Key`].
//!
//! | Position | Bytes | Content |
//! |---|---|---|
//! | 0 | 3 | Flop: the card identifiers of the canonical flop, ascending |
//! | 3 | 1 | Reserved: 0 |
//! | 4 | 4 | Node: the number of the decision node |
//! | 8 | 2 | Kind of the block. See [`BlockKind`] |
//! | 10 | 2 | Encoding of the block. See [`Encoding`] |
//! | 12 | 4 | Length of the block in the pack |
//! | 16 | 8 | Position of the block |
//! | 24 | 4 | CRC-32 of the bytes of the block in the pack |
//! | 28 | 4 | Length of the block after its encoding is undone |
//!
//! ## Blocks
//!
//! The blocks are stored in the order of the index. The first block starts
//! where the index ends. Every block starts at a multiple of 8, and the
//! bytes between the end of a block and the next multiple of 8 are 0. So a
//! set of blocks has exactly one layout, and blocks cannot overlap.
//!
//! The container does not look into a block. The kind says what the bytes
//! mean: see [`BlockKind`] for the three kinds of this version,
//! [`FrequencyBlock`] and [`ValueBlock`] for their bytes, and
//! [`hand_index`] for the order of the hands in them. The third kind,
//! [`BlockKind::TURN_VALUES`], holds the values of the hands at the start
//! of the turn for a safe re-solve. A pack has these blocks only if its
//! job asks for them. A reader skips blocks of a kind or an encoding that
//! it does not know.
//!
//! A block has at most [`MAX_BLOCK_LEN`] bytes, which is 1 MiB.
//!
//! ## Manifest
//!
//! The manifest is JSON text in UTF-8. See [`Manifest`] for its fields. It
//! holds the SHA-256 hashes of the index and of the blocks. It has at most
//! [`MAX_MANIFEST_LEN`] bytes, which is 4 MiB.
//!
//! ## Integrity
//!
//! The format has two levels of checks. Neither is a signature.
//!
//! - The CRC-32 checksums ([`crc32`]) cover the header, the index, the
//!   manifest and every block. They let a reader notice accidental damage
//!   in everything it reads, without reading the whole pack.
//! - The SHA-256 content hashes in the manifest name the content of the
//!   pack. Tools use them to verify and compare packs and to trace a result
//!   to its data.
//!
//! # Examples
//!
//! ```
//! use reisko_store::{Precision, decode_frequencies, encode_frequencies};
//!
//! // Two hands with three actions each: fold, call, raise.
//! let frequencies = [0.7, 0.2, 0.1, 0.0, 0.0, 1.0];
//! let bytes = encode_frequencies(&frequencies, 3, Precision::Bits8)?;
//! assert_eq!(bytes.len(), 6);
//!
//! let decoded = decode_frequencies(&bytes, 3, Precision::Bits8)?;
//! for hand in decoded.chunks(3) {
//!     assert_eq!(hand.iter().sum::<f64>(), 1.0);
//! }
//! // No frequency is off by more than two thirds of a step of 1/256.
//! let bound = Precision::Bits8.frequency_error(3);
//! for (decoded, exact) in decoded.iter().zip(&frequencies) {
//!     assert!((decoded - exact).abs() <= bound);
//! }
//! # Ok::<(), reisko_store::QuantizeError>(())
//! ```
//!
//! Reading the parts of a pack one by one, as a reader of a file does:
//!
//! ```
//! use reisko_store::{
//!     BlockKind, FrequencyBlock, Header, IndexEntry, Key, Precision, find_entry, parse_index,
//! };
//!
//! // A pack with one block and an empty manifest, put together by hand.
//! let key = Key::new([0, 21, 46], 7, BlockKind::FREQUENCIES)?;
//! let block = FrequencyBlock::encode(&[0.25, 0.75], 2, Precision::Bits8)?;
//! let entry = IndexEntry::stored(key, 96 + 32, &block)?;
//! let index = entry.to_bytes();
//! let header = Header::new(1, 8, b"{}")?.with_index(&index);
//! let mut pack = header.to_bytes().to_vec();
//! pack.extend_from_slice(&index);
//! pack.extend_from_slice(&block);
//! pack.extend_from_slice(&[0, 0, b'{', b'}']);
//!
//! // The header says where the index is, and the index where the block is.
//! let header = Header::parse(&pack[..96])?;
//! let entries = parse_index(&header, &pack[96..128])?;
//! let entry = find_entry(&entries, &key).ok_or("the pack does not hold the block")?;
//! let block = &pack[128..134];
//! assert!(entry.matches(block));
//! assert_eq!(FrequencyBlock::parse(block)?.hand(0)?, [0.25, 0.75]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod block;
mod crc;
mod format;
#[cfg(feature = "manifest")]
mod manifest;
#[cfg(feature = "write")]
mod pack;
mod quantize;

pub use block::{
    BlockError, FrequencyBlock, HANDS_PER_FLOP, TURN_CARDS, TURN_VALUE_COLUMNS, ValueBlock,
    hand_index, hands, turn_index,
};
pub use crc::crc32;
pub use format::{
    ALIGNMENT, BlockKind, ENTRY_LEN, Encoding, FORMAT_VERSION, HEADER_LEN, Header, IndexCheck,
    IndexEntry, Key, MAGIC, MAX_BLOCK_LEN, MAX_MANIFEST_LEN, PackError, PackPart, find_entry,
    parse_index,
};
#[cfg(feature = "manifest")]
pub use manifest::{Manifest, PackInfo};
#[cfg(feature = "write")]
pub use pack::{Pack, PackWriter};
pub use quantize::{
    Precision, QuantizeError, decode_frequencies, decode_values, encode_frequencies, encode_values,
};
