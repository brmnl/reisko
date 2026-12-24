use reisko_cfr::{Discount, DiscountFactors};
use reisko_pushfold::{StackValue, hand_pairs, preflop_equity, preflop_tie};
use reisko_ranges::HandClass;
use reisko_values::{Edge, EdgeValues, PositionValues, ValueKind};

use crate::pots::layers;
use crate::prize::Worth;
use crate::tree::{PreflopNodeKind, PreflopTree};
use crate::{PreflopAction, PreflopError};

const CLASSES: usize = HandClass::COUNT;

/// The number of pairs of hands of two players without a shared card.
const DEALS: f64 = 1_624_350.0;

/// How often the exploitability is computed, in iterations.
const CHECK_EVERY: u64 = 10;

/// The stopping rules of [`solve_heads_up`].
///
/// The defaults are a target of 0.001 big blinds, at most 5,000 iterations,
/// [`Discount::dcfr`] and stacks valued as chips.
#[derive(Debug, Clone, PartialEq)]
pub struct SolveOptions {
    target: f64,
    max_iterations: u64,
    discount: Discount,
    stack_value: StackValue,
}

impl SolveOptions {
    /// Creates the default options.
    #[must_use]
    pub const fn new() -> SolveOptions {
        SolveOptions {
            target: 0.001,
            max_iterations: 5_000,
            discount: Discount::dcfr(),
            stack_value: StackValue::Chips,
        }
    }

    /// Sets the target exploitability in big blinds.
    #[must_use]
    pub const fn with_target(mut self, target: f64) -> SolveOptions {
        self.target = target;
        self
    }

    /// Sets the largest number of iterations.
    #[must_use]
    pub const fn with_max_iterations(mut self, max_iterations: u64) -> SolveOptions {
        self.max_iterations = max_iterations;
        self
    }

    /// Sets the discounting scheme.
    #[must_use]
    pub const fn with_discount(mut self, discount: Discount) -> SolveOptions {
        self.discount = discount;
        self
    }

    /// Sets how the final stacks are valued: as chips, which is the
    /// default, or as prize equity in a tournament. See [`solve_heads_up`]
    /// for what a tournament changes.
    #[must_use]
    pub fn with_stack_value(mut self, stack_value: StackValue) -> SolveOptions {
        self.stack_value = stack_value;
        self
    }

    /// Returns how the final stacks are valued.
    #[must_use]
    pub const fn stack_value(&self) -> &StackValue {
        &self.stack_value
    }

    /// Returns the target exploitability in big blinds.
    #[must_use]
    pub const fn target(&self) -> f64 {
        self.target
    }

    /// Returns the largest number of iterations.
    #[must_use]
    pub const fn max_iterations(&self) -> u64 {
        self.max_iterations
    }

    /// Returns the discounting scheme.
    #[must_use]
    pub const fn discount(&self) -> Discount {
        self.discount
    }
}

/// The default options are those of [`SolveOptions::new`].
impl Default for SolveOptions {
    fn default() -> SolveOptions {
        SolveOptions::new()
    }
}

/// How the ends of the lines of a solved tree were valued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Leaves {
    /// Lines that end with a fold or with a showdown after an all-in. Their
    /// values are exact: a fold is settled by the chips, and a showdown by
    /// the exact equity of the two hand classes.
    pub exact: usize,
    /// Lines that reach a flop valued by solved play.
    pub solved: usize,
    /// Lines that reach a flop valued by a model.
    pub modeled: usize,
}

/// The strategy and the values of one decision of a solved tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub(crate) seat: usize,
    pub(crate) actions: Vec<PreflopAction>,
    /// By action, then by hand class.
    pub(crate) frequencies: Vec<f64>,
    pub(crate) values: Vec<f64>,
}

impl Decision {
    /// Returns the seat that acts.
    #[must_use]
    pub const fn seat(&self) -> usize {
        self.seat
    }

    /// Returns the actions, in the order of the tree.
    #[must_use]
    pub fn actions(&self) -> &[PreflopAction] {
        &self.actions
    }

    /// Returns how often each hand class takes the action with the given
    /// index, in the order of [`HandClass::all`], or `None` if there is no
    /// such action.
    #[must_use]
    pub fn frequencies(&self, action: usize) -> Option<&[f64]> {
        (action < self.actions.len())
            .then(|| &self.frequencies[action * CLASSES..(action + 1) * CLASSES])
    }

