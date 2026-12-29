use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{PoisonError, RwLock};
use std::thread;

use reisko_cfr::{Discount, DiscountFactors};
use reisko_pushfold::{Deals, StackValue, preflop_equity, preflop_tie};
use reisko_ranges::HandClass;
use reisko_values::{Edge, PositionValues, ValueKind};

use crate::heads_up::{Decision, Leaves, Table};
use crate::pots::{Layer, layers};
use crate::prize::Worth;
use crate::tree::{PreflopNodeKind, PreflopTree};
use crate::{PreflopAction, PreflopError};

const CLASSES: usize = HandClass::COUNT;

/// How often the gains from deviating are computed, in iterations.
const CHECK_EVERY: u64 = 10;

/// An action that a hand class takes less often than this is removed from
/// the result.
const SMALLEST_FREQUENCY: f64 = 0.001;

/// The largest number of threads of a solve.
const MAX_THREADS: usize = 256;

/// The smallest subtree, in nodes, whose children may run on other threads.
const FORK_NODES: usize = 256;

/// The options of [`solve_multiway`].
///
/// The defaults are 50,000 deals with seed 0, a target of 0.01 big blinds,
/// at most 300 iterations, [`Discount::dcfr`], a memory limit of 2 GiB, one
/// thread and stacks valued as chips.
///
/// With three or more players the largest gain often stops falling before
/// it reaches the target. The solver then runs to the iteration limit, and
/// the result states the gains that were reached.
#[derive(Debug, Clone, PartialEq)]
pub struct MultiwayOptions {
    deals: usize,
    seed: u64,
    target: f64,
    max_iterations: u64,
    discount: Discount,
    memory_limit: usize,
    threads: usize,
    stack_value: StackValue,
}

impl MultiwayOptions {
    /// Creates the default options.
    #[must_use]
    pub const fn new() -> MultiwayOptions {
        MultiwayOptions {
            deals: 50_000,
            seed: 0,
            target: 0.01,
            max_iterations: 300,
            discount: Discount::dcfr(),
            memory_limit: 2 << 30,
            threads: 1,
            stack_value: StackValue::Chips,
        }
    }

    /// Sets the number of deals in the sample.
    #[must_use]
    pub const fn with_deals(mut self, deals: usize) -> MultiwayOptions {
        self.deals = deals;
        self
    }

    /// Sets the seed of the sample.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> MultiwayOptions {
        self.seed = seed;
        self
    }

    /// Sets the target in big blinds: the solver stops when no seat gains
    /// more than this by deviating.
    #[must_use]
    pub const fn with_target(mut self, target: f64) -> MultiwayOptions {
        self.target = target;
        self
    }

    /// Sets the largest number of iterations.
    #[must_use]
    pub const fn with_max_iterations(mut self, max_iterations: u64) -> MultiwayOptions {
        self.max_iterations = max_iterations;
        self
    }

    /// Sets the discounting scheme.
    #[must_use]
    pub const fn with_discount(mut self, discount: Discount) -> MultiwayOptions {
        self.discount = discount;
        self
    }

    /// Sets the memory limit in bytes. It covers the tables of the solver
    /// and the sample of deals, which hold nearly all of the memory of the
    /// solver. It does not cover what the source of the position values
    /// holds: the equity model of `reisko-values` keeps a table of 17 MB
    /// for flops of three or more players.
    #[must_use]
    pub const fn with_memory_limit(mut self, memory_limit: usize) -> MultiwayOptions {
        self.memory_limit = memory_limit;
        self
    }

    /// Sets the number of threads that work on the tree, from 1 to 256. A
    /// number outside that is taken as the nearest of the two. The result
    /// is the same for every number of threads. The default is one thread.
    #[must_use]
    pub const fn with_threads(mut self, threads: usize) -> MultiwayOptions {
        self.threads = if threads == 0 {
            1
        } else if threads > MAX_THREADS {
            MAX_THREADS
        } else {
            threads
        };
        self
    }

    /// Returns the number of threads.
    #[must_use]
    pub const fn threads(&self) -> usize {
        self.threads
    }

    /// Sets how the final stacks are valued: as chips, which is the
    /// default, or as prize equity in a tournament. See [`solve_multiway`]
    /// for what a tournament changes.
    #[must_use]
    pub fn with_stack_value(mut self, stack_value: StackValue) -> MultiwayOptions {
        self.stack_value = stack_value;
        self
    }

    /// Returns how the final stacks are valued.
    #[must_use]
    pub const fn stack_value(&self) -> &StackValue {
        &self.stack_value
    }

    /// Returns the number of deals in the sample.
    #[must_use]
    pub const fn deals(&self) -> usize {
        self.deals
    }

    /// Returns the seed of the sample.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns the target in big blinds.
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

    /// Returns the memory limit in bytes.
    #[must_use]
    pub const fn memory_limit(&self) -> usize {
        self.memory_limit
    }
}

/// The default options are those of [`MultiwayOptions::new`].
impl Default for MultiwayOptions {
    fn default() -> MultiwayOptions {
        MultiwayOptions::new()
    }
}

/// The result of [`solve_multiway`].
#[derive(Debug, Clone, PartialEq)]
pub struct MultiwaySolution {
    decisions: Vec<Option<Decision>>,
    values: Vec<f64>,
    gains: Vec<f64>,
    iterations: u64,
    converged: bool,
    leaves: Leaves,
    prize_equity: bool,
}

impl MultiwaySolution {
    /// Returns the strategy and the values of a decision node, or `None` if
    /// the node is not a decision.
    #[must_use]
    pub fn decision(&self, node: usize) -> Option<&Decision> {
        self.decisions.get(node)?.as_ref()
    }

    /// Returns what each seat wins or loses per hand on average, over the
    /// deals of the sample: in chips, or in prize equity if
    /// [`MultiwaySolution::is_prize_equity`] says so.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Returns what each seat gains by switching to its best strategy while
    /// the others keep theirs, in the unit of the values. A gain is never
    /// negative.
    ///
    /// The gains are exact for the deals of the sample and for the values
    /// that the flops have with the ranges of the strategy. If every gain
    /// is zero, the strategy is a Nash equilibrium of that game.
    #[must_use]
    pub fn gains(&self) -> &[f64] {
        &self.gains
    }

    /// Returns the largest gain of a seat, in the unit of the values.
    #[must_use]
    pub fn largest_gain(&self) -> f64 {
        self.gains.iter().copied().fold(0.0, f64::max)
    }

