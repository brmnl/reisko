//! The container of the pack format: header, keys and index.
//!
//! See the crate documentation for the layout of a pack.

use crate::crc::Running;
use crate::crc32;

/// The first eight bytes of every pack.
pub const MAGIC: [u8; 8] = *b"REISKOPK";

/// The version of the pack format that this crate writes.
pub const FORMAT_VERSION: u32 = 1;

/// The number of bytes of the header of a pack.
pub const HEADER_LEN: usize = HEADER_BYTES as usize;

/// The number of bytes of one entry of the index of a pack.
pub const ENTRY_LEN: usize = ENTRY_BYTES as usize;

/// The length of the header as it is stored in the header.
const HEADER_BYTES: u32 = 96;

/// The length of an entry of the index.
const ENTRY_BYTES: u32 = 32;

/// Every block of a pack starts at a multiple of this number of bytes from
/// the start of the pack.
pub const ALIGNMENT: u64 = 8;

/// The number of cards in a deck.
const CARDS: u8 = 52;

/// The bytes of the header that its checksum covers.
const HEADER_CHECKED: usize = HEADER_LEN - 4;

/// The error returned when the bytes of a pack are not valid, or when a pack
/// cannot be written.
///
/// Entries of the index are identified by their position, starting at 0.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PackError {
    /// The input ends before the part that is read.
    #[error("the pack is truncated: {needed} bytes are needed, {found} are there")]
    Truncated {
        /// The number of bytes that the part needs.
        needed: u64,
        /// The number of bytes that are there.
        found: u64,
    },
    /// The input has bytes after the end of the pack.
    #[error("the pack has {0} bytes after its end")]
    TrailingBytes(u64),
    /// The input does not start with the magic number of a pack.
    #[error("the input is not a pack: wrong magic number")]
    BadMagic,
    /// The pack has a format version that this crate does not know.
    #[error("the format version {0} is not supported")]
    UnsupportedVersion(u32),
    /// A fixed field of the header has a wrong value, or a reserved byte of
    /// the header is not 0.
    #[error("the header of the pack is invalid")]
    InvalidHeader,
    /// The checksum of the header does not match its bytes.
    #[error("the header of the pack is damaged: wrong checksum")]
    HeaderChecksum,
    /// The parts of the pack do not follow each other as the format says, or
    /// their sizes do not add up.
    #[error("the parts of the pack do not fit together")]
    InvalidLayout,
    /// The checksum of the index does not match its bytes.
    #[error("the index of the pack is damaged: wrong checksum")]
    IndexChecksum,
    /// An entry of the index has an invalid key, a reserved byte that is not
    /// 0, or lengths that contradict its encoding.
    #[error("entry {0} of the index is invalid")]
    InvalidEntry(u64),
    /// An entry of the index does not have a larger key than the entry
    /// before it.
    #[error("entry {0} of the index is out of order")]
    IndexOrder(u64),
    /// A block lies outside the part of the pack that holds the blocks.
    #[error("the block of entry {0} lies outside the pack")]
    BlockOutOfBounds(u64),
    /// A block starts before the end of the block before it.
    #[error("the block of entry {0} overlaps the block before it")]
    BlockOverlap(u64),
    /// A block does not start at the first aligned position after the block
    /// before it.
    #[error("the block of entry {0} is not where the format puts it")]
    BlockMisplaced(u64),
    /// The checksum of a block does not match its bytes.
    #[error("the block of entry {0} is damaged: wrong checksum")]
    BlockChecksum(u64),
    /// A padding byte between two blocks is not 0.
    #[error("the padding after the block of entry {0} is not zero")]
    Padding(u64),
    /// The checksum of the manifest does not match its bytes.
    #[error("the manifest of the pack is damaged: wrong checksum")]
    ManifestChecksum,
    /// The manifest is not valid. The text names the reason and is at most
    /// 120 characters long.
    #[error("the manifest of the pack is invalid: {0}")]
    InvalidManifest(String),
    /// The manifest states another format version than the header.
    #[error("the header has format version {header}, the manifest {manifest}")]
    VersionMismatch {
        /// The format version of the header.
        header: u32,
        /// The format version of the manifest.
        manifest: u32,
    },
    /// A content hash of the manifest does not match the bytes of the pack.
    #[error("the content hash of the {0} does not match")]
    HashMismatch(PackPart),
    /// The card identifiers of a flop are not below 52 and ascending, or a
    /// block kind is 0.
    #[error("the key of a block is invalid")]
    InvalidKey,
    /// Two blocks were added with the same key.
    #[error("two blocks have the key {0:?}")]
    DuplicateKey(Key),
    /// A block or the pack is larger than the format can express.
    #[error("a block or the pack is too large")]
    TooLarge,
}

/// A part of a pack that has a content hash in the manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PackPart {
    /// The index.
    Index,
    /// The blocks, with the padding between them.
    Blocks,
}

impl std::fmt::Display for PackPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PackPart::Index => "index",
            PackPart::Blocks => "blocks",
        })
    }
}

/// The kind of a block: what its bytes mean.
///
/// The container of a pack does not look into a block. The kind tells a
/// reader how to read it. Kinds are numbers, so that later versions of the
/// software can add kinds without a new format version:
///
/// | Number | Meaning |
/// |---|---|
/// | 0 | Not a kind. Never stored. |
/// | 1 | Action frequencies per hand: [`BlockKind::FREQUENCIES`] |
/// | 2 | Action values per hand: [`BlockKind::VALUES`] |
/// | 3 | Values per hand at the start of the turn: [`BlockKind::TURN_VALUES`] |
/// | 4 to 32,767 | Reserved for kinds that this project defines later |
/// | 32,768 to 65,535 | Free for private and experimental use |
///
/// A reader that does not know a kind skips its blocks.
///
/// # Examples
///
/// ```
/// use reisko_store::BlockKind;
///
/// assert_eq!(BlockKind::FREQUENCIES.number(), 1);
/// assert!(BlockKind::VALUES.is_known());
///
/// let later = BlockKind::new(700).ok_or("0 is not a kind")?;
/// assert!(!later.is_known());
/// assert!(BlockKind::new(0).is_none());
/// # Ok::<(), &str>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockKind(u16);

impl BlockKind {
    /// The action frequencies of the hands of a decision. See
    /// [`FrequencyBlock`](crate::FrequencyBlock).
    pub const FREQUENCIES: BlockKind = BlockKind(1);

    /// The action values of the hands of a decision. See
    /// [`ValueBlock`](crate::ValueBlock).
    pub const VALUES: BlockKind = BlockKind(2);

