#[cfg(feature = "shuffle")]
use rand::Rng;
#[cfg(feature = "shuffle")]
use rand::SeedableRng;
#[cfg(feature = "shuffle")]
use rand::rngs::ChaCha20Rng;
#[cfg(feature = "shuffle")]
use rand::seq::SliceRandom;

use crate::{Card, ParseCardError};

/// An ordered sequence of distinct cards. The next card drawn is the first.
///
/// The order is explicit and can be stored as card codes with [`Deck::codes`]
/// and restored with [`Deck::from_codes`], so a deal can be replayed exactly.
///
/// # Shuffles
///
/// The shuffles need the feature `shuffle`, which is on by default.
///
/// - `Deck::shuffled_seeded` is reproducible. The same seed gives the same
///   order on every platform and in every version of this crate.
/// - `Deck::shuffled_secure` uses a cryptographically secure generator
///   seeded by the operating system. Store the resulting [`Deck::codes`] to
///   replay it.
/// - `Deck::shuffled_with` uses a generator supplied by the caller.
///
/// # Examples
///
/// ```
/// use reisko_cards::{Card, Deck};
///
/// let mut deck = Deck::standard();
/// let hand = deck.draw(2)?;
/// assert_eq!(hand, Card::parse_list("2c 2d")?);
/// assert_eq!(deck.len(), 50);
///
/// // The order of a deck can be stored and restored.
/// assert_eq!(Deck::from_codes(&deck.codes())?, deck);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Deck {
    cards: Vec<Card>,
}

/// The error returned when more cards are drawn than the deck holds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cannot draw {requested} cards from a deck of {available}")]
pub struct DrawError {
    requested: usize,
    available: usize,
}

impl DrawError {
    /// Returns the number of cards that were requested.
    #[must_use]
    pub fn requested(&self) -> usize {
        self.requested
    }

    /// Returns the number of cards that the deck held.
    #[must_use]
    pub fn available(&self) -> usize {
        self.available
    }
}

/// The error returned when a deck cannot be built from the given cards.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DeckError {
    /// A card occurs more than once.
    #[error("duplicate card in deck: {0}")]
    Duplicate(Card),
    /// A card code is invalid.
    #[error(transparent)]
    Parse(#[from] ParseCardError),
}

impl Deck {
    /// Returns the 52 cards in canonical order, from `2c` to `As`.
    #[must_use]
    pub fn standard() -> Deck {
        Deck {
            cards: Card::all().collect(),
        }
    }

    /// Returns a full deck shuffled reproducibly from a seed.
    ///
    /// The algorithm is fixed: a `ChaCha20` generator seeded with
    /// `seed_from_u64(seed)` drives the Fisher-Yates shuffle of version 0.10
    /// of the `rand` crate over the standard deck. Snapshot tests pin the
    /// output, so a stored seed replays the same deal in later versions.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_cards::Deck;
    ///
    /// let mut deck = Deck::shuffled_seeded(42);
    /// let hand = deck.draw(2)?;
    /// assert_eq!(hand.len(), 2);
    /// assert_eq!(deck.len(), 50);
    ///
    /// // The same seed gives the same deal.
    /// assert_eq!(Deck::shuffled_seeded(42).draw(2)?, hand);
    /// # Ok::<(), reisko_cards::DrawError>(())
    /// ```
    #[cfg(feature = "shuffle")]
    #[must_use]
    pub fn shuffled_seeded(seed: u64) -> Deck {
        Deck::shuffled_with(&mut ChaCha20Rng::seed_from_u64(seed))
    }

    /// Returns a full deck shuffled with a cryptographically secure generator
    /// that is seeded by the operating system.
    ///
    /// The result is not reproducible. Store [`Deck::codes`] to replay it.
    #[cfg(feature = "shuffle")]
    #[must_use]
    pub fn shuffled_secure() -> Deck {
        Deck::shuffled_with(&mut rand::rng())
    }

    /// Returns a full deck shuffled with the given random number generator.
    #[cfg(feature = "shuffle")]
    #[must_use]
    pub fn shuffled_with<R: Rng + ?Sized>(rng: &mut R) -> Deck {
        let mut cards: Vec<Card> = Card::all().collect();
        cards.shuffle(rng);
        Deck { cards }
    }

    /// Builds a deck from cards in drawing order.
    ///
    /// The deck may hold fewer than 52 cards.
    ///
    /// # Errors
    ///
    /// Returns [`DeckError::Duplicate`] if a card occurs more than once.
    pub fn from_cards(cards: Vec<Card>) -> Result<Deck, DeckError> {
        let mut seen = 0u64;
        for card in &cards {
            if seen & card.mask() != 0 {
                return Err(DeckError::Duplicate(*card));
            }
            seen |= card.mask();
        }
        Ok(Deck { cards })
    }

    /// Builds a deck from card codes in drawing order.
    ///
    /// # Errors
    ///
    /// Returns [`DeckError::Parse`] if a code is invalid and
    /// [`DeckError::Duplicate`] if a card occurs more than once.
    pub fn from_codes<S: AsRef<str>>(codes: &[S]) -> Result<Deck, DeckError> {
        let cards = codes
            .iter()
            .map(|code| code.as_ref().parse())
            .collect::<Result<Vec<Card>, _>>()?;
        Deck::from_cards(cards)
    }