    /// Returns the number of iterations that were run.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Returns `true` if the target was reached.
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

/// Solves a preflop tree of two to nine players on a seeded sample of deals.
///
/// # The sampled game
///
/// The game is too large to list every combination of hands of three or
/// more players. The solver therefore works on a sample: hole cards for
/// every seat and a board, drawn with a seeded generator, the same sample
/// that the multiway push/fold solver of `reisko-pushfold` uses. The
/// sampled deals, each equally likely, replace the deck. Strategies are per
/// hand class.
///
/// The ends of the lines are valued like this:
///
/// - A fold is settled by the chips.
/// - A showdown of two seats after an all-in uses the exact equity of the
///   two hand classes. A showdown of three or more seats is decided by the
///   board of the deal.
/// - A flop is valued by `values`, for the ranges that the strategy brings
///   to it. The seats are given in the order in which they act after the
///   flop. The source must cover flops of three or more players if the tree
///   has them, as the equity model of `reisko-values` does.
/// - Every flop is asked with the number of players of the tree as the
///   game of its edge, also a flop of fewer players after a fold. A source
///   can then value all flops of a game by one rule. The equity model does:
///   in a game of three or more players it moves the showdown shares of
///   every flop along its line.
/// - With unequal stacks the pot is cut into a main pot and side pots. Each
///   of them is settled or valued on its own, among the seats that can win
///   it. At a flop this ignores that the seats play for all pots at once.
///   The edge of such a pot has the amount of that pot and the smallest
///   stack that its seats have behind. So a source that counts the depth
///   of a flop in pots counts it over that pot and not over all chips of
///   the hand, and a main pot with a seat that is all-in has no depth.
///
/// # Tournaments
///
/// With [`StackValue::Icm`] every seat maximizes its prize equity under the
/// Independent Chip Model, and all values are in the unit of the prizes.
/// The stacks of the table are in chips, and so are the other stacks of
/// the tournament.
///
/// - A fold and a showdown give final stacks, which are valued exactly.
///   The result of a hand then matters to the seats that folded too.
/// - A flop is valued at the average chips that a hand class gets from the
///   pot, with the rest of the pot going to the other seats in proportion
///   to their averages. The position values state no more than averages,
///   so the spread of the results after the flop is ignored. This is an
///   approximation, and it makes a flop look better than it is to a seat
///   that should avoid risk.
/// - The target counts a big blind with its share of the prizes: the sum
///   of the prizes divided by all chips in play, times the big blind.
///
/// # Algorithm
///
/// The solver runs Discounted CFR on the sampled game and updates all
/// seats in each iteration. It keeps, for every seat, the deals in which
/// the other seats come to the current point of the tree, and drops a deal
/// when its weight is zero. Parts of the tree that no deal reaches are
/// skipped. Their regrets are discounted when they are reached again.
///
/// [`MultiwayOptions::with_threads`] lets several threads work on parts of
/// the tree that share no tables. The result is the same for every number
/// of threads.
///
/// # What the result means
///
/// With three or more players a game can have many equilibria with
/// different values, and regret minimization is not guaranteed to reach
/// one. The result therefore states, for every seat, what the seat gains
/// by switching to its best strategy while the others keep theirs. These
/// gains are exact within the model: for the deals of the sample, and with
/// every flop worth what the source says for the ranges of the strategy.
/// With few deals the strategy of a rare situation fits the deals it
/// happened to see, so on other deals the gains are larger.
///
/// The values of the seats are in-sample numbers too, and they are
/// optimistic. The strategy fits the deals of the sample, and it fits the
/// sampling error of a source that samples the value of a flop: near
/// indifference, the hand classes whose value was sampled too high are
/// the ones that take the line. So the seats win more together than the
/// pots hold, and on other deals or with another seed of the source they
/// win less. With three players at 100 big blinds, the default options and
/// the equity model, the values of the seats sum to 0.04 big blinds a
/// hand, where a game that pays out every pot exactly sums to zero. That
/// is four times the default target for the largest gain. Decision record
/// 0028 in `docs/decisions` of the repository has the measurement.
///
/// The result is the average strategy without the actions that a hand class
/// takes less than once in a thousand times. Every 10 iterations its gains
/// are computed. The solver stops when the largest gain is at most the
/// target or when the iteration limit is reached.
///
/// The solver uses no clock. Its only randomness is the seeded sample. The
/// same tree, source and options always give the same result.
///
/// # Errors
///
/// Returns [`PreflopError::InvalidDeals`] if the sample is empty or too
/// large, [`PreflopError::MemoryLimit`] if the tables and the sample need
/// more memory than the limit allows, [`PreflopError::Icm`] if the
/// tournament is not valid, and [`PreflopError::Values`] if a flop cannot
/// be valued.
///
/// # Examples
///
/// ```
/// use reisko_preflop::{MultiwayOptions, PreflopConfig, PreflopTree, solve_multiway};
/// use reisko_values::EquityModel;
///
/// // Three players with 15 big blinds each.
/// let tree = PreflopTree::build(&PreflopConfig::new(3, 1_500, 50, 100)?)?;
/// let options = MultiwayOptions::new().with_deals(2_000).with_max_iterations(20);
/// let solution = solve_multiway(&tree, &EquityModel::new(), &options)?;
///
/// // Each seat has a value and a gain from deviating.
/// assert_eq!(solution.values().len(), 3);
/// assert!(solution.gains().iter().all(|gain| *gain >= 0.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn solve_multiway(
    tree: &PreflopTree,
    values: &(dyn PositionValues + Sync),
    options: &MultiwayOptions,
) -> Result<MultiwaySolution, PreflopError> {
    let seats = tree.config().players();
    if options.deals == 0 || u32::try_from(options.deals).is_err() {
        return Err(PreflopError::InvalidDeals(options.deals));
    }
    let needed = memory(tree, options.deals);
    if needed > options.memory_limit {
        return Err(PreflopError::MemoryLimit {
            needed,
            limit: options.memory_limit,
        });
    }
    let deals =
        Deals::new(seats, options.deals, options.seed).ok_or(PreflopError::PlayerCount(seats))?;
    let worth = Worth::new(tree.config().stacks(), &options.stack_value)?;
    let model = Model::new(tree, values, Sample::drawn(&deals), options.threads, worth)?;
    model.solve(options)
}

/// Returns the bytes that the tables of a solve and its sample need.
fn memory(tree: &PreflopTree, deals: usize) -> usize {
    let entries: usize = tree
        .nodes()
        .iter()
        .map(|node| match node.kind() {
            PreflopNodeKind::Decision { actions, .. } => actions.len() * CLASSES,
            _ => 0,
        })
        .sum();
    // Two numbers of eight bytes per entry. A deal holds a class and a rank
    // per seat and a weight.
    let tables = entries.saturating_mul(16);
    let sample = deals.saturating_mul(2 * tree.config().players() + 8);
    tables.saturating_add(sample)
}

/// The deals that the game is played on.
struct Sample {
    /// The class of each seat, deal by deal: `classes[seat][deal]`.
    classes: Vec<Vec<u8>>,
    /// The showdown rank of each seat, deal by deal. Rank 0 is the best.
    ranks: Vec<Vec<u8>>,
    /// The probability of each deal.
    weights: Vec<f64>,
}

impl Sample {
    /// Copies a drawn sample. Every deal is equally likely.
    fn drawn(deals: &Deals) -> Sample {
        let count = deals.len();
        let class = |deal, seat| {
            let class = deals.class(deal, seat).unwrap_or(0);
            u8::try_from(class).unwrap_or(0)
        };
        let weight = 1.0 / f64::from(u32::try_from(count.max(1)).unwrap_or(u32::MAX));
        Sample {
            classes: (0..deals.seats())
                .map(|seat| (0..count).map(|deal| class(deal, seat)).collect())
                .collect(),
            ranks: (0..deals.seats())
                .map(|seat| {
                    (0..count)
                        .map(|deal| deals.rank(deal, seat).unwrap_or(0))
                        .collect()
                })
                .collect(),
            weights: vec![weight; count],
        }
    }

    fn len(&self) -> usize {
        self.weights.len()
    }
}

/// The deals in which the seats other than one seat come to a point of the
/// tree, each with the product of their probabilities and the probability
/// of the deal. Deals with a weight of zero are left out.
#[derive(Debug, Default)]
struct Reach {
    deals: Vec<u32>,
    weights: Vec<f64>,
}

impl Reach {
    /// Returns the reach at the root: every deal with its probability.
    fn root(sample: &Sample) -> Reach {
        let count = u32::try_from(sample.len()).unwrap_or(u32::MAX);
        Reach {
            deals: (0..count).collect(),
            weights: sample.weights.clone(),
        }
    }

    fn is_empty(&self) -> bool {
        self.deals.is_empty()
    }

