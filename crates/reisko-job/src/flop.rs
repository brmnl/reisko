//! The solve of one flop of a job, and its result as the blocks of a pack.

use reisko_cards::{Card, canonical_flop};
use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, Solver};
use reisko_store::{
    BlockError, BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, PackError, Precision, TURN_CARDS,
    TURN_VALUE_COLUMNS, ValueBlock, hand_index, turn_index,
};
use reisko_tree::{Action, NodeId, NodeKind, Position, Street};

use crate::job::{Job, JobError};

/// How far the frequencies of a hand may be from a sum of one.
const SUM_TOLERANCE: f64 = 1e-6;

/// The error returned when a flop of a job cannot be solved or stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FlopError {
    /// The subgame of the flop cannot be set up, for example because a
    /// range has no hands on the flop.
    #[error(transparent)]
    Subgame(#[from] JobError),
    /// The solver cannot be created. The solve needs more memory than the
    /// limit of the job.
    #[error(transparent)]
    Solver(#[from] PostflopError),
    /// The exploitability that the solve reached is not a number of at
    /// least 0.
    #[error("the exploitability is not a number of at least 0")]
    Exploitability,
    /// The solver has no strategy or no values for a decision of the flop
    /// or for a hand at it.
    #[error("the solver has no strategy for the decision {0}")]
    MissingStrategy(NodeId),
    /// A hand of a range shares a card with the flop.
    #[error("a hand of a range holds a card of the flop")]
    HandOnFlop,
    /// A frequency of a hand is not from 0 to 1, or the frequencies of the
    /// hand do not sum to one.
    #[error(
        "the frequencies of the hand {}{} at the decision {node} do not sum to one",
        hand[0],
        hand[1]
    )]
    Frequencies {
        /// The number of the decision node.
        node: NodeId,
        /// The hand.
        hand: [Card; 2],
    },
    /// A value of a hand is not finite.
    #[error(
        "a value of the hand {}{} at the decision {node} is not finite",
        hand[0],
        hand[1]
    )]
    Value {
        /// The number of the decision node.
        node: NodeId,
        /// The hand.
        hand: [Card; 2],
    },
    /// The number of a decision node does not fit into the key of a block.
    #[error("the tree has too many nodes")]
    TooManyNodes,
    /// The key of a block cannot be built.
    #[error(transparent)]
    Key(#[from] PackError),
    /// A block cannot be encoded.
    #[error(transparent)]
    Block(#[from] BlockError),
}

/// The strategy of one decision of a flop: the frequency and the value of
/// every action for each of the 1,176 hands that the flop leaves.
///
/// The hands are in the order of a block of a pack, which
/// `reisko_store::hand_index` gives. The numbers are stored hand by hand: the
/// number of the hand `h` and the action `a` is at `h * actions + a`.
///
/// A hand of the range of the acting player has what the solver holds for
/// it. A hand that is not in the range has the same frequency for every
/// action and the value 0, which is also what the solver gives a hand that
/// never reaches a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct DecisionTable {
    node: u32,
    actions: Vec<Action>,
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

impl DecisionTable {
    /// Returns the number of the decision node in the betting tree of the
    /// job.
    #[must_use]
    pub const fn node(&self) -> u32 {
        self.node
    }

    /// Returns the actions of the decision, in the order of the tree.
    #[must_use]
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// Returns one frequency for every hand and action, hand by hand.
    #[must_use]
    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Returns one value in chips for every hand and action, hand by hand.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Returns the frequency of every action for the hand at a position of
    /// `reisko_store::hand_index`, or `None` if the position is not below
    /// 1,176.
    #[must_use]
    pub fn hand_frequencies(&self, position: usize) -> Option<&[f64]> {
        row(&self.frequencies, self.actions.len(), position)
    }

    /// Returns the value of every action for the hand at a position of
    /// `reisko_store::hand_index`, or `None` if the position is not below
    /// 1,176.
    #[must_use]
    pub fn hand_values(&self, position: usize) -> Option<&[f64]> {
        row(&self.values, self.actions.len(), position)
    }
}

/// The values of the hands of both players at the start of the turn, after
/// one line of the flop, as a block of kind
/// [`BlockKind::TURN_VALUES`](reisko_store::BlockKind::TURN_VALUES) stores
/// them.
///
/// The table has a row for each of the 1,176 hands of the flop, in the
/// order of [`reisko_store::hand_index`], and
/// [`TURN_VALUE_COLUMNS`](reisko_store::TURN_VALUE_COLUMNS) values per row:
/// for the player out of position and then for the player in position, one
/// value for each turn card in the order of [`reisko_store::turn_index`]. A
/// hand outside the range of a player, and a hand that holds the turn card,
/// has the value 0.
///
/// # Examples
///
/// ```
/// use reisko_job::Job;
/// use reisko_store::{HANDS_PER_FLOP, TURN_VALUE_COLUMNS};
///
/// let job = Job::parse(
///     r#"{
///         "schema": 1,
///         "name": "example",
///         "ranges": { "out_of_position": "KK+", "in_position": "QQ-JJ" },
///         "pot": 100,
///         "stack": 100,
///         "tree": { "max_raises": 0, "all_in": false },
///         "flops": ["Ks 7d 4c"],
///         "solve": { "max_iterations": 10 },
///         "pack": { "turn_values": true },
///         "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
///     }"#,
/// )?;
/// let solved = job.solve_flop(job.flops()[0], 1)?;
/// // One table for every line of the flop that leads to the turn.
/// assert_eq!(solved.turn_values().len(), job.turn_nodes().len());
/// let table = &solved.turn_values()[0];
/// assert_eq!(table.values().len(), HANDS_PER_FLOP * TURN_VALUE_COLUMNS);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct TurnValueTable {
    node: u32,
    values: Vec<f64>,
}

