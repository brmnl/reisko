//! The reference game of the speed targets, and the subgames with the
//! default tree that were measured before it.
//!
//! The speed and memory targets of the project refer to the subgames of
//! this module. The criterion benchmark `targets` of this crate and the
//! command `reisko bench` both take them from here, so a published number
//! names one game.
//!
//! # The reference game
//!
//! One hand of a single-raised pot between the button and the big blind at
//! 100 big blinds, with a big blind of 100 chips. The big blind is out of
//! position. The pot on the flop is 550 chips with 9,750 chips behind. The
//! ranges on the flop are [`BIG_BLIND`] and [`BUTTON`]. The board is
//! `Ks 7d 4c`, then `3h`, then `2s`.
//!
//! The reference tree is the default tree of `TreeConfig::new` of the
//! `reisko-tree` crate with one raise per street instead of three. It keeps
//! the bet sizes of 33 and 75 percent of the pot, the raise sizes of 50 and
//! 100 percent of the pot, and the all-in as an extra size with its
//! threshold.
//!
//! The button raised before the flop. On the flop of the reference game the
//! button is therefore the previous aggressor, and the big blind checks
//! first, because the default tree has no donk bets.
//!
//! | Subgame | Pot | Behind | Ranges |
//! |---|---|---|---|
//! | [`ReferenceSubgame::River`] | 550 | 9,750 | The ranges of the flop |
//! | [`ReferenceSubgame::Turn`] | 914 | 9,568 | The ranges after [`FLOP_LINE`] |
//! | [`ReferenceSubgame::Flop`] | 550 | 9,750 | The ranges of the flop |
//! | [`ReferenceSubgame::FlopWithoutRaises`] | 550 | 9,750 | The ranges of the flop |
//!
//! The turn subgame is what a live solve of the turn sees after betting on
//! the flop. On the flop the big blind checks, the button bets 182 chips,
//! which is 33 percent of the pot, and the big blind calls. The pot is then
//! 914 chips with 9,568 chips behind. The button is the previous aggressor
//! again, so the big blind checks first on the turn too.
//!
//! The ranges of the turn subgame are not made up. They are the weights
//! with which both players reach the turn card `3h` after [`FLOP_LINE`] in
//! a solve of [`ReferenceSubgame::FlopWithoutRaises`] to the default target
//! of 0.3 percent of the pot, which takes 130 iterations. Each weight is
//! rounded to a multiple of 1/65,535, the precision with which a pack stores
//! a frequency, and a hand with a weight of 0 is left out. The weights are
//! stored in this crate. A test that is ignored by default solves the flop
//! and compares.
//!
//! The flop of that solve has no raises, because the flop with the
//! reference tree needs more memory than the machine of the benchmarks has.
//! The line has no raise, so both trees have it.
//!
//! The river subgame keeps the ranges and the pot of the flop, and either
//! player can bet first. It is larger than the river of a live solve, which
//! starts from narrower ranges.
//!
//! # The subgames with the default tree
//!
//! [`ReferenceSubgame::DefaultTreeRiver`],
//! [`ReferenceSubgame::DefaultTreeTurn`] and
//! [`ReferenceSubgame::DefaultTreeFlop`] are the subgames that were
//! measured before the reference game was defined. All three start with the
//! pot and the ranges of the flop, and no player is the previous aggressor,
//! so the big blind can bet first. They stay, so that earlier numbers can
//! be compared.
//!
//! # Examples
//!
//! ```
//! use reisko_postflop::reference::ReferenceSubgame;
//! use reisko_tree::Position;
//!
//! let turn = ReferenceSubgame::Turn;
//! assert_eq!(turn.name(), "reference-turn");
//! let config = turn.config();
//! assert_eq!(config.starting_pot(), 914);
//! assert_eq!(config.effective_stack(), 9_568);
//! assert_eq!(config.max_raises(), 1);
//!
//! let subgame = turn.subgame()?;
//! assert_eq!(subgame.board().len(), 4);
//! assert!(!subgame.hands(Position::OutOfPosition).is_empty());
//! # Ok::<(), reisko_postflop::reference::ReferenceError>(())
//! ```

use reisko_cards::{Card, Rank, Suit};
use reisko_eval::WeightedHand;
use reisko_ranges::HandRange;
use reisko_tree::{Action, BetTree, Position, Street, TreeConfig};

use crate::Subgame;

