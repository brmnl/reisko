//! Writing a pack to bytes and checking a whole pack.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use sha2::{Digest, Sha256};

use crate::format::length;
use crate::{
    ALIGNMENT, Header, IndexEntry, Key, Manifest, PackError, PackInfo, PackPart, find_entry,
    parse_index,
};

/// Collects the blocks of a pack and writes the pack to bytes.
///
/// The blocks are stored in the order of their keys, whatever the order in
/// which they were added. The same blocks and the same statement always
/// give the same bytes.
///
/// The writer does not look into the blocks. [`FrequencyBlock::encode`] and
/// [`ValueBlock::encode`] produce the blocks of the kinds that this crate
/// defines.
///
/// # Examples
///
/// ```
/// use reisko_store::{BlockKind, FrequencyBlock, Key, Pack, PackInfo, PackWriter, Precision};
///
/// let flop = [0, 21, 46];
/// let mut writer = PackWriter::new();
/// let block = FrequencyBlock::encode(&[0.5, 0.5, 1.0, 0.0], 2, Precision::Bits8)?;
/// writer.add(Key::new(flop, 0, BlockKind::FREQUENCIES)?, block)?;
///
/// let info = PackInfo::new("0.1.0", "2026-12-23")
///     .with_exploitability(flop, 0.004)
///     .with_license("CC-BY-4.0")
///     .with_origin("Example Lab", "job.json");
/// let bytes = writer.finish(&info)?;
///
/// let pack = Pack::parse(&bytes)?;
/// assert_eq!(pack.entries().len(), 1);
/// assert_eq!(pack.manifest().info(), &info);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// [`FrequencyBlock::encode`]: crate::FrequencyBlock::encode
/// [`ValueBlock::encode`]: crate::ValueBlock::encode
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackWriter {
    blocks: BTreeMap<Key, Vec<u8>>,
}

impl PackWriter {
    /// Returns a writer without blocks.
    #[must_use]
    pub fn new() -> PackWriter {
        PackWriter::default()
    }

    /// Adds a block under a key.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::DuplicateKey`] if a block with the key was
    /// added before, and [`PackError::TooLarge`] if the block has more than
    /// [`MAX_BLOCK_LEN`](crate::MAX_BLOCK_LEN) bytes.
    pub fn add(&mut self, key: Key, block: Vec<u8>) -> Result<(), PackError> {
        if u32::try_from(block.len()).map_or(true, |length| length > crate::MAX_BLOCK_LEN) {
            return Err(PackError::TooLarge);
        }
        match self.blocks.entry(key) {
            Entry::Occupied(_) => Err(PackError::DuplicateKey(key)),
            Entry::Vacant(place) => {
                place.insert(block);
                Ok(())
            }
        }
    }

    /// Returns the number of blocks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Returns `true` if no block was added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Writes the pack: header, index, blocks and manifest.
    ///
    /// The manifest holds the statement of the producer, the format version
    /// and the content hashes of the index and the blocks.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::InvalidManifest`] if the statement is not
    /// complete or not valid, and [`PackError::TooLarge`] if the pack is
    /// larger than the format can express.
    pub fn finish(&self, info: &PackInfo) -> Result<Vec<u8>, PackError> {
        let count = u64::try_from(self.blocks.len()).map_err(|_| PackError::TooLarge)?;
        let blocks_offset = Header::new(count, 0, &[])?.blocks_offset();

        let mut index = Vec::new();
        let mut blocks: Vec<u8> = Vec::new();
        for (key, block) in &self.blocks {
            let offset = blocks_offset
                .checked_add(length(&blocks))
                .ok_or(PackError::TooLarge)?;
            index.extend_from_slice(&IndexEntry::stored(*key, offset, block)?.to_bytes());
            blocks.extend_from_slice(block);
            while !length(&blocks).is_multiple_of(ALIGNMENT) {
                blocks.push(0);
            }
        }

        let manifest = Manifest::new(info.clone(), &sha256(&index), &sha256(&blocks))?.to_json()?;
        let header = Header::new(count, length(&blocks), &manifest)?.with_index(&index);
        let mut bytes = header.to_bytes().to_vec();
        bytes.extend_from_slice(&index);
        bytes.extend_from_slice(&blocks);
        bytes.extend_from_slice(&manifest);
        Ok(bytes)
    }
}

/// A whole pack in memory, checked in full.
///
/// [`Pack::parse`] checks everything that the format says, including the
/// checksum of every block and the content hashes of the manifest. It is
/// for tools that verify, compare or convert packs. A reader that serves
/// lookups reads the header, the index and single blocks instead, with
/// [`Header::parse`], [`parse_index`] and [`IndexEntry::matches`].
///
/// See [`PackWriter`] for an example.
#[derive(Debug, Clone, PartialEq)]
pub struct Pack<'a> {
    bytes: &'a [u8],
    header: Header,
    entries: Vec<IndexEntry>,
    manifest: Manifest,
}