impl TurnValueTable {
    /// Returns the number of the node at which the turn card is dealt. It
    /// is the node of the key of the block.
    #[must_use]
    pub const fn node(&self) -> u32 {
        self.node
    }

    /// Returns the values of all hands, hand by hand.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Returns the values of the hand at a position of the flop, or `None`
    /// if the flop has no such position.
    #[must_use]
    pub fn hand_values(&self, position: usize) -> Option<&[f64]> {
        row(&self.values, TURN_VALUE_COLUMNS, position)
    }
}

/// Returns the numbers of one hand of a table.
fn row(numbers: &[f64], actions: usize, position: usize) -> Option<&[f64]> {
    let start = position.checked_mul(actions)?;
    numbers.get(start..start.checked_add(actions)?)
}

/// The result of [`Job::solve_flop`]: the strategy of every decision of the
/// flop and what the solve reached.
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedFlop {
    flop: [Card; 3],
    tables: Vec<DecisionTable>,
    turn_values: Vec<TurnValueTable>,
    iterations: u64,
    exploitability_share: f64,
    converged: bool,
    frequency_precision: Precision,
    value_precision: Precision,
}

impl SolvedFlop {
    /// Returns the flop in its canonical form, which is the flop of the keys
    /// of the blocks.
    #[must_use]
    pub const fn flop(&self) -> [Card; 3] {
        self.flop
    }

    /// Returns the strategy of every decision of the flop, in the order of
    /// the nodes of the betting tree.
    #[must_use]
    pub fn tables(&self) -> &[DecisionTable] {
        &self.tables
    }

    /// Returns the values at the start of the turn, one table for every
    /// line of the flop that leads to the turn, in the order of their
    /// nodes. The list is empty unless the job asks for the values: see
    /// [`Job::turn_values`].
    #[must_use]
    pub fn turn_values(&self) -> &[TurnValueTable] {
        &self.turn_values
    }

    /// Returns the number of iterations that were run.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Returns the exploitability that was reached, as a share of the pot.
    #[must_use]
    pub const fn exploitability_share(&self) -> f64 {
        self.exploitability_share
    }

    /// Returns `true` if the target of the job was reached.
    #[must_use]
    pub const fn converged(&self) -> bool {
        self.converged
    }