    /// Returns the value in chips of the action with the given index for
    /// each hand class, or `None` if there is no such action.
    ///
    /// The value of an action is what the player wins or loses on average
    /// from the start of the hand, when taking the action with a hand of
    /// the class and following the strategy afterward. It counts the blinds
    /// and antes the player posted as lost. If the other player never comes
    /// to the decision, the values are 0.
    #[must_use]
    pub fn values(&self, action: usize) -> Option<&[f64]> {
        (action < self.actions.len())
            .then(|| &self.values[action * CLASSES..(action + 1) * CLASSES])
    }
}

/// The result of [`solve_heads_up`].
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsUpSolution {
    decisions: Vec<Option<Decision>>,
    values: [f64; 2],
    gains: [f64; 2],
    iterations: u64,
    converged: bool,
    leaves: Leaves,
    prize_equity: bool,
}

impl HeadsUpSolution {
    /// Returns the strategy and the values of a decision node, or `None` if
    /// the node is not a decision.
    #[must_use]
    pub fn decision(&self, node: usize) -> Option<&Decision> {
        self.decisions.get(node)?.as_ref()
    }

    /// Returns what each seat wins or loses per hand on average: in chips,
    /// or in prize equity if [`HeadsUpSolution::is_prize_equity`] says so.
    /// For chips without rake the two values sum to zero.
    #[must_use]
    pub const fn values(&self) -> [f64; 2] {
        self.values
    }

    /// Returns what each seat gains by switching to a best response
    /// against the strategy of the other, in the unit of the values. A
    /// gain is never negative.
    #[must_use]
    pub const fn gains(&self) -> [f64; 2] {
        self.gains
    }

    /// Returns the exploitability in the unit of the values: the mean of
    /// the two gains. With prize equity the game is not zero-sum, and the
    /// two gains are the more useful report.
    ///
    /// It is exact within the model: the best responses are exact, and the
    /// flops are worth what the source of position values says for the
    /// ranges of the strategy.
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        f64::midpoint(self.gains[0], self.gains[1])
    }

    /// Returns the number of iterations that were run.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Returns `true` if the target exploitability was reached.
    #[must_use]
    pub const fn converged(&self) -> bool {
        self.converged
    }

    /// Returns how the ends of the lines were valued.
    #[must_use]
    pub const fn leaves(&self) -> Leaves {
        self.leaves
    }

    /// Returns `true` if the values and the gains are prize equity in a
    /// tournament, in the unit of its prizes, and not chips.
    #[must_use]
    pub const fn is_prize_equity(&self) -> bool {
        self.prize_equity
    }
}

