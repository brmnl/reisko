//! The blocks that this crate can read: frequencies and values per hand.

use crate::{Precision, QuantizeError, decode_frequencies, decode_values};
use crate::{encode_frequencies, encode_values};

/// The number of two-card hands that share no card with a flop: the pairs
/// of the 49 other cards.
pub const HANDS_PER_FLOP: usize = 1_176;

/// The number of cards in a deck.
const CARDS: u8 = 52;

/// The bytes before the numbers of a block of frequencies.
const FREQUENCY_HEADER: usize = 4;

/// The bytes before the offset and scale of a block of values.
const VALUE_HEADER: usize = 8;

/// The bytes of the offset and the scale of a block of values.
const SCALE_LEN: usize = 16;

/// The error returned when a block cannot be written or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BlockError {
    /// The block is shorter than its first bytes say, or longer.
    #[error("the block has {found} bytes, but its header describes {expected}")]
    Length {
        /// The number of bytes that the header of the block describes.
        expected: u64,
        /// The number of bytes of the block.
        found: u64,
    },
    /// The first bytes of the block are not valid: an unknown precision, no
    /// actions, or a reserved byte that is not 0.
    #[error("the header of the block is invalid")]
    InvalidHeader,
    /// The block would have more than 255 numbers per hand or more than
    /// 65,535 hands.
    #[error("the block has too many hands or too many numbers per hand")]
    TooLarge,
    /// The block has no hand with the given position.
    #[error("the block has no hand {0}")]
    NoSuchHand(usize),
    /// The numbers could not be encoded or decoded.
    #[error(transparent)]
    Quantize(#[from] QuantizeError),
}

/// Returns the position of a hand in a block: its place among the hands that
/// share no card with the flop.
///
/// A block lists the 1,176 hands that are possible on its flop in a fixed
/// order. A hand is written with its lower card identifier first, and the
/// hands are sorted by the first card, then by the second. Hands with a
/// card of the flop are left out. Card identifiers are `rank * 4 + suit`,
/// as in `reisko-cards`.
///
/// The flop is the canonical flop of the key of the block. A hand on
/// another flop with the same suit pattern is mapped to it with the same
/// suit permutation as the flop.
///
/// Returns `None` if a card identifier is 52 or more, if the cards of the
/// flop or of the hand are not all different, or if the hand uses a card of
/// the flop. The order of the cards of the hand and of the flop does not
/// matter.
///
/// # Examples
///
/// ```
/// use reisko_store::{HANDS_PER_FLOP, hand_index};
///
/// // On the flop with the cards 0, 1 and 2, the first hand is 3 and 4 and
/// // the last is 50 and 51.
/// let flop = [0, 1, 2];
/// assert_eq!(hand_index(flop, [3, 4]), Some(0));
/// assert_eq!(hand_index(flop, [4, 3]), Some(0));
/// assert_eq!(hand_index(flop, [3, 5]), Some(1));
/// assert_eq!(hand_index(flop, [50, 51]), Some(HANDS_PER_FLOP - 1));
///
/// // A hand cannot use a card of the flop.
/// assert_eq!(hand_index(flop, [2, 30]), None);
/// ```
#[must_use]
pub fn hand_index(flop: [u8; 3], hand: [u8; 2]) -> Option<usize> {
    let [first, second, third] = flop;
    let distinct = first != second && first != third && second != third;
    if !distinct || flop.iter().chain(&hand).any(|&card| card >= CARDS) {
        return None;
    }
    let low = hand[0].min(hand[1]);
    let high = hand[0].max(hand[1]);
    if low == high || flop.contains(&low) || flop.contains(&high) {
        return None;
    }
    // The place of each card among the 49 cards that are not on the flop.
    let place = |card: u8| {
        let before = flop.iter().filter(|&&other| other < card).count();
        usize::from(card) - before
    };
    let (low, high) = (place(low), place(high));
    // The hands with a lower first card: 48 + 47 + ... for `low` terms.
    let cards = usize::from(CARDS) - flop.len();
    Some(low * (2 * cards - low - 1) / 2 + (high - low - 1))
}

/// The number of cards that can come on the turn of a flop.
pub const TURN_CARDS: usize = 49;