    /// Returns the blocks of the flop with their keys, in the order of a
    /// pack: for every decision the block of the frequencies, then the
    /// block of the values. The numbers are encoded with the precision of
    /// the job.
    ///
    /// # Errors
    ///
    /// Returns [`FlopError::Key`] if a key cannot be built and
    /// [`FlopError::Block`] if a block cannot be encoded.
    pub fn blocks(&self) -> Result<Vec<(Key, Vec<u8>)>, FlopError> {
        let ids = self.flop.map(Card::id);
        let mut blocks = Vec::with_capacity(2 * self.tables.len());
        for table in &self.tables {
            let actions = table.actions.len();
            blocks.push((
                Key::new(ids, table.node, BlockKind::FREQUENCIES)?,
                FrequencyBlock::encode(&table.frequencies, actions, self.frequency_precision)?,
            ));
            blocks.push((
                Key::new(ids, table.node, BlockKind::VALUES)?,
                ValueBlock::encode(&table.values, actions, self.value_precision)?,
            ));
        }
        for table in &self.turn_values {
            blocks.push((
                Key::new(ids, table.node, BlockKind::TURN_VALUES)?,
                ValueBlock::encode(&table.values, TURN_VALUE_COLUMNS, self.value_precision)?,
            ));
        }
        Ok(blocks)
    }
}

/// Returns the precision for a number of bits that a job accepts.
const fn precision(bits: u8) -> Precision {
    if bits == 8 {
        Precision::Bits8
    } else {
        Precision::Bits16
    }
}

impl Job {
    /// Returns the precision of a stored frequency of the pack.
    #[must_use]
    pub const fn frequency_precision(&self) -> Precision {
        precision(self.frequency_bits())
    }

    /// Returns the precision of a stored value of the pack.
    #[must_use]
    pub const fn value_precision(&self) -> Precision {
        precision(self.value_bits())
    }

    /// Solves one flop as the job says and returns the strategy of every
    /// decision of the flop and what the solve reached.
    ///
    /// The flop can have any suits. It is solved in its canonical form.
    /// The solve runs Discounted CFR with the target, the iteration limit,
    /// the schedule of the checks, the storage and the memory limit of the
    /// job, on the given number of threads. A number of 0 counts as 1.
    ///
    /// The solver uses no clock and no randomness, and its result does not
    /// depend on the number of threads. So the same job and flop give the
    /// same numbers on every machine.
    ///
    /// The strategy is checked before it is returned: every frequency is
    /// from 0 to 1, the frequencies of a hand sum to one, and every value
    /// is finite.
    ///
    /// # Errors
    ///
    /// Returns [`FlopError::Subgame`] if the subgame of the flop cannot be
    /// set up, [`FlopError::Solver`] if the solve needs more memory than
    /// the limit of the job, and another [`FlopError`] if the result of the
    /// solver fails a check.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_job::Job;
    ///
    /// let job = Job::parse(
    ///     r#"{
    ///         "schema": 1,
    ///         "name": "example",
    ///         "ranges": { "out_of_position": "KK+, AKs", "in_position": "QQ-JJ, AQs" },
    ///         "pot": 100,
    ///         "stack": 100,
    ///         "tree": { "max_raises": 0 },
    ///         "flops": ["Ks 7s 4s"],
    ///         "solve": { "target": 0.01, "max_iterations": 50 },
    ///         "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
    ///     }"#,
    /// )?;
    /// let flop = job.flops()[0];
    /// let solved = job.solve_flop(flop, 1)?;
    /// assert!(solved.exploitability_share() >= 0.0);
    ///
    /// // The first decision of the flop is the root of the tree.
    /// let root = &solved.tables()[0];
    /// assert_eq!(root.node(), 0);
    /// assert_eq!(root.frequencies().len(), 1_176 * root.actions().len());
    ///
    /// // Every decision gives a block of frequencies and a block of values.
    /// assert_eq!(solved.blocks()?.len(), 2 * solved.tables().len());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn solve_flop(&self, flop: [Card; 3], threads: usize) -> Result<SolvedFlop, FlopError> {
        let (flop, _) = canonical_flop(flop);
        let subgame = self.subgame(flop)?;
        let solver = Solver::with_memory_limit(subgame, Discount::dcfr(), self.memory_limit())?;
        let mut solver = solver.with_threads(threads);
        let report = solver.solve(&self.solve_options());
        let exploitability_share = report.exploitability_share();
        if !(exploitability_share.is_finite() && exploitability_share >= 0.0) {
            return Err(FlopError::Exploitability);
        }
        Ok(SolvedFlop {
            flop,
            tables: tables(&solver, flop)?,
            turn_values: if self.turn_values() {
                turn_tables(self, &solver, flop)?
            } else {
                Vec::new()
            },
            iterations: report.iterations(),
            exploitability_share,
            converged: report.converged(),
            frequency_precision: self.frequency_precision(),
            value_precision: self.value_precision(),
        })
    }
}