/// Solves the preflop tree of two players on the 169 hand classes.
///
/// The solver runs Discounted CFR with one frequency per action, decision
/// and hand class. A pair of classes counts with its number of hand pairs
/// without a shared card, which accounts for card removal. Each iteration
/// updates seat 0 and then seat 1.
///
/// The ends of the lines are valued in three ways:
///
/// - A fold is settled by the chips.
/// - A showdown after an all-in is settled by the exact equity of the two
///   classes, for the smaller of the two stacks.
/// - A flop is valued by `values`, for the ranges that the strategy brings
///   to it. The big blind acts first after the flop.
///
/// Every 10 iterations the exploitability of the average strategy is
/// computed with exact best responses. The solver stops when it is at most
/// the target or when the iteration limit is reached.
///
/// # Tournaments
///
/// With [`StackValue::Icm`] each seat maximizes its prize equity under the
/// Independent Chip Model, and all values are in the unit of the prizes.
/// The stacks of the table are in chips, and so are the other stacks of
/// the tournament.
///
/// - A fold and a showdown give final stacks, which are valued exactly. A
///   showdown counts wins, ties and losses on their own.
/// - A flop is valued at the average chips that a hand class gets from the
///   pot, with the rest of the pot going to the other seat. The position
///   values state no more than averages, so the spread of the results
///   after the flop is ignored. This is an approximation, and it makes a
///   flop look better than it is to a seat that should avoid risk.
/// - The target counts a big blind with its share of the prizes: the sum
///   of the prizes divided by all chips in play, times the big blind.
/// - The game is not zero-sum, so regret minimization is not guaranteed to
///   reach an equilibrium. The gains of the result say how close it is.
///
/// # Errors
///
/// Returns [`PreflopError::NotHeadsUp`] if the tree does not have two
/// players, [`PreflopError::Icm`] if the tournament is not valid, and
/// [`PreflopError::Values`] if a flop cannot be valued.
///
/// # Examples
///
/// ```
/// use reisko_preflop::{PreflopConfig, PreflopTree, SolveOptions, solve_heads_up};
/// use reisko_ranges::HandClass;
/// use reisko_values::{EquityModel, class_index};
///
/// // 20 big blinds each.
/// let tree = PreflopTree::build(&PreflopConfig::new(2, 2_000, 50, 100)?)?;
/// let solution = solve_heads_up(&tree, &EquityModel::new(), &SolveOptions::new())?;
/// assert!(solution.converged());
///
/// // The small blind never folds aces.
/// let root = solution.decision(0).ok_or("the root is a decision")?;
/// let aces = class_index("AA".parse::<HandClass>()?);
/// assert!(root.frequencies(0).ok_or("the first action")?[aces] < 0.001);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn solve_heads_up(
    tree: &PreflopTree,
    values: &dyn PositionValues,
    options: &SolveOptions,
) -> Result<HeadsUpSolution, PreflopError> {
    if tree.config().players() != 2 {
        return Err(PreflopError::NotHeadsUp(tree.config().players()));
    }
    let worth = Worth::new(tree.config().stacks(), &options.stack_value)?;
    let target = options.target * worth.unit(f64::from(tree.config().big_blind()));
    let model = Model::new(tree, values, worth)?;
    let mut tables: Vec<Table> = tree
        .nodes()
        .iter()
        .map(|node| match node.kind() {
            PreflopNodeKind::Decision { actions, .. } => Table::new(actions.len()),
            _ => Table::new(0),
        })
        .collect();
    let mut iterations = 0;
    let mut time = 0.0;
    let mut pending: Option<DiscountFactors> = None;
    loop {
        let evaluation = model.evaluate(&tables)?;
        let exploitability = f64::midpoint(evaluation.gains[0], evaluation.gains[1]);
        let converged = exploitability <= target;
        if converged || iterations >= options.max_iterations {
            return Ok(HeadsUpSolution {
                decisions: evaluation.decisions,
                values: evaluation.values,
                gains: evaluation.gains,
                iterations,
                converged,
                leaves: evaluation.leaves,
                prize_equity: !model.worth.is_chips(),
            });
        }
        for _ in 0..CHECK_EVERY.min(options.max_iterations - iterations) {
            iterations += 1;
            time += 1.0;
            for player in 0..2 {
                let ones = vec![1.0; CLASSES];
                model.update(&mut tables, 0, player, &ones, &ones, pending)?;
            }
            pending = Some(options.discount.factors(time));
        }
    }
}

/// How far the frequencies of a hand class may be from a sum of one in a
/// strategy that is given to [`evaluate_heads_up`].
const SUM_TOLERANCE: f64 = 1e-6;