impl<'a> Pack<'a> {
    /// Reads and checks a pack.
    ///
    /// The bytes of the blocks are not copied and not interpreted.
    ///
    /// # Errors
    ///
    /// Returns a [`PackError`] for any deviation from the format: input
    /// that is shorter or longer than the pack, a wrong magic number, an
    /// unknown format version, a wrong checksum of the header, the index,
    /// a block or the manifest, an index that is not sorted, blocks that
    /// lie outside the pack, overlap or leave gaps, padding that is not 0,
    /// a manifest that is not valid, and content hashes that do not match.
    pub fn parse(bytes: &'a [u8]) -> Result<Pack<'a>, PackError> {
        let header = Header::parse(bytes)?;
        let found = length(bytes);
        let needed = header.file_len();
        if found < needed {
            return Err(PackError::Truncated { needed, found });
        }
        if found > needed {
            return Err(PackError::TrailingBytes(found - needed));
        }

        let index = part(bytes, header.index_offset(), header.index_len())?;
        let entries = parse_index(&header, index)?;
        for (position, entry) in (0..).zip(&entries) {
            let block = part(bytes, entry.offset(), u64::from(entry.length()))?;
            if !entry.matches(block) {
                return Err(PackError::BlockChecksum(position));
            }
            let padded = entry.end().next_multiple_of(ALIGNMENT);
            let padding = part(bytes, entry.end(), padded - entry.end())?;
            if padding.iter().any(|&byte| byte != 0) {
                return Err(PackError::Padding(position));
            }
        }

        let json = part(bytes, header.manifest_offset(), header.manifest_len())?;
        if crate::crc32(json) != header.manifest_crc() {
            return Err(PackError::ManifestChecksum);
        }
        let manifest = Manifest::from_json(json).map_err(|error| match error {
            PackError::UnsupportedVersion(manifest) => PackError::VersionMismatch {
                header: header.version(),
                manifest,
            },
            other => other,
        })?;

        let blocks = part(bytes, header.blocks_offset(), header.blocks_len())?;
        if sha256(index) != manifest.index_sha256() {
            return Err(PackError::HashMismatch(PackPart::Index));
        }
        if sha256(blocks) != manifest.blocks_sha256() {
            return Err(PackError::HashMismatch(PackPart::Blocks));
        }
        Ok(Pack {
            bytes,
            header,
            entries,
            manifest,
        })
    }

    /// Returns the header.
    #[must_use]
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the entries of the index, in the order of their keys.
    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Returns the manifest.
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Returns the bytes of the block with the given key, or `None` if the
    /// pack does not hold it.
    #[must_use]
    pub fn block(&self, key: &Key) -> Option<&'a [u8]> {
        self.bytes_of(find_entry(&self.entries, key)?)
    }

    /// Returns all blocks with their keys, in the order of the keys.
    pub fn blocks(&self) -> impl Iterator<Item = (Key, &'a [u8])> + '_ {
        self.entries
            .iter()
            .filter_map(|entry| Some((entry.key(), self.bytes_of(entry)?)))
    }

    fn bytes_of(&self, entry: &IndexEntry) -> Option<&'a [u8]> {
        part(self.bytes, entry.offset(), u64::from(entry.length())).ok()
    }
}

/// Returns `len` bytes from `offset`.
fn part(bytes: &[u8], offset: u64, len: u64) -> Result<&[u8], PackError> {
    let truncated = PackError::Truncated {
        needed: offset.saturating_add(len),
        found: length(bytes),
    };
    let (Ok(start), Ok(len)) = (usize::try_from(offset), usize::try_from(len)) else {
        return Err(truncated);
    };
    start
        .checked_add(len)
        .and_then(|end| bytes.get(start..end))
        .ok_or(truncated)
}

/// Returns the SHA-256 hash of some bytes in lowercase hexadecimal.
fn sha256(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0xF)]));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_inputs_have_their_published_hashes() {
        // The test vectors of the standard for the empty input and "abc".
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_part_must_lie_inside_the_bytes() {
        let bytes = [1, 2, 3, 4];
        assert_eq!(part(&bytes, 1, 2), Ok(&bytes[1..3]));
        assert_eq!(part(&bytes, 4, 0), Ok(&bytes[4..]));
        assert_eq!(
            part(&bytes, 3, 2),
            Err(PackError::Truncated {
                needed: 5,
                found: 4
            })
        );
        assert_eq!(
            part(&bytes, u64::MAX, 2),
            Err(PackError::Truncated {
                needed: u64::MAX,
                found: 4
            })
        );
    }
}