/// The range of the big blind after a call of a button raise, in range
/// notation. It is the range of the player out of position on the flop.
pub const BIG_BLIND: &str = "22-99, A2s-A9s, K2s+, Q5s+, J7s+, T7s+, 96s+, 85s+, 75s+, 64s+, \
                             54s, A2o-AJo, K8o+, Q9o+, J9o+, T9o, 98o";

/// The range of a button raise, in range notation. It is the range of the
/// player in position on the flop.
pub const BUTTON: &str = "22+, A2s+, K2s+, Q4s+, J6s+, T6s+, 96s+, 85s+, 75s+, 64s+, 53s+, \
                          A2o+, K8o+, Q9o+, J9o+, T8o+, 98o";

/// The actions of the flop that lead to the turn subgame of the reference
/// game: the big blind checks, the button bets 182 chips, which is 33
/// percent of the pot, and the big blind calls.
pub const FLOP_LINE: [Action; 3] = [Action::Check, Action::Bet(182), Action::Call];

/// The pot and the chips behind on the flop.
const POT: u32 = 550;
const STACK: u32 = 9_750;

/// The pot and the chips behind on the turn after [`FLOP_LINE`].
const TURN_POT: u32 = 914;
const TURN_STACK: u32 = 9_568;

/// The board of the reference game: the flop, the turn card and the river
/// card.
const BOARD: [Card; 5] = [
    Card::new(Rank::King, Suit::Spades),
    Card::new(Rank::Seven, Suit::Diamonds),
    Card::new(Rank::Four, Suit::Clubs),
    Card::new(Rank::Three, Suit::Hearts),
    Card::new(Rank::Two, Suit::Spades),
];

/// The number of units of a stored weight that stand for a weight of 1.
const UNITS: f64 = 65_535.0;

/// The ranges at the start of the turn subgame of the reference game: one
/// hand per line with its weight in units of 1/65,535.
const TURN_OUT_OF_POSITION: &str = include_str!("../data/reference_turn_out_of_position.txt");
const TURN_IN_POSITION: &str = include_str!("../data/reference_turn_in_position.txt");

/// The error returned when a reference subgame cannot be set up.
///
/// The subgames are fixed, and tests set up every one of them. So this
/// error means a mistake in this crate, not in the input of the caller.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a reference subgame cannot be set up: {reason}")]
pub struct ReferenceError {
    reason: String,
}

impl ReferenceError {
    fn new(reason: &dyn std::fmt::Display) -> ReferenceError {
        ReferenceError {
            reason: reason.to_string(),
        }
    }
}

/// A subgame that the benchmarks measure.
///
/// The first four are the reference game of the speed targets. The other
/// three are the subgames with the default tree that were measured before.
/// See the [module documentation](self) for the definitions.
///
/// # Examples
///
/// ```
/// use reisko_postflop::reference::ReferenceSubgame;
///
/// let names: Vec<&str> = ReferenceSubgame::ALL
///     .iter()
///     .map(|subgame| subgame.name())
///     .collect();
/// assert_eq!(
///     names,
///     [
///         "reference-river",
///         "reference-turn",
///         "reference-flop",
///         "reference-flop-no-raises",
///         "river",
///         "turn",
///         "flop"
///     ]
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReferenceSubgame {
    /// The river of the reference game: the reference tree on
    /// `Ks 7d 4c 3h 2s` with the pot and the ranges of the flop.
    River,
    /// The turn of the reference game: the reference tree on `Ks 7d 4c 3h`
    /// with the pot, the chips behind and the ranges after [`FLOP_LINE`].
    Turn,
    /// The flop of the reference game: the reference tree on `Ks 7d 4c`.
    /// The big blind checks first.
    Flop,
    /// The flop of the reference game without raises. It fits into the
    /// memory of the machine of the benchmarks, and the ranges of
    /// [`ReferenceSubgame::Turn`] come from a solve of it.
    FlopWithoutRaises,
    /// The default tree on `Ks 7d 4c 3h 2s` with the pot and the ranges of
    /// the flop.
    DefaultTreeRiver,
    /// The default tree on `Ks 7d 4c 3h` with the pot and the ranges of
    /// the flop.
    DefaultTreeTurn,
    /// The default tree without raises on `Ks 7d 4c`. The big blind can
    /// bet first.
    DefaultTreeFlop,
}

impl ReferenceSubgame {
    /// All subgames: the reference game first, then the subgames with the
    /// default tree.
    pub const ALL: [ReferenceSubgame; 7] = [
        ReferenceSubgame::River,
        ReferenceSubgame::Turn,
        ReferenceSubgame::Flop,
        ReferenceSubgame::FlopWithoutRaises,
        ReferenceSubgame::DefaultTreeRiver,
        ReferenceSubgame::DefaultTreeTurn,
        ReferenceSubgame::DefaultTreeFlop,
    ];