    /// Returns the reach after a seat with the given classes took an action
    /// with the given probability per class.
    fn scaled(&self, classes: &[u8], probabilities: &[f64]) -> Reach {
        let mut deals = Vec::with_capacity(self.deals.len());
        let mut weights = Vec::with_capacity(self.deals.len());
        for (&deal, &weight) in self.deals.iter().zip(&self.weights) {
            let scaled = weight * probabilities[usize::from(classes[deal as usize])];
            if scaled > 0.0 {
                deals.push(deal);
                weights.push(scaled);
            }
        }
        Reach { deals, weights }
    }

    /// Returns the sum of the weights by the class of a seat.
    fn bins(&self, classes: &[u8]) -> Vec<f64> {
        let mut bins = vec![0.0; CLASSES];
        for (&deal, &weight) in self.deals.iter().zip(&self.weights) {
            bins[usize::from(classes[deal as usize])] += weight;
        }
        bins
    }
}

/// Where a walk is: what it needs to know about the line so far.
#[derive(Clone)]
struct Path<'a> {
    /// For every seat that has not folded: the reach of the others.
    reach: Vec<Option<&'a Reach>>,
    /// For every seat: how often each class comes here by its own actions.
    ranges: Vec<&'a [f64]>,
}

impl Path<'_> {
    /// Returns `true` if no deal reaches this point for any seat that is
    /// still in the hand.
    fn is_dead(&self) -> bool {
        self.reach.iter().flatten().all(|reach| reach.is_empty())
    }
}

/// The reach of the seats other than the acting one after an action.
struct Scaled {
    /// The different lists.
    lists: Vec<Reach>,
    /// The list of every seat that has one.
    of_seat: Vec<Option<usize>>,
}

/// What every seat wins or loses at a showdown, by the order of the hands
/// of the seats in the hand. An order is four bits per seat.
type Seen = RwLock<HashMap<u64, Vec<f64>>>;

/// The end of a line, prepared once.
enum Leaf {
    /// All seats but one folded. What each seat with a value wins or
    /// loses.
    Fold { values: Vec<f64> },
    /// A flop, or a showdown for chips: the layers of the pot.
    Pots { layers: Vec<Layer>, flop: bool },
    /// A showdown of two seats in a tournament: what every seat wins or
    /// loses if the first seat wins, if they tie and if the second wins.
    Duel {
        first: usize,
        second: usize,
        outcomes: [Vec<f64>; 3],
    },
    /// A showdown of three or more seats in a tournament: the layers of
    /// the pot, the seats in the hand, and what every seat wins or loses
    /// for the orders of their hands that were seen so far.
    Ranked {
        layers: Vec<Layer>,
        contenders: Vec<usize>,
        seen: Seen,
    },
}

/// What an update needs to know about the iteration.
struct Step<'a> {
    iteration: u64,
    /// The discount factors after each iteration so far.
    factors: &'a [DiscountFactors],
}

impl Step<'_> {
    /// Returns the discount that a node has missed since its last update,
    /// and marks it as updated. `last` is the iteration of that update, or
    /// 0.
    fn missed(&self, last: &mut u64) -> DiscountFactors {
        let mut missed = DiscountFactors {
            positive: 1.0,
            negative: 1.0,
            strategy: 1.0,
        };
        let since = usize::try_from(*last).unwrap_or(usize::MAX);
        if since > 0 {
            for factors in self.factors.iter().skip(since - 1) {
                missed.positive *= factors.positive;
                missed.negative *= factors.negative;
                missed.strategy *= factors.strategy;
            }
        }
        *last = self.iteration;
        missed
    }
}

/// The values of every class of every seat in the hand below a node, seat
/// by seat in rising order.
struct Pair {
    /// With the average strategy.
    average: Vec<f64>,
    /// With a best response of the seat.
    best: Vec<f64>,
}

/// What the merge of an evaluation needs to know about the acting seat and
/// one of its actions.
struct Own<'a> {
    seat: usize,
    /// Whether the action is the first one of the decision.
    first: bool,
    /// How often each class takes the action.
    probabilities: &'a [f64],
    /// What a fold is worth: minus what the seat has paid.
    fold: f64,
    /// The reach of the other seats by the class of the seat.
    bins: Option<&'a [f64]>,
}

/// The game as the solver sees it.
struct Model<'a> {
    tree: &'a PreflopTree,
    values: &'a (dyn PositionValues + Sync),
    sample: Sample,
    /// The equity of the first class against the second at
    /// `first * 169 + second`.
    equity: Vec<f64>,
    /// The prepared end of every line, by node.
    leaves: Vec<Option<Leaf>>,
    /// The seats in the order in which they act after the flop.
    order: Vec<usize>,
    /// The seats that have not folded, by node, in rising order.
    alive: Vec<Vec<usize>>,
    /// The first node behind the subtree of every node.
    end: Vec<usize>,
    /// The number of threads that may still be started.
    spare: AtomicUsize,
    /// What final stacks are worth.
    worth: Worth,
    /// The share of ties of the first class against the second at
    /// `first * 169 + second`. Only a tournament needs it.
    tie: Vec<f64>,
}

