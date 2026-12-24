//! Opening a pack file and looking up decisions in it.

use std::fs::File;
use std::path::Path;

use reisko_cards::{Card, canonical_flop};
use reisko_store::{
    BlockError, BlockKind, ENTRY_LEN, FrequencyBlock, HANDS_PER_FLOP, HEADER_LEN, Header,
    IndexCheck, IndexEntry, Key, Manifest, PackError, TURN_CARDS, TURN_VALUE_COLUMNS, ValueBlock,
    crc32, hand_index, turn_index,
};

use crate::source::Source;

/// The error returned when a pack cannot be opened or a lookup fails.
///
/// A flop or a decision that a pack does not hold is not an error. It is
/// the result [`Lookup::NotCovered`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReaderError {
    /// The file cannot be opened or read.
    #[error("the pack cannot be read: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not a valid pack, or a part of it is damaged.
    #[error(transparent)]
    Pack(#[from] PackError),
    /// A block of the pack cannot be decoded.
    #[error("a block of the pack is not valid: {0}")]
    Block(#[from] BlockError),
    /// The three cards of the flop and the two cards of the hand are not
    /// five different cards.
    #[error("the flop and the hand are not five different cards")]
    InvalidCards,
    /// A block does not list the 1,176 hands of a flop. The number is the
    /// number of hands that it lists.
    #[error("a block of the pack lists {0} hands, and a flop has 1,176")]
    Hands(usize),
    /// A block of values at the start of the turn does not have one value
    /// for each of the two players and each of the 49 turn cards. The
    /// number is the number of values that it has for a hand.
    #[error(
        "a block of values at the start of the turn has {0} values for a hand, and the kind has 98"
    )]
    TurnValues(usize),
}

/// The result of a lookup in a pack.
///
/// # Examples
///
/// ```
/// use reisko_reader::Lookup;
///
/// let found = Lookup::Found(vec![0.25, 0.75]);
/// assert!(found.is_found());
/// assert_eq!(found.found(), Some(vec![0.25, 0.75]));
///
/// let missing: Lookup<Vec<f64>> = Lookup::NotCovered;
/// assert_eq!(missing.found(), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lookup<T> {
    /// The pack holds the data.
    Found(T),
    /// The pack does not hold the flop, the decision or the kind of data
    /// that was asked for.
    NotCovered,
    /// The pack holds the data in an encoding that this reader does not
    /// know. The pack was written by a later version of the software.
    Unsupported,
}

impl<T> Lookup<T> {
    /// Returns the data, or `None` if the pack does not hold it or holds it
    /// in an encoding that this reader does not know.
    #[must_use]
    pub fn found(self) -> Option<T> {
        match self {
            Lookup::Found(data) => Some(data),
            Lookup::NotCovered | Lookup::Unsupported => None,
        }
    }

    /// Returns `true` if the pack holds the data.
    #[must_use]
    pub const fn is_found(&self) -> bool {
        matches!(self, Lookup::Found(_))
    }

    /// Applies a function to the data, if the pack holds it.
    fn try_map<U>(
        self,
        decode: impl FnOnce(T) -> Result<U, ReaderError>,
    ) -> Result<Lookup<U>, ReaderError> {
        Ok(match self {
            Lookup::Found(data) => Lookup::Found(decode(data)?),
            Lookup::NotCovered => Lookup::NotCovered,
            Lookup::Unsupported => Lookup::Unsupported,
        })
    }
}