/// The number of values per hand in a block of kind
/// [`BlockKind::TURN_VALUES`](crate::BlockKind::TURN_VALUES): one for each
/// of the two players and each turn card.
pub const TURN_VALUE_COLUMNS: usize = 2 * TURN_CARDS;

/// Returns the place of a turn card among the 49 cards that are not on a
/// flop, in the order of the card identifiers.
///
/// Returns `None` if a card identifier is 52 or more, if the cards of the
/// flop are not all different, or if the turn card is on the flop.
///
/// # Examples
///
/// ```
/// use reisko_store::{TURN_CARDS, turn_index};
///
/// // On the flop with the cards 0, 1 and 2, the first turn card is 3.
/// let flop = [0, 1, 2];
/// assert_eq!(turn_index(flop, 3), Some(0));
/// assert_eq!(turn_index(flop, 51), Some(TURN_CARDS - 1));
/// assert_eq!(turn_index(flop, 2), None);
/// // A card of the flop below the turn card is not counted.
/// assert_eq!(turn_index([0, 10, 20], 15), Some(13));
/// ```
#[must_use]
pub fn turn_index(flop: [u8; 3], turn: u8) -> Option<usize> {
    let [first, second, third] = flop;
    let distinct = first != second && first != third && second != third;
    if !distinct || flop.contains(&turn) || flop.iter().any(|&card| card >= CARDS) || turn >= CARDS
    {
        return None;
    }
    let before = flop.iter().filter(|&&card| card < turn).count();
    Some(usize::from(turn) - before)
}

/// Returns the hands of a flop in the order of a block. See [`hand_index`].
///
/// Each hand has its lower card identifier first. Returns `None` if the
/// card identifiers of the flop are not below 52 and all different.
///
/// # Examples
///
/// ```
/// use reisko_store::{HANDS_PER_FLOP, hand_index, hands};
///
/// let flop = [0, 21, 46];
/// let hands = hands(flop).ok_or("invalid flop")?;
/// assert_eq!(hands.len(), HANDS_PER_FLOP);
/// assert_eq!(hands[0], [1, 2]);
/// for (position, &hand) in hands.iter().enumerate() {
///     assert_eq!(hand_index(flop, hand), Some(position));
/// }
/// # Ok::<(), &str>(())
/// ```
#[must_use]
pub fn hands(flop: [u8; 3]) -> Option<Vec<[u8; 2]>> {
    let [first, second, third] = flop;
    let distinct = first != second && first != third && second != third;
    if !distinct || flop.iter().any(|&card| card >= CARDS) {
        return None;
    }
    let free = |card: &u8| !flop.contains(card);
    let mut hands = Vec::with_capacity(HANDS_PER_FLOP);
    for low in (0..CARDS).filter(free) {
        for high in (low + 1..CARDS).filter(free) {
            hands.push([low, high]);
        }
    }
    Some(hands)
}

/// A block of kind [`BlockKind::FREQUENCIES`]: the action frequencies of
/// the hands of a decision.
///
/// # Bytes
///
/// | Offset | Bytes | Content |
/// |---|---|---|
/// | 0 | 1 | Bits per number: 8 or 16 |
/// | 1 | 1 | Number of actions, 1 to 255 |
/// | 2 | 2 | Number of hands |
/// | 4 | | The numbers of [`encode_frequencies`], hand by hand |
///
/// The hands are in the order of [`hand_index`]. The actions are in the
/// order of the decision node in the betting tree.
///
/// # Examples
///
/// ```
/// use reisko_store::{FrequencyBlock, Precision};
///
/// // Two hands with two actions each.
/// let bytes = FrequencyBlock::encode(&[0.5, 0.5, 1.0, 0.0], 2, Precision::Bits8)?;
/// assert_eq!(bytes, [8, 2, 2, 0, 128, 128, 255, 0]);
///
/// let block = FrequencyBlock::parse(&bytes)?;
/// assert_eq!((block.hands(), block.actions()), (2, 2));
/// assert_eq!(block.hand(1)?, [1.0, 0.0]);
/// # Ok::<(), reisko_store::BlockError>(())
/// ```
///
/// [`BlockKind::FREQUENCIES`]: crate::BlockKind::FREQUENCIES
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrequencyBlock<'a> {
    precision: Precision,
    actions: usize,
    hands: usize,
    numbers: &'a [u8],
}