/// Evaluates a given strategy of both seats on the preflop tree of two
/// players: what each seat wins or loses with it, and what each seat gains
/// with an exact best response against it.
///
/// Nothing is solved. The result has the form of a solution with no
/// iterations: the decisions hold the given frequencies and the values of
/// the actions under the strategy, and [`HeadsUpSolution::converged`] says
/// whether the exploitability is at most the target of the options. The
/// ends of the lines are valued as [`solve_heads_up`] values them, with
/// `values` at every flop for the ranges that the strategy brings to it.
/// The stopping rules of the options other than the target are not used.
///
/// `strategy` has one entry for every node of the tree. The entry of a
/// decision holds, action by action in the order of the tree, how often
/// each of the 169 hand classes takes the action, in the order of
/// [`HandClass::all`]: the form of [`Decision::frequencies`] for all actions
/// in a row. The entry of any other node is empty. The frequencies of a
/// class at a decision sum to one. A sum within 0.000001 of one is taken as
/// one, and the frequencies are divided by it.
///
/// # Errors
///
/// Returns [`PreflopError::NotHeadsUp`] if the tree does not have two
/// players, [`PreflopError::StrategyLength`] with the two numbers if the
/// strategy has fewer or more entries than the tree has nodes,
/// [`PreflopError::InvalidStrategy`] with the number of the first node
/// whose entry does not have this form, and the other errors of
/// [`solve_heads_up`]. A frequency outside of 0 to 1 is refused also if
/// the frequencies of its class sum to one.
///
/// # Examples
///
/// ```
/// use reisko_preflop::{
///     PreflopConfig, PreflopNodeKind, PreflopTree, SolveOptions, evaluate_heads_up,
/// };
/// use reisko_values::EquityModel;
///
/// // 20 big blinds each. Both seats take every action equally often.
/// let tree = PreflopTree::build(&PreflopConfig::new(2, 2_000, 50, 100)?)?;
/// let strategy: Vec<Vec<f64>> = tree
///     .nodes()
///     .iter()
///     .map(|node| match node.kind() {
///         PreflopNodeKind::Decision { actions, .. } => {
///             vec![1.0 / actions.len() as f64; actions.len() * 169]
///         }
///         _ => Vec::new(),
///     })
///     .collect();
/// let options = SolveOptions::new();
/// let found = evaluate_heads_up(&tree, &strategy, &EquityModel::new(), &options)?;
/// assert_eq!(found.iterations(), 0);
/// // Such a strategy can be exploited by both seats.
/// assert!(found.gains()[0] > 1.0 && found.gains()[1] > 1.0);
/// assert!(!found.converged());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn evaluate_heads_up(
    tree: &PreflopTree,
    strategy: &[Vec<f64>],
    values: &dyn PositionValues,
    options: &SolveOptions,
) -> Result<HeadsUpSolution, PreflopError> {
    if tree.config().players() != 2 {
        return Err(PreflopError::NotHeadsUp(tree.config().players()));
    }
    if strategy.len() != tree.len() {
        return Err(PreflopError::StrategyLength {
            entries: strategy.len(),
            nodes: tree.len(),
        });
    }
    let mut tables = Vec::with_capacity(tree.len());
    for (id, (node, given)) in tree.nodes().iter().zip(strategy).enumerate() {
        let actions = match node.kind() {
            PreflopNodeKind::Decision { actions, .. } => actions.len(),
            _ => 0,
        };
        let valid = given.len() == actions * CLASSES
            && given
                .iter()
                .all(|frequency| (0.0..=1.0 + SUM_TOLERANCE).contains(frequency))
            && (0..CLASSES).all(|class| {
                let sum: f64 = given.iter().skip(class).step_by(CLASSES).sum();
                actions == 0 || (sum - 1.0).abs() <= SUM_TOLERANCE
            });
        if !valid {
            return Err(PreflopError::InvalidStrategy(id));
        }
        // The evaluation reads the strategy from the sums of a table.
        let mut table = Table::new(actions);
        table.sums.copy_from_slice(given);
        tables.push(table);
    }
    let worth = Worth::new(tree.config().stacks(), &options.stack_value)?;
    let target = options.target * worth.unit(f64::from(tree.config().big_blind()));
    let model = Model::new(tree, values, worth)?;
    let evaluation = model.evaluate(&tables)?;
    let exploitability = f64::midpoint(evaluation.gains[0], evaluation.gains[1]);
    Ok(HeadsUpSolution {
        decisions: evaluation.decisions,
        values: evaluation.values,
        gains: evaluation.gains,
        iterations: 0,
        converged: exploitability <= target,
        leaves: evaluation.leaves,
        prize_equity: !model.worth.is_chips(),
    })
}

/// The regrets and the strategy sums of one decision, by action and class.
#[derive(Debug, Clone)]
pub(crate) struct Table {
    actions: usize,
    pub(crate) regrets: Vec<f64>,
    pub(crate) sums: Vec<f64>,
}

impl Table {
    pub(crate) fn new(actions: usize) -> Table {
        Table {
            actions,
            regrets: vec![0.0; actions * CLASSES],
            sums: vec![0.0; actions * CLASSES],
        }
    }

    /// Returns a strategy from stored numbers: each action in proportion
    /// to its positive number, or all actions equally if none is positive.
    fn proportional(&self, stored: &[f64]) -> Vec<f64> {
        let mut totals = [0.0; CLASSES];
        for row in stored.chunks(CLASSES) {
            for (total, value) in totals.iter_mut().zip(row) {
                *total += value.max(0.0);
            }
        }
        let uniform = 1.0 / f64::from(u32::try_from(self.actions.max(1)).unwrap_or(1));
        let mut strategy = Vec::with_capacity(stored.len());
        for row in stored.chunks(CLASSES) {
            for (total, value) in totals.iter().zip(row) {
                strategy.push(if *total > 0.0 {
                    value.max(0.0) / total
                } else {
                    uniform
                });
            }
        }
        strategy
    }