/// Where the data of a hand on a flop is in a pack: the canonical flop of
/// the keys, and the position of the hand in a block.
///
/// Packs store one flop for all flops that differ only by a renaming of
/// suits. `reisko_cards::canonical_flop` gives that flop and the suit
/// permutation that leads to it. The same permutation is applied to the
/// hand. If the suits of a flop can be renamed in several ways, for example
/// on a flop of one suit, the permutation that `canonical_flop` returns is
/// used. The same cards always give the same place.
///
/// [`PackReader::frequencies`] and [`PackReader::values`] do this
/// themselves. The type is public for decoders of other kinds of blocks,
/// together with [`PackReader::block`].
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_reader::HandPlace;
///
/// // Ks 7h 2d is the canonical flop 2c 7d Kh with spades as hearts,
/// // hearts as diamonds and diamonds as clubs.
/// let flop = Card::parse_list("Ks 7h 2d")?;
/// let hand = Card::parse_list("Ah Qs")?;
/// let place = HandPlace::locate([flop[0], flop[1], flop[2]], [hand[0], hand[1]])?;
/// assert_eq!(place.flop(), [0, 21, 46]);
///
/// // The hand is Ad Qh on the canonical flop.
/// let flop = Card::parse_list("2c 7d Kh")?;
/// let hand = Card::parse_list("Ad Qh")?;
/// let same = HandPlace::locate([flop[0], flop[1], flop[2]], [hand[0], hand[1]])?;
/// assert_eq!(place, same);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HandPlace {
    flop: [u8; 3],
    position: usize,
}

impl HandPlace {
    /// Finds the place of a hand on a flop. The order of the cards does not
    /// matter.
    ///
    /// # Errors
    ///
    /// Returns [`ReaderError::InvalidCards`] if the five cards are not all
    /// different.
    pub fn locate(flop: [Card; 3], hand: [Card; 2]) -> Result<HandPlace, ReaderError> {
        let mut seen = 0;
        for card in flop.iter().chain(&hand) {
            if seen & card.mask() != 0 {
                return Err(ReaderError::InvalidCards);
            }
            seen |= card.mask();
        }
        let (canonical, permutation) = canonical_flop(flop);
        let flop = canonical.map(Card::id);
        let hand = hand.map(|card| permutation.apply(card).id());
        let position = hand_index(flop, hand).ok_or(ReaderError::InvalidCards)?;
        Ok(HandPlace { flop, position })
    }

    /// Returns the card identifiers of the canonical flop, in ascending
    /// order, as they are in the keys of a pack.
    #[must_use]
    pub const fn flop(&self) -> [u8; 3] {
        self.flop
    }

    /// Returns the position of the hand among the hands of a block. See
    /// `reisko_store::hand_index`.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.position
    }

    /// Returns the key of the block of the given kind at a decision node on
    /// the flop.
    ///
    /// # Errors
    ///
    /// Returns [`ReaderError::Pack`] if the key is not valid. That cannot
    /// happen for a place that [`HandPlace::locate`] returned.
    pub fn key(&self, node: u32, kind: BlockKind) -> Result<Key, ReaderError> {
        Ok(Key::new(self.flop, node, kind)?)
    }
}

/// An open pack file.
///
/// # Opening
///
/// [`PackReader::open`] reads and checks the header, the index and the
/// manifest, and keeps the index in memory: 32 bytes per block. It does not
/// read the blocks. The content hashes of the manifest are not checked,
/// because that means reading the whole pack. The `verify` tool does that.
///
/// # Lookups
///
/// A lookup finds the block in the index, reads it from the file with one
/// positioned read, checks its checksum and decodes the hand that was asked
/// for. Lookups take `&self` and do not block each other, so one reader
/// serves any number of threads.
///
/// A block holds all 1,176 hands that fit its flop, whatever the ranges of
/// the players were. For a hand that a player never holds at the decision,
/// a lookup returns what the writer stored. The pack does not say which
/// hands were in a range, unless its manifest does.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_reader::{Lookup, PackReader};
/// use reisko_store::{BlockKind, FrequencyBlock, Key, PackInfo, PackWriter, Precision};
///
/// // A pack with one decision on the flop 2c 7d Kh: every hand checks a
/// // quarter of the time and bets three quarters.
/// let frequencies: Vec<f64> = (0..1_176).flat_map(|_| [0.25, 0.75]).collect();
/// let mut writer = PackWriter::new();
/// writer.add(
///     Key::new([0, 21, 46], 0, BlockKind::FREQUENCIES)?,
///     FrequencyBlock::encode(&frequencies, 2, Precision::Bits8)?,
/// )?;
/// let info = PackInfo::new("0.1.0", "2026-12-23")
///     .with_license("CC-BY-4.0")
///     .with_origin("Example Lab", "job.json");
/// let path = std::env::temp_dir().join(format!("reisko-doc-{}.pack", std::process::id()));
/// std::fs::write(&path, writer.finish(&info)?)?;
///
/// let reader = PackReader::open(&path)?;
/// assert_eq!(reader.manifest().info().license(), "CC-BY-4.0");
///
/// // The same flop with other suits, and a hand on it.
/// let flop = Card::parse_list("Ks 7h 2d")?;
/// let hand = Card::parse_list("Ah Qh")?;
/// let (flop, hand) = ([flop[0], flop[1], flop[2]], [hand[0], hand[1]]);
/// assert_eq!(reader.frequencies(flop, 0, hand)?, Lookup::Found(vec![0.25, 0.75]));
///
/// // The pack holds no values, no other decision and no other flop.
/// assert_eq!(reader.values(flop, 0, hand)?, Lookup::NotCovered);
/// assert_eq!(reader.frequencies(flop, 1, hand)?, Lookup::NotCovered);
/// # std::fs::remove_file(&path)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct PackReader {
    source: Source,
    header: Header,
    entries: Vec<IndexEntry>,
    manifest: Manifest,
}