/// Returns the strategy of a solved flop: one table for every decision of
/// the flop.
fn tables(solver: &Solver, flop: [Card; 3]) -> Result<Vec<DecisionTable>, FlopError> {
    let ids = flop.map(Card::id);
    let subgame = solver.subgame();
    let mut tables = Vec::new();
    for (id, node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { player, .. } = node.kind() else {
            continue;
        };
        if node.street() != Street::Flop {
            continue;
        }
        let missing = || FlopError::MissingStrategy(id);
        let strategy = solver.strategy(id).ok_or_else(missing)?;
        let action_values = solver.action_values(id).ok_or_else(missing)?;
        let actions = strategy.actions().len();
        let uniform = 1.0 / f64::from(u32::try_from(actions).unwrap_or(u32::MAX));
        let mut frequencies = vec![uniform; HANDS_PER_FLOP * actions];
        let mut values = vec![0.0; HANDS_PER_FLOP * actions];
        for (hand, cards) in subgame.hands(*player).iter().enumerate() {
            let place = hand_index(ids, cards.map(Card::id)).ok_or(FlopError::HandOnFlop)?;
            let of_hand = strategy.hand(hand).ok_or_else(missing)?;
            let worth = action_values.hand(hand).ok_or_else(missing)?;
            check(id, *cards, &of_hand, &worth)?;
            frequencies[place * actions..][..actions].copy_from_slice(&of_hand);
            values[place * actions..][..actions].copy_from_slice(&worth);
        }
        tables.push(DecisionTable {
            node: u32::try_from(id).map_err(|_| FlopError::TooManyNodes)?,
            actions: strategy.actions().to_vec(),
            frequencies,
            values,
        });
    }
    Ok(tables)
}

/// Returns the values at the start of the turn after every line of the flop
/// that leads there: for both players, for every turn card and every hand of
/// the range, the best response value against the strategy of the other
/// player, with the chips that the player put in on the flop counted back in.
/// This is the value that a safe re-solve of the turn gives a hand for ending
/// the game.
fn turn_tables(
    job: &Job,
    solver: &Solver,
    flop: [Card; 3],
) -> Result<Vec<TurnValueTable>, FlopError> {
    let ids = flop.map(Card::id);
    let subgame = solver.subgame();
    let nodes = subgame.tree().nodes();
    let mut tables = Vec::new();
    for dealt_at in job.turn_nodes() {
        let missing = || FlopError::MissingStrategy(dealt_at);
        let NodeKind::Chance { child } = nodes.get(dealt_at).ok_or_else(missing)?.kind() else {
            return Err(missing());
        };
        let start = nodes.get(*child).ok_or_else(missing)?;
        let mut values = vec![0.0; HANDS_PER_FLOP * TURN_VALUE_COLUMNS];
        for (side, player) in [Position::OutOfPosition, Position::InPosition]
            .into_iter()
            .enumerate()
        {
            let before = f64::from(start.invested(player));
            let places: Vec<usize> = subgame
                .hands(player)
                .iter()
                .map(|cards| hand_index(ids, cards.map(Card::id)).ok_or(FlopError::HandOnFlop))
                .collect::<Result<_, _>>()?;
            for turn in (0..52).filter_map(Card::from_id) {
                let Some(column) = turn_index(ids, turn.id()) else {
                    continue;
                };
                let found = solver
                    .best_response_hand_values_at(*child, &[turn], player)
                    .ok_or_else(missing)?;
                for ((cards, place), value) in subgame.hands(player).iter().zip(&places).zip(found)
                {
                    if cards.contains(&turn) {
                        continue;
                    }
                    let value = value + before;
                    if !value.is_finite() {
                        return Err(FlopError::Value {
                            node: dealt_at,
                            hand: *cards,
                        });
                    }
                    values[place * TURN_VALUE_COLUMNS + side * TURN_CARDS + column] = value;
                }
            }
        }
        tables.push(TurnValueTable {
            node: u32::try_from(dealt_at).map_err(|_| FlopError::TooManyNodes)?,
            values,
        });
    }
    Ok(tables)
}

