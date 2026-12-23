//! Cards, ranks and suits for the Reisko GTO Solver.
//!
//! This crate is pure: it does no I/O and has no global state.
//!
//! A [`Card`] is stored in one byte. Card codes have two characters, the rank
//! followed by the suit, for example `As` for the ace of spades or `Td` for
//! the ten of diamonds.
//!
//! # Examples
//!
//! ```
//! use reisko_cards::{Card, Rank, Suit};
//!
//! let card: Card = "As".parse()?;
//! assert_eq!(card.rank(), Rank::Ace);
//! assert_eq!(card.suit(), Suit::Spades);
//! assert_eq!(card.to_string(), "As");
//!
//! let board = Card::parse_list("Kh 7d 2c")?;
//! assert_eq!(board.len(), 3);
//! # Ok::<(), reisko_cards::ParseCardError>(())
//! ```
//!
//! # Features
//!
//! - `serde`: implements `Serialize` and `Deserialize` for [`Card`]. A card
//!   is serialized as its code. The feature is off by default.

mod card;
mod rank;
mod suit;

pub use card::{Card, ParseCardError};
pub use rank::Rank;
pub use suit::Suit;
