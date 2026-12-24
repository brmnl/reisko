//! The Reisko GTO Solver: a No-Limit Hold'em solver library.
//!
//! This crate has no code of its own. It re-exports the library crates of
//! the project as modules, so that an application needs one dependency. The
//! module [`cards`] is the crate `reisko-cards`, and so on.
//!
//! # Parts
//!
//! The base:
//!
//! - [`cards`]: cards, decks and the renaming of suits that maps a flop to
//!   its canonical flop.
//! - [`eval`]: the hand evaluator, and the all-in equity of hands and ranges.
//! - [`ranges`]: range notation and the 169 hand classes.
//!
//! The solvers:
//!
//! - [`pushfold`]: games in which every decision is to move all-in or to
//!   fold, for two to nine players, and the Independent Chip Model (ICM).
//! - [`tree`]: the betting tree of a heads-up subgame after the flop, built
//!   from bet sizes, stacks and rake.
//! - [`postflop`]: the heads-up solver for a subgame on the flop, the turn or
//!   the river. It reports the exploitability of every solution. It also
//!   solves the game below a node again, as a live solve with budgets.
//! - [`preflop`]: the betting tree before the flop and its solvers.
//! - [`values`]: what a position is worth at an edge, where a solver stops.
//!   The preflop solver asks it when a line reaches the flop.
//! - [`cfr`]: the generic engine for small two-player zero-sum games. The
//!   other solvers take its discount settings, and the tests check them
//!   against it.
//!
//! Stored solutions:
//!
//! - [`job`]: the description of a library job: one situation and the flops
//!   it is solved on.
//! - [`store`]: the pack format, its writer and the quantization of the
//!   numbers in a pack.
//! - [`reader`]: lookups in a pack: how a hand plays at a decision on a flop,
//!   what its actions are worth, and what the hand is worth at the start of
//!   the turn if the pack holds these values.
//! - [`study`]: study functions on a pack: the evaluation of a decision, the
//!   view of a range, reports across flops, a sampler of spots for drills,
//!   and live solves of the turn and the river, also against a declared
//!   strategy. A live solve is a safe re-solve if the pack holds the values
//!   for it, and every result states whether it is one.
//! - [`player`]: a player that chooses actions from stored and solved
//!   strategies, with a seed and style profiles, for training tools.
//!
//! The file `docs/GLOSSARY.md` of the repository explains the terms.
//!
//! # Where to start
//!
//! - To solve a spot with short stacks, start with
//!   [`pushfold::HeadsUpGame`].
//! - To solve a spot after the flop, start with [`postflop::Subgame`] and
//!   [`postflop::Solver`]. The ranges come from [`ranges::HandRange`] and the
//!   tree from [`tree::TreeConfig`].
//! - To solve the round before the flop, start with
//!   [`preflop::solve_heads_up`] and [`values::EquityModel`].
//! - To use stored solutions, start with [`reader::PackReader`] and
//!   [`study::Library`]. An application that only looks up packs can depend
//!   on the crate `reisko-reader` alone, which has few dependencies.
//!
//! Packs are generated with the command `reisko` of the crate `reisko-cli`,
//! which this crate does not re-export.
//!
//! The directory `examples` of this crate has a program for each of the four
//! starting points.
//!
//! # Features
//!
//! - `serde`: the feature `serde` of [`cards`], which serializes a card as
//!   its code. The feature is off by default.
//!
//! The shuffles of [`cards`] and the writer of [`store`] are always on. An
//! application that needs less depends on the single crates.
//!
//! # Examples
//!
//! ```
//! use reisko::cards::Card;
//! use reisko::eval::{Category, evaluate};
//! use reisko::ranges::HandRange;
//!
//! // Card removal: a king on the board leaves three ways to hold two kings.
//! let board = Card::parse_list("Ks 7d 4c 3h 2s")?;
//! let range: HandRange = "KK, AKs".parse()?;
//! let live = range.without(&board);
//! assert_eq!(live.len(), 3 + 3);
//!
//! // Two kings make three of a kind on this board.
//! let hand = Card::parse_list("Kh Kd")?;
//! let value = evaluate(&[board.as_slice(), hand.as_slice()].concat())?;
//! assert_eq!(value.category(), Category::ThreeOfAKind);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#[doc(inline)]
pub use reisko_cards as cards;
#[doc(inline)]
pub use reisko_cfr as cfr;
#[doc(inline)]
pub use reisko_eval as eval;
#[doc(inline)]
pub use reisko_job as job;
#[doc(inline)]
pub use reisko_player as player;
#[doc(inline)]
pub use reisko_postflop as postflop;
#[doc(inline)]
pub use reisko_preflop as preflop;
#[doc(inline)]
pub use reisko_pushfold as pushfold;
#[doc(inline)]
pub use reisko_ranges as ranges;
#[doc(inline)]
pub use reisko_reader as reader;
#[doc(inline)]
pub use reisko_store as store;
#[doc(inline)]
pub use reisko_study as study;
#[doc(inline)]
pub use reisko_tree as tree;
#[doc(inline)]
pub use reisko_values as values;