    pub(crate) fn current(&self) -> Vec<f64> {
        self.proportional(&self.regrets)
    }

    pub(crate) fn average(&self) -> Vec<f64> {
        self.proportional(&self.sums)
    }
}

/// The values of every hand class of a seat below a node.
struct Pair {
    /// With the average strategy.
    average: Vec<f64>,
    /// With a best response.
    best: Vec<f64>,
}

/// The values at the end of a line.
struct Leaf {
    values: Vec<f64>,
    /// Where the values of a flop come from.
    kind: Option<ValueKind>,
}

/// What the walks of an evaluation fill in, by node.
struct Report {
    decisions: Vec<Option<Decision>>,
    kinds: Vec<Option<ValueKind>>,
}

/// What an evaluation of the average strategy returns.
struct Evaluation {
    decisions: Vec<Option<Decision>>,
    values: [f64; 2],
    gains: [f64; 2],
    leaves: Leaves,
}

/// The game as the solver sees it.
struct Model<'a> {
    tree: &'a PreflopTree,
    values: &'a dyn PositionValues,
    /// For each pair of classes at `hand * 169 + other`: the share of all
    /// deals in which the two players hold these classes.
    deals: Vec<f64>,
    /// The same share times the equity of the first class.
    wins: Vec<f64>,
    /// The same share times how often the two classes tie.
    ties: Vec<f64>,
    /// What final stacks are worth.
    worth: Worth,
    /// For a tournament: what each seat wins or loses at the end of every
    /// line that ends without a flop.
    prizes: Vec<Option<Prize>>,
}

/// What the two seats win or lose in a tournament at the end of a line.
enum Prize {
    /// After a fold.
    Fold([f64; 2]),
    /// At a showdown: if seat 0 wins, if the two tie and if seat 1 wins.
    Showdown([[f64; 2]; 3]),
}