/// Checks the numbers of one hand at a decision: every frequency is from 0
/// to 1, the frequencies sum to one, and every value is finite.
fn check(
    node: NodeId,
    hand: [Card; 2],
    frequencies: &[f64],
    values: &[f64],
) -> Result<(), FlopError> {
    let in_range = frequencies
        .iter()
        .all(|frequency| (0.0..=1.0).contains(frequency));
    let sum: f64 = frequencies.iter().sum();
    if !in_range || (sum - 1.0).abs() > SUM_TOLERANCE {
        return Err(FlopError::Frequencies { node, hand });
    }
    if !values.iter().all(|value| value.is_finite()) {
        return Err(FlopError::Value { node, hand });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand() -> [Card; 2] {
        [Card::from_id(51).unwrap(), Card::from_id(47).unwrap()]
    }

    #[test]
    fn a_valid_hand_passes_the_check() {
        assert_eq!(
            check(3, hand(), &[0.25, 0.75, 0.0], &[1.0, -2.5, 0.0]),
            Ok(())
        );
        // The sum may be off by less than the tolerance.
        assert_eq!(check(3, hand(), &[0.5, 0.5 + 1e-9], &[0.0, 0.0]), Ok(()));
    }

    #[test]
    fn frequencies_must_be_from_0_to_1_and_sum_to_one() {
        let rejected = Err(FlopError::Frequencies {
            node: 3,
            hand: hand(),
        });
        assert_eq!(check(3, hand(), &[0.5, 0.4], &[0.0, 0.0]), rejected);
        assert_eq!(check(3, hand(), &[0.5, 0.6], &[0.0, 0.0]), rejected);
        assert_eq!(check(3, hand(), &[1.5, -0.5], &[0.0, 0.0]), rejected);
        assert_eq!(check(3, hand(), &[f64::NAN, 1.0], &[0.0, 0.0]), rejected);
    }

    #[test]
    fn values_must_be_finite() {
        let rejected = Err(FlopError::Value {
            node: 3,
            hand: hand(),
        });
        assert_eq!(check(3, hand(), &[1.0, 0.0], &[f64::NAN, 0.0]), rejected);
        assert_eq!(
            check(3, hand(), &[1.0, 0.0], &[0.0, f64::INFINITY]),
            rejected
        );
    }

    #[test]
    fn the_messages_name_the_hand_and_the_decision() {
        let frequencies = FlopError::Frequencies {
            node: 7,
            hand: hand(),
        };
        let text = frequencies.to_string();
        assert!(
            text.ends_with("at the decision 7 do not sum to one"),
            "{text}"
        );
        assert!(text.starts_with("the frequencies of the hand "), "{text}");
        let value = FlopError::Value {
            node: 7,
            hand: hand(),
        };
        assert!(
            value
                .to_string()
                .ends_with("at the decision 7 is not finite")
        );
    }

    #[test]
    fn a_row_is_the_numbers_of_one_hand() {
        let numbers = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert_eq!(row(&numbers, 2, 0), Some(&numbers[..2]));
        assert_eq!(row(&numbers, 2, 2), Some(&numbers[4..]));
        assert_eq!(row(&numbers, 2, 3), None);
        assert_eq!(row(&numbers, 2, usize::MAX), None);
    }
}