impl<'a> Model<'a> {
    fn new(
        tree: &'a PreflopTree,
        values: &'a (dyn PositionValues + Sync),
        sample: Sample,
        threads: usize,
        worth: Worth,
    ) -> Result<Model<'a>, PreflopError> {
        let seats = tree.config().players();
        let classes = HandClass::all();
        let mut equity = Vec::with_capacity(CLASSES * CLASSES);
        let mut tie = Vec::with_capacity(CLASSES * CLASSES);
        for &hand in &classes {
            for &other in &classes {
                equity.push(preflop_equity(hand, other));
                tie.push(preflop_tie(hand, other));
            }
        }
        // The small blind acts first after the flop, then the big blind,
        // then the seats in their order. With two players the big blind is
        // first.
        let order = if seats == 2 {
            vec![1, 0]
        } else {
            (0..seats).map(|step| (seats - 2 + step) % seats).collect()
        };
        let alive = tree
            .nodes()
            .iter()
            .map(|node| {
                // In a tournament the result of a hand matters to the
                // seats that folded too.
                (0..seats)
                    .filter(|&seat| !worth.is_chips() || !node.is_folded(seat))
                    .collect()
            })
            .collect();
        // Children come after their parent, so a pass from the back sees
        // every child first.
        let mut end: Vec<usize> = (1..=tree.len()).collect();
        for (node, tree_node) in tree.nodes().iter().enumerate().rev() {
            if let PreflopNodeKind::Decision { children, .. } = tree_node.kind()
                && let Some(&last) = children.last()
            {
                end[node] = end[last];
            }
        }
        let mut model = Model {
            tree,
            values,
            sample,
            equity,
            leaves: Vec::new(),
            order,
            alive,
            end,
            spare: AtomicUsize::new(threads.saturating_sub(1)),
            worth,
            tie,
        };
        model.leaves = (0..tree.len())
            .map(|node| model.prepare(node))
            .collect::<Result<_, _>>()?;
        Ok(model)
    }

    /// Returns what a seat has put into the pot at a node: bet and ante.
    fn paid(&self, node: usize, seat: usize) -> f64 {
        f64::from(self.tree.nodes()[node].bets()[seat]) + f64::from(self.tree.config().ante())
    }

    /// Prepares the end of a line, or returns `None` for a decision.
    fn prepare(&self, node: usize) -> Result<Option<Leaf>, PreflopError> {
        let seats = self.tree.config().players();
        let tree_node = &self.tree.nodes()[node];
        let paid: Vec<f64> = (0..seats).map(|seat| self.paid(node, seat)).collect();
        let in_hand: Vec<bool> = (0..seats).map(|seat| !tree_node.is_folded(seat)).collect();
        let layers = layers(&paid, &in_hand);
        let chips = self.worth.is_chips();
        Ok(Some(match tree_node.kind() {
            PreflopNodeKind::Decision { .. } => return Ok(None),
            PreflopNodeKind::Fold { winner } if chips => Leaf::Fold {
                values: vec![f64::from(tree_node.pot()) - paid[*winner]],
            },
            PreflopNodeKind::Fold { .. } => {
                // The winner is the only taker of every layer.
                let finals = self.worth.finals(&paid, &layers, |_| vec![1.0]);
                Leaf::Fold {
                    values: self.worth.of(&finals)?,
                }
            }
            PreflopNodeKind::Flop => Leaf::Pots { layers, flop: true },
            PreflopNodeKind::Showdown if chips => Leaf::Pots {
                layers,
                flop: false,
            },
            PreflopNodeKind::Showdown => {
                let contenders: Vec<usize> = (0..seats).filter(|&seat| in_hand[seat]).collect();
                if let [first, second] = contenders[..] {
                    // A layer for both seats is shared as the showdown
                    // says. The takers of a layer are in rising order.
                    let outcome = |shares: [f64; 2]| {
                        let finals = self.worth.finals(&paid, &layers, |layer| {
                            if layer.takers.len() == 2 {
                                shares.to_vec()
                            } else {
                                vec![1.0]
                            }
                        });
                        self.worth.of(&finals)
                    };
                    Leaf::Duel {
                        first,
                        second,
                        outcomes: [
                            outcome([1.0, 0.0])?,
                            outcome([0.5, 0.5])?,
                            outcome([0.0, 1.0])?,
                        ],
                    }
                } else {
                    Leaf::Ranked {
                        layers,
                        contenders,
                        seen: RwLock::new(HashMap::new()),
                    }
                }
            }
        }))
    }

    /// Runs jobs, some of them on other threads if the subtree is large
    /// and threads are left. Returns the results in the order of the jobs.
    /// The results do not depend on which jobs ran on which thread.
    fn fan_out<J: Send, T: Send>(
        &self,
        size: usize,
        jobs: Vec<J>,
        run: impl Fn(J) -> T + Sync,
    ) -> Vec<T> {
        if size < FORK_NODES || jobs.len() < 2 || self.spare.load(Ordering::Relaxed) == 0 {
            return jobs.into_iter().map(run).collect();
        }
        let run = &run;
        let count = jobs.len();
        thread::scope(|scope| {
            let mut results: Vec<Option<T>> = (0..count).map(|_| None).collect();
            let mut started = Vec::new();
            let mut kept = Vec::new();
            for (index, job) in jobs.into_iter().enumerate() {
                // The last job always runs on this thread.
                if index + 1 < count && self.take_thread() {
                    let handle = scope.spawn(move || {
                        let result = run(job);
                        self.spare.fetch_add(1, Ordering::Relaxed);
                        result
                    });
                    started.push((index, handle));
                } else {
                    kept.push((index, job));
                }
            }
            for (index, job) in kept {
                results[index] = Some(run(job));
            }
            for (index, handle) in started {
                match handle.join() {
                    Ok(result) => results[index] = Some(result),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            results.into_iter().flatten().collect()
        })
    }

    /// Takes one of the threads that may still be started, if any is left.
    fn take_thread(&self) -> bool {
        let mut spare = self.spare.load(Ordering::Relaxed);
        while spare > 0 {
            match self.spare.compare_exchange_weak(
                spare,
                spare - 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(found) => spare = found,
            }
        }
        false
    }

    /// Returns the counterfactual value of every class of every seat with
    /// a value at the end of a line, seat by seat in rising order, and
    /// where the values of a flop come from.
    fn leaf(
        &self,
        node: usize,
        leaf: &Leaf,
        path: &Path<'_>,
    ) -> Result<(Vec<f64>, Option<ValueKind>), PreflopError> {
        let alive = &self.alive[node];
        let mut values = vec![0.0; alive.len() * CLASSES];
        let mut kind = None;
        let bins =
            |seat: usize| path.reach[seat].map(|reach| reach.bins(&self.sample.classes[seat]));
        let slots = alive.iter().zip(values.chunks_mut(CLASSES));
        match leaf {
            Leaf::Fold { values: won } => {
                for ((&seat, slot), won) in slots.zip(won) {
                    for (value, bin) in slot.iter_mut().zip(bins(seat).iter().flatten()) {
                        *value = won * bin;
                    }
                }
            }
            Leaf::Pots { layers, flop: true } => {
                let reached: Vec<Option<Vec<f64>>> = alive.iter().map(|&seat| bins(seat)).collect();
                let worth = self.flop(node, layers, path, &reached, &mut kind)?;
                for ((_, slot), (worth, bins)) in slots.zip(worth.chunks(CLASSES).zip(&reached)) {
                    for ((value, worth), bin) in
                        slot.iter_mut().zip(worth).zip(bins.iter().flatten())
                    {
                        *value = worth * bin;
                    }
                }
            }
            Leaf::Pots { layers, .. } => {
                for (&seat, slot) in slots {
                    if let Some(reach) = path.reach[seat] {
                        self.showdown(node, layers, seat, reach, slot);
                    }
                }
            }
            Leaf::Duel {
                first,
                second,
                outcomes,
            } => {
                for (&seat, slot) in slots {
                    if let Some(reach) = path.reach[seat] {
                        self.duel([*first, *second], outcomes, seat, reach, slot);
                    }
                }
            }
            Leaf::Ranked {
                layers,
                contenders,
                seen,
            } => {
                for (&seat, slot) in slots {
                    if let Some(reach) = path.reach[seat] {
                        self.ranked(node, (layers, contenders, seen), seat, reach, slot)?;
                    }
                }
            }
        }
        Ok((values, kind))
    }

    /// Adds up what a showdown of two seats in a tournament is worth for
    /// every class of a seat, over the deals of its reach. The seat may be
    /// one of the two or a seat that folded.
    fn duel(
        &self,
        pair: [usize; 2],
        outcomes: &[Vec<f64>; 3],
        seat: usize,
        reach: &Reach,
        slot: &mut [f64],
    ) {
        let classes = &self.sample.classes;
        let [win, tie, lose] = [outcomes[0][seat], outcomes[1][seat], outcomes[2][seat]];
        for (&deal, &weight) in reach.deals.iter().zip(&reach.weights) {
            let deal = deal as usize;
            let hands =
                usize::from(classes[pair[0]][deal]) * CLASSES + usize::from(classes[pair[1]][deal]);
            // How often the first seat wins and how often the two tie.
            let tied = self.tie[hands];
            let won = self.equity[hands] - tied / 2.0;
            let value = won * win + tied * tie + (1.0 - won - tied) * lose;
            slot[usize::from(classes[seat][deal])] += weight * value;
        }
    }

    /// Adds up what a showdown of three or more seats in a tournament is
    /// worth for every class of a seat, over the deals of its reach. The
    /// board of a deal decides, and every order of the hands is valued
    /// once.
    fn ranked(
        &self,
        node: usize,
        (layers, contenders, seen): (&[Layer], &[usize], &Seen),
        seat: usize,
        reach: &Reach,
        slot: &mut [f64],
    ) -> Result<(), PreflopError> {
        let ranks = &self.sample.ranks;
        let seats = self.tree.config().players();
        for (&deal, &weight) in reach.deals.iter().zip(&reach.weights) {
            let deal = deal as usize;
            let order = contenders.iter().fold(0, |order, &taker| {
                order << 4 | u64::from(ranks[taker][deal])
            });
            let known = seen
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&order)
                .map(|values| values[seat]);
            let value = if let Some(value) = known {
                value
            } else {
                // The best hand among the takers of a layer wins it, in
                // equal parts if several hands tie.
                let paid: Vec<f64> = (0..seats).map(|seat| self.paid(node, seat)).collect();
                let finals = self.worth.finals(&paid, layers, |layer| {
                    let rank = |taker: &usize| ranks[*taker][deal];
                    let best = layer.takers.iter().map(rank).min().unwrap_or(0);
                    let ties = layer.takers.iter().filter(|taker| rank(taker) == best);
                    let part = 1.0 / f64::from(u8::try_from(ties.count()).unwrap_or(1));
                    let won = |taker| if rank(taker) == best { part } else { 0.0 };
                    layer.takers.iter().map(won).collect()
                });
                let values = self.worth.of(&finals)?;
                let value = values[seat];
                seen.write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(order, values);
                value
            };
            slot[usize::from(self.sample.classes[seat][deal])] += weight * value;
        }
        Ok(())
    }

    /// Returns what a flop is worth for every class of every seat with a
    /// value, in chips or prize equity won or lost, seat by seat in rising
    /// order. `reached` holds, for each of these seats, the reach of the
    /// others by the class of the seat. In a tournament only the classes
    /// with a reach are valued.
    fn flop(
        &self,
        node: usize,
        layers: &[Layer],
        path: &Path<'_>,
        reached: &[Option<Vec<f64>>],
        kind: &mut Option<ValueKind>,
    ) -> Result<Vec<f64>, PreflopError> {
        let config = self.tree.config();
        let alive = &self.alive[node];
        let ones = [1.0; CLASSES];
        let mut worth = vec![0.0; alive.len() * CLASSES];
        for (&seat, slot) in alive.iter().zip(worth.chunks_mut(CLASSES)) {
            slot.fill(-self.paid(node, seat));
        }
        let slot_of = |seat: usize| alive.iter().position(|&other| other == seat);
        for layer in layers {
            // A pot with one taker goes back to it. With the rules of the
            // betting a flop has no such pot: the seats with chips behind
            // have matched the largest bet.
            if let [alone] = layer.takers[..] {
                if let Some(slot) = slot_of(alone) {
                    for value in &mut worth[slot * CLASSES..][..CLASSES] {
                        *value += layer.amount;
                    }
                }
                continue;
            }
            // The takers in the order in which they act after the flop. A
            // seat that never comes here is valued as if it came with
            // every hand.
            let takers: Vec<usize> = self
                .order
                .iter()
                .copied()
                .filter(|seat| layer.takers.contains(seat))
                .collect();
            let ranges: Vec<&[f64]> = takers
                .iter()
                .map(|&seat| {
                    if path.ranges[seat].iter().any(|weight| *weight > 0.0) {
                        path.ranges[seat]
                    } else {
                        &ones[..]
                    }
                })
                .collect();
            let behind = takers
                .iter()
                .map(|&seat| f64::from(config.stacks()[seat]) - self.paid(node, seat))
                .fold(f64::INFINITY, f64::min);
            // The source hears how many players the game has. The takers
            // of a pot can be fewer, and a model may value a pot by its
            // game.
            let edge =
                Edge::new(layer.amount, behind.max(0.0), &ranges)?.in_game_of(config.players())?;
            let values = self.values.values(&edge)?.checked()?;
            // A flop with a part from a model is a modeled flop.
            *kind = match (*kind, values.kind()) {
                (None | Some(ValueKind::Solved), ValueKind::Solved) => Some(ValueKind::Solved),
                (_, other) => Some(other),
            };
            for (index, &seat) in takers.iter().enumerate() {
                let own = values.player(index).unwrap_or(&[]);
                let Some(slot) = slot_of(seat) else { continue };
                for (value, own) in worth[slot * CLASSES..][..CLASSES].iter_mut().zip(own) {
                    *value += own;
                }
            }
        }
        if self.worth.is_chips() {
            return Ok(worth);
        }
        // A tournament: every seat has a value, so a seat is its own slot.
        // What a seat in the hand gets from the pot is turned into prize
        // equity, and the seats that folded get the value of the average
        // result.
        let tree_node = &self.tree.nodes()[node];
        let seats = config.players();
        let paid: Vec<f64> = (0..seats).map(|seat| self.paid(node, seat)).collect();
        let takers: Vec<usize> = (0..seats)
            .filter(|&seat| !tree_node.is_folded(seat))
            .collect();
        let gets: Vec<Vec<f64>> = takers
            .iter()
            .map(|&seat| {
                let chips = &worth[seat * CLASSES..(seat + 1) * CLASSES];
                chips.iter().map(|chips| chips + paid[seat]).collect()
            })
            .collect();
        let ranges: Vec<&[f64]> = takers.iter().map(|&seat| path.ranges[seat]).collect();
        let wanted = |taker: usize, class: usize| {
            let bins = reached.get(takers[taker]).and_then(Option::as_ref);
            bins.is_some_and(|bins| bins[class] > 0.0)
        };
        let (values, mean) = self.worth.flop(&paid, &takers, &gets, &ranges, wanted)?;
        for (seat, slot) in worth.chunks_mut(CLASSES).enumerate() {
            match takers.iter().position(|&taker| taker == seat) {
                Some(taker) => slot.copy_from_slice(&values[taker]),
                None => slot.fill(mean[seat]),
            }
        }
        Ok(worth)
    }

    /// Adds up what a showdown is worth for every class of a seat, over the
    /// deals of its reach.
    fn showdown(
        &self,
        node: usize,
        layers: &[Layer],
        seat: usize,
        reach: &Reach,
        slot: &mut [f64],
    ) {
        let classes = &self.sample.classes;
        let paid = self.paid(node, seat);
        let own: Vec<&Layer> = layers
            .iter()
            .filter(|layer| layer.takers.contains(&seat))
            .collect();
        let contested = own.iter().filter(|layer| layer.takers.len() > 1);
        let others: Vec<usize> = contested
            .clone()
            .flat_map(|layer| layer.takers.iter().copied())
            .filter(|&taker| taker != seat)
            .collect();
        let two = others.iter().all(|other| Some(other) == others.first());
        if let (true, Some(&other)) = (two, others.first()) {
            // Two seats: the exact equity of the two classes.
            let shared: f64 = contested.map(|layer| layer.amount).sum();
            let alone: f64 = own.iter().map(|layer| layer.amount).sum::<f64>() - shared;
            for (&deal, &weight) in reach.deals.iter().zip(&reach.weights) {
                let hand = usize::from(classes[seat][deal as usize]);
                let against = usize::from(classes[other][deal as usize]);
                let equity = self.equity[hand * CLASSES + against];
                slot[hand] += weight * (shared * equity + alone - paid);
            }
            return;
        }
        // Three or more seats, or nobody to beat: the board decides.
        let ranks = &self.sample.ranks;
        for (&deal, &weight) in reach.deals.iter().zip(&reach.weights) {
            let deal = deal as usize;
            let rank = ranks[seat][deal];
            let mut won = 0.0;
            for layer in &own {
                let mut ties = 0.0;
                let mut best = true;
                for &taker in &layer.takers {
                    let other = ranks[taker][deal];
                    best &= other >= rank;
                    if other == rank {
                        ties += 1.0;
                    }
                }
                if best {
                    won += layer.amount / ties;
                }
            }
            slot[usize::from(classes[seat][deal])] += weight * (won - paid);
        }
    }

    /// Returns the path of a child: the acting seat took an action with
    /// the given probability per class. `scaled` holds the new reach of
    /// the other seats and `range` the new range of the acting seat.
    fn child<'p>(
        path: &Path<'p>,
        seat: usize,
        folds: bool,
        scaled: &'p Scaled,
        range: &'p [f64],
    ) -> Path<'p> {
        let mut next = path.clone();
        for (reach, list) in next.reach.iter_mut().zip(&scaled.of_seat) {
            if let Some(list) = list {
                *reach = Some(&scaled.lists[*list]);
            }
        }
        if folds {
            next.reach[seat] = None;
        }
        next.ranges[seat] = range;
        next
    }

    /// Returns the reach of the seats other than the acting one after an
    /// action with the given probability per class.
    ///
    /// Seats that have not acted yet share one list, because the same
    /// seats led to this point for each of them. The new lists are shared
    /// in the same way.
    fn scale(&self, path: &Path<'_>, seat: usize, probabilities: &[f64]) -> Scaled {
        let mut scaled = Scaled {
            lists: Vec::new(),
            of_seat: vec![None; path.reach.len()],
        };
        let mut sources: Vec<&Reach> = Vec::new();
        for (other, reach) in path.reach.iter().enumerate() {
            let Some(reach) = *reach else { continue };
            if other == seat {
                continue;
            }
            let known = sources
                .iter()
                .position(|source| std::ptr::eq(*source, reach));
            let list = known.unwrap_or_else(|| {
                sources.push(reach);
                scaled
                    .lists
                    .push(reach.scaled(&self.sample.classes[seat], probabilities));
                scaled.lists.len() - 1
            });
            scaled.of_seat[other] = Some(list);
        }
        scaled
    }

    /// Walks into the child of a decision for one action and hands the
    /// path of the child to `below`.
    fn descend<T>(
        &self,
        path: &Path<'_>,
        seat: usize,
        folds: bool,
        probabilities: &[f64],
        below: impl FnOnce(&Path<'_>) -> T,
    ) -> T {
        let scaled = self.scale(path, seat, probabilities);
        let range: Vec<f64> = path.ranges[seat]
            .iter()
            .zip(probabilities)
            .map(|(reach, probability)| reach * probability)
            .collect();
        // A fold settles what the seat wins or loses, unless the stacks
        // are valued as prize equity.
        let settled = folds && self.worth.is_chips();
        below(&Model::child(path, seat, settled, &scaled, &range))
    }

    /// Returns the part of the values of a child that belongs to each seat
    /// of the parent, or `None` for a seat that is not in the hand below.
    fn parts<'v>(
        &self,
        node: usize,
        child: usize,
        below: &'v [f64],
    ) -> impl Iterator<Item = (usize, Option<&'v [f64]>)> {
        let kept = &self.alive[child];
        let mut next = 0;
        self.alive[node].iter().map(move |&seat| {
            let part = (kept.get(next) == Some(&seat)).then(|| {
                next += 1;
                &below[(next - 1) * CLASSES..next * CLASSES]
            });
            (seat, part)
        })
    }

    /// One update of all seats below a node. `tables` and `last` hold the
    /// tables and the iterations of the last update of the node and of
    /// everything below it. Returns the counterfactual value of every
    /// class of every seat in the hand, seat by seat in rising order.
    fn update(
        &self,
        step: &Step<'_>,
        tables: &mut [Table],
        last: &mut [u64],
        node: usize,
        path: &Path<'_>,
    ) -> Result<Vec<f64>, PreflopError> {
        let alive = &self.alive[node];
        let mut values = vec![0.0; alive.len() * CLASSES];
        if path.is_dead() {
            return Ok(values);
        }
        if let Some(leaf) = &self.leaves[node] {
            return Ok(self.leaf(node, leaf, path)?.0);
        }
        let PreflopNodeKind::Decision {
            seat,
            actions,
            children,
        } = self.tree.nodes()[node].kind()
        else {
            return Ok(values);
        };
        let seat = *seat;
        let (Some((table, mut tables)), Some((last, mut lasts))) =
            (tables.split_first_mut(), last.split_first_mut())
        else {
            return Ok(values);
        };
        let strategy = table.current();
        // One job per child, with the tables of its subtree.
        let mut jobs = Vec::with_capacity(children.len());
        for (index, &child) in children.iter().enumerate() {
            let size = self.end[child] - child;
            let (Some((own_tables, other_tables)), Some((own_lasts, other_lasts))) = (
                tables.split_at_mut_checked(size),
                lasts.split_at_mut_checked(size),
            ) else {
                return Ok(values);
            };
            jobs.push((index, own_tables, own_lasts));
            tables = other_tables;
            lasts = other_lasts;
        }
        let results = self.fan_out(self.end[node] - node, jobs, |(index, tables, lasts)| {
            let probabilities = &strategy[index * CLASSES..(index + 1) * CLASSES];
            let folds = actions[index] == PreflopAction::Fold;
            self.descend(path, seat, folds, probabilities, |next| {
                self.update(step, tables, lasts, children[index], next)
            })
        });

        // A fold loses what the seat has paid, whatever follows.
        let fold = -self.paid(node, seat);
        let bins = path.reach[seat].map(|reach| reach.bins(&self.sample.classes[seat]));
        let mut own = vec![0.0; CLASSES];
        let mut by_action = Vec::with_capacity(children.len());
        for ((result, &child), probabilities) in results
            .into_iter()
            .zip(children)
            .zip(strategy.chunks(CLASSES))
        {
            let below = result?;
            for ((other, part), slot) in self
                .parts(node, child, &below)
                .zip(values.chunks_mut(CLASSES))
            {
                if other != seat {
                    if let Some(part) = part {
                        for (value, below) in slot.iter_mut().zip(part) {
                            *value += below;
                        }
                    }
                    continue;
                }
                let taken: Vec<f64> = match (part, &bins) {
                    (Some(part), _) => part.to_vec(),
                    (None, Some(bins)) => bins.iter().map(|bin| fold * bin).collect(),
                    (None, None) => vec![0.0; CLASSES],
                };
                for ((value, taken), probability) in slot.iter_mut().zip(&taken).zip(probabilities)
                {
                    *value += taken * probability;
                }
                own.copy_from_slice(slot);
                by_action.push(taken);
            }
        }
        let missed = step.missed(last);
        for (action, below) in by_action.iter().enumerate() {
            let row = action * CLASSES..(action + 1) * CLASSES;
            for ((regret, below), value) in
                table.regrets[row.clone()].iter_mut().zip(below).zip(&own)
            {
                let factor = if *regret > 0.0 {
                    missed.positive
                } else {
                    missed.negative
                };
                *regret = *regret * factor + below - value;
            }
            for ((sum, reach), probability) in table.sums[row.clone()]
                .iter_mut()
                .zip(path.ranges[seat])
                .zip(&strategy[row])
            {
                *sum = *sum * missed.strategy + reach * probability;
            }
        }
        Ok(values)
    }

    /// Returns the values of every class of every seat in the hand below a
    /// node, with the given strategy and with a best response of each
    /// seat, and fills in the decisions and the kinds of the flops of the
    /// node and of everything below it.
    fn walk(
        &self,
        strategies: &[Vec<f64>],
        decisions: &mut [Option<Decision>],
        kinds: &mut [Option<ValueKind>],
        node: usize,
        path: &Path<'_>,
    ) -> Result<Pair, PreflopError> {
        let alive = &self.alive[node];
        let mut pair = Pair {
            average: vec![0.0; alive.len() * CLASSES],
            best: vec![0.0; alive.len() * CLASSES],
        };
        if path.is_dead() {
            return Ok(pair);
        }
        let (Some((decision, mut decisions)), Some((kind, mut kinds))) =
            (decisions.split_first_mut(), kinds.split_first_mut())
        else {
            return Ok(pair);
        };
        if let Some(leaf) = &self.leaves[node] {
            let (values, found) = self.leaf(node, leaf, path)?;
            *kind = found;
            return Ok(Pair {
                best: values.clone(),
                average: values,
            });
        }
        let PreflopNodeKind::Decision {
            seat,
            actions,
            children,
        } = self.tree.nodes()[node].kind()
        else {
            return Ok(pair);
        };
        let seat = *seat;
        let strategy = &strategies[node];
        let mut jobs = Vec::with_capacity(children.len());
        for (index, &child) in children.iter().enumerate() {
            let size = self.end[child] - child;
            let (Some((own_decisions, other_decisions)), Some((own_kinds, other_kinds))) = (
                decisions.split_at_mut_checked(size),
                kinds.split_at_mut_checked(size),
            ) else {
                return Ok(pair);
            };
            jobs.push((index, own_decisions, own_kinds));
            decisions = other_decisions;
            kinds = other_kinds;
        }
        let results = self.fan_out(self.end[node] - node, jobs, |(index, decisions, kinds)| {
            let probabilities = &strategy[index * CLASSES..(index + 1) * CLASSES];
            let folds = actions[index] == PreflopAction::Fold;
            self.descend(path, seat, folds, probabilities, |next| {
                self.walk(strategies, decisions, kinds, children[index], next)
            })
        });

        let bins = path.reach[seat].map(|reach| reach.bins(&self.sample.classes[seat]));
        let mut action_values = Vec::with_capacity(strategy.len());
        for (index, ((result, &child), probabilities)) in results
            .into_iter()
            .zip(children)
            .zip(strategy.chunks(CLASSES))
            .enumerate()
        {
            let below = result?;
            let own = Own {
                seat,
                first: index == 0,
                probabilities,
                // A fold loses what the seat has paid, whatever follows.
                fold: -self.paid(node, seat),
                bins: bins.as_deref(),
            };
            self.merge(node, child, &below, &own, &mut pair, &mut action_values);
        }
        // The value of an action for a class, for the deals in which the
        // other seats come to the decision.
        if let Some(bins) = &bins {
            for row in action_values.chunks_mut(CLASSES) {
                for (value, bin) in row.iter_mut().zip(bins) {
                    *value = if *bin > 0.0 { *value / bin } else { 0.0 };
                }
            }
        }
        *decision = Some(Decision {
            seat,
            actions: actions.clone(),
            frequencies: strategy.clone(),
            values: action_values,
        });
        Ok(pair)
    }

    /// Adds the values below one action of a decision to the values of the
    /// decision, and the values of the acting seat to `action_values`.
    fn merge(
        &self,
        node: usize,
        child: usize,
        below: &Pair,
        own: &Own<'_>,
        pair: &mut Pair,
        action_values: &mut Vec<f64>,
    ) {
        let averages = self.parts(node, child, &below.average);
        let bests = self.parts(node, child, &below.best);
        for (slot, ((other, average), (_, best))) in averages.zip(bests).enumerate() {
            let range = slot * CLASSES..(slot + 1) * CLASSES;
            if other != own.seat {
                if let (Some(average), Some(best)) = (average, best) {
                    for (value, below) in pair.average[range.clone()].iter_mut().zip(average) {
                        *value += below;
                    }
                    for (value, below) in pair.best[range].iter_mut().zip(best) {
                        *value += below;
                    }
                }
                continue;
            }
            let folded: Vec<f64> = own
                .bins
                .iter()
                .flat_map(|bins| bins.iter())
                .map(|bin| own.fold * bin)
                .chain(std::iter::repeat(0.0))
                .take(CLASSES)
                .collect();
            let average = average.unwrap_or(&folded);
            let best = best.unwrap_or(&folded);
            for ((value, below), probability) in pair.average[range.clone()]
                .iter_mut()
                .zip(average)
                .zip(own.probabilities)
            {
                *value += below * probability;
            }
            for (value, below) in pair.best[range].iter_mut().zip(best) {
                *value = if own.first { *below } else { value.max(*below) };
            }
            action_values.extend_from_slice(average);
        }
    }

    /// Returns the path at the root: every deal with its probability, and
    /// full ranges.
    fn root<'p>(&self, reach: &'p Reach, ones: &'p [f64]) -> Path<'p> {
        let seats = self.tree.config().players();
        Path {
            reach: vec![Some(reach); seats],
            ranges: vec![ones; seats],
        }
    }

    /// Evaluates a strategy: the decisions, the value of each seat, what
    /// each seat gains with a best response, and the kinds of the leaves.
    fn evaluate(&self, strategies: &[Vec<f64>]) -> Result<Evaluation, PreflopError> {
        let mut decisions = vec![None; self.tree.len()];
        let mut kinds = vec![None; self.tree.len()];
        let reach = Reach::root(&self.sample);
        let ones = vec![1.0; CLASSES];
        let path = self.root(&reach, &ones);
        let pair = self.walk(strategies, &mut decisions, &mut kinds, 0, &path)?;
        let values: Vec<f64> = pair
            .average
            .chunks(CLASSES)
            .map(|classes| classes.iter().sum())
            .collect();
        let gains = pair
            .best
            .chunks(CLASSES)
            .zip(&values)
            .map(|(classes, value)| (classes.iter().sum::<f64>() - value).max(0.0))
            .collect();
        let mut leaves = Leaves::default();
        for (node, tree_node) in self.tree.nodes().iter().enumerate() {
            match tree_node.kind() {
                PreflopNodeKind::Decision { seat, actions, .. } => {
                    // A decision that no deal reaches: the strategy, and
                    // no values.
                    if decisions[node].is_none() {
                        decisions[node] = Some(Decision {
                            seat: *seat,
                            actions: actions.clone(),
                            frequencies: strategies[node].clone(),
                            values: vec![0.0; actions.len() * CLASSES],
                        });
                    }
                }
                PreflopNodeKind::Fold { .. } | PreflopNodeKind::Showdown => leaves.exact += 1,
                PreflopNodeKind::Flop => {
                    let kind = match kinds[node] {
                        Some(kind) => kind,
                        // A flop that no deal reaches is labeled by what
                        // the source gives for full ranges.
                        None => self.label(node, &path)?,
                    };
                    if kind == ValueKind::Solved {
                        leaves.solved += 1;
                    } else {
                        leaves.modeled += 1;
                    }
                }
            }
        }
        Ok(Evaluation {
            decisions,
            values,
            gains,
            leaves,
        })
    }

    /// Returns where the values of a flop come from, asked with the ranges
    /// of a path.
    fn label(&self, node: usize, path: &Path<'_>) -> Result<ValueKind, PreflopError> {
        let mut kind = None;
        if let Some(Leaf::Pots { layers, .. }) = &self.leaves[node] {
            let nobody = vec![None; self.alive[node].len()];
            self.flop(node, layers, path, &nobody, &mut kind)?;
        }
        Ok(kind.unwrap_or(ValueKind::Model))
    }

    fn solve(&self, options: &MultiwayOptions) -> Result<MultiwaySolution, PreflopError> {
        let big_blind = f64::from(self.tree.config().big_blind());
        let target = options.target * self.worth.unit(big_blind);
        let mut tables: Vec<Table> = self
            .tree
            .nodes()
            .iter()
            .map(|node| match node.kind() {
                PreflopNodeKind::Decision { actions, .. } => Table::new(actions.len()),
                _ => Table::new(0),
            })
            .collect();
        let mut last = vec![0; self.tree.len()];
        let mut factors = Vec::new();
        let mut iteration = 0;
        let reach = Reach::root(&self.sample);
        let ones = vec![1.0; CLASSES];
        let path = self.root(&reach, &ones);
        let mut time = 0.0;
        loop {
            for _ in 0..CHECK_EVERY.min(options.max_iterations - iteration) {
                iteration += 1;
                time += 1.0;
                let step = Step {
                    iteration,
                    factors: &factors,
                };
                self.update(&step, &mut tables, &mut last, 0, &path)?;
                factors.push(options.discount.factors(time));
            }
            let strategies: Vec<Vec<f64>> = tables
                .iter()
                .map(|table| cleaned(table.average()))
                .collect();
            let evaluation = self.evaluate(&strategies)?;
            let largest = evaluation.gains.iter().copied().fold(0.0, f64::max);
            let converged = largest <= target;
            if converged || iteration >= options.max_iterations {
                return Ok(MultiwaySolution {
                    decisions: evaluation.decisions,
                    values: evaluation.values,
                    gains: evaluation.gains,
                    iterations: iteration,
                    converged,
                    leaves: evaluation.leaves,
                    prize_equity: !self.worth.is_chips(),
                });
            }
        }
    }
}

