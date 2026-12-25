//! Study functions of the Reisko GTO Solver.
//!
//! This version evaluates decisions and shows ranges against a stored
//! solution. A
//! [`Library`] wraps a pack that is open for lookups. [`Library::evaluate`]
//! takes a [`Spot`], which is a flop, the actions so far and the hand of
//! the player to act, and returns every action of the tree with its value
//! and its frequency in the stored strategy, the best action, and what a
//! selected action loses against it.
//!
//! The crate returns numbers only. What counts as a mistake is for the
//! caller to decide.
//!
//! [`Library::range_view`] shows the whole range of the player at a
//! decision: every hand and every hand class with its frequencies and
//! values, the category of every hand on the flop, and a summary of how
//! the range takes each action.
//!
//! [`Library::position_values`] reads what the hand classes of both
//! players are worth at the start of the flop, as a source of position
//! values for the preflop solver. [`Library::class_values`] reads the same
//! values from a pack that holds a sample of the flops, with the standard
//! error that the sample leaves.
//!
//! [`Library::report`] adds up a decision over all flops of a pack, by
//! flop and by flop type. [`Library::sample`] selects spots for drills with
//! a seed, by player, line, flop type and difficulty.
//!
//! # What is covered
//!
//! A pack holds the decisions of the flop of its situation. A spot on a
//! flop that the pack does not hold, after the flop, or with a hand outside
//! the range of the player is [`Evaluated::NotCovered`], with the reason.
//! The crate never answers with a nearby spot instead.
//!
//! Decisions of the turn and the river are evaluated against a live solve:
//! [`Library::solve_turn`] solves the rest of the hand for the ranges that
//! the stored strategy brings to the turn. If the pack holds the values of
//! the hands at the start of the turn, the solve is a safe re-solve. Its
//! strategy cannot be exploited more than the stored solution, up to a
//! slack: on a turn that is reached, twice the target of the re-solve
//! times the pot of the turn, and the error of the stored numbers. With a
//! loose target it can be more exploitable than the stored solution. If
//! the pack does not hold the values, the solve is a solve from the ranges
//! alone, without any such bound. Every result states which one it is:
//! [`TurnSolve::kind`] and [`ReferenceKind`]. See [`TurnSolve`] for what
//! each kind is and is not, and for the numbers that each states about
//! itself. A live solve runs in a canonical order of the suits, so a spot
//! and the same spot with its suits renamed give the same bits.
//!
//! A line of the flop that the stored strategy takes with one player and
//! never with the other has a range for one player only. With the values
//! the turn is then re-solved safely for that player alone, and the
//! result says so: [`ReferenceKind::SafeResolveOfOnePlayer`] and
//! [`TurnSolve::covered_player`]. A decision of the other player stays
//! not covered.
//!
//! [`Library::solve_turn_locked`] does the same with decisions that are
//! fixed to a declared strategy, a [`Lock`] each: node locking. The result
//! shows how to play against a player who is known or assumed to play
//! that way.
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

mod canonical;
mod category;
mod class_values;
mod evaluate;
mod flop_type;
mod library;
mod live;
mod lock;
mod range_view;
mod report;
mod sampler;
mod translate;
mod values;

pub use category::{Group, HandCategory, Made, PairKind, StraightDraw};
pub use class_values::{ClassValues, FlopSample};
pub use evaluate::{
    ActionResult, Evaluated, Evaluation, Loss, NotCovered, OffTree, Reference, ReferenceKind,
    Selected, Spot, Translation,
};
pub use flop_type::{FlopType, SuitPattern};
pub use library::{DecisionPoint, Library, StudyError};
pub use live::{LaterSpot, LiveOptions, TurnSolve, TurnSolved};
pub use lock::Lock;
pub use range_view::{ActionSummary, ClassRow, HandRow, RangeView, Viewed};
pub use report::{FlopLine, Report, Reported, Totals};
pub use sampler::{SampledSpot, SpotFilter};
pub use translate::{Mapping, bet_to_match, can_be_played, pseudo_harmonic, same_chips};
pub use values::{LibraryValues, RootValues};