impl<'a> FrequencyBlock<'a> {
    /// Writes a block from the frequencies of the hands, hand by hand, with
    /// `actions` frequencies per hand.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::TooLarge`] for more than 255 actions or more
    /// than 65,535 hands, and [`BlockError::Quantize`] if the frequencies
    /// cannot be encoded. See [`encode_frequencies`].
    pub fn encode(
        frequencies: &[f64],
        actions: usize,
        precision: Precision,
    ) -> Result<Vec<u8>, BlockError> {
        let numbers = encode_frequencies(frequencies, actions, precision)?;
        let mut bytes = shape(precision, actions, frequencies.len() / actions)?.to_vec();
        bytes.extend_from_slice(&numbers);
        Ok(bytes)
    }

    /// Reads the first bytes of a block and checks its length. The numbers
    /// are checked when hands are decoded.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::InvalidHeader`] if the first bytes are not
    /// valid, and [`BlockError::Length`] if the block does not have the
    /// length that they describe.
    pub fn parse(bytes: &'a [u8]) -> Result<FrequencyBlock<'a>, BlockError> {
        let (precision, actions, hands) = parse_shape(bytes)?;
        let expected = FREQUENCY_HEADER + hands * actions * precision.bytes();
        let numbers = body(bytes, FREQUENCY_HEADER, expected)?;
        Ok(FrequencyBlock {
            precision,
            actions,
            hands,
            numbers,
        })
    }

    /// Returns the precision of the numbers.
    #[must_use]
    pub const fn precision(&self) -> Precision {
        self.precision
    }

    /// Returns the number of actions of the decision.
    #[must_use]
    pub const fn actions(&self) -> usize {
        self.actions
    }

    /// Returns the number of hands.
    #[must_use]
    pub const fn hands(&self) -> usize {
        self.hands
    }

    /// Decodes the frequencies of one hand, one per action. They are not
    /// negative and sum to one exactly.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::NoSuchHand`] if the block has no hand at the
    /// position, and [`BlockError::Quantize`] if the stored numbers of the
    /// hand are not valid.
    pub fn hand(&self, position: usize) -> Result<Vec<f64>, BlockError> {
        let width = self.actions * self.precision.bytes();
        let numbers = self
            .numbers
            .chunks_exact(width)
            .nth(position)
            .ok_or(BlockError::NoSuchHand(position))?;
        Ok(decode_frequencies(numbers, self.actions, self.precision)?)
    }

    /// Decodes the frequencies of all hands, hand by hand.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::Quantize`] if the stored numbers of a hand are
    /// not valid.
    pub fn decode(&self) -> Result<Vec<f64>, BlockError> {
        Ok(decode_frequencies(
            self.numbers,
            self.actions,
            self.precision,
        )?)
    }
}

/// A block of kind [`BlockKind::VALUES`]: the action values of the hands of
/// a decision.
///
/// # Bytes
///
/// | Offset | Bytes | Content |
/// |---|---|---|
/// | 0 | 1 | Bits per number: 8 or 16 |
/// | 1 | 1 | Number of values per hand, 1 to 255: one per action |
/// | 2 | 2 | Number of hands |
/// | 4 | 4 | Reserved, 0 |
/// | 8 | | The bytes of [`encode_values`]: offset, scale and numbers |
///
/// The hands are in the order of [`hand_index`], and the values of a hand
/// in the order of the actions. All values of the block share one offset
/// and one scale.
///
/// # Examples
///
/// ```
/// use reisko_store::{Precision, ValueBlock};
///
/// // Two hands with two values each, from -1 to 1.
/// let bytes = ValueBlock::encode(&[-1.0, 1.0, 0.5, -1.0], 2, Precision::Bits8)?;
/// assert_eq!(bytes.len(), 8 + 16 + 4);
///
/// let block = ValueBlock::parse(&bytes)?;
/// assert_eq!((block.hands(), block.columns()), (2, 2));
/// let second = block.hand(1)?;
/// assert!((second[0] - 0.5).abs() < 0.004);
/// assert_eq!(second[1], -1.0);
/// # Ok::<(), reisko_store::BlockError>(())
/// ```
///
/// [`BlockKind::VALUES`]: crate::BlockKind::VALUES
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueBlock<'a> {
    precision: Precision,
    columns: usize,
    hands: usize,
    /// The offset and the scale.
    scale: &'a [u8],
    numbers: &'a [u8],
}