/// Removes the actions that a class takes less often than
/// [`SMALLEST_FREQUENCY`] from a strategy and scales the others to sum to
/// one.
fn cleaned(mut strategy: Vec<f64>) -> Vec<f64> {
    let mut totals = [0.0; CLASSES];
    for row in strategy.chunks_mut(CLASSES) {
        for (total, frequency) in totals.iter_mut().zip(row) {
            if *frequency < SMALLEST_FREQUENCY {
                *frequency = 0.0;
            }
            *total += *frequency;
        }
    }
    for row in strategy.chunks_mut(CLASSES) {
        for (total, frequency) in totals.iter().zip(row) {
            *frequency /= total;
        }
    }
    strategy
}

/// What an evaluation of a strategy returns.
struct Evaluation {
    decisions: Vec<Option<Decision>>,
    values: Vec<f64>,
    gains: Vec<f64>,
    leaves: Leaves,
}

#[cfg(test)]
mod tests {
    use reisko_pushfold::hand_pairs;
    use reisko_values::EquityModel;

    use super::*;
    use crate::{PreflopConfig, SolveOptions, solve_heads_up};

    fn chips(tree: &PreflopTree) -> Worth {
        Worth::new(tree.config().stacks(), &StackValue::Chips).unwrap()
    }

    /// Every pair of hand classes of two seats, with its exact probability.
    fn every_pair() -> Sample {
        let classes = HandClass::all();
        let mut sample = Sample {
            classes: vec![Vec::new(), Vec::new()],
            ranks: vec![Vec::new(), Vec::new()],
            weights: Vec::new(),
        };
        for (first, &hand) in classes.iter().enumerate() {
            for (second, &other) in classes.iter().enumerate() {
                sample.classes[0].push(u8::try_from(first).unwrap());
                sample.classes[1].push(u8::try_from(second).unwrap());
                sample.ranks[0].push(0);
                sample.ranks[1].push(0);
                sample
                    .weights
                    .push(f64::from(hand_pairs(hand, other)) / 1_624_350.0);
            }
        }
        sample
    }

