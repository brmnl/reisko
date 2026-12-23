//! Study functions of the Reisko GTO Solver.
//!
//! This version evaluates a decision against a stored solution. A
//! [`Library`] wraps a pack that is open for lookups. [`Library::evaluate`]
//! takes a [`Spot`], which is a flop, the actions so far and the hand of
//! the player to act, and returns every action of the tree with its value
//! and its frequency in the stored strategy, the best action, and what a
//! selected action loses against it.
//!
//! The crate returns numbers only. What counts as a mistake is for the
//! caller to decide.
//!
//! # What is covered
//!
//! A pack holds the decisions of the flop of its situation. A spot on a
//! flop that the pack does not hold, after the flop, or with a hand outside
//! the range of the player is [`Evaluated::NotCovered`], with the reason.
//! The crate never answers with a nearby spot instead.
//!
//! A bet or a raise of a size that the tree does not have is handled as
//! the spot says: it is not covered, which is the default, or it is
//! translated to a size of the tree with [`OffTree::Translate`]. The result
//! then lists every translation and is marked as approximate.
//!
//! # Examples
//!
//! ```no_run
//! use reisko_reader::PackReader;
//! use reisko_study::{Evaluated, Library, Spot};
//! use reisko_tree::Action;
//!
//! let library = Library::new(PackReader::open("button-vs-big-blind.pack")?)?;
//! let flop = ["Ks".parse()?, "7d".parse()?, "4c".parse()?];
//! let hand = ["Ah".parse()?, "Kd".parse()?];
//!
//! // The big blind checked. The button holds top pair and bets 30.
//! let spot = Spot::new(flop, hand)
//!     .after(&[Action::Check])
//!     .selecting(Action::Bet(30));
//! if let Evaluated::Covered(evaluation) = library.evaluate(&spot)? {
//!     let selected = evaluation.selected().ok_or("an action was selected")?;
//!     println!("the bet loses {} chips", selected.loss().chips());
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod evaluate;
mod library;
mod translate;

pub use evaluate::{
    ActionResult, Evaluated, Evaluation, Loss, NotCovered, OffTree, Reference, ReferenceKind,
    Selected, Spot, Translation,
};
pub use library::{DecisionPoint, Library, StudyError};