impl<'a> Model<'a> {
    fn new(
        tree: &'a PreflopTree,
        values: &'a dyn PositionValues,
        worth: Worth,
    ) -> Result<Model<'a>, PreflopError> {
        let classes = HandClass::all();
        let mut deals = Vec::with_capacity(CLASSES * CLASSES);
        let mut wins = Vec::with_capacity(CLASSES * CLASSES);
        let mut ties = Vec::with_capacity(CLASSES * CLASSES);
        for &hand in &classes {
            for &other in &classes {
                let share = f64::from(hand_pairs(hand, other)) / DEALS;
                deals.push(share);
                wins.push(share * preflop_equity(hand, other));
                ties.push(share * preflop_tie(hand, other));
            }
        }
        let mut model = Model {
            tree,
            values,
            deals,
            wins,
            ties,
            worth,
            prizes: Vec::new(),
        };
        model.prizes = (0..tree.len())
            .map(|node| model.prize(node))
            .collect::<Result<_, _>>()?;
        Ok(model)
    }

    /// Returns what the seats win or lose in a tournament at the end of a
    /// line without a flop, or `None` for other nodes and for chips.
    fn prize(&self, node: usize) -> Result<Option<Prize>, PreflopError> {
        let tree_node = &self.tree.nodes()[node];
        if self.worth.is_chips() {
            return Ok(None);
        }
        let paid = [self.paid(node, 0), self.paid(node, 1)];
        let in_hand = [!tree_node.is_folded(0), !tree_node.is_folded(1)];
        let layers = layers(&paid, &in_hand);
        // A layer for both seats is shared as given. Any other layer has
        // one taker.
        let outcome = |shares: [f64; 2]| -> Result<[f64; 2], PreflopError> {
            let finals = self.worth.finals(&paid, &layers, |layer| {
                if layer.takers.len() == 2 {
                    shares.to_vec()
                } else {
                    vec![1.0]
                }
            });
            let values = self.worth.of(&finals)?;
            Ok([values[0], values[1]])
        };
        Ok(match tree_node.kind() {
            PreflopNodeKind::Fold { .. } => Some(Prize::Fold(outcome([0.0, 0.0])?)),
            PreflopNodeKind::Showdown => Some(Prize::Showdown([
                outcome([1.0, 0.0])?,
                outcome([0.5, 0.5])?,
                outcome([0.0, 1.0])?,
            ])),
            _ => None,
        })
    }

    /// Returns, for every class of a player, how often the class and the
    /// hands of the other player that reach a point tie, weighted like
    /// [`Model::against`].
    fn tied(&self, reach_other: &[f64]) -> Vec<f64> {
        self.ties
            .chunks(CLASSES)
            .map(|ties| {
                ties.iter()
                    .zip(reach_other)
                    .map(|(tie, reach)| tie * reach)
                    .sum()
            })
            .collect()
    }

    /// Returns the counterfactual value of every class of a player at the
    /// end of a line in a tournament, or `None` for chips and for
    /// decisions.
    fn tournament(
        &self,
        node: usize,
        player: usize,
        reach: [&[f64]; 2],
    ) -> Result<Option<Leaf>, PreflopError> {
        if self.worth.is_chips() {
            return Ok(None);
        }
        let other = 1 - player;
        let tree_node = &self.tree.nodes()[node];
        let (fitting, beaten) = self.against(reach[other]);
        match (&self.prizes[node], tree_node.kind()) {
            (Some(Prize::Fold(values)), _) => Ok(Some(Leaf {
                values: fitting.iter().map(|fit| values[player] * fit).collect(),
                kind: None,
            })),
            (Some(Prize::Showdown(outcomes)), _) => {
                // The first outcome is a win of seat 0.
                let win = outcomes[2 * player][player];
                let tie = outcomes[1][player];
                let lose = outcomes[2 - 2 * player][player];
                let tied = self.tied(reach[other]);
                let values = fitting
                    .iter()
                    .zip(&beaten)
                    .zip(&tied)
                    .map(|((fit, beaten), tied)| {
                        let won = beaten - tied / 2.0;
                        won * win + tied * tie + (fit - won - tied) * lose
                    })
                    .collect();
                Ok(Some(Leaf { values, kind: None }))
            }
            (None, PreflopNodeKind::Flop) => {
                let values = self.flop_values(node, reach)?;
                let paid = [self.paid(node, 0), self.paid(node, 1)];
                // The big blind, seat 1, is the first player of the edge.
                let gets = [1, 0].map(|index| values.player(index).unwrap_or(&[]).to_vec());
                let wanted = |taker: usize, class: usize| taker == player && fitting[class] > 0.0;
                let (worth, _) = self.worth.flop(&paid, &[0, 1], &gets, &reach, wanted)?;
                Ok(Some(Leaf {
                    values: fitting
                        .iter()
                        .zip(&worth[player])
                        .map(|(fit, worth)| worth * fit)
                        .collect(),
                    kind: Some(values.kind()),
                }))
            }
            _ => Ok(None),
        }
    }

    /// Returns the position values of a flop for the ranges that reach it.
    fn flop_values(&self, node: usize, reach: [&[f64]; 2]) -> Result<EdgeValues, PreflopError> {
        let config = self.tree.config();
        let behind = (0..2)
            .map(|seat| f64::from(config.stacks()[seat]) - self.paid(node, seat))
            .fold(f64::INFINITY, f64::min);
        // A seat that never comes to the flop is valued as if it came with
        // every hand. Its own values still count: they say what coming
        // here would be worth.
        let ones = [1.0; CLASSES];
        let range = |seat: usize| {
            if reach[seat].iter().any(|weight| *weight > 0.0) {
                reach[seat]
            } else {
                &ones[..]
            }
        };
        // The big blind acts first after the flop.
        let edge = Edge::new(
            f64::from(self.tree.nodes()[node].pot()),
            behind.max(0.0),
            &[range(1), range(0)],
        )?;
        Ok(self.values.values(&edge)?.checked()?)
    }

    /// Returns, for every class of a player, the reach of the other
    /// player's hands that fit it, and the part of it that the class beats
    /// at a showdown, with ties counted half.
    fn against(&self, reach_other: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let mut fitting = Vec::with_capacity(CLASSES);
        let mut beaten = Vec::with_capacity(CLASSES);
        for (deals, wins) in self.deals.chunks(CLASSES).zip(self.wins.chunks(CLASSES)) {
            let (mut fit, mut won) = (0.0, 0.0);
            for ((deal, win), reach) in deals.iter().zip(wins).zip(reach_other) {
                fit += deal * reach;
                won += win * reach;
            }
            fitting.push(fit);
            beaten.push(won);
        }
        (fitting, beaten)
    }

    /// Returns what a seat has put into the pot at a node: bet and ante.
    fn paid(&self, node: usize, seat: usize) -> f64 {
        f64::from(self.tree.nodes()[node].bets()[seat]) + f64::from(self.tree.config().ante())
    }

    /// Returns the counterfactual value of every class of a player at the
    /// end of a line, or `None` if the node is a decision.
    ///
    /// `reach` holds the reach of both seats. The value of a class is what
    /// the player wins or loses in chips, weighted with the share of the
    /// deals in which the other player comes to the node with a hand that
    /// fits.
    fn terminal(
        &self,
        node: usize,
        player: usize,
        reach: [&[f64]; 2],
    ) -> Result<Option<Leaf>, PreflopError> {
        if let Some(leaf) = self.tournament(node, player, reach)? {
            return Ok(Some(leaf));
        }
        let other = 1 - player;
        let tree_node = &self.tree.nodes()[node];
        let exact = |values| Some(Leaf { values, kind: None });
        Ok(match tree_node.kind() {
            PreflopNodeKind::Decision { .. } => None,
            PreflopNodeKind::Fold { winner } => {
                // The winner gets what the other put in.
                let payoff = if *winner == player {
                    self.paid(node, other)
                } else {
                    -self.paid(node, player)
                };
                let (fitting, _) = self.against(reach[other]);
                exact(fitting.iter().map(|fit| payoff * fit).collect())
            }
            PreflopNodeKind::Showdown => {
                // Both play for the smaller of the two amounts. The rest of
                // the larger one goes back.
                let stake = self.paid(node, 0).min(self.paid(node, 1));
                let (fitting, beaten) = self.against(reach[other]);
                exact(
                    fitting
                        .iter()
                        .zip(&beaten)
                        .map(|(fit, won)| stake * (2.0 * won - fit))
                        .collect(),
                )
            }
            PreflopNodeKind::Flop => {
                let values = self.flop_values(node, reach)?;
                let own = values.player(1 - player).unwrap_or(&[]);
                let paid = self.paid(node, player);
                let (fitting, _) = self.against(reach[other]);
                Some(Leaf {
                    values: fitting
                        .iter()
                        .zip(own)
                        .map(|(fit, value)| (value - paid) * fit)
                        .collect(),
                    kind: Some(values.kind()),
                })
            }
        })
    }

    /// One CFR update of a player below a node. Returns the counterfactual
    /// value of every class of the player.
    fn update(
        &self,
        tables: &mut [Table],
        node: usize,
        player: usize,
        reach_own: &[f64],
        reach_other: &[f64],
        pending: Option<DiscountFactors>,
    ) -> Result<Vec<f64>, PreflopError> {
        let reach = if player == 0 {
            [reach_own, reach_other]
        } else {
            [reach_other, reach_own]
        };
        if let Some(leaf) = self.terminal(node, player, reach)? {
            return Ok(leaf.values);
        }
        let PreflopNodeKind::Decision { seat, children, .. } = self.tree.nodes()[node].kind()
        else {
            return Ok(vec![0.0; CLASSES]);
        };
        let strategy = tables[node].current();
        let scaled = |reach: &[f64], probabilities: &[f64]| -> Vec<f64> {
            reach
                .iter()
                .zip(probabilities)
                .map(|(reach, probability)| reach * probability)
                .collect()
        };
        let mut values = vec![0.0; CLASSES];
        if *seat != player {
            for (&child, probabilities) in children.iter().zip(strategy.chunks(CLASSES)) {
                let reach = scaled(reach_other, probabilities);
                let below = self.update(tables, child, player, reach_own, &reach, pending)?;
                for (value, below) in values.iter_mut().zip(below) {
                    *value += below;
                }
            }
            return Ok(values);
        }
        let mut below = Vec::with_capacity(children.len());
        for (&child, probabilities) in children.iter().zip(strategy.chunks(CLASSES)) {
            let reach = scaled(reach_own, probabilities);
            let action = self.update(tables, child, player, &reach, reach_other, pending)?;
            for ((value, action), probability) in values.iter_mut().zip(&action).zip(probabilities)
            {
                *value += action * probability;
            }
            below.push(action);
        }
        // The discount of the last iteration is applied on the way.
        let table = &mut tables[node];
        let (positive, negative, sums) = pending.map_or((1.0, 1.0, 1.0), |factors| {
            (factors.positive, factors.negative, factors.strategy)
        });
        for (action, below) in below.iter().enumerate() {
            let row = action * CLASSES..(action + 1) * CLASSES;
            for ((regret, below), value) in table.regrets[row.clone()]
                .iter_mut()
                .zip(below)
                .zip(&values)
            {
                let kept = *regret * if *regret > 0.0 { positive } else { negative };
                *regret = kept + below - value;
            }
            let probabilities = &strategy[row.clone()];
            for ((sum, reach), probability) in
                table.sums[row].iter_mut().zip(reach_own).zip(probabilities)
            {
                *sum = *sum * sums + reach * probability;
            }
        }
        Ok(values)
    }

    /// Returns the values of every class of a player below a node when the
    /// other player follows the average strategy, and fills in the
    /// decisions of the player on the way.
    fn walk(
        &self,
        tables: &[Table],
        node: usize,
        player: usize,
        reach: [&[f64]; 2],
        report: &mut Report,
    ) -> Result<Pair, PreflopError> {
        if let Some(leaf) = self.terminal(node, player, reach)? {
            report.kinds[node] = leaf.kind;
            return Ok(Pair {
                best: leaf.values.clone(),
                average: leaf.values,
            });
        }
        let PreflopNodeKind::Decision {
            seat,
            actions,
            children,
        } = self.tree.nodes()[node].kind()
        else {
            return Ok(Pair {
                average: vec![0.0; CLASSES],
                best: vec![0.0; CLASSES],
            });
        };
        let strategy = tables[node].average();
        let acting = *seat;
        let mut pair = Pair {
            average: vec![0.0; CLASSES],
            best: vec![
                if acting == player {
                    f64::NEG_INFINITY
                } else {
                    0.0
                };
                CLASSES
            ],
        };
        let mut action_values = Vec::with_capacity(strategy.len());
        for (&child, probabilities) in children.iter().zip(strategy.chunks(CLASSES)) {
            let scaled: Vec<f64> = reach[acting]
                .iter()
                .zip(probabilities)
                .map(|(reach, probability)| reach * probability)
                .collect();
            let next = if acting == 0 {
                [&scaled[..], reach[1]]
            } else {
                [reach[0], &scaled[..]]
            };
            let below = self.walk(tables, child, player, next, report)?;
            if acting == player {
                for ((value, below), probability) in pair
                    .average
                    .iter_mut()
                    .zip(&below.average)
                    .zip(probabilities)
                {
                    *value += below * probability;
                }
                for (value, below) in pair.best.iter_mut().zip(&below.best) {
                    *value = value.max(*below);
                }
                action_values.extend(below.average);
            } else {
                for (value, below) in pair.average.iter_mut().zip(&below.average) {
                    *value += below;
                }
                for (value, below) in pair.best.iter_mut().zip(&below.best) {
                    *value += below;
                }
            }
        }
        if acting == player {
            // The value of an action for a class, for the deals in which
            // the other player comes to the decision with a hand that fits.
            let (fitting, _) = self.against(reach[1 - player]);
            for row in action_values.chunks_mut(CLASSES) {
                for (value, fit) in row.iter_mut().zip(&fitting) {
                    *value = if *fit > 0.0 { *value / fit } else { 0.0 };
                }
            }
            report.decisions[node] = Some(Decision {
                seat: acting,
                actions: actions.clone(),
                frequencies: strategy,
                values: action_values,
            });
        }
        Ok(pair)
    }

    /// Evaluates the average strategy: the decisions, the value of each
    /// seat and what each seat gains with a best response.
    fn evaluate(&self, tables: &[Table]) -> Result<Evaluation, PreflopError> {
        let ones = vec![1.0; CLASSES];
        let mut report = Report {
            decisions: vec![None; tables.len()],
            kinds: vec![None; tables.len()],
        };
        let mut values = [0.0; 2];
        let mut gains = [0.0; 2];
        for player in 0..2 {
            let pair = self.walk(tables, 0, player, [&ones, &ones], &mut report)?;
            values[player] = pair.average.iter().sum();
            gains[player] = pair.best.iter().sum::<f64>() - values[player];
        }
        let mut leaves = Leaves::default();
        for (node, kind) in self.tree.nodes().iter().zip(&report.kinds) {
            match (node.kind(), kind) {
                (PreflopNodeKind::Decision { .. }, _) => {}
                (PreflopNodeKind::Flop, Some(ValueKind::Solved)) => leaves.solved += 1,
                (PreflopNodeKind::Flop, _) => leaves.modeled += 1,
                _ => leaves.exact += 1,
            }
        }
        let decisions = report.decisions;
        Ok(Evaluation {
            decisions,
            values,
            gains,
            leaves,
        })
    }
}