    /// On the full list of pairs of two seats, the evaluation of a strategy
    /// is that of the heads-up solver, which works on the table of class
    /// pairs. This holds for chips and for a tournament.
    #[test]
    fn two_seats_on_every_pair_match_the_heads_up_solver() {
        let tables = [
            PreflopConfig::new(2, 10_000, 50, 100).unwrap(),
            PreflopConfig::new(2, 2_500, 50, 100)
                .unwrap()
                .with_stacks(&[2_500, 900])
                .unwrap()
                .with_limp(true)
                .with_ante(10)
                .unwrap(),
        ];
        let tournament = StackValue::Icm {
            other_stacks: vec![1_500.0, 4_000.0],
            payouts: vec![50.0, 30.0, 20.0],
        };
        let cases = [
            (&tables[0], 0.0, StackValue::Chips),
            (&tables[1], 0.1, StackValue::Chips),
            (&tables[1], 0.1, tournament.clone()),
            (&tables[0], 0.0, tournament),
        ];
        for (config, edge, stack_value) in cases {
            let tree = PreflopTree::build(config).unwrap();
            let values = EquityModel::new().with_position_edge(edge).unwrap();
            let options = SolveOptions::new()
                .with_target(0.0)
                .with_max_iterations(15)
                .with_stack_value(stack_value.clone());
            let reference = solve_heads_up(&tree, &values, &options).unwrap();
            let strategies: Vec<Vec<f64>> = (0..tree.len())
                .map(|node| {
                    reference
                        .decision(node)
                        .map_or_else(Vec::new, |decision| decision.frequencies.clone())
                })
                .collect();

            let worth = Worth::new(config.stacks(), &stack_value).unwrap();
            let model = Model::new(&tree, &values, every_pair(), 1, worth).unwrap();
            let evaluation = model.evaluate(&strategies).unwrap();
            for seat in 0..2 {
                let value = evaluation.values[seat];
                assert!((value - reference.values()[seat]).abs() < 1e-9, "{value}");
                let gain = evaluation.gains[seat];
                assert!((gain - reference.gains()[seat]).abs() < 1e-9, "{gain}");
            }
            assert_eq!(evaluation.leaves, reference.leaves());
            for (node, found) in evaluation.decisions.iter().enumerate() {
                let (Some(found), Some(expected)) = (found, reference.decision(node)) else {
                    assert!(found.is_none());
                    assert!(reference.decision(node).is_none());
                    continue;
                };
                assert_eq!(found.frequencies, expected.frequencies);
                for (found, expected) in found.values.iter().zip(&expected.values) {
                    assert!((found - expected).abs() < 1e-9, "node {node}");
                }
            }
        }
    }

