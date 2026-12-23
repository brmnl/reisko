use reisko_cfr::{Discount, DiscountFactors};
use reisko_pushfold::{Deals, preflop_equity};
use reisko_ranges::HandClass;
use reisko_values::{Edge, PositionValues, ValueKind};

use crate::heads_up::{Decision, Leaves, Table};
use crate::pots::{Layer, layers};
use crate::tree::{PreflopNodeKind, PreflopTree};
use crate::{PreflopAction, PreflopError};

const CLASSES: usize = HandClass::COUNT;

/// How often the gains from deviating are computed, in iterations.
const CHECK_EVERY: u64 = 10;

/// An action that a hand class takes less often than this is removed from
/// the result.
const SMALLEST_FREQUENCY: f64 = 0.001;

/// The options of [`solve_multiway`].
///
/// The defaults are 50,000 deals with seed 0, a target of 0.01 big blinds,
/// at most 300 iterations, [`Discount::dcfr`] and a memory limit of 2 GiB.
///
/// With three or more players the largest gain often stops falling before
/// it reaches the target. The solver then runs to the iteration limit, and
/// the result states the gains that were reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultiwayOptions {
    deals: usize,
    seed: u64,
    target: f64,
    max_iterations: u64,
    discount: Discount,
    memory_limit: usize,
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
    /// and the sample of deals, which hold nearly all of the memory.
    #[must_use]
    pub const fn with_memory_limit(mut self, memory_limit: usize) -> MultiwayOptions {
        self.memory_limit = memory_limit;
        self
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
}

impl MultiwaySolution {
    /// Returns the strategy and the values of a decision node, or `None` if
    /// the node is not a decision.
    #[must_use]
    pub fn decision(&self, node: usize) -> Option<&Decision> {
        self.decisions.get(node)?.as_ref()
    }

    /// Returns what each seat wins or loses per hand on average, in chips,
    /// over the deals of the sample.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Returns what each seat gains in chips by switching to its best
    /// strategy while the others keep theirs. A gain is never negative.
    ///
    /// The gains are exact for the deals of the sample and for the values
    /// that the flops have with the ranges of the strategy. If every gain
    /// is zero, the strategy is a Nash equilibrium of that game.
    #[must_use]
    pub fn gains(&self) -> &[f64] {
        &self.gains
    }

    /// Returns the largest gain of a seat, in chips.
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
/// - With unequal stacks the pot is cut into a main pot and side pots. Each
///   of them is settled or valued on its own, among the seats that can win
///   it. At a flop this ignores that the seats play for all pots at once.
///
/// # Algorithm
///
/// The solver runs Discounted CFR on the sampled game and updates all
/// seats in each iteration. It keeps, for every seat, the deals in which
/// the other seats come to the current point of the tree, and drops a deal
/// when its weight is zero. Parts of the tree that no deal reaches are
/// skipped. Their regrets are discounted when they are reached again.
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
/// more memory than the limit allows, and [`PreflopError::Values`] if a
/// flop cannot be valued.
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
    values: &dyn PositionValues,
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
    let model = Model::new(tree, values, Sample::drawn(&deals));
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

/// The end of a line, prepared once.
enum Leaf {
    /// All seats but one folded. The winner gains what the others paid.
    Fold { winner: usize, gain: f64 },
    /// A showdown or a flop: the layers of the pot.
    Pots { layers: Vec<Layer>, flop: bool },
}

/// The tables of a solve and what the lazy discount needs.
struct Training {
    tables: Vec<Table>,
    /// The iteration of the last update of every node, or 0.
    last: Vec<u64>,
    iteration: u64,
    /// The discount factors after each iteration so far.
    factors: Vec<DiscountFactors>,
}

impl Training {
    /// Returns the discount that a node has missed since its last update,
    /// and marks it as updated.
    fn missed(&mut self, node: usize) -> DiscountFactors {
        let mut missed = DiscountFactors {
            positive: 1.0,
            negative: 1.0,
            strategy: 1.0,
        };
        let last = usize::try_from(self.last[node]).unwrap_or(usize::MAX);
        if last > 0 {
            for factors in self.factors.iter().skip(last - 1) {
                missed.positive *= factors.positive;
                missed.negative *= factors.negative;
                missed.strategy *= factors.strategy;
            }
        }
        self.last[node] = self.iteration;
        missed
    }
}

/// The values of every class of every seat below a node, seat by seat.
struct Pair {
    /// With the average strategy.
    average: Vec<f64>,
    /// With a best response of the seat.
    best: Vec<f64>,
}

/// What the walk of an evaluation fills in, by node.
struct Report {
    decisions: Vec<Option<Decision>>,
    kinds: Vec<Option<ValueKind>>,
}

/// The game as the solver sees it.
struct Model<'a> {
    tree: &'a PreflopTree,
    values: &'a dyn PositionValues,
    sample: Sample,
    /// The equity of the first class against the second at
    /// `first * 169 + second`.
    equity: Vec<f64>,
    /// The prepared end of every line, by node.
    leaves: Vec<Option<Leaf>>,
    /// The seats in the order in which they act after the flop.
    order: Vec<usize>,
}