    /// The values of the hands of both players at the start of the turn,
    /// for every turn card. A safe re-solve of the turn needs them.
    ///
    /// The node of the key is the node at which the turn card is dealt: the
    /// end of a line of the flop. The block is a
    /// [`ValueBlock`](crate::ValueBlock) with
    /// [`TURN_VALUE_COLUMNS`](crate::TURN_VALUE_COLUMNS) values per hand. The
    /// first 49 are those of the player out of position, one for each turn
    /// card in the order of [`turn_index`](crate::turn_index). The next 49
    /// are those of the player in position. The value of a hand that holds
    /// the turn card is 0.
    ///
    /// A value is the best response value of the hand at the start of the
    /// turn against the stored strategy of the other player, in chips, with
    /// the chips that the player put in before the turn counted back in.
    /// This is the value that the re-solving of Burch, Johanson and Bowling
    /// (2014) gives a hand for ending the game.
    pub const TURN_VALUES: BlockKind = BlockKind(3);

    /// Returns the kind with the given number, or `None` for 0.
    #[must_use]
    pub const fn new(number: u16) -> Option<BlockKind> {
        if number == 0 {
            None
        } else {
            Some(BlockKind(number))
        }
    }

    /// Returns the number of the kind.
    #[must_use]
    pub const fn number(self) -> u16 {
        self.0
    }

    /// Returns `true` if this crate can read blocks of the kind.
    #[must_use]
    pub const fn is_known(self) -> bool {
        matches!(self.0, 1..=3)
    }
}

/// The key of a block: a canonical flop, a decision node and a block kind.
///
/// Keys are ordered by flop, then node, then kind. The index of a pack is
/// sorted in this order.
///
/// # The flop
///
/// The flop is given by the identifiers of its three cards, in ascending
/// order. A card identifier is `rank * 4 + suit`, from 0 for the two of
/// clubs to 51 for the ace of spades, as in `reisko-cards`. The three cards
/// must be the canonical flop that `reisko_cards::canonical_flop` returns,
/// so that all suit patterns of a flop share one key. This crate does not
/// depend on `reisko-cards`. It checks that the identifiers are valid and
/// ascending, and not that the flop is canonical.
///
/// # The node
///
/// The node is the number of the decision in the betting tree of the
/// situation of the pack. The container does not interpret it.
///
/// # Examples
///
/// ```
/// use reisko_store::{BlockKind, Key};
///
/// // The flop 2c 7d Kh has the card identifiers 0, 21 and 46.
/// let key = Key::new([0, 21, 46], 3, BlockKind::FREQUENCIES)?;
/// assert_eq!(key.flop(), [0, 21, 46]);
/// assert_eq!(key.node(), 3);
///
/// // Cards must be ascending and below 52.
/// assert!(Key::new([21, 0, 46], 3, BlockKind::FREQUENCIES).is_err());
/// assert!(Key::new([0, 21, 52], 3, BlockKind::FREQUENCIES).is_err());
/// # Ok::<(), reisko_store::PackError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    flop: [u8; 3],
    node: u32,
    kind: BlockKind,
}

impl Key {
    /// Builds a key from the card identifiers of a canonical flop, a node
    /// and a kind.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::InvalidKey`] if the card identifiers are not
    /// below 52 and strictly ascending.
    pub fn new(flop: [u8; 3], node: u32, kind: BlockKind) -> Result<Key, PackError> {
        let [first, second, third] = flop;
        if first < second && second < third && third < CARDS {
            Ok(Key { flop, node, kind })
        } else {
            Err(PackError::InvalidKey)
        }
    }

    /// Returns the card identifiers of the flop, in ascending order.
    #[must_use]
    pub const fn flop(&self) -> [u8; 3] {
        self.flop
    }

    /// Returns the number of the decision node.
    #[must_use]
    pub const fn node(&self) -> u32 {
        self.node
    }

    /// Returns the kind of the block.
    #[must_use]
    pub const fn kind(&self) -> BlockKind {
        self.kind
    }
}

/// How the bytes of a block are stored.
///
/// Format version 1 defines one encoding, [`Encoding::STORED`]: the bytes of
/// the block as they are. The number leaves room for compressed encodings.
/// A reader that does not know an encoding skips the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Encoding(u16);

impl Encoding {
    /// The bytes of the block as they are.
    pub const STORED: Encoding = Encoding(0);

    /// Returns the encoding with the given number.
    #[must_use]
    pub const fn new(number: u16) -> Encoding {
        Encoding(number)
    }

    /// Returns the number of the encoding.
    #[must_use]
    pub const fn number(self) -> u16 {
        self.0
    }

    /// Returns `true` if this crate can read blocks with the encoding.
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 == 0
    }
}

/// The header of a pack: the format version and where the parts are.
///
/// See the crate documentation for the bytes of the header.
///
/// # Examples
///
/// ```
/// use reisko_store::{HEADER_LEN, Header};
///
/// // A pack without blocks and with a manifest of two bytes.
/// let header = Header::new(0, 0, b"{}")?;
/// let bytes = header.to_bytes();
/// assert_eq!(bytes.len(), HEADER_LEN);
/// assert_eq!(&bytes[..8], b"REISKOPK");
/// assert_eq!(Header::parse(&bytes)?, header);
/// assert_eq!(header.file_len(), 98);
/// # Ok::<(), reisko_store::PackError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    index_count: u64,
    blocks_len: u64,
    manifest_len: u64,
    index_crc: u32,
    manifest_crc: u32,
}

impl Header {
    /// Builds the header of a pack from the number of entries of the index,
    /// the checksum of the index, the length of the part with the blocks,
    /// and the bytes of the manifest.
    ///
    /// This is for writers. The checksum of the index is 0 here and set
    /// with [`Header::with_index`], because the index is built after the
    /// blocks are placed.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::InvalidLayout`] if the length of the blocks is
    /// not a multiple of [`ALIGNMENT`], and [`PackError::TooLarge`] if the
    /// manifest has more than [`MAX_MANIFEST_LEN`] bytes or the length of
    /// the pack does not fit in 64 bits.
    pub fn new(index_count: u64, blocks_len: u64, manifest: &[u8]) -> Result<Header, PackError> {
        let manifest_len = u64::try_from(manifest.len()).map_err(|_| PackError::TooLarge)?;
        if manifest_len > MAX_MANIFEST_LEN {
            return Err(PackError::TooLarge);
        }
        let header = Header {
            index_count,
            blocks_len,
            manifest_len,
            index_crc: 0,
            manifest_crc: crc32(manifest),
        };
        if !blocks_len.is_multiple_of(ALIGNMENT) {
            return Err(PackError::InvalidLayout);
        }
        header.checked_file_len().ok_or(PackError::TooLarge)?;
        Ok(header)
    }