    /// Returns the name of the subgame as the command `reisko bench` and
    /// the benchmarks write it. The subgames with the default tree keep the
    /// names that they had before the reference game was defined.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            ReferenceSubgame::River => "reference-river",
            ReferenceSubgame::Turn => "reference-turn",
            ReferenceSubgame::Flop => "reference-flop",
            ReferenceSubgame::FlopWithoutRaises => "reference-flop-no-raises",
            ReferenceSubgame::DefaultTreeRiver => "river",
            ReferenceSubgame::DefaultTreeTurn => "turn",
            ReferenceSubgame::DefaultTreeFlop => "flop",
        }
    }

    /// Returns the betting tree of the subgame in words.
    #[must_use]
    pub const fn tree(self) -> &'static str {
        match self {
            ReferenceSubgame::River | ReferenceSubgame::Turn | ReferenceSubgame::Flop => {
                "reference: two bet sizes, two raise sizes, all-in, one raise"
            }
            ReferenceSubgame::FlopWithoutRaises => {
                "reference without raises: two bet sizes and all-in"
            }
            ReferenceSubgame::DefaultTreeRiver | ReferenceSubgame::DefaultTreeTurn => {
                "default: two bet sizes, two raise sizes, all-in, three raises"
            }
            ReferenceSubgame::DefaultTreeFlop => "two bet sizes and all-in, no raises",
        }
    }

    /// Returns the street on which the subgame starts.
    #[must_use]
    pub const fn street(self) -> Street {
        match self {
            ReferenceSubgame::River | ReferenceSubgame::DefaultTreeRiver => Street::River,
            ReferenceSubgame::Turn | ReferenceSubgame::DefaultTreeTurn => Street::Turn,
            ReferenceSubgame::Flop
            | ReferenceSubgame::FlopWithoutRaises
            | ReferenceSubgame::DefaultTreeFlop => Street::Flop,
        }
    }

    /// Returns the board of the subgame: three, four or five cards of
    /// `Ks 7d 4c 3h 2s`.
    #[must_use]
    pub fn board(self) -> &'static [Card] {
        match self.street() {
            Street::Flop => &BOARD[..3],
            Street::Turn => &BOARD[..4],
            Street::River => &BOARD,
        }
    }

    /// Returns the configuration of the betting tree of the subgame, with
    /// its pot, the chips behind and the previous aggressor.
    #[must_use]
    pub fn config(self) -> TreeConfig {
        let flop_pot = TreeConfig::new(self.street(), POT, STACK);
        let button = Some(Position::InPosition);
        match self {
            ReferenceSubgame::River => flop_pot.with_max_raises(1),
            ReferenceSubgame::Turn => TreeConfig::new(Street::Turn, TURN_POT, TURN_STACK)
                .with_max_raises(1)
                .with_previous_aggressor(button),
            ReferenceSubgame::Flop => flop_pot.with_max_raises(1).with_previous_aggressor(button),
            ReferenceSubgame::FlopWithoutRaises => {
                flop_pot.with_max_raises(0).with_previous_aggressor(button)
            }
            ReferenceSubgame::DefaultTreeRiver | ReferenceSubgame::DefaultTreeTurn => flop_pot,
            ReferenceSubgame::DefaultTreeFlop => flop_pot.with_max_raises(0),
        }
    }

    /// Returns the range of the player out of position and that of the
    /// player in position at the start of the subgame. The ranges still
    /// hold the hands with a card of the board. [`Subgame::new`] removes
    /// them.
    ///
    /// # Errors
    ///
    /// Returns a [`ReferenceError`] if a stored range cannot be read. That
    /// is a mistake in this crate.
    pub fn ranges(self) -> Result<[Vec<WeightedHand>; 2], ReferenceError> {
        match self {
            ReferenceSubgame::Turn => {
                Ok([stored(TURN_OUT_OF_POSITION)?, stored(TURN_IN_POSITION)?])
            }
            _ => Ok([notation(BIG_BLIND)?, notation(BUTTON)?]),
        }
    }

    /// Sets up the subgame: its board, its ranges and its betting tree,
    /// with full storage.
    ///
    /// # Errors
    ///
    /// Returns a [`ReferenceError`] if the subgame cannot be set up. That
    /// is a mistake in this crate.
    pub fn subgame(self) -> Result<Subgame, ReferenceError> {
        let [out_of_position, in_position] = self.ranges()?;
        let tree = BetTree::build(&self.config()).map_err(|error| ReferenceError::new(&error))?;
        Subgame::new(self.board(), &out_of_position, &in_position, tree)
            .map_err(|error| ReferenceError::new(&error))
    }
}