impl PackReader {
    /// Opens a pack file and checks its header, its index and its manifest.
    ///
    /// # Errors
    ///
    /// Returns [`ReaderError::Io`] if the file cannot be opened or read,
    /// and [`ReaderError::Pack`] if it is not a valid pack: if it is
    /// shorter or longer than its header says, has a wrong magic number or
    /// an unknown format version, if the header, the index or the manifest
    /// is damaged, or if the index breaks a rule of the format.
    pub fn open(path: impl AsRef<Path>) -> Result<PackReader, ReaderError> {
        let source = Source::new(File::open(path)?);
        let found = source.len()?;
        if found < length(HEADER_LEN) {
            return Err(PackError::Truncated {
                needed: length(HEADER_LEN),
                found,
            }
            .into());
        }
        let header = Header::parse(&read(&source, 0, length(HEADER_LEN))?)?;
        let needed = header.file_len();
        if found < needed {
            return Err(PackError::Truncated { needed, found }.into());
        }
        if found > needed {
            return Err(PackError::TrailingBytes(found - needed).into());
        }

        // The index is read and checked in parts. A file that claims an
        // index that it does not hold is refused at the first entry that
        // breaks a rule, before much of it is read or kept.
        let mut check = IndexCheck::new(&header);
        let mut offset = header.index_offset();
        let mut left = header.index_len();
        let mut part = vec![0; INDEX_PART];
        while left > 0 {
            let take = usize::try_from(left).map_or(INDEX_PART, |left| left.min(INDEX_PART));
            source.read_exact_at(&mut part[..take], offset)?;
            check.push(&part[..take])?;
            offset = offset.saturating_add(length(take));
            left = left.saturating_sub(length(take));
        }
        let entries = check.finish()?;

        let json = read(&source, header.manifest_offset(), header.manifest_len())?;
        if crc32(&json) != header.manifest_crc() {
            return Err(PackError::ManifestChecksum.into());
        }
        let manifest = Manifest::from_json(&json).map_err(|error| match error {
            PackError::UnsupportedVersion(manifest) => PackError::VersionMismatch {
                header: header.version(),
                manifest,
            },
            other => other,
        })?;
        Ok(PackReader {
            source,
            header,
            entries,
            manifest,
        })
    }

