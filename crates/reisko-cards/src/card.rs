use std::fmt;
use std::str::FromStr;

use crate::{Rank, Suit};

/// The longest piece of rejected input that a [`ParseCardError`] keeps.
const MAX_ERROR_INPUT_CHARS: usize = 16;

/// A playing card, stored in one byte.
///
/// The identifier of a card is `rank index * 4 + suit index`, from 0 for the
/// two of clubs to 51 for the ace of spades. This numbering is stable: stored
/// data and seeded shuffles depend on it.
///
/// Equality is identity, so `As != Ah`. Compare [`Card::rank`] to compare
/// strength. The derived order (by identifier) exists only for canonical
/// sorting.
///
/// # Examples
///
/// ```
/// use reisko_cards::{Card, Rank, Suit};
///
/// let card = Card::new(Rank::Ten, Suit::Diamonds);
/// assert_eq!(card.to_string(), "Td");
/// assert_eq!("td".parse::<Card>(), Ok(card));
/// assert_eq!(card.id(), 33);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Card(u8);

/// The error returned when a card code or a list of card codes is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid card code: {input:?}")]
pub struct ParseCardError {
    input: String,
}

impl ParseCardError {
    fn new(input: &str) -> ParseCardError {
        ParseCardError {
            input: input.chars().take(MAX_ERROR_INPUT_CHARS).collect(),
        }
    }

    /// Returns the rejected input, truncated to 16 characters.
    #[must_use]
    pub fn input(&self) -> &str {
        &self.input
    }
}

impl Card {
    /// The number of cards in a deck.
    pub const COUNT: usize = 52;

    /// Builds a card from a rank and a suit.
    #[must_use]
    pub const fn new(rank: Rank, suit: Suit) -> Card {
        Card(rank.index() * 4 + suit.index())
    }

    /// Returns the card with the given identifier, or `None` if the
    /// identifier is greater than 51.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Card> {
        if (id as usize) < Card::COUNT {
            Some(Card(id))
        } else {
            None
        }
    }

    /// Returns all 52 cards in canonical order: `2c`, `2d`, `2h`, `2s`, `3c`
    /// and so on up to `As`.
    pub fn all() -> impl DoubleEndedIterator<Item = Card> + ExactSizeIterator + Clone {
        (0..52).map(Card)
    }

    /// Returns the identifier of the card, from 0 to 51.
    #[must_use]
    pub const fn id(self) -> u8 {
        self.0
    }

    /// Returns the rank of the card.
    #[must_use]
    pub const fn rank(self) -> Rank {
        Rank::ALL[(self.0 / 4) as usize]
    }

    /// Returns the suit of the card.
    #[must_use]
    pub const fn suit(self) -> Suit {
        Suit::ALL[(self.0 % 4) as usize]
    }

    /// Returns the bit of this card in a 52-bit set. Bit `n` belongs to the
    /// card with identifier `n`.
    #[must_use]
    pub const fn mask(self) -> u64 {
        1 << self.0
    }

    /// Parses a list of card codes such as `"AsKd"`, `"As Kd"` or `"As, Kd"`.
    ///
    /// Whitespace and commas between codes are ignored. The two characters
    /// of a code follow each other directly. Letters are accepted in
    /// either case. An empty list is valid. Duplicate cards are not
    /// rejected.
    ///
    /// # Errors
    ///
    /// Returns [`ParseCardError`] if a code is not a rank character followed
    /// by a suit character, or if a character is left over.
    pub fn parse_list(input: &str) -> Result<Vec<Card>, ParseCardError> {
        let mut cards = Vec::new();
        let mut chars = input.chars();
        // Separators are skipped before a code, not inside one.
        while let Some(rank_char) = chars.find(|c| !c.is_whitespace() && *c != ',') {
            let Some(suit_char) = chars.next() else {
                return Err(ParseCardError::new(&String::from(rank_char)));
            };
            let card = Card::from_chars(rank_char, suit_char)
                .ok_or_else(|| ParseCardError::new(&String::from_iter([rank_char, suit_char])))?;
            cards.push(card);
        }
        Ok(cards)
    }

    fn from_chars(rank_char: char, suit_char: char) -> Option<Card> {
        let rank = Rank::from_char(rank_char)?;
        let suit = Suit::from_char(suit_char)?;
        Some(Card::new(rank, suit))
    }
}

impl FromStr for Card {
    type Err = ParseCardError;

    /// Parses a two-character card code such as `As`. Letters are accepted in
    /// either case.
    fn from_str(code: &str) -> Result<Card, ParseCardError> {
        let mut chars = code.chars();
        match (chars.next(), chars.next(), chars.next()) {
            (Some(rank_char), Some(suit_char), None) => {
                Card::from_chars(rank_char, suit_char).ok_or_else(|| ParseCardError::new(code))
            }
            _ => Err(ParseCardError::new(code)),
        }
    }
}