    /// Returns the header with the checksum of the given bytes of the
    /// index.
    #[must_use]
    pub fn with_index(mut self, index: &[u8]) -> Header {
        self.index_crc = crc32(index);
        self
    }

    /// Reads and checks the header at the start of a pack. Bytes after the
    /// header are ignored.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::Truncated`] if there are fewer than
    /// [`HEADER_LEN`] bytes, [`PackError::BadMagic`] for another magic
    /// number, [`PackError::UnsupportedVersion`] for another format version,
    /// [`PackError::HeaderChecksum`] if the checksum is wrong,
    /// [`PackError::InvalidHeader`] if a fixed field or a reserved byte is
    /// wrong, [`PackError::InvalidLayout`] if the parts do not follow each
    /// other as the format says, and [`PackError::TooLarge`] if the
    /// manifest has more than [`MAX_MANIFEST_LEN`] bytes.
    pub fn parse(bytes: &[u8]) -> Result<Header, PackError> {
        let Some(header) = bytes.first_chunk::<HEADER_LEN>() else {
            return Err(PackError::Truncated {
                needed: u64::from(HEADER_BYTES),
                found: length(bytes),
            });
        };
        let mut fields = Fields(header);
        if fields.take::<8>() != MAGIC {
            return Err(PackError::BadMagic);
        }
        let version = fields.u32();
        if version != FORMAT_VERSION {
            return Err(PackError::UnsupportedVersion(version));
        }
        let (checked, checksum) = header.split_at(HEADER_CHECKED);
        if checksum != crc32(checked).to_le_bytes() {
            return Err(PackError::HeaderChecksum);
        }

        let header_len = fields.u32();
        let file_len = fields.u64();
        let index_offset = fields.u64();
        let index_count = fields.u64();
        let blocks_offset = fields.u64();
        let blocks_len = fields.u64();
        let manifest_offset = fields.u64();
        let manifest_len = fields.u64();
        let index_crc = fields.u32();
        let manifest_crc = fields.u32();
        let reserved = fields.take::<12>();
        if header_len != HEADER_BYTES || reserved != [0; 12] {
            return Err(PackError::InvalidHeader);
        }
        let parsed = Header {
            index_count,
            blocks_len,
            manifest_len,
            index_crc,
            manifest_crc,
        };
        let consistent = index_offset == parsed.index_offset()
            && blocks_len.is_multiple_of(ALIGNMENT)
            && parsed.checked_blocks_offset() == Some(blocks_offset)
            && parsed.checked_manifest_offset() == Some(manifest_offset)
            && parsed.checked_file_len() == Some(file_len);
        if !consistent {
            return Err(PackError::InvalidLayout);
        }
        if manifest_len > MAX_MANIFEST_LEN {
            return Err(PackError::TooLarge);
        }
        Ok(parsed)
    }

    /// Returns the bytes of the header.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let mut bytes = Vec::with_capacity(HEADER_LEN);
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        bytes.extend_from_slice(&HEADER_BYTES.to_le_bytes());
        bytes.extend_from_slice(&self.file_len().to_le_bytes());
        bytes.extend_from_slice(&self.index_offset().to_le_bytes());
        bytes.extend_from_slice(&self.index_count.to_le_bytes());
        bytes.extend_from_slice(&self.blocks_offset().to_le_bytes());
        bytes.extend_from_slice(&self.blocks_len.to_le_bytes());
        bytes.extend_from_slice(&self.manifest_offset().to_le_bytes());
        bytes.extend_from_slice(&self.manifest_len.to_le_bytes());
        bytes.extend_from_slice(&self.index_crc.to_le_bytes());
        bytes.extend_from_slice(&self.manifest_crc.to_le_bytes());
        bytes.extend_from_slice(&[0; 12]);
        bytes.extend_from_slice(&crc32(&bytes).to_le_bytes());
        let mut header = [0; HEADER_LEN];
        header.copy_from_slice(&bytes);
        header
    }

    /// Returns the format version of the pack.
    #[must_use]
    pub const fn version(&self) -> u32 {
        FORMAT_VERSION
    }

    /// Returns the length of the whole pack in bytes.
    #[must_use]
    pub fn file_len(&self) -> u64 {
        self.checked_file_len().unwrap_or(u64::MAX)
    }

    /// Returns the position of the index: right after the header.
    #[must_use]
    pub fn index_offset(&self) -> u64 {
        u64::from(HEADER_BYTES)
    }

    /// Returns the number of entries of the index.
    #[must_use]
    pub const fn index_count(&self) -> u64 {
        self.index_count
    }

    /// Returns the length of the index in bytes.
    #[must_use]
    pub fn index_len(&self) -> u64 {
        self.checked_index_len().unwrap_or(u64::MAX)
    }

    /// Returns the checksum of the bytes of the index.
    #[must_use]
    pub const fn index_crc(&self) -> u32 {
        self.index_crc
    }

    /// Returns the position of the first block: right after the index.
    #[must_use]
    pub fn blocks_offset(&self) -> u64 {
        self.checked_blocks_offset().unwrap_or(u64::MAX)
    }

    /// Returns the length of the part with the blocks in bytes, with the
    /// padding after each block.
    #[must_use]
    pub const fn blocks_len(&self) -> u64 {
        self.blocks_len
    }

    /// Returns the position of the manifest: right after the blocks.
    #[must_use]
    pub fn manifest_offset(&self) -> u64 {
        self.checked_manifest_offset().unwrap_or(u64::MAX)
    }

    /// Returns the length of the manifest in bytes.
    #[must_use]
    pub const fn manifest_len(&self) -> u64 {
        self.manifest_len
    }

    /// Returns the checksum of the bytes of the manifest.
    #[must_use]
    pub const fn manifest_crc(&self) -> u32 {
        self.manifest_crc
    }

    fn checked_index_len(&self) -> Option<u64> {
        self.index_count.checked_mul(u64::from(ENTRY_BYTES))
    }

    fn checked_blocks_offset(&self) -> Option<u64> {
        self.checked_index_len()?.checked_add(self.index_offset())
    }

    fn checked_manifest_offset(&self) -> Option<u64> {
        self.checked_blocks_offset()?.checked_add(self.blocks_len)
    }

    fn checked_file_len(&self) -> Option<u64> {
        self.checked_manifest_offset()?
            .checked_add(self.manifest_len)
    }
}

/// One entry of the index of a pack: the key of a block and where its bytes
/// are.
///
/// See the crate documentation for the bytes of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IndexEntry {
    key: Key,
    encoding: Encoding,
    length: u32,
    raw_length: u32,
    offset: u64,
    crc: u32,
}