impl<'a> ValueBlock<'a> {
    /// Writes a block from the values of the hands, hand by hand, with
    /// `columns` values per hand.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::TooLarge`] for more than 255 values per hand or
    /// more than 65,535 hands, and [`BlockError::Quantize`] if there are no
    /// columns, if the values are not a whole number of hands, or if they
    /// cannot be encoded. See [`encode_values`].
    pub fn encode(
        values: &[f64],
        columns: usize,
        precision: Precision,
    ) -> Result<Vec<u8>, BlockError> {
        if columns == 0 {
            return Err(QuantizeError::NoActions.into());
        }
        if !values.len().is_multiple_of(columns) {
            return Err(QuantizeError::PartialHand {
                length: values.len(),
                unit: columns,
            }
            .into());
        }
        let numbers = encode_values(values, precision)?;
        let mut bytes = shape(precision, columns, values.len() / columns)?.to_vec();
        bytes.extend_from_slice(&[0; VALUE_HEADER - FREQUENCY_HEADER]);
        bytes.extend_from_slice(&numbers);
        Ok(bytes)
    }

    /// Reads the first bytes of a block and checks its length, its offset
    /// and its scale.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::InvalidHeader`] if the first bytes are not
    /// valid, [`BlockError::Length`] if the block does not have the length
    /// that they describe, and [`BlockError::Quantize`] if the offset or
    /// the scale is not valid.
    pub fn parse(bytes: &'a [u8]) -> Result<ValueBlock<'a>, BlockError> {
        let (precision, columns, hands) = parse_shape(bytes)?;
        let expected = VALUE_HEADER + SCALE_LEN + hands * columns * precision.bytes();
        let rest = body(bytes, FREQUENCY_HEADER, expected)?;
        let Some((reserved, rest)) = rest.split_at_checked(VALUE_HEADER - FREQUENCY_HEADER) else {
            return Err(BlockError::InvalidHeader);
        };
        if reserved.iter().any(|&byte| byte != 0) {
            return Err(BlockError::InvalidHeader);
        }
        let Some((scale, numbers)) = rest.split_at_checked(SCALE_LEN) else {
            return Err(BlockError::InvalidHeader);
        };
        // The offset and the scale are checked by decoding no values.
        decode_values(scale, precision)?;
        Ok(ValueBlock {
            precision,
            columns,
            hands,
            scale,
            numbers,
        })
    }

    /// Returns the precision of the numbers.
    #[must_use]
    pub const fn precision(&self) -> Precision {
        self.precision
    }

    /// Returns the number of values per hand.
    #[must_use]
    pub const fn columns(&self) -> usize {
        self.columns
    }

    /// Returns the number of hands.
    #[must_use]
    pub const fn hands(&self) -> usize {
        self.hands
    }

    /// Decodes the values of one hand, one per action.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::NoSuchHand`] if the block has no hand at the
    /// position.
    pub fn hand(&self, position: usize) -> Result<Vec<f64>, BlockError> {
        let width = self.columns * self.precision.bytes();
        let numbers = self
            .numbers
            .chunks_exact(width)
            .nth(position)
            .ok_or(BlockError::NoSuchHand(position))?;
        let mut bytes = self.scale.to_vec();
        bytes.extend_from_slice(numbers);
        Ok(decode_values(&bytes, self.precision)?)
    }

    /// Decodes the values of all hands, hand by hand.
    ///
    /// # Errors
    ///
    /// Returns [`BlockError::Quantize`] if the block cannot be decoded.
    pub fn decode(&self) -> Result<Vec<f64>, BlockError> {
        let mut bytes = self.scale.to_vec();
        bytes.extend_from_slice(self.numbers);
        Ok(decode_values(&bytes, self.precision)?)
    }
}

/// Returns the first four bytes of a block: the precision, the numbers per
/// hand and the number of hands.
fn shape(precision: Precision, per_hand: usize, hands: usize) -> Result<[u8; 4], BlockError> {
    let bits = match precision {
        Precision::Bits8 => 8,
        Precision::Bits16 => 16,
    };
    let per_hand = u8::try_from(per_hand).map_err(|_| BlockError::TooLarge)?;
    let [low, high] = u16::try_from(hands)
        .map_err(|_| BlockError::TooLarge)?
        .to_le_bytes();
    Ok([bits, per_hand, low, high])
}

/// Reads the first four bytes of a block.
fn parse_shape(bytes: &[u8]) -> Result<(Precision, usize, usize), BlockError> {
    let Some(&[bits, per_hand, low, high]) = bytes.first_chunk() else {
        return Err(BlockError::Length {
            expected: 4,
            found: crate::format::length(bytes),
        });
    };
    let precision = match bits {
        8 => Precision::Bits8,
        16 => Precision::Bits16,
        _ => return Err(BlockError::InvalidHeader),
    };
    if per_hand == 0 {
        return Err(BlockError::InvalidHeader);
    }
    let hands = usize::from(u16::from_le_bytes([low, high]));
    Ok((precision, usize::from(per_hand), hands))
}

/// Returns the bytes of a block after its first `skip` bytes, if the block
/// has the expected length.
fn body(bytes: &[u8], skip: usize, expected: usize) -> Result<&[u8], BlockError> {
    if bytes.len() != expected {
        return Err(BlockError::Length {
            expected: u64::try_from(expected).unwrap_or(u64::MAX),
            found: crate::format::length(bytes),
        });
    }
    bytes.get(skip..).ok_or(BlockError::InvalidHeader)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_are_ordered_by_their_cards() {
        // The flop takes the cards 0, 1 and 2. The first card 3 has 48
        // partners, the next card 4 has 47, and so on.
        let flop = [0, 1, 2];
        assert_eq!(hand_index(flop, [3, 4]), Some(0));
        assert_eq!(hand_index(flop, [3, 51]), Some(47));
        assert_eq!(hand_index(flop, [4, 5]), Some(48));
        assert_eq!(hand_index(flop, [4, 51]), Some(48 + 46));
        assert_eq!(hand_index(flop, [50, 51]), Some(1_175));

        // With the flop cards 0, 21 and 46, the free cards below 22 are 1
        // to 20, so the card 22 is at place 20, counted from 0, and the
        // card 47 is at place 44. The hands before are 48 + 47 + ... + 29 =
        // 770 for the 20 lower first cards, and 44 - 20 - 1 = 23 with the
        // same first card.
        assert_eq!(hand_index([0, 21, 46], [22, 47]), Some(770 + 23));
        // The order of the cards does not matter.
        assert_eq!(hand_index([46, 0, 21], [47, 22]), Some(793));
    }

    #[test]
    fn every_hand_has_its_place() {
        for flop in [[0, 1, 2], [0, 21, 46], [49, 50, 51], [10, 30, 40]] {
            let hands = hands(flop).unwrap();
            assert_eq!(hands.len(), HANDS_PER_FLOP);
            for (position, &hand) in hands.iter().enumerate() {
                assert!(hand[0] < hand[1]);
                assert_eq!(hand_index(flop, hand), Some(position), "{flop:?} {hand:?}");
            }
            // Sorted by the first card, then the second.
            assert!(hands.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }

    #[test]
    fn every_turn_card_has_its_place() {
        for flop in [[0, 1, 2], [0, 21, 46], [49, 50, 51], [40, 10, 30]] {
            // The 49 cards that are not on the flop, in their order.
            let places: Vec<usize> = (0..52).filter_map(|card| turn_index(flop, card)).collect();
            assert_eq!(places, (0..TURN_CARDS).collect::<Vec<_>>(), "{flop:?}");
            for card in flop {
                assert_eq!(turn_index(flop, card), None, "{flop:?} {card}");
            }
        }
        // A card or a flop that does not exist.
        assert_eq!(turn_index([0, 1, 2], 52), None);
        assert_eq!(turn_index([0, 1, 52], 5), None);
        assert_eq!(turn_index([0, 0, 2], 5), None);
        assert_eq!(TURN_VALUE_COLUMNS, 98);
    }

    #[test]
    fn impossible_hands_have_no_place() {
        let flop = [0, 21, 46];
        for hand in [[0, 5], [5, 21], [46, 46], [5, 5], [5, 52], [200, 3]] {
            assert_eq!(hand_index(flop, hand), None, "{hand:?}");
        }
        for flop in [[0, 0, 5], [5, 7, 5], [1, 9, 9], [0, 1, 52]] {
            assert_eq!(hand_index(flop, [20, 30]), None, "{flop:?}");
            assert!(hands(flop).is_none(), "{flop:?}");
        }
    }

    #[test]
    fn a_block_of_frequencies_has_four_bytes_before_its_numbers() {
        let frequencies = [0.5, 0.5, 1.0, 0.0, 0.25, 0.75];
        let bytes = FrequencyBlock::encode(&frequencies, 2, Precision::Bits8).unwrap();
        assert_eq!(bytes, [8, 2, 3, 0, 128, 128, 255, 0, 64, 192]);

        let block = FrequencyBlock::parse(&bytes).unwrap();
        assert_eq!(block.precision(), Precision::Bits8);
        assert_eq!(block.actions(), 2);
        assert_eq!(block.hands(), 3);
        assert_eq!(block.hand(0), Ok(vec![0.5, 0.5]));
        assert_eq!(block.hand(2), Ok(vec![0.25, 0.75]));
        assert_eq!(block.hand(3), Err(BlockError::NoSuchHand(3)));
        assert_eq!(block.decode(), Ok(frequencies.to_vec()));

        // Sixteen bits: 0x4000 and 0xC000 for one hand.
        let bytes = FrequencyBlock::encode(&[0.25, 0.75], 2, Precision::Bits16).unwrap();
        assert_eq!(bytes, [16, 2, 1, 0, 0x00, 0x40, 0x00, 0xC0]);
        let block = FrequencyBlock::parse(&bytes).unwrap();
        assert_eq!(block.hand(0), Ok(vec![0.25, 0.75]));
    }

    #[test]
    fn a_block_of_values_has_its_shape_offset_and_scale_before_its_numbers() {
        // Two hands with two values each. The range from -1 to 1 has 255
        // steps, and 0.5 is at step 191.
        let values = [-1.0, 1.0, 0.5, -1.0];
        let bytes = ValueBlock::encode(&values, 2, Precision::Bits8).unwrap();
        assert_eq!(bytes[..8], [8, 2, 2, 0, 0, 0, 0, 0]);
        assert_eq!(bytes[8..16], (-1.0_f64).to_le_bytes());
        assert_eq!(bytes[16..24], (2.0_f64 / 255.0).to_le_bytes());
        assert_eq!(bytes[24..], [0, 255, 191, 0]);

        let block = ValueBlock::parse(&bytes).unwrap();
        assert_eq!(block.precision(), Precision::Bits8);
        assert_eq!((block.hands(), block.columns()), (2, 2));
        let first = block.hand(0).unwrap();
        assert_eq!(first[0].to_bits(), (-1.0_f64).to_bits());
        assert!((first[1] - 1.0).abs() < 1e-15);
        let second = block.hand(1).unwrap();
        assert!((second[0] - (191.0 * 2.0 / 255.0 - 1.0)).abs() < 1e-15);
        assert_eq!(block.hand(2), Err(BlockError::NoSuchHand(2)));
        let all = block.decode().unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[2..], second[..]);
    }

    #[test]
    fn blocks_that_are_too_large_are_rejected() {
        let wide = vec![1.0; 256];
        assert_eq!(
            ValueBlock::encode(&wide, 256, Precision::Bits8),
            Err(BlockError::TooLarge)
        );
        let many = vec![1.0; 65_536];
        assert_eq!(
            FrequencyBlock::encode(&many, 1, Precision::Bits8),
            Err(BlockError::TooLarge)
        );
        assert!(FrequencyBlock::encode(&many[..65_535], 1, Precision::Bits8).is_ok());
        assert_eq!(
            ValueBlock::encode(&many, 1, Precision::Bits8),
            Err(BlockError::TooLarge)
        );
    }

    #[test]
    fn invalid_input_for_a_block_is_rejected() {
        assert_eq!(
            FrequencyBlock::encode(&[0.5, 0.6], 2, Precision::Bits8),
            Err(BlockError::Quantize(QuantizeError::NotNormalized(0)))
        );
        assert_eq!(
            FrequencyBlock::encode(&[1.0], 0, Precision::Bits8),
            Err(BlockError::Quantize(QuantizeError::NoActions))
        );
        assert_eq!(
            ValueBlock::encode(&[1.0], 0, Precision::Bits8),
            Err(BlockError::Quantize(QuantizeError::NoActions))
        );
        assert_eq!(
            ValueBlock::encode(&[1.0, 2.0, 3.0], 2, Precision::Bits8),
            Err(BlockError::Quantize(QuantizeError::PartialHand {
                length: 3,
                unit: 2
            }))
        );
        assert_eq!(
            ValueBlock::encode(&[1.0, f64::NAN], 2, Precision::Bits8),
            Err(BlockError::Quantize(QuantizeError::InvalidValue(1)))
        );
    }

    #[test]
    fn invalid_blocks_are_rejected() {
        let frequencies = FrequencyBlock::encode(&[0.5, 0.5], 2, Precision::Bits8).unwrap();
        // Too short for the first bytes, and one byte short or long.
        assert_eq!(
            FrequencyBlock::parse(&frequencies[..3]),
            Err(BlockError::Length {
                expected: 4,
                found: 3
            })
        );
        assert_eq!(
            FrequencyBlock::parse(&frequencies[..5]),
            Err(BlockError::Length {
                expected: 6,
                found: 5
            })
        );
        let mut long = frequencies.clone();
        long.push(0);
        assert!(matches!(
            FrequencyBlock::parse(&long),
            Err(BlockError::Length { .. })
        ));
        // An unknown precision and no actions.
        for (position, byte) in [(0, 12), (1, 0)] {
            let mut bytes = frequencies.clone();
            bytes[position] = byte;
            assert_eq!(
                FrequencyBlock::parse(&bytes),
                Err(BlockError::InvalidHeader)
            );
        }
        // Stored numbers that do not sum to one are found when the hand is
        // decoded.
        let mut bytes = frequencies.clone();
        bytes[5] = 100;
        let block = FrequencyBlock::parse(&bytes).unwrap();
        assert_eq!(
            block.hand(0),
            Err(BlockError::Quantize(QuantizeError::InvalidSteps(0)))
        );

        let values = ValueBlock::encode(&[1.0, 2.0], 1, Precision::Bits16).unwrap();
        assert!(matches!(
            ValueBlock::parse(&values[..values.len() - 1]),
            Err(BlockError::Length { .. })
        ));
        // A reserved byte that is not 0, and a scale that is not a number.
        let mut bytes = values.clone();
        bytes[5] = 1;
        assert_eq!(ValueBlock::parse(&bytes), Err(BlockError::InvalidHeader));
        let mut bytes = values.clone();
        bytes[16..24].copy_from_slice(&f64::NAN.to_le_bytes());
        assert_eq!(
            ValueBlock::parse(&bytes),
            Err(BlockError::Quantize(QuantizeError::InvalidScale))
        );
    }

    #[test]
    fn errors_have_messages() {
        assert_eq!(
            BlockError::Length {
                expected: 10,
                found: 7
            }
            .to_string(),
            "the block has 7 bytes, but its header describes 10"
        );
        assert_eq!(
            BlockError::NoSuchHand(9).to_string(),
            "the block has no hand 9"
        );
        assert_eq!(
            BlockError::Quantize(QuantizeError::NoActions).to_string(),
            "a decision needs at least one action"
        );
        assert_ne!(BlockError::InvalidHeader.to_string(), "");
        assert_ne!(BlockError::TooLarge.to_string(), "");
    }
}