    /// Returns the header of the pack.
    #[must_use]
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the manifest of the pack.
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Returns the entries of the index, in the order of their keys. They
    /// say which flops, decisions and kinds of blocks the pack holds.
    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Reads the block with the given key and checks its checksum.
    ///
    /// The bytes are returned as they are, for blocks of every kind. The
    /// flop of the key is the canonical flop. See [`HandPlace`].
    ///
    /// # Errors
    ///
    /// Returns [`ReaderError::Io`] if the file cannot be read,
    /// [`ReaderError::Pack`] with [`PackError::BlockChecksum`] if the block
    /// is damaged, and, for a block with frequencies or values,
    /// [`ReaderError::Block`] if it cannot be read and
    /// [`ReaderError::Hands`] if it does not list 1,176 hands.
    pub fn block(&self, key: &Key) -> Result<Lookup<Vec<u8>>, ReaderError> {
        let Ok(position) = self.entries.binary_search_by(|entry| entry.key().cmp(key)) else {
            return Ok(Lookup::NotCovered);
        };
        let entry = &self.entries[position];
        if !entry.encoding().is_known() {
            return Ok(Lookup::Unsupported);
        }
        let block = read(&self.source, entry.offset(), u64::from(entry.length()))?;
        if !entry.matches(&block) {
            return Err(PackError::BlockChecksum(length(position)).into());
        }
        // A block of a pack lists the hands of one flop. A block of a kind
        // of this crate with another number of hands is not answered from.
        let hands = if key.kind() == BlockKind::FREQUENCIES {
            Some(FrequencyBlock::parse(&block)?.hands())
        } else if key.kind() == BlockKind::VALUES {
            Some(ValueBlock::parse(&block)?.hands())
        } else if key.kind() == BlockKind::TURN_VALUES {
            let parsed = ValueBlock::parse(&block)?;
            if parsed.columns() != TURN_VALUE_COLUMNS {
                return Err(ReaderError::TurnValues(parsed.columns()));
            }
            Some(parsed.hands())
        } else {
            None
        };
        if let Some(found) = hands
            && found != HANDS_PER_FLOP
        {
            return Err(ReaderError::Hands(found));
        }
        Ok(Lookup::Found(block))
    }

    /// Looks up how often a hand takes each action at a decision on a flop.
    ///
    /// `flop` and `hand` are the actual cards, in any order. `node` is the
    /// number of the decision in the betting tree of the situation. The
    /// result has one frequency per action of the decision, in the order of
    /// the actions. The frequencies are not negative and sum to one
    /// exactly. Each is within `Precision::frequency_error` of the
    /// frequency that was written.
    ///
    /// # Errors
    ///
    /// Returns [`ReaderError::InvalidCards`] if the five cards are not all
    /// different, [`ReaderError::Io`] if the file cannot be read,
    /// [`ReaderError::Pack`] if the block is damaged,
    /// [`ReaderError::Block`] if it cannot be decoded, and
    /// [`ReaderError::Hands`] if it does not list 1,176 hands.
    pub fn frequencies(
        &self,
        flop: [Card; 3],
        node: u32,
        hand: [Card; 2],
    ) -> Result<Lookup<Vec<f64>>, ReaderError> {
        let place = HandPlace::locate(flop, hand)?;
        let key = place.key(node, BlockKind::FREQUENCIES)?;
        self.block(&key)?
            .try_map(|block| Ok(FrequencyBlock::parse(&block)?.hand(place.position())?))
    }

    /// Looks up the value of each action for a hand at a decision on a
    /// flop.
    ///
    /// The arguments are those of [`PackReader::frequencies`]. The result
    /// has one value per action. Each is within `Precision::value_error`
    /// times the range of the values of the block of the value that was
    /// written.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`PackReader::frequencies`].
    pub fn values(
        &self,
        flop: [Card; 3],
        node: u32,
        hand: [Card; 2],
    ) -> Result<Lookup<Vec<f64>>, ReaderError> {
        let place = HandPlace::locate(flop, hand)?;
        let key = place.key(node, BlockKind::VALUES)?;
        self.block(&key)?
            .try_map(|block| Ok(ValueBlock::parse(&block)?.hand(place.position())?))
    }
}