impl IndexEntry {
    /// Builds the entry of a block that is stored as it is, at the given
    /// position from the start of the pack.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::TooLarge`] if the block has more than
    /// [`MAX_BLOCK_LEN`] bytes.
    pub fn stored(key: Key, offset: u64, block: &[u8]) -> Result<IndexEntry, PackError> {
        let length = u32::try_from(block.len())
            .ok()
            .filter(|length| *length <= MAX_BLOCK_LEN)
            .ok_or(PackError::TooLarge)?;
        Ok(IndexEntry {
            key,
            encoding: Encoding::STORED,
            length,
            raw_length: length,
            offset,
            crc: crc32(block),
        })
    }

    /// Reads one entry.
    ///
    /// Returns `None` if the key is not valid, if a reserved byte is not 0,
    /// if the block has more than [`MAX_BLOCK_LEN`] bytes, or if a stored
    /// block states a raw length that differs from its length.
    #[must_use]
    pub fn parse(bytes: &[u8; ENTRY_LEN]) -> Option<IndexEntry> {
        let mut fields = Fields(bytes);
        let flop = fields.take::<3>();
        let reserved = fields.take::<1>();
        let node = fields.u32();
        let kind = BlockKind::new(fields.u16())?;
        let entry = IndexEntry {
            key: Key::new(flop, node, kind).ok()?,
            encoding: Encoding::new(fields.u16()),
            length: fields.u32(),
            raw_length: 0,
            offset: fields.u64(),
            crc: fields.u32(),
        };
        let entry = IndexEntry {
            raw_length: fields.u32(),
            ..entry
        };
        let stored_as_is = entry.encoding != Encoding::STORED || entry.raw_length == entry.length;
        (reserved == [0] && stored_as_is && entry.length <= MAX_BLOCK_LEN).then_some(entry)
    }

    /// Returns the bytes of the entry.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; ENTRY_LEN] {
        let mut bytes = Vec::with_capacity(ENTRY_LEN);
        bytes.extend_from_slice(&self.key.flop);
        bytes.push(0);
        bytes.extend_from_slice(&self.key.node.to_le_bytes());
        bytes.extend_from_slice(&self.key.kind.number().to_le_bytes());
        bytes.extend_from_slice(&self.encoding.number().to_le_bytes());
        bytes.extend_from_slice(&self.length.to_le_bytes());
        bytes.extend_from_slice(&self.offset.to_le_bytes());
        bytes.extend_from_slice(&self.crc.to_le_bytes());
        bytes.extend_from_slice(&self.raw_length.to_le_bytes());
        let mut entry = [0; ENTRY_LEN];
        entry.copy_from_slice(&bytes);
        entry
    }

    /// Returns the key of the block.
    #[must_use]
    pub const fn key(&self) -> Key {
        self.key
    }

    /// Returns how the bytes of the block are stored.
    #[must_use]
    pub const fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Returns the position of the block from the start of the pack.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Returns the number of bytes of the block in the pack.
    #[must_use]
    pub const fn length(&self) -> u32 {
        self.length
    }

    /// Returns the number of bytes of the block after its encoding is
    /// undone. For a stored block it equals [`IndexEntry::length`].
    #[must_use]
    pub const fn raw_length(&self) -> u32 {
        self.raw_length
    }

    /// Returns the checksum of the bytes of the block in the pack.
    #[must_use]
    pub const fn crc(&self) -> u32 {
        self.crc
    }

    /// Returns the position after the last byte of the block.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.offset.saturating_add(u64::from(self.length))
    }

    /// Checks the bytes of the block against the checksum of the entry.
    #[must_use]
    pub fn matches(&self, block: &[u8]) -> bool {
        length(block) == u64::from(self.length) && crc32(block) == self.crc
    }
}

/// The largest number of bytes of a block in a pack: 1 MiB.
///
/// A block of 1,176 hands with 255 numbers of 16 bits per hand has about
/// 600,000 bytes. The limit bounds what a reader allocates for a lookup,
/// whatever an index says.
pub const MAX_BLOCK_LEN: u32 = 1 << 20;

/// The largest number of bytes of the manifest of a pack: 4 MiB.
///
/// A manifest holds the settings, which are a job file of at most 1 MiB,
/// and a few numbers per flop. The limit bounds what a reader allocates
/// before it can check the manifest, whatever a header says. A reader of
/// the JSON text can need several times its size while it reads: a number
/// of two characters takes more memory than its text.
pub const MAX_MANIFEST_LEN: u64 = 4 << 20;

/// Reads and checks the index of a pack.
///
/// `bytes` holds the index: [`Header::index_len`] bytes from
/// [`Header::index_offset`]. The entries are returned in the order of their
/// keys.
///
/// The check covers everything that the format says about the index: its
/// checksum, valid keys in strictly ascending order, and blocks that follow
/// each other without gaps or overlaps from the start to the end of the
/// part with the blocks, each at the next multiple of [`ALIGNMENT`].
///
/// # Errors
///
/// Returns a [`PackError`] that names the first entry that breaks a rule,
/// [`PackError::Truncated`] or [`PackError::TrailingBytes`] if the bytes do
/// not have the length of the index, and [`PackError::IndexChecksum`] if
/// the checksum is wrong.
pub fn parse_index(header: &Header, bytes: &[u8]) -> Result<Vec<IndexEntry>, PackError> {
    let needed = header.index_len();
    let found = length(bytes);
    if found < needed {
        return Err(PackError::Truncated { needed, found });
    }
    if found > needed {
        return Err(PackError::TrailingBytes(found - needed));
    }
    if crc32(bytes) != header.index_crc() {
        return Err(PackError::IndexChecksum);
    }
    let mut check = IndexCheck::new(header);
    check.push(bytes)?;
    check.finish()
}

/// A check of the index of a pack that takes the index in parts.
///
/// It applies the rules of [`parse_index`] to each entry as it arrives, so
/// a reader of a file does not have to hold the bytes of the index, and it
/// can give up at the first entry that breaks a rule. A file that only
/// claims a large index is then refused after its first entries. The
/// checksum is compared at the end. An index that is damaged can therefore
/// be refused with the error of a rule and not with
/// [`PackError::IndexChecksum`].
///
/// # Examples
///
/// ```
/// use reisko_store::{
///     ALIGNMENT, BlockKind, ENTRY_LEN, Header, IndexCheck, IndexEntry, Key, parse_index,
/// };
///
/// // The index of three blocks of 20 bytes, each at a multiple of the
/// // alignment.
/// let block = [7; 20];
/// let step = 20_u64.next_multiple_of(ALIGNMENT);
/// let header = Header::new(3, 3 * step, b"{}")?;
/// let mut index = Vec::new();
/// for node in 0..3 {
///     let key = Key::new([0, 5, 10], node, BlockKind::VALUES)?;
///     let offset = header.blocks_offset() + u64::from(node) * step;
///     index.extend_from_slice(&IndexEntry::stored(key, offset, &block)?.to_bytes());
/// }
/// let header = header.with_index(&index);
///
/// // One entry at a time.
/// let mut check = IndexCheck::new(&header);
/// for entry in index.chunks(ENTRY_LEN) {
///     check.push(entry)?;
/// }
/// assert_eq!(check.finish()?, parse_index(&header, &index)?);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct IndexCheck {
    header: Header,
    entries: Vec<IndexEntry>,
    next: u64,
    crc: Running,
}