    /// Returns the card codes in drawing order.
    #[must_use]
    pub fn codes(&self) -> Vec<String> {
        self.cards.iter().map(Card::to_string).collect()
    }

    /// Returns the cards in drawing order.
    #[must_use]
    pub fn cards(&self) -> &[Card] {
        &self.cards
    }

    /// Returns the number of cards left in the deck.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cards.len()
    }

    /// Returns `true` if no cards are left.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Removes and returns `count` cards from the top of the deck.
    ///
    /// # Errors
    ///
    /// Returns [`DrawError`] if the deck holds fewer than `count` cards. The
    /// deck is unchanged in that case.
    pub fn draw(&mut self, count: usize) -> Result<Vec<Card>, DrawError> {
        if count > self.cards.len() {
            return Err(DrawError {
                requested: count,
                available: self.cards.len(),
            });
        }
        Ok(self.cards.drain(..count).collect())
    }

    /// Returns a copy of this deck without the given cards. The order of the
    /// remaining cards is kept. Cards that are not in the deck are ignored.
    #[must_use]
    pub fn without(&self, cards: &[Card]) -> Deck {
        let removed = cards.iter().fold(0u64, |mask, card| mask | card.mask());
        Deck {
            cards: self
                .cards
                .iter()
                .copied()
                .filter(|card| removed & card.mask() == 0)
                .collect(),
        }
    }
}

/// The default deck is the standard deck in canonical order.
impl Default for Deck {
    fn default() -> Deck {
        Deck::standard()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_deck_is_canonical() {
        let deck = Deck::standard();
        assert_eq!(deck.len(), 52);
        assert_eq!(&deck.codes()[..4], ["2c", "2d", "2h", "2s"]);
        assert_eq!(deck.codes()[51], "As");
        assert_eq!(Deck::default(), deck);
    }

    #[test]
    fn draw_takes_from_the_top() {
        let mut deck = Deck::standard();
        let drawn = deck.draw(2).unwrap();
        assert_eq!(drawn, Card::parse_list("2c2d").unwrap());
        assert_eq!(deck.len(), 50);
        assert_eq!(deck.draw(0).unwrap(), vec![]);
        assert_eq!(deck.len(), 50);
    }

    #[test]
    fn drawing_too_many_fails_and_keeps_the_deck() {
        let mut deck = Deck::standard();
        let error = deck.draw(53).unwrap_err();
        assert_eq!(error.requested(), 53);
        assert_eq!(error.available(), 52);
        assert_eq!(error.to_string(), "cannot draw 53 cards from a deck of 52");
        assert_eq!(deck, Deck::standard());

        deck.draw(52).unwrap();
        assert!(deck.is_empty());
        let error = deck.draw(1).unwrap_err();
        assert_eq!((error.requested(), error.available()), (1, 0));
    }

    #[test]
    fn without_removes_known_cards_and_keeps_the_order() {
        let removed = Card::parse_list("As Kd").unwrap();
        let deck = Deck::standard().without(&removed);
        assert_eq!(deck.len(), 50);
        assert!(deck.cards().iter().all(|card| !removed.contains(card)));
        assert!(deck.cards().is_sorted());
        assert_eq!(deck.without(&removed), deck);
    }

    #[test]
    fn rejects_duplicates() {
        let duplicate: Card = "As".parse().unwrap();
        assert_eq!(
            Deck::from_codes(&["As", "Kd", "As"]),
            Err(DeckError::Duplicate(duplicate))
        );
        assert_eq!(
            Deck::from_cards(vec![duplicate, duplicate]),
            Err(DeckError::Duplicate(duplicate))
        );
    }

    #[test]
    fn rejects_invalid_codes() {
        let error = Deck::from_codes(&["As", "Kx"]).unwrap_err();
        assert!(matches!(&error, DeckError::Parse(parse) if parse.input() == "Kx"));
        assert_eq!(error.to_string(), "invalid card code: \"Kx\"");
    }

    #[test]
    fn partial_decks_are_allowed() {
        let deck = Deck::from_codes(&["As", "Kd"]).unwrap();
        assert_eq!(deck.len(), 2);
        assert_eq!(deck.codes(), ["As", "Kd"]);
        assert!(Deck::from_cards(vec![]).unwrap().is_empty());
    }

    #[test]
    fn codes_round_trip_for_a_deck_in_another_order() {
        let mut cards: Vec<Card> = Card::all().collect();
        cards.reverse();
        let deck = Deck::from_cards(cards).unwrap();
        assert_eq!(deck.codes()[0], "As");
        assert_eq!(Deck::from_codes(&deck.codes()).unwrap(), deck);
    }

    #[cfg(feature = "shuffle")]
    #[test]
    fn codes_round_trip_for_replay() {
        let deck = Deck::shuffled_secure();
        assert_eq!(Deck::from_codes(&deck.codes()).unwrap(), deck);
    }

    #[cfg(feature = "shuffle")]
    #[test]
    fn secure_shuffles_differ() {
        assert_ne!(Deck::shuffled_secure(), Deck::shuffled_secure());
    }

    #[cfg(feature = "shuffle")]
    #[test]
    fn shuffle_with_a_generator_matches_the_seeded_shuffle() {
        let mut rng = ChaCha20Rng::seed_from_u64(7);
        assert_eq!(Deck::shuffled_with(&mut rng), Deck::shuffled_seeded(7));
    }
}