    /// With two seats the game is zero-sum and the solver converges.
    #[test]
    fn two_seats_on_every_pair_are_solved_to_the_target() {
        let tree = PreflopTree::build(&PreflopConfig::new(2, 10_000, 50, 100).unwrap()).unwrap();
        let values = EquityModel::new();
        let model = Model::new(&tree, &values, every_pair(), 1, chips(&tree)).unwrap();
        let options = MultiwayOptions::new()
            .with_target(0.001)
            .with_max_iterations(1_000);
        let solution = model.solve(&options).unwrap();
        assert!(solution.converged(), "{:?}", solution.gains());
        assert!(solution.largest_gain() <= 0.1);
        // The value of the small blind is that of the heads-up solver,
        // within the two exploitabilities.
        let reference = solve_heads_up(&tree, &values, &SolveOptions::new()).unwrap();
        let slack = 2.0 * (reference.exploitability() + solution.largest_gain());
        assert!((solution.values()[0] - reference.values()[0]).abs() <= slack);
    }

    /// The first strategy plays every action equally often, and the second
    /// one follows the regrets of the first.
    #[test]
    fn the_second_strategy_follows_the_regrets_of_the_first() {
        let tree = PreflopTree::build(&PreflopConfig::new(2, 4_000, 50, 100).unwrap()).unwrap();
        let values = EquityModel::new();
        let model = Model::new(&tree, &values, every_pair(), 1, chips(&tree)).unwrap();
        let one = MultiwayOptions::new()
            .with_target(0.0)
            .with_max_iterations(1);
        let solution = model.solve(&one).unwrap();
        // After one iteration the average strategy is the first strategy:
        // every action equally often.
        let root = solution.decision(0).unwrap();
        let share = 1.0 / f64::from(u8::try_from(root.actions.len()).unwrap());
        assert!(root.frequencies.iter().all(|f| (f - share).abs() < 1e-12));
        // Two iterations: the second strategy follows the regrets of the
        // first. With aces, folding has a negative regret for the small
        // blind, so the average of the two strategies folds less than half
        // of what the uniform strategy folds.
        let two = MultiwayOptions::new()
            .with_target(0.0)
            .with_max_iterations(2);
        let solution = model.solve(&two).unwrap();
        let root = solution.decision(0).unwrap();
        let aces = 0;
        assert_eq!(HandClass::all()[aces].to_string(), "AA");
        assert!(
            root.frequencies[aces] < share * 0.75,
            "{}",
            root.frequencies[aces]
        );
    }
}