impl IndexCheck {
    /// Starts the check of the index of a pack with the given header.
    #[must_use]
    pub fn new(header: &Header) -> IndexCheck {
        IndexCheck {
            header: *header,
            entries: Vec::new(),
            next: header.blocks_offset(),
            crc: Running::new(),
        }
    }

    /// Returns the number of entries that were read so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no entry was read so far.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Reads the next entries. `bytes` holds a whole number of entries of
    /// [`ENTRY_LEN`] bytes each.
    ///
    /// # Errors
    ///
    /// Returns the [`PackError`] of the first entry that breaks a rule,
    /// [`PackError::InvalidLayout`] if the bytes are not a whole number of
    /// entries, [`PackError::TrailingBytes`] if there are more entries than
    /// the header says, and [`PackError::TooLarge`] if there is no memory
    /// for the entries.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), PackError> {
        let (chunks, rest) = bytes.as_chunks::<ENTRY_LEN>();
        if !rest.is_empty() {
            return Err(PackError::InvalidLayout);
        }
        let read = length_of(self.entries.len());
        let left = self.header.index_count().saturating_sub(read);
        if length_of(chunks.len()) > left {
            return Err(PackError::TrailingBytes(
                (length_of(chunks.len()) - left).saturating_mul(length_of(ENTRY_LEN)),
            ));
        }
        self.entries
            .try_reserve(chunks.len())
            .map_err(|_| PackError::TooLarge)?;
        let end = self.header.manifest_offset();
        for (position, chunk) in (read..).zip(chunks) {
            let entry = IndexEntry::parse(chunk).ok_or(PackError::InvalidEntry(position))?;
            if self
                .entries
                .last()
                .is_some_and(|last| last.key >= entry.key)
            {
                return Err(PackError::IndexOrder(position));
            }
            if entry.offset < self.header.blocks_offset() || entry.end() > end {
                return Err(PackError::BlockOutOfBounds(position));
            }
            if entry.offset < self.next {
                return Err(PackError::BlockOverlap(position));
            }
            if entry.offset > self.next {
                return Err(PackError::BlockMisplaced(position));
            }
            self.next = entry.end().next_multiple_of(ALIGNMENT);
            self.entries.push(entry);
        }
        self.crc.add(bytes);
        Ok(())
    }

    /// Ends the check and returns the entries in the order of their keys.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::Truncated`] if fewer entries were read than
    /// the header says, [`PackError::IndexChecksum`] if the checksum is
    /// wrong, and [`PackError::InvalidLayout`] if the blocks do not end
    /// where the manifest starts.
    pub fn finish(self) -> Result<Vec<IndexEntry>, PackError> {
        let found = length_of(self.entries.len()).saturating_mul(length_of(ENTRY_LEN));
        let needed = self.header.index_len();
        if found < needed {
            return Err(PackError::Truncated { needed, found });
        }
        if self.crc.finish() != self.header.index_crc() {
            return Err(PackError::IndexChecksum);
        }
        if self.next == self.header.manifest_offset() {
            Ok(self.entries)
        } else {
            Err(PackError::InvalidLayout)
        }
    }
}

/// Returns a count as a 64-bit number.
fn length_of(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// Returns the entry of a key in an index that [`parse_index`] returned, or
/// `None` if the pack does not hold the block.
#[must_use]
pub fn find_entry<'a>(entries: &'a [IndexEntry], key: &Key) -> Option<&'a IndexEntry> {
    entries
        .binary_search_by(|entry| entry.key.cmp(key))
        .ok()
        .map(|position| &entries[position])
}