/// Reads a range in range notation.
fn notation(range: &str) -> Result<Vec<WeightedHand>, ReferenceError> {
    let range: HandRange = range.parse().map_err(|error| ReferenceError::new(&error))?;
    Ok(range.iter().collect())
}

/// Reads a stored range: one hand per line with its weight in units of
/// 1/65,535. A line that starts with `#` is a comment.
fn stored(text: &str) -> Result<Vec<WeightedHand>, ReferenceError> {
    let broken = || ReferenceError::new(&"a line of a stored range is not a hand and a weight");
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (hand, units) = line.split_once(' ').ok_or_else(broken)?;
            let cards = Card::parse_list(hand).map_err(|_| broken())?;
            let &[first, second] = cards.as_slice() else {
                return Err(broken());
            };
            let units: u16 = units.parse().map_err(|_| broken())?;
            Ok(([first, second], f64::from(units) / UNITS))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use reisko_cfr::Discount;
    use reisko_tree::NodeKind;

    use super::*;
    use crate::{SolveOptions, Solver};

    #[test]
    fn a_stored_range_is_read_line_by_line() {
        let range = stored("# A comment.\nAsKd 65535\n\n7h6h 1\n").unwrap();
        assert_eq!(range.len(), 2);
        let ace = Card::new(Rank::Ace, Suit::Spades);
        let king = Card::new(Rank::King, Suit::Diamonds);
        assert_eq!(range[0].0, [ace, king]);
        assert_eq!(range[0].1.to_bits(), 1.0_f64.to_bits());
        assert_eq!(range[1].1.to_bits(), (1.0_f64 / 65_535.0).to_bits());
        for text in [
            "AsKd",
            "AsKd 65536",
            "AsKd -1",
            "As 1",
            "AsKdQc 1",
            "AsXd 1",
            "AsKd  1",
        ] {
            assert!(stored(text).is_err(), "{text}");
        }
    }

    /// Solves the flop without raises to the default target and compares
    /// the weights with which both players reach the turn after the line
    /// of the reference game with the stored ranges.
    #[test]
    #[ignore = "solves a flop subgame: 1.5 GB of memory and minutes on four cores"]
    fn the_stored_turn_ranges_come_from_the_flop_solve() {
        let subgame = ReferenceSubgame::FlopWithoutRaises.subgame().unwrap();
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
        // The iterations of the benchmarks page: to 0.5 percent of the pot
        // and to 0.3 percent.
        let report = solver.solve(&SolveOptions::new().with_target(0.005));
        assert!(report.converged());
        assert_eq!(report.iterations(), 100);
        let report = solver.solve(&SolveOptions::new());
        assert!(report.converged());
        assert_eq!(report.iterations(), 130);

        // The node of the turn after the line.
        let tree = solver.subgame().tree();
        let mut node = 0;
        for taken in FLOP_LINE {
            let NodeKind::Decision {
                actions, children, ..
            } = tree.nodes()[node].kind()
            else {
                panic!("the line leaves the decisions of the flop");
            };
            let index = actions.iter().position(|action| *action == taken).unwrap();
            node = children[index];
        }
        let NodeKind::Chance { child: turn } = tree.nodes()[node].kind() else {
            panic!("the line does not end where the turn is dealt");
        };

        let stored = ReferenceSubgame::Turn.ranges().unwrap();
        for (player, stored) in Position::ALL.into_iter().zip(stored) {
            let reach = solver.reach_at(*turn, &BOARD[3..4], player).unwrap();
            // The weights in units of 1/65,535, without the hands that
            // round to 0.
            let derived: Vec<([Card; 2], f64)> = solver
                .subgame()
                .hands(player)
                .iter()
                .zip(&reach)
                .map(|(hand, weight)| (*hand, (weight * UNITS).round()))
                .filter(|(_, units)| *units > 0.0)
                .collect();
            let stored: Vec<([Card; 2], f64)> = stored
                .into_iter()
                .map(|(hand, weight)| (hand, (weight * UNITS).round()))
                .collect();
            assert_eq!(derived, stored, "{player}");
        }
    }
}