impl fmt::Display for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.rank(), self.suit())
    }
}

/// Formats the card as its code, the same as `Display`.
impl fmt::Debug for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Card {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Card {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Card, D::Error> {
        let code = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        code.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(code: &str) -> Card {
        code.parse().unwrap()
    }

    #[test]
    fn there_are_52_distinct_cards_in_canonical_order() {
        let all: Vec<Card> = Card::all().collect();
        assert_eq!(all.len(), Card::COUNT);
        assert_eq!(all[0].to_string(), "2c");
        assert_eq!(all[1].to_string(), "2d");
        assert_eq!(all[4].to_string(), "3c");
        assert_eq!(all[51].to_string(), "As");
        assert!(
            all.iter()
                .enumerate()
                .all(|(i, card)| usize::from(card.id()) == i)
        );
    }

    #[test]
    fn identifiers_round_trip() {
        for card in Card::all() {
            assert_eq!(Card::from_id(card.id()), Some(card));
            assert_eq!(Card::new(card.rank(), card.suit()), card);
        }
        assert_eq!(Card::from_id(52), None);
        assert_eq!(Card::from_id(u8::MAX), None);
    }

    #[test]
    fn parse_and_display_round_trip() {
        for card in Card::all() {
            assert_eq!(c(&card.to_string()), card);
        }
        assert_eq!(c("As").rank(), Rank::Ace);
        assert_eq!(c("As").suit(), Suit::Spades);
        assert_eq!(c("2c").id(), 0);
    }

    #[test]
    fn parse_is_case_insensitive() {
        assert_eq!(c("as"), c("As"));
        assert_eq!(c("AS"), c("As"));
        assert_eq!(c("tD"), c("Td"));
    }

    #[test]
    fn parse_rejects_invalid_codes() {
        for code in ["1s", "Ax", "10h", "AKs", "", "A", " As", "As ", "A\u{2660}"] {
            let error = code.parse::<Card>().unwrap_err();
            assert_eq!(error.input(), code);
        }
    }

    #[test]
    fn parse_list_accepts_compact_spaced_and_comma_separated() {
        let expected = vec![c("As"), c("Kd"), c("Tc")];
        assert_eq!(Card::parse_list("AsKdTc").unwrap(), expected);
        assert_eq!(Card::parse_list("As Kd Tc").unwrap(), expected);
        assert_eq!(Card::parse_list("As, Kd, Tc").unwrap(), expected);
        assert_eq!(Card::parse_list("as kd tc").unwrap(), expected);
        assert_eq!(Card::parse_list("").unwrap(), vec![]);
        assert_eq!(Card::parse_list(" , ").unwrap(), vec![]);
    }

    #[test]
    fn parse_list_reports_the_invalid_code() {
        assert_eq!(Card::parse_list("AsK").unwrap_err().input(), "K");
        assert_eq!(Card::parse_list("As Kx Tc").unwrap_err().input(), "Kx");
        assert_eq!(Card::parse_list("10h").unwrap_err().input(), "10");
        // A separator inside a code is not skipped.
        assert_eq!(Card::parse_list("A,s").unwrap_err().input(), "A,");
        assert_eq!(Card::parse_list("As K d").unwrap_err().input(), "K ");
        assert_eq!(Card::parse_list("As K\nd").unwrap_err().input(), "K\n");
        assert_eq!(Card::parse_list("As, K").unwrap_err().input(), "K");
    }

    #[test]
    fn error_keeps_a_bounded_part_of_the_input() {
        let long = "x".repeat(1000);
        let error = long.parse::<Card>().unwrap_err();
        assert_eq!(error.input().chars().count(), MAX_ERROR_INPUT_CHARS);
        assert_eq!(
            error.to_string(),
            format!("invalid card code: {:?}", "x".repeat(16))
        );
    }

    #[test]
    fn equality_is_identity_not_rank() {
        assert_ne!(c("As"), c("Ah"));
        assert_eq!(c("As").rank(), c("Ah").rank());
    }

    #[test]
    fn masks_are_distinct_bits() {
        let mut seen = 0u64;
        for card in Card::all() {
            assert_eq!(card.mask().count_ones(), 1);
            assert_eq!(card.mask(), 1u64 << card.id());
            assert_eq!(seen & card.mask(), 0);
            seen |= card.mask();
        }
        assert_eq!(seen, (1u64 << 52) - 1);
    }

    #[test]
    fn debug_prints_the_code() {
        assert_eq!(format!("{:?}", c("Qd")), "Qd");
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serializes_as_code() {
        assert_eq!(serde_json::to_string(&c("Td")).unwrap(), "\"Td\"");
        assert_eq!(serde_json::from_str::<Card>("\"td\"").unwrap(), c("Td"));
        assert!(serde_json::from_str::<Card>("\"Tx\"").is_err());
        assert!(serde_json::from_str::<Card>("7").is_err());
    }
}