/// Returns the length of some bytes as a 64-bit number.
pub(crate) fn length(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// Reads fixed-size fields from the front of some bytes. The callers read
/// exactly as many bytes as there are.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        match self.0.split_first_chunk::<N>() {
            Some((field, rest)) => {
                self.0 = rest;
                *field
            }
            None => [0; N],
        }
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(flop: [u8; 3], node: u32, kind: u16) -> Key {
        Key::new(flop, node, BlockKind::new(kind).unwrap()).unwrap()
    }

    /// Returns a header and an index for blocks of the given lengths, with
    /// the keys in ascending order.
    fn layout(lengths: &[usize]) -> (Header, Vec<u8>) {
        let count = u64::try_from(lengths.len()).unwrap();
        let mut offset = Header::new(count, 0, &[]).unwrap().blocks_offset();
        let start = offset;
        let mut index = Vec::new();
        for (node, &length) in (0..).zip(lengths) {
            let block = vec![0xAB; length];
            let entry = IndexEntry::stored(key([0, 21, 46], node, 1), offset, &block).unwrap();
            index.extend_from_slice(&entry.to_bytes());
            offset = entry.end().next_multiple_of(ALIGNMENT);
        }
        let header = Header::new(count, offset - start, b"{}")
            .unwrap()
            .with_index(&index);
        (header, index)
    }

    /// Sets some bytes of a header and repairs its checksum.
    fn patched_header(header: &Header, position: usize, bytes: &[u8]) -> [u8; HEADER_LEN] {
        let mut header = header.to_bytes();
        header[position..position + bytes.len()].copy_from_slice(bytes);
        let checksum = crc32(&header[..HEADER_CHECKED]);
        header[HEADER_CHECKED..].copy_from_slice(&checksum.to_le_bytes());
        header
    }

    /// Sets some bytes of an index and returns it with a header that has
    /// the checksum of the changed index.
    fn patched_index(
        header: &Header,
        index: &[u8],
        position: usize,
        bytes: &[u8],
    ) -> (Header, Vec<u8>) {
        let mut index = index.to_vec();
        index[position..position + bytes.len()].copy_from_slice(bytes);
        (header.with_index(&index), index)
    }

    #[test]
    fn keys_are_ordered_by_flop_then_node_then_kind() {
        let mut keys = [
            key([0, 21, 46], 5, 2),
            key([0, 21, 46], 5, 1),
            key([0, 4, 8], 9, 1),
            key([0, 21, 46], 4, 700),
            key([1, 2, 3], 0, 1),
        ];
        keys.sort();
        assert_eq!(
            keys,
            [
                key([0, 4, 8], 9, 1),
                key([0, 21, 46], 4, 700),
                key([0, 21, 46], 5, 1),
                key([0, 21, 46], 5, 2),
                key([1, 2, 3], 0, 1),
            ]
        );
        let first = keys[0];
        assert_eq!(first.flop(), [0, 4, 8]);
        assert_eq!(first.node(), 9);
        assert_eq!(first.kind(), BlockKind::FREQUENCIES);
    }

    #[test]
    fn invalid_keys_are_rejected() {
        for flop in [
            [5, 5, 9],
            [9, 5, 20],
            [1, 2, 2],
            [3, 2, 1],
            [0, 1, 52],
            [0, 60, 61],
        ] {
            assert_eq!(
                Key::new(flop, 0, BlockKind::VALUES),
                Err(PackError::InvalidKey),
                "{flop:?}"
            );
        }
        assert!(Key::new([49, 50, 51], u32::MAX, BlockKind::VALUES).is_ok());
    }

    #[test]
    fn kinds_and_encodings_are_numbers() {
        assert_eq!(BlockKind::new(0), None);
        assert_eq!(BlockKind::new(1), Some(BlockKind::FREQUENCIES));
        assert_eq!(BlockKind::new(2), Some(BlockKind::VALUES));
        assert!(BlockKind::FREQUENCIES.is_known() && BlockKind::VALUES.is_known());
        assert_eq!(BlockKind::new(3), Some(BlockKind::TURN_VALUES));
        assert!(BlockKind::TURN_VALUES.is_known());
        for number in [4, 700, 0x8000, u16::MAX] {
            let kind = BlockKind::new(number).unwrap();
            assert_eq!(kind.number(), number);
            assert!(!kind.is_known());
        }
        assert_eq!(Encoding::STORED.number(), 0);
        assert!(Encoding::STORED.is_known());
        assert!(!Encoding::new(1).is_known());
        assert_eq!(Encoding::new(9).number(), 9);
    }

    #[test]
    fn the_header_has_its_fields_at_fixed_positions() {
        // Two blocks of 5 and 16 bytes: 8 + 16 = 24 bytes with padding. The
        // index has 64 bytes, so the blocks start at 160 and the manifest
        // at 184. With a manifest of 2 bytes the pack has 186 bytes.
        let (header, index) = layout(&[5, 16]);
        let bytes = header.to_bytes();
        assert_eq!(bytes[..8], *b"REISKOPK");
        assert_eq!(bytes[8..12], [1, 0, 0, 0]);
        assert_eq!(bytes[12..16], [96, 0, 0, 0]);
        assert_eq!(bytes[16..24], 186u64.to_le_bytes());
        assert_eq!(bytes[24..32], 96u64.to_le_bytes());
        assert_eq!(bytes[32..40], 2u64.to_le_bytes());
        assert_eq!(bytes[40..48], 160u64.to_le_bytes());
        assert_eq!(bytes[48..56], 24u64.to_le_bytes());
        assert_eq!(bytes[56..64], 184u64.to_le_bytes());
        assert_eq!(bytes[64..72], 2u64.to_le_bytes());
        assert_eq!(bytes[72..76], crc32(&index).to_le_bytes());
        assert_eq!(bytes[76..80], crc32(b"{}").to_le_bytes());
        assert_eq!(bytes[80..92], [0; 12]);
        assert_eq!(bytes[92..], crc32(&bytes[..92]).to_le_bytes());

        let parsed = Header::parse(&bytes).unwrap();
        assert_eq!(parsed, header);
        assert_eq!(parsed.version(), 1);
        assert_eq!(parsed.file_len(), 186);
        assert_eq!(parsed.index_offset(), 96);
        assert_eq!(parsed.index_count(), 2);
        assert_eq!(parsed.index_len(), 64);
        assert_eq!(parsed.index_crc(), crc32(&index));
        assert_eq!(parsed.blocks_offset(), 160);
        assert_eq!(parsed.blocks_len(), 24);
        assert_eq!(parsed.manifest_offset(), 184);
        assert_eq!(parsed.manifest_len(), 2);
        assert_eq!(parsed.manifest_crc(), crc32(b"{}"));

        // Bytes after the header are ignored.
        let mut longer = bytes.to_vec();
        longer.extend_from_slice(&index);
        assert_eq!(Header::parse(&longer), Ok(header));
    }

    #[test]
    fn a_damaged_header_is_rejected() {
        let (header, _) = layout(&[5, 16]);
        let bytes = header.to_bytes();
        assert_eq!(
            Header::parse(&bytes[..95]),
            Err(PackError::Truncated {
                needed: 96,
                found: 95
            })
        );
        assert_eq!(
            Header::parse(&[]),
            Err(PackError::Truncated {
                needed: 96,
                found: 0
            })
        );

        let mut other = bytes;
        other[0] = b'X';
        assert_eq!(Header::parse(&other), Err(PackError::BadMagic));

        // Another version is reported as such, with or without a checksum
        // that fits.
        let mut later = bytes;
        later[8] = 2;
        assert_eq!(Header::parse(&later), Err(PackError::UnsupportedVersion(2)));
        let later = patched_header(&header, 8, &[0, 1, 0, 0]);
        assert_eq!(
            Header::parse(&later),
            Err(PackError::UnsupportedVersion(256))
        );

        // Every other changed byte breaks the checksum.
        for position in 12..HEADER_LEN {
            let mut damaged = bytes;
            damaged[position] ^= 0x10;
            assert_eq!(
                Header::parse(&damaged),
                Err(PackError::HeaderChecksum),
                "{position}"
            );
        }
    }

    #[test]
    fn a_header_with_wrong_fields_is_rejected() {
        let (header, _) = layout(&[5, 16]);
        // The stated length of the header, and reserved bytes.
        let wrong = patched_header(&header, 12, &[100, 0, 0, 0]);
        assert_eq!(Header::parse(&wrong), Err(PackError::InvalidHeader));
        let wrong = patched_header(&header, 85, &[1]);
        assert_eq!(Header::parse(&wrong), Err(PackError::InvalidHeader));

        // Parts that do not follow each other: the length of the pack, the
        // position of the index, the number of entries, the position and
        // the length of the blocks, and the position and the length of the
        // manifest.
        for (position, value) in [
            (16, 187u64),
            (24, 104),
            (32, 3),
            (40, 168),
            (48, 32),
            (48, 20),
            (56, 192),
            (64, 3),
        ] {
            let wrong = patched_header(&header, position, &value.to_le_bytes());
            assert_eq!(
                Header::parse(&wrong),
                Err(PackError::InvalidLayout),
                "{position}"
            );
        }
        // Numbers that overflow.
        let wrong = patched_header(&header, 32, &u64::MAX.to_le_bytes());
        assert_eq!(Header::parse(&wrong), Err(PackError::InvalidLayout));
    }

    #[test]
    fn a_header_cannot_describe_an_impossible_pack() {
        assert_eq!(Header::new(0, 12, b"{}"), Err(PackError::InvalidLayout));
        assert_eq!(Header::new(u64::MAX, 0, b"{}"), Err(PackError::TooLarge));
        assert_eq!(
            Header::new(1, u64::MAX - 7, b"{}"),
            Err(PackError::TooLarge)
        );
        let empty = Header::new(0, 0, &[]).unwrap();
        assert_eq!(empty.file_len(), 96);
        assert_eq!(empty.blocks_offset(), 96);
        assert_eq!(empty.manifest_offset(), 96);
    }

    #[test]
    fn an_entry_has_its_fields_at_fixed_positions() {
        let block = [8, 2, 1, 0, 64, 192];
        let entry = IndexEntry::stored(key([0, 21, 46], 7, 1), 128, &block).unwrap();
        let bytes = entry.to_bytes();
        assert_eq!(bytes[..4], [0, 21, 46, 0]);
        assert_eq!(bytes[4..8], [7, 0, 0, 0]);
        assert_eq!(bytes[8..10], [1, 0]);
        assert_eq!(bytes[10..12], [0, 0]);
        assert_eq!(bytes[12..16], [6, 0, 0, 0]);
        assert_eq!(bytes[16..24], 128u64.to_le_bytes());
        assert_eq!(bytes[24..28], crc32(&block).to_le_bytes());
        assert_eq!(bytes[28..], [6, 0, 0, 0]);

        let parsed = IndexEntry::parse(&bytes).unwrap();
        assert_eq!(parsed, entry);
        assert_eq!(parsed.key(), key([0, 21, 46], 7, 1));
        assert_eq!(parsed.encoding(), Encoding::STORED);
        assert_eq!(parsed.offset(), 128);
        assert_eq!(parsed.length(), 6);
        assert_eq!(parsed.raw_length(), 6);
        assert_eq!(parsed.crc(), crc32(&block));
        assert_eq!(parsed.end(), 134);

        assert!(parsed.matches(&block));
        assert!(!parsed.matches(&block[..5]));
        assert!(!parsed.matches(&[8, 2, 1, 0, 64, 193]));
    }

    #[test]
    fn invalid_entries_are_rejected() {
        let entry = IndexEntry::stored(key([0, 21, 46], 7, 1), 128, &[1, 2, 3]).unwrap();
        let bytes = entry.to_bytes();
        // Cards out of order, a card that does not exist, a reserved byte,
        // the kind 0, and a stored block with another raw length.
        for (position, value) in [(1, 0), (2, 52), (3, 1), (8, 0), (28, 4)] {
            let mut wrong = bytes;
            wrong[position] = value;
            assert_eq!(IndexEntry::parse(&wrong), None, "{position}");
        }
        // An encoding from a later version of the software can have another
        // raw length. The entry is read, and the block is skipped.
        let mut later = bytes;
        later[10] = 3;
        later[28] = 200;
        let parsed = IndexEntry::parse(&later).unwrap();
        assert_eq!(parsed.encoding(), Encoding::new(3));
        assert!(!parsed.encoding().is_known());
        assert_eq!((parsed.length(), parsed.raw_length()), (3, 200));
    }

    #[test]
    fn the_index_lists_the_blocks_in_order() {
        // Blocks of 5, 16 and 1 bytes at 192, 200 and 216. The part with
        // the blocks ends at 224.
        let (header, index) = layout(&[5, 16, 1]);
        let entries = parse_index(&header, &index).unwrap();
        let places: Vec<(u64, u32)> = entries
            .iter()
            .map(|entry| (entry.offset(), entry.length()))
            .collect();
        assert_eq!(places, [(192, 5), (200, 16), (216, 1)]);
        assert_eq!(header.manifest_offset(), 224);

        let second = key([0, 21, 46], 1, 1);
        assert_eq!(find_entry(&entries, &second), Some(&entries[1]));
        assert_eq!(find_entry(&entries, &key([0, 21, 46], 1, 2)), None);
        assert_eq!(find_entry(&entries, &key([0, 21, 47], 1, 1)), None);
        assert_eq!(find_entry(&[], &second), None);

        // A pack without blocks has an empty index.
        let (header, index) = layout(&[]);
        assert_eq!(parse_index(&header, &index), Ok(vec![]));
    }

    #[test]
    fn an_index_of_the_wrong_length_or_with_a_wrong_checksum_is_rejected() {
        let (header, index) = layout(&[5, 16, 1]);
        assert_eq!(
            parse_index(&header, &index[..95]),
            Err(PackError::Truncated {
                needed: 96,
                found: 95
            })
        );
        let mut longer = index.clone();
        longer.push(0);
        assert_eq!(
            parse_index(&header, &longer),
            Err(PackError::TrailingBytes(1))
        );
        for position in 0..index.len() {
            let mut damaged = index.clone();
            damaged[position] ^= 1;
            assert_eq!(
                parse_index(&header, &damaged),
                Err(PackError::IndexChecksum),
                "{position}"
            );
        }
    }

    #[test]
    fn an_index_that_breaks_the_rules_is_rejected() {
        let (header, index) = layout(&[5, 16, 1]);
        let check = |position: usize, bytes: &[u8]| {
            let (header, index) = patched_index(&header, &index, position, bytes);
            parse_index(&header, &index)
        };
        // The second entry has the kind 0.
        assert_eq!(check(32 + 8, &[0, 0]), Err(PackError::InvalidEntry(1)));
        // The second entry has the node of the first, and the third a
        // smaller node than the second.
        assert_eq!(check(32 + 4, &[0, 0, 0, 0]), Err(PackError::IndexOrder(1)));
        assert_eq!(check(64 + 4, &[0, 0, 0, 0]), Err(PackError::IndexOrder(2)));

        // The first block starts inside the index, and the last block ends
        // after the part with the blocks.
        assert_eq!(
            check(16, &184u64.to_le_bytes()),
            Err(PackError::BlockOutOfBounds(0))
        );
        assert_eq!(
            check(64 + 16, &224u64.to_le_bytes()),
            Err(PackError::BlockOutOfBounds(2))
        );
        assert_eq!(
            check(64 + 16, &u64::MAX.to_le_bytes()),
            Err(PackError::BlockOutOfBounds(2))
        );
        // The second block starts inside the first, and at the first.
        assert_eq!(
            check(32 + 16, &196u64.to_le_bytes()),
            Err(PackError::BlockOverlap(1))
        );
        assert_eq!(
            check(32 + 16, &192u64.to_le_bytes()),
            Err(PackError::BlockOverlap(1))
        );
        // The third block leaves a gap, and the first is not at the start.
        // A block that is not aligned is also not where it belongs.
        assert_eq!(
            check(64 + 16, &217u64.to_le_bytes()),
            Err(PackError::BlockMisplaced(2))
        );
        assert_eq!(
            check(16, &193u64.to_le_bytes()),
            Err(PackError::BlockMisplaced(0))
        );
    }

    #[test]
    fn an_index_in_parts_is_checked_like_the_whole() {
        let (header, index) = layout(&[10, 64, 1, 200, 33]);
        let expected = parse_index(&header, &index).unwrap();
        for entries in 1..=5 {
            let mut check = IndexCheck::new(&header);
            assert!(check.is_empty());
            for part in index.chunks(entries * ENTRY_LEN) {
                check.push(part).unwrap();
            }
            assert_eq!(check.len(), 5);
            assert_eq!(check.finish().unwrap(), expected, "{entries}");
        }

        // Bytes that are not whole entries, too few entries and too many.
        let mut check = IndexCheck::new(&header);
        assert_eq!(
            check.push(&index[..=ENTRY_LEN]),
            Err(PackError::InvalidLayout)
        );
        let mut check = IndexCheck::new(&header);
        check.push(&index[..4 * ENTRY_LEN]).unwrap();
        assert_eq!(
            check.clone().finish(),
            Err(PackError::Truncated {
                needed: 160,
                found: 128
            })
        );
        check.push(&index[4 * ENTRY_LEN..]).unwrap();
        assert_eq!(
            check.push(&index[..2 * ENTRY_LEN]),
            Err(PackError::TrailingBytes(64))
        );

        // A rule is checked when its entry arrives, before the checksum.
        let (header, wrong) = patched_index(&header, &index, ENTRY_LEN, &[0, 21, 46, 0, 0]);
        let mut check = IndexCheck::new(&header);
        check.push(&wrong[..ENTRY_LEN]).unwrap();
        assert_eq!(
            check.push(&wrong[ENTRY_LEN..2 * ENTRY_LEN]),
            Err(PackError::IndexOrder(1))
        );
        // The checksum is compared at the end.
        let mut check = IndexCheck::new(&header);
        check.push(&index).unwrap();
        assert_eq!(check.finish(), Err(PackError::IndexChecksum));
    }

    #[test]
    fn blocks_and_manifests_have_a_largest_size() {
        let largest = vec![0; MAX_BLOCK_LEN as usize];
        let entry = IndexEntry::stored(key([0, 21, 46], 0, 1), 4_096, &largest).unwrap();
        assert_eq!(entry.length(), MAX_BLOCK_LEN);
        assert!(IndexEntry::parse(&entry.to_bytes()).is_some());
        let mut larger = largest;
        larger.push(0);
        assert_eq!(
            IndexEntry::stored(key([0, 21, 46], 0, 1), 4_096, &larger),
            Err(PackError::TooLarge)
        );
        // An entry that states a larger block is not read.
        let stated = IndexEntry {
            length: MAX_BLOCK_LEN + 1,
            raw_length: MAX_BLOCK_LEN + 1,
            ..entry
        };
        assert_eq!(IndexEntry::parse(&stated.to_bytes()), None);

        let manifest = vec![b' '; usize::try_from(MAX_MANIFEST_LEN).unwrap()];
        let header = Header::new(0, 0, &manifest).unwrap();
        assert_eq!(Header::parse(&header.to_bytes()), Ok(header));
        let mut longer = manifest;
        longer.push(b' ');
        assert_eq!(Header::new(0, 0, &longer), Err(PackError::TooLarge));
        // A header that states a longer manifest is not read.
        let stated = Header {
            manifest_len: MAX_MANIFEST_LEN + 1,
            ..header
        };
        assert_eq!(Header::parse(&stated.to_bytes()), Err(PackError::TooLarge));
    }

    #[test]
    fn the_blocks_must_fill_their_part_of_the_pack() {
        // The header says that the blocks take 32 bytes, but the index
        // places only 24.
        let (header, index) = layout(&[5, 16]);
        let longer = Header::new(2, 32, b"{}").unwrap().with_index(&index);
        assert_eq!(parse_index(&longer, &index), Err(PackError::InvalidLayout));
        assert!(parse_index(&header, &index).is_ok());
        // An index without entries cannot have a part with blocks.
        let header = Header::new(0, 8, b"{}").unwrap().with_index(&[]);
        assert_eq!(parse_index(&header, &[]), Err(PackError::InvalidLayout));
    }

    #[test]
    fn errors_have_messages() {
        assert_eq!(
            PackError::Truncated {
                needed: 96,
                found: 10
            }
            .to_string(),
            "the pack is truncated: 96 bytes are needed, 10 are there"
        );
        assert_eq!(
            PackError::UnsupportedVersion(7).to_string(),
            "the format version 7 is not supported"
        );
        assert_eq!(
            PackError::HashMismatch(PackPart::Blocks).to_string(),
            "the content hash of the blocks does not match"
        );
        assert_eq!(
            PackError::HashMismatch(PackPart::Index).to_string(),
            "the content hash of the index does not match"
        );
        assert_eq!(
            PackError::BlockOverlap(3).to_string(),
            "the block of entry 3 overlaps the block before it"
        );
        for error in [
            PackError::TrailingBytes(1),
            PackError::BadMagic,
            PackError::InvalidHeader,
            PackError::HeaderChecksum,
            PackError::InvalidLayout,
            PackError::IndexChecksum,
            PackError::InvalidEntry(0),
            PackError::IndexOrder(0),
            PackError::BlockOutOfBounds(0),
            PackError::BlockMisplaced(0),
            PackError::BlockChecksum(0),
            PackError::Padding(0),
            PackError::ManifestChecksum,
            PackError::InvalidManifest("reason".to_owned()),
            PackError::VersionMismatch {
                header: 1,
                manifest: 2,
            },
            PackError::InvalidKey,
            PackError::DuplicateKey(key([0, 1, 2], 0, 1)),
            PackError::TooLarge,
        ] {
            assert_ne!(error.to_string(), "");
        }
    }
}