impl PackReader {
    /// Looks up the values of a hand at the start of the turn, for a safe
    /// re-solve of the turn.
    ///
    /// `node` is the node of the betting tree at which the turn card is
    /// dealt: the end of a line of the flop. The result has two values: that
    /// of the hand for the player out of position, and that for the player
    /// in position. Each is the best response value of the hand at the start
    /// of the turn against the stored strategy of the other player, in
    /// chips, with the chips that the player put in on the flop counted back
    /// in. A hand outside the range of a player has the value 0 for that
    /// player. Each value is within `Precision::value_error` times the range
    /// of the values of the block of the value that was written.
    ///
    /// The cards are the actual ones. Their suits are renamed to those of
    /// the canonical flop, the suit of the turn card with them.
    ///
    /// A pack holds these values only if its job asked for them. The result
    /// is [`Lookup::NotCovered`] for a pack without them.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use reisko_cards::Card;
    /// use reisko_reader::{Lookup, PackReader};
    ///
    /// let reader = PackReader::open("button-vs-big-blind.pack")?;
    /// let flop = Card::parse_list("Ks 7h 2d")?;
    /// let hand = Card::parse_list("Ah Qh")?;
    /// let turn: Card = "9s".parse()?;
    /// // The node 3 is where the turn card is dealt after two checks.
    /// match reader.turn_values([flop[0], flop[1], flop[2]], 3, turn, [hand[0], hand[1]])? {
    ///     Lookup::Found([out_of_position, in_position]) => {
    ///         println!("worth {out_of_position} or {in_position} chips");
    ///     }
    ///     Lookup::NotCovered => println!("the pack does not hold these values"),
    ///     Lookup::Unsupported => println!("the pack is newer than this reader"),
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ReaderError::InvalidCards`] if the six cards are not all
    /// different, [`ReaderError::TurnValues`] if the block does not have
    /// the shape of its kind, and the errors of [`PackReader::frequencies`].
    pub fn turn_values(
        &self,
        flop: [Card; 3],
        node: u32,
        turn: Card,
        hand: [Card; 2],
    ) -> Result<Lookup<[f64; 2]>, ReaderError> {
        let found = self.turn_values_of(flop, node, turn, &[hand])?;
        found.try_map(|values| values.first().copied().ok_or(ReaderError::InvalidCards))
    }

    /// Looks up the values of several hands at the start of the turn with
    /// one read of their block. See [`PackReader::turn_values`]. The result
    /// has the two values of every hand, in the order of the hands.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`PackReader::turn_values`]. Every hand must
    /// be two cards that are not on the flop and not the turn card.
    pub fn turn_values_of(
        &self,
        flop: [Card; 3],
        node: u32,
        turn: Card,
        hands: &[[Card; 2]],
    ) -> Result<Lookup<Vec<[f64; 2]>>, ReaderError> {
        if flop.contains(&turn) || hands.iter().any(|hand| hand.contains(&turn)) {
            return Err(ReaderError::InvalidCards);
        }
        let (canonical, permutation) = canonical_flop(flop);
        let ids = canonical.map(Card::id);
        let column =
            turn_index(ids, permutation.apply(turn).id()).ok_or(ReaderError::InvalidCards)?;
        let places = hands
            .iter()
            .map(|hand| HandPlace::locate(flop, *hand))
            .collect::<Result<Vec<HandPlace>, ReaderError>>()?;
        let key = Key::new(ids, node, BlockKind::TURN_VALUES)?;
        self.block(&key)?.try_map(|block| {
            let block = ValueBlock::parse(&block)?;
            let mut found = Vec::with_capacity(places.len());
            for place in &places {
                let values = block.hand(place.position())?;
                // `block` returns a block of this kind with 98 values for
                // a hand only.
                let pair = (values.get(column), values.get(TURN_CARDS + column));
                let (Some(first), Some(second)) = pair else {
                    return Err(ReaderError::TurnValues(values.len()));
                };
                found.push([*first, *second]);
            }
            Ok(found)
        })
    }
}

/// The number of bytes of the index that are read at a time: 2,048 entries.
const INDEX_PART: usize = 2_048 * ENTRY_LEN;

/// Reads `len` bytes at `offset`. The callers read the manifest and single
/// blocks, whose lengths the format bounds.
fn read(source: &Source, offset: u64, len: u64) -> Result<Vec<u8>, ReaderError> {
    let len = usize::try_from(len).map_err(|_| PackError::TooLarge)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| PackError::TooLarge)?;
    bytes.resize(len, 0);
    source.read_exact_at(&mut bytes, offset)?;
    Ok(bytes)
}

/// Returns a length or a position as a 64-bit number.
fn length(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}