impl<'a> Model<'a> {
    fn new(tree: &'a PreflopTree, values: &'a dyn PositionValues, sample: Sample) -> Model<'a> {
        let seats = tree.config().players();
        let classes = HandClass::all();
        let mut equity = Vec::with_capacity(CLASSES * CLASSES);
        for &hand in &classes {
            for &other in &classes {
                equity.push(preflop_equity(hand, other));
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
        let mut model = Model {
            tree,
            values,
            sample,
            equity,
            leaves: Vec::new(),
            order,
        };
        model.leaves = (0..tree.len()).map(|node| model.prepare(node)).collect();
        model
    }

    /// Returns what a seat has put into the pot at a node: bet and ante.
    fn paid(&self, node: usize, seat: usize) -> f64 {
        f64::from(self.tree.nodes()[node].bets()[seat]) + f64::from(self.tree.config().ante())
    }

    /// Prepares the end of a line, or returns `None` for a decision.
    fn prepare(&self, node: usize) -> Option<Leaf> {
        let seats = self.tree.config().players();
        let tree_node = &self.tree.nodes()[node];
        let flop = match tree_node.kind() {
            PreflopNodeKind::Decision { .. } => return None,
            PreflopNodeKind::Fold { winner } => {
                let gain = f64::from(tree_node.pot()) - self.paid(node, *winner);
                return Some(Leaf::Fold {
                    winner: *winner,
                    gain,
                });
            }
            PreflopNodeKind::Showdown => false,
            PreflopNodeKind::Flop => true,
        };
        let paid: Vec<f64> = (0..seats).map(|seat| self.paid(node, seat)).collect();
        let in_hand: Vec<bool> = (0..seats).map(|seat| !tree_node.is_folded(seat)).collect();
        Some(Leaf::Pots {
            layers: layers(&paid, &in_hand),
            flop,
        })
    }

    /// Returns the counterfactual value of every class of every seat at the
    /// end of a line, seat by seat, and where the values of a flop come
    /// from.
    fn leaf(
        &self,
        node: usize,
        leaf: &Leaf,
        path: &Path<'_>,
    ) -> Result<(Vec<f64>, Option<ValueKind>), PreflopError> {
        let seats = self.tree.config().players();
        let mut values = vec![0.0; seats * CLASSES];
        let mut kind = None;
        match leaf {
            Leaf::Fold { winner, gain } => {
                if let Some(reach) = path.reach[*winner] {
                    let bins = reach.bins(&self.sample.classes[*winner]);
                    for (value, bin) in values[winner * CLASSES..][..CLASSES].iter_mut().zip(bins) {
                        *value = gain * bin;
                    }
                }
            }
            Leaf::Pots { layers, flop: true } => {
                let worth = self.flop(node, layers, path, &mut kind)?;
                for (seat, reach) in path.reach.iter().enumerate() {
                    let Some(reach) = reach else { continue };
                    let bins = reach.bins(&self.sample.classes[seat]);
                    let range = seat * CLASSES..(seat + 1) * CLASSES;
                    for ((value, worth), bin) in values[range.clone()]
                        .iter_mut()
                        .zip(&worth[range])
                        .zip(bins)
                    {
                        *value = worth * bin;
                    }
                }
            }
            Leaf::Pots {
                layers,
                flop: false,
            } => {
                for (seat, reach) in path.reach.iter().enumerate() {
                    let Some(reach) = reach else { continue };
                    let slot = &mut values[seat * CLASSES..][..CLASSES];
                    self.showdown(node, layers, seat, reach, slot);
                }
            }
        }
        Ok((values, kind))
    }

    /// Returns what a flop is worth for every class of every seat in the
    /// hand, in chips won or lost, seat by seat.
    fn flop(
        &self,
        node: usize,
        layers: &[Layer],
        path: &Path<'_>,
        kind: &mut Option<ValueKind>,
    ) -> Result<Vec<f64>, PreflopError> {
        let config = self.tree.config();
        let seats = config.players();
        let ones = [1.0; CLASSES];
        let mut worth = vec![0.0; seats * CLASSES];
        for seat in 0..seats {
            if path.reach[seat].is_some() {
                worth[seat * CLASSES..][..CLASSES].fill(-self.paid(node, seat));
            }
        }
        for layer in layers {
            // A pot with one taker goes back to it. With the rules of the
            // betting a flop has no such pot: the seats with chips behind
            // have matched the largest bet.
            if let [alone] = layer.takers[..] {
                for value in &mut worth[alone * CLASSES..][..CLASSES] {
                    *value += layer.amount;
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
            let edge = Edge::new(layer.amount, behind.max(0.0), &ranges)?;
            let values = self.values.values(&edge)?;
            // A flop with a part from a model is a modeled flop.
            *kind = match (*kind, values.kind()) {
                (None | Some(ValueKind::Solved), ValueKind::Solved) => Some(ValueKind::Solved),
                (_, other) => Some(other),
            };
            for (index, &seat) in takers.iter().enumerate() {
                let own = values.player(index).unwrap_or(&[]);
                for (value, own) in worth[seat * CLASSES..][..CLASSES].iter_mut().zip(own) {
                    *value += own;
                }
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

    /// One update of all seats below a node. Returns the counterfactual
    /// value of every class of every seat, seat by seat.
    fn update(
        &self,
        training: &mut Training,
        node: usize,
        path: &Path<'_>,
    ) -> Result<Vec<f64>, PreflopError> {
        let seats = self.tree.config().players();
        if path.is_dead() {
            return Ok(vec![0.0; seats * CLASSES]);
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
            return Ok(vec![0.0; seats * CLASSES]);
        };
        let seat = *seat;
        let strategy = training.tables[node].current();
        let own = seat * CLASSES..(seat + 1) * CLASSES;
        let bins = path.reach[seat].map(|reach| reach.bins(&self.sample.classes[seat]));
        let mut values = vec![0.0; seats * CLASSES];
        let mut by_action = Vec::with_capacity(children.len());
        for ((&child, &action), probabilities) in
            children.iter().zip(actions).zip(strategy.chunks(CLASSES))
        {
            let folds = action == PreflopAction::Fold;
            let scaled = self.scale(path, seat, probabilities);
            let range: Vec<f64> = path.ranges[seat]
                .iter()
                .zip(probabilities)
                .map(|(reach, probability)| reach * probability)
                .collect();
            let next = Model::child(path, seat, folds, &scaled, &range);
            let mut below = self.update(training, child, &next)?;
            if let (true, Some(bins)) = (folds, &bins) {
                // A fold loses what the seat has paid, whatever follows.
                let lost = -self.paid(node, seat);
                for (value, bin) in below[own.clone()].iter_mut().zip(bins) {
                    *value = lost * bin;
                }
            }
            for (other, (value, below)) in values.iter_mut().zip(&below).enumerate() {
                if !own.contains(&other) {
                    *value += below;
                }
            }
            for ((value, below), probability) in values[own.clone()]
                .iter_mut()
                .zip(&below[own.clone()])
                .zip(probabilities)
            {
                *value += below * probability;
            }
            by_action.push(below[own.clone()].to_vec());
        }
        let missed = training.missed(node);
        let table = &mut training.tables[node];
        for (action, below) in by_action.iter().enumerate() {
            let row = action * CLASSES..(action + 1) * CLASSES;
            for ((regret, below), value) in table.regrets[row.clone()]
                .iter_mut()
                .zip(below)
                .zip(&values[own.clone()])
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

    /// Returns the values of every class of every seat below a node, with
    /// the given strategy and with a best response of each seat, and fills
    /// in the decisions on the way.
    fn walk(
        &self,
        strategies: &[Vec<f64>],
        node: usize,
        path: &Path<'_>,
        report: &mut Report,
    ) -> Result<Pair, PreflopError> {
        let seats = self.tree.config().players();
        let zeros = || Pair {
            average: vec![0.0; seats * CLASSES],
            best: vec![0.0; seats * CLASSES],
        };
        if path.is_dead() {
            return Ok(zeros());
        }
        if let Some(leaf) = &self.leaves[node] {
            let (values, kind) = self.leaf(node, leaf, path)?;
            report.kinds[node] = kind;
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
            return Ok(zeros());
        };
        let seat = *seat;
        let strategy = &strategies[node];
        let own = seat * CLASSES..(seat + 1) * CLASSES;
        let bins = path.reach[seat].map(|reach| reach.bins(&self.sample.classes[seat]));
        let mut pair = zeros();
        pair.best[own.clone()].fill(f64::NEG_INFINITY);
        let mut action_values = Vec::with_capacity(strategy.len());
        for ((&child, &action), probabilities) in
            children.iter().zip(actions).zip(strategy.chunks(CLASSES))
        {
            let folds = action == PreflopAction::Fold;
            let scaled = self.scale(path, seat, probabilities);
            let range: Vec<f64> = path.ranges[seat]
                .iter()
                .zip(probabilities)
                .map(|(reach, probability)| reach * probability)
                .collect();
            let next = Model::child(path, seat, folds, &scaled, &range);
            let mut below = self.walk(strategies, child, &next, report)?;
            if let (true, Some(bins)) = (folds, &bins) {
                let lost = -self.paid(node, seat);
                for (index, bin) in own.clone().zip(bins) {
                    below.average[index] = lost * bin;
                    below.best[index] = lost * bin;
                }
            }
            for index in 0..seats * CLASSES {
                if own.contains(&index) {
                    let probability = probabilities[index - own.start];
                    pair.average[index] += below.average[index] * probability;
                    pair.best[index] = pair.best[index].max(below.best[index]);
                } else {
                    pair.average[index] += below.average[index];
                    pair.best[index] += below.best[index];
                }
            }
            action_values.extend_from_slice(&below.average[own.clone()]);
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
        report.decisions[node] = Some(Decision {
            seat,
            actions: actions.clone(),
            frequencies: strategy.clone(),
            values: action_values,
        });
        Ok(pair)
    }

    /// Evaluates a strategy: the decisions, the value of each seat, what
    /// each seat gains with a best response, and the kinds of the leaves.
    fn evaluate(&self, strategies: &[Vec<f64>]) -> Result<Evaluation, PreflopError> {
        let seats = self.tree.config().players();
        let mut report = Report {
            decisions: vec![None; self.tree.len()],
            kinds: vec![None; self.tree.len()],
        };
        let root = Reach::root(&self.sample);
        let ones = vec![1.0; CLASSES];
        let path = Path {
            reach: vec![Some(&root); seats],
            ranges: vec![&ones[..]; seats],
        };
        let pair = self.walk(strategies, 0, &path, &mut report)?;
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
                    if report.decisions[node].is_none() {
                        report.decisions[node] = Some(Decision {
                            seat: *seat,
                            actions: actions.clone(),
                            frequencies: strategies[node].clone(),
                            values: vec![0.0; actions.len() * CLASSES],
                        });
                    }
                }
                PreflopNodeKind::Fold { .. } | PreflopNodeKind::Showdown => leaves.exact += 1,
                PreflopNodeKind::Flop => {
                    let kind = match report.kinds[node] {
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
            decisions: report.decisions,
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
            let mut at_flop = path.clone();
            for (seat, reach) in at_flop.reach.iter_mut().enumerate() {
                if self.tree.nodes()[node].is_folded(seat) {
                    *reach = None;
                }
            }
            self.flop(node, layers, &at_flop, &mut kind)?;
        }
        Ok(kind.unwrap_or(ValueKind::Model))
    }

    fn solve(&self, options: &MultiwayOptions) -> Result<MultiwaySolution, PreflopError> {
        let seats = self.tree.config().players();
        let target = options.target * f64::from(self.tree.config().big_blind());
        let mut training = Training {
            tables: self
                .tree
                .nodes()
                .iter()
                .map(|node| match node.kind() {
                    PreflopNodeKind::Decision { actions, .. } => Table::new(actions.len()),
                    _ => Table::new(0),
                })
                .collect(),
            last: vec![0; self.tree.len()],
            iteration: 0,
            factors: Vec::new(),
        };
        let root = Reach::root(&self.sample);
        let ones = vec![1.0; CLASSES];
        let path = Path {
            reach: vec![Some(&root); seats],
            ranges: vec![&ones[..]; seats],
        };
        let mut time = 0.0;
        loop {
            for _ in 0..CHECK_EVERY.min(options.max_iterations - training.iteration) {
                training.iteration += 1;
                time += 1.0;
                self.update(&mut training, 0, &path)?;
                training.factors.push(options.discount.factors(time));
            }
            let strategies: Vec<Vec<f64>> = training
                .tables
                .iter()
                .map(|table| cleaned(table.average()))
                .collect();
            let evaluation = self.evaluate(&strategies)?;
            let largest = evaluation.gains.iter().copied().fold(0.0, f64::max);
            let converged = largest <= target;
            if converged || training.iteration >= options.max_iterations {
                return Ok(MultiwaySolution {
                    decisions: evaluation.decisions,
                    values: evaluation.values,
                    gains: evaluation.gains,
                    iterations: training.iteration,
                    converged,
                    leaves: evaluation.leaves,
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
    /// pairs.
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
        for (config, edge) in tables.iter().zip([0.0, 0.1]) {
            let tree = PreflopTree::build(config).unwrap();
            let values = EquityModel::new().with_position_edge(edge).unwrap();
            let options = SolveOptions::new().with_target(0.0).with_max_iterations(15);
            let reference = solve_heads_up(&tree, &values, &options).unwrap();
            let strategies: Vec<Vec<f64>> = (0..tree.len())
                .map(|node| {
                    reference
                        .decision(node)
                        .map_or_else(Vec::new, |decision| decision.frequencies.clone())
                })
                .collect();

            let model = Model::new(&tree, &values, every_pair());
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
        let model = Model::new(&tree, &values, every_pair());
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
        let model = Model::new(&tree, &values, every_pair());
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
