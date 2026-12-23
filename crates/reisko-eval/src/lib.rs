//! Hand evaluator for the Reisko GTO Solver.
//!
//! The evaluator finds the best five-card hand among 5, 6 or 7 cards and
//! returns a [`HandValue`]. A higher value is a stronger hand, and equal
//! values tie. Seven-card hands are evaluated directly, without enumerating
//! their 21 five-card subsets.
//!
//! This crate is pure: it does no I/O and has no global state.
//!
//! # Examples
//!
//! ```
//! use reisko_cards::Card;
//! use reisko_eval::{Category, evaluate};
//!
//! let hand = Card::parse_list("Kh Kd Ks 4c 4d 4h 2c")?;
//! let value = evaluate(&hand)?;
//! assert_eq!(value.category(), Category::FullHouse);
//! assert_eq!(value.to_string(), "Full house, Kings full of Fours");
//!
//! let flush = evaluate(&Card::parse_list("Ah 9h 7h 4h 2h")?)?;
//! assert!(value > flush);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod category;
mod evaluator;
mod hand_value;

pub use category::Category;
pub use evaluator::{EvaluateError, evaluate, evaluate_unchecked, winners};
pub use hand_value::HandValue;
