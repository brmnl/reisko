//! Cards, ranks, suits and decks for the Reisko GTO Solver.
//!
//! This crate does no file or network I/O and has no global state. Randomness
//! is passed in explicitly, as a seed or a generator. The only exception is
//! [`Deck::shuffled_secure`], which reads the operating system's randomness.
//!
//! A [`Card`] is stored in one byte. Card codes have two characters, the rank
//! followed by the suit, for example `As` for the ace of spades or `Td` for
//! the ten of diamonds. A [`Deck`] is an ordered sequence of distinct cards
//! with reproducible and secure shuffles.
//!
//! Suits have no strength in Hold'em. [`canonicalize`] maps boards and hands
//! that differ only by a renaming of suits to one canonical form, and
//! [`canonical_flops`] lists the 1,755 strategically distinct flops.
//!
//! # Examples
//!
//! ```
//! use reisko_cards::{Card, Deck, Rank, Suit};
//!
//! let card: Card = "As".parse()?;
//! assert_eq!(card.rank(), Rank::Ace);
//! assert_eq!(card.suit(), Suit::Spades);
//! assert_eq!(card.to_string(), "As");
//!
//! let board = Card::parse_list("Kh 7d 2c")?;
//! assert_eq!(board.len(), 3);
//!
//! // A seeded shuffle is reproducible.
//! let deck = Deck::shuffled_seeded(1).without(&board);
//! assert_eq!(deck.len(), 49);
//! assert_eq!(deck, Deck::shuffled_seeded(1).without(&board));
//! # Ok::<(), reisko_cards::ParseCardError>(())
//! ```
//!
//! # Features
//!
//! - `serde`: implements `Serialize` and `Deserialize` for [`Card`]. A card
//!   is serialized as its code. The feature is off by default.

mod card;
mod deck;
mod isomorphism;
mod rank;
mod suit;

pub use card::{Card, ParseCardError};
pub use deck::{Deck, DeckError, DrawError};
pub use isomorphism::{
    CanonicalFlop, SuitPermutation, canonical_flop, canonical_flops, canonicalize,
};
pub use rank::Rank;
pub use suit::Suit;
