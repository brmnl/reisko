//! The heads-up push/fold game and its solver.

use reisko_cfr::{Discount, DiscountFactors};
use reisko_ranges::{HandClass, HandRange};

use crate::{IcmError, hand_pairs, icm, preflop_equity, preflop_tie};

/// The number of hand classes.
const CLASSES: usize = HandClass::COUNT;

/// The number of ordered pairs of hands without a shared card: each of the
/// 1,326 hands meets the 1,225 hands made from the other 50 cards.
const DEALS: f64 = 1_624_350.0;

/// The solver measures the exploitability after this many iterations.
const CHECK_EVERY: u64 = 10;

/// The error returned when a heads-up push/fold game or a strategy for it is
/// invalid.
///
/// Players are identified by their index: 0 for the first player and 1 for
/// the second.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HeadsUpError {
    /// A stack is not a finite, positive number.
    #[error("the stack of player {0} is not a finite, positive number")]
    InvalidStack(usize),
    /// A blind is negative or not finite, the big blind is 0, or the small
    /// blind is larger than the big blind.
    #[error("the blinds need 0 <= small blind <= big blind and a positive big blind")]
    InvalidBlinds,
    /// The ante is negative or not a finite number.
    #[error("the ante is negative or not finite")]
    InvalidAnte,
    /// A stack is smaller than the big blind plus the ante.
    #[error("the stack of player {0} does not cover the big blind and the ante")]
    StackTooSmall(usize),
    /// The tournament of an ICM value function is invalid. The two players
    /// of the hand are players 0 and 1 of the ICM calculation, followed by
    /// the other players.
    #[error("the tournament is invalid: {0}")]
    Icm(#[from] IcmError),
    /// The value of an outcome is not a finite number, because the stacks
    /// are too large.
    #[error("the value of an outcome is not finite")]
    NonFiniteValue,
    /// A strategy does not have one frequency per hand class.
    #[error("a strategy needs {CLASSES} frequencies per player, got {0}")]
    StrategyLength(usize),
    /// A frequency of a strategy is not a number from 0 to 1.
    #[error("a frequency is not a number from 0 to 1")]
    InvalidFrequency,
}

/// How the final stacks of a hand are valued.
///
/// The solver maximizes the expected value of each player's final stack. The
/// values of the two players need not sum to a constant.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum StackValue {
    /// A stack is worth its chips. The game is then constant-sum.
    #[default]
    Chips,
    /// A stack is worth its prize equity in a tournament under the
    /// Independent Chip Model. See [`icm`].
    Icm {
        /// The stacks of the other players of the tournament, who are not in
        /// the hand. There can be up to seven.
        other_stacks: Vec<f64>,
        /// The prize for each place, starting with first place.
        payouts: Vec<f64>,
    },
}

impl StackValue {
    /// Returns the values of the two players for their final stacks.
    fn values(&self, stacks: [f64; 2]) -> Result<[f64; 2], HeadsUpError> {
        let values = match self {
            StackValue::Chips => stacks,
            StackValue::Icm {
                other_stacks,
                payouts,
            } => {
                let mut all = stacks.to_vec();
                all.extend_from_slice(other_stacks);
                let equities = icm(&all, payouts)?;
                [equities[0], equities[1]]
            }
        };
        if values.iter().all(|value| value.is_finite()) {
            Ok(values)
        } else {
            Err(HeadsUpError::NonFiniteValue)
        }
    }
}

/// The values of the two players for each way a hand can end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Outcomes {
    /// The first player folds.
    fold: [f64; 2],
    /// The first player moves all-in and the second player folds.
    steal: [f64; 2],
    /// The first player wins the showdown.
    win: [f64; 2],
    /// The showdown is a split pot.
    tie: [f64; 2],
    /// The first player loses the showdown.
    lose: [f64; 2],
}

/// A heads-up game in which the first player moves all-in or folds and the
/// second player calls or folds.
///
/// # Rules
///
/// The first player is the button and posts the small blind. The second
/// player posts the big blind. Both post the ante. A stack is the number of
/// chips before the blinds and antes are posted.
///
/// - If the first player folds, the second player wins the small blind and
///   the ante of the first player.
/// - If the first player moves all-in and the second player folds, the first
///   player wins the big blind and the ante of the second player.
/// - If the second player calls, the hands are shown down for the smaller of
///   the two stacks, the effective stack. The winner gains it and the loser
///   loses it. In a split pot both keep their stacks. The larger stack keeps
///   the chips above the effective stack in every case.
///
/// Each stack must cover the big blind plus the ante. A shorter stack would
/// be all-in by posting, and the uncalled part of a blind would have to be
/// returned, which these rules do not describe. Such a game is rejected.
///
/// # Hand classes
///
/// Strategies are per [`HandClass`]. The pair of classes that the two
/// players hold has the probability [`hand_pairs`] divided by 1,624,350, the
/// number of hand pairs without a shared card. This accounts for card
/// removal between the classes. The showdown uses [`preflop_equity`] and
/// [`preflop_tie`]. Within a class all hands play the same strategy, so the
/// game is the full game restricted to strategies that do not look at suits.
///
/// # Values
///
/// A [`StackValue`] turns the final stacks into the value each player
/// maximizes: the chips themselves, or the prize equity in a tournament.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::{HeadsUpGame, SolveOptions, StackValue};
/// use reisko_ranges::HandClass;
///
/// // Both players have 10 big blinds. The blinds are 0.5 and 1.
/// let game = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, StackValue::Chips)?;
/// let solution = game.solve(&SolveOptions::new());
/// assert!(solution.converged());
///
/// // Aces always move all-in and always call.
/// let aces: HandClass = "AA".parse()?;
/// assert!(solution.strategy().all_in(aces) > 0.99);
/// assert!(solution.strategy().call(aces) > 0.99);
///
/// // The final stacks sum to the chips in play.
/// let values = solution.evaluation().values();
/// assert!((values[0] + values[1] - 20.0).abs() < 1e-9);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsUpGame {
    stacks: [f64; 2],
    small_blind: f64,
    big_blind: f64,
    ante: f64,
    stack_value: StackValue,
    outcomes: Outcomes,
}

impl HeadsUpGame {
    /// Builds a game from the two stacks, the blinds, the ante and the value
    /// function. The first stack belongs to the first player, who posts the
    /// small blind. An ante of 0 means no ante.
    ///
    /// # Errors
    ///
    /// Returns a [`HeadsUpError`] if a stack is not finite and positive, if
    /// the blinds or the ante are invalid, if a stack does not cover the big
    /// blind plus the ante, if the tournament of an ICM value function is
    /// invalid, or if the value of an outcome is not finite.
    pub fn new(
        stacks: [f64; 2],
        small_blind: f64,
        big_blind: f64,
        ante: f64,
        stack_value: StackValue,
    ) -> Result<HeadsUpGame, HeadsUpError> {
        if let Some(player) = stacks
            .iter()
            .position(|stack| !(stack.is_finite() && *stack > 0.0))
        {
            return Err(HeadsUpError::InvalidStack(player));
        }
        let blinds_valid = small_blind.is_finite()
            && big_blind.is_finite()
            && small_blind >= 0.0
            && big_blind > 0.0
            && small_blind <= big_blind;
        if !blinds_valid {
            return Err(HeadsUpError::InvalidBlinds);
        }
        if !(ante.is_finite() && ante >= 0.0) {
            return Err(HeadsUpError::InvalidAnte);
        }
        if let Some(player) = stacks.iter().position(|&stack| stack < big_blind + ante) {
            return Err(HeadsUpError::StackTooSmall(player));
        }

        let [first, second] = stacks;
        let effective = first.min(second);
        let small = small_blind + ante;
        let big = big_blind + ante;
        let outcomes = Outcomes {
            fold: stack_value.values([first - small, second + small])?,
            steal: stack_value.values([first + big, second - big])?,
            win: stack_value.values([first + effective, second - effective])?,
            tie: stack_value.values(stacks)?,
            lose: stack_value.values([first - effective, second + effective])?,
        };
        Ok(HeadsUpGame {
            stacks,
            small_blind,
            big_blind,
            ante,
            stack_value,
            outcomes,
        })
    }

    /// Returns the stacks of the two players before the blinds and antes.
    #[must_use]
    pub const fn stacks(&self) -> [f64; 2] {
        self.stacks
    }

    /// Returns the small blind, which the first player posts.
    #[must_use]
    pub const fn small_blind(&self) -> f64 {
        self.small_blind
    }

    /// Returns the big blind, which the second player posts.
    #[must_use]
    pub const fn big_blind(&self) -> f64 {
        self.big_blind
    }

    /// Returns the ante that each player posts.
    #[must_use]
    pub const fn ante(&self) -> f64 {
        self.ante
    }

    /// Returns the value function.
    #[must_use]
    pub const fn stack_value(&self) -> &StackValue {
        &self.stack_value
    }

    /// Returns the value of the blinds and antes.
    ///
    /// For each player it is the difference in value between winning the
    /// blinds and antes without a showdown and giving them up. The result is
    /// the mean over the two players. With [`StackValue::Chips`] it is the
    /// small blind plus the big blind plus two antes.
    ///
    /// [`SolveOptions`] states its target as a fraction of this value.
    #[must_use]
    pub fn pot_value(&self) -> f64 {
        let Outcomes { fold, steal, .. } = self.outcomes;
        f64::midpoint(steal[0] - fold[0], fold[1] - steal[1])
    }

    /// Returns the values and the best response gains of a strategy.
    #[must_use]
    pub fn evaluate(&self, strategy: &HeadsUpStrategy) -> HeadsUpEvaluation {
        Model::new(self).evaluate(&strategy.all_in, &strategy.call)
    }

    /// Solves the game.
    ///
    /// # Algorithm
    ///
    /// The solver runs Discounted CFR on the two vectors of 169 frequencies.
    /// In each iteration the first player and then the second player is
    /// updated. An update computes, for every hand class, the gain of the
    /// aggressive action (all-in or call) over folding against the other
    /// player's current strategy, weighted by the probability of the hand
    /// pairs. It adds the regret of both actions to the accumulated regrets
    /// and the current strategy to the sums of the average strategy. The
    /// current strategy plays each action in proportion to its positive
    /// accumulated regret. After each iteration the accumulated values are
    /// discounted as the [`Discount`] of the options says. One iteration is
    /// two passes over the 169 by 169 table of class pairs.
    ///
    /// The result is the average strategy. With [`StackValue::Chips`] the
    /// game is constant-sum and the average strategy converges to a Nash
    /// equilibrium. With [`StackValue::Icm`] the game is not constant-sum
    /// and convergence is not guaranteed. The [`HeadsUpEvaluation`] of the
    /// result states how far it is from an equilibrium in either case.
    ///
    /// # Stopping rule
    ///
    /// Every 10 iterations the solver computes the exploitability of the
    /// average strategy with an exact best response. It stops when the
    /// exploitability is at most the target of the options times
    /// [`HeadsUpGame::pot_value`], or when the iteration limit is reached.
    /// The result states the number of iterations and whether the target
    /// was reached.
    ///
    /// The solver uses no clock and no randomness. The same game and options
    /// always give the same result.
    #[must_use]
    pub fn solve(&self, options: &SolveOptions) -> HeadsUpSolution {
        let model = Model::new(self);
        let target = options.target * self.pot_value();
        let mut solver = Solver::new(&model, options.discount);
        loop {
            let strategy = solver.average();
            let evaluation = model.evaluate(&strategy.all_in, &strategy.call);
            let converged = evaluation.exploitability() <= target;
            if converged || solver.iterations >= options.max_iterations {
                return HeadsUpSolution {
                    strategy,
                    evaluation,
                    iterations: solver.iterations,
                    converged,
                };
            }
            let left = options.max_iterations - solver.iterations;
            for _ in 0..CHECK_EVERY.min(left) {
                solver.iterate();
            }
        }
    }
}

/// The options of [`HeadsUpGame::solve`].
///
/// # Examples
///
/// ```
/// use reisko_cfr::Discount;
/// use reisko_pushfold::SolveOptions;
///
/// let options = SolveOptions::new();
/// assert_eq!(options.target(), 1e-6);
/// assert_eq!(options.max_iterations(), 10_000);
/// assert_eq!(options.discount(), Discount::dcfr());
///
/// let quick = SolveOptions::new().with_target(1e-3).with_max_iterations(500);
/// assert_eq!(quick.max_iterations(), 500);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveOptions {
    target: f64,
    max_iterations: u64,
    discount: Discount,
}

impl SolveOptions {
    /// Returns the default options: a target of one millionth of the value
    /// of the blinds and antes, at most 10,000 iterations, and Discounted
    /// CFR with the parameters of [`Discount::dcfr`].
    #[must_use]
    pub const fn new() -> SolveOptions {
        SolveOptions {
            target: 1e-6,
            max_iterations: 10_000,
            discount: Discount::dcfr(),
        }
    }

    /// Sets the target exploitability as a fraction of
    /// [`HeadsUpGame::pot_value`].
    ///
    /// A target of 0 is reached only by an exact equilibrium. A target that
    /// is negative or not a number is never reached, so the solver runs to
    /// the iteration limit.
    #[must_use]
    pub const fn with_target(mut self, target: f64) -> SolveOptions {
        self.target = target;
        self
    }

    /// Sets the largest number of iterations. With 0 the result is the
    /// strategy that plays every action half of the time.
    #[must_use]
    pub const fn with_max_iterations(mut self, max_iterations: u64) -> SolveOptions {
        self.max_iterations = max_iterations;
        self
    }

    /// Sets the discounting scheme of the regret minimization.
    #[must_use]
    pub const fn with_discount(mut self, discount: Discount) -> SolveOptions {
        self.discount = discount;
        self
    }

    /// Returns the target exploitability as a fraction of the value of the
    /// blinds and antes.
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

/// The default is [`SolveOptions::new`].
impl Default for SolveOptions {
    fn default() -> SolveOptions {
        SolveOptions::new()
    }
}

/// A strategy for both players of a heads-up push/fold game.
///
/// It holds, for each hand class, how often the first player moves all-in
/// and how often the second player calls an all-in. The rest of the time the
/// player folds. Lists of frequencies are in the order of
/// [`HandClass::all`].
///
/// # Examples
///
/// ```
/// use reisko_pushfold::HeadsUpStrategy;
/// use reisko_ranges::HandClass;
///
/// // The first player always moves all-in and the second player never calls.
/// let strategy = HeadsUpStrategy::new(&[1.0; 169], &[0.0; 169])?;
/// let aces: HandClass = "AA".parse()?;
/// assert_eq!(strategy.all_in(aces), 1.0);
/// assert_eq!(strategy.call(aces), 0.0);
/// assert_eq!(strategy.all_in_range().len(), 1_326);
/// assert!(strategy.call_range().is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsUpStrategy {
    all_in: Vec<f64>,
    call: Vec<f64>,
}

impl HeadsUpStrategy {
    /// Builds a strategy from the all-in frequencies of the first player and
    /// the calling frequencies of the second player, each in the order of
    /// [`HandClass::all`].
    ///
    /// # Errors
    ///
    /// Returns [`HeadsUpError::StrategyLength`] if a list does not have 169
    /// entries, and [`HeadsUpError::InvalidFrequency`] if an entry is not a
    /// number from 0 to 1.
    pub fn new(all_in: &[f64], call: &[f64]) -> Result<HeadsUpStrategy, HeadsUpError> {
        for frequencies in [all_in, call] {
            if frequencies.len() != CLASSES {
                return Err(HeadsUpError::StrategyLength(frequencies.len()));
            }
            if !frequencies
                .iter()
                .all(|frequency| (0.0..=1.0).contains(frequency))
            {
                return Err(HeadsUpError::InvalidFrequency);
            }
        }
        Ok(HeadsUpStrategy {
            all_in: all_in.to_vec(),
            call: call.to_vec(),
        })
    }

    /// Returns how often the first player moves all-in with a hand class,
    /// from 0 to 1.
    #[must_use]
    pub fn all_in(&self, hand: HandClass) -> f64 {
        self.all_in[index(hand)]
    }

    /// Returns how often the second player calls an all-in with a hand
    /// class, from 0 to 1.
    #[must_use]
    pub fn call(&self, hand: HandClass) -> f64 {
        self.call[index(hand)]
    }

    /// Returns the all-in frequencies of the first player for all classes,
    /// in the order of [`HandClass::all`].
    #[must_use]
    pub fn all_in_frequencies(&self) -> &[f64] {
        &self.all_in
    }

    /// Returns the calling frequencies of the second player for all classes,
    /// in the order of [`HandClass::all`].
    #[must_use]
    pub fn call_frequencies(&self) -> &[f64] {
        &self.call
    }

    /// Returns the hands that the first player moves all-in with as a range.
    /// The weight of a hand is the frequency of its class.
    #[must_use]
    pub fn all_in_range(&self) -> HandRange {
        range(&self.all_in)
    }

    /// Returns the hands that the second player calls with as a range. The
    /// weight of a hand is the frequency of its class.
    #[must_use]
    pub fn call_range(&self) -> HandRange {
        range(&self.call)
    }
}

/// The values of a strategy and what each player could gain by deviating.
///
/// All numbers are in the unit of the [`StackValue`] of the game: chips, or
/// the unit of the payouts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadsUpEvaluation {
    values: [f64; 2],
    gains: [f64; 2],
}

impl HeadsUpEvaluation {
    /// Returns the expected value of each player's final stack when both
    /// follow the strategy.
    ///
    /// With [`StackValue::Chips`] this is the expected final stack, and the
    /// two values sum to the chips in play. Subtract the starting stack to
    /// get the expected profit of the hand.
    #[must_use]
    pub const fn values(&self) -> [f64; 2] {
        self.values
    }

    /// Returns the value that each player gets by switching to a best
    /// response while the other player keeps the strategy.
    ///
    /// The best response is exact within the game of 169 hand classes: each
    /// class takes the better of its two actions against the other player's
    /// frequencies.
    #[must_use]
    pub fn best_response_values(&self) -> [f64; 2] {
        [
            self.values[0] + self.gains[0],
            self.values[1] + self.gains[1],
        ]
    }

    /// Returns what each player gains by switching to a best response. A
    /// gain is never negative.
    #[must_use]
    pub const fn best_response_gains(&self) -> [f64; 2] {
        self.gains
    }

    /// Returns the exploitability of the strategy: the mean of the two best
    /// response gains.
    ///
    /// It is zero exactly when the strategy is a Nash equilibrium. In a
    /// constant-sum game, such as with [`StackValue::Chips`], it is the
    /// usual exploitability: the expected loss per hand against a best
    /// response, averaged over the two seats. With [`StackValue::Icm`] the
    /// game is not constant-sum. The number is then only the mean of the two
    /// gains, and [`HeadsUpEvaluation::best_response_gains`] is the more
    /// useful report.
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        f64::midpoint(self.gains[0], self.gains[1])
    }
}

/// The result of [`HeadsUpGame::solve`].
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsUpSolution {
    strategy: HeadsUpStrategy,
    evaluation: HeadsUpEvaluation,
    iterations: u64,
    converged: bool,
}

impl HeadsUpSolution {
    /// Returns the strategy: the frequencies of moving all-in and of
    /// calling for each hand class.
    #[must_use]
    pub const fn strategy(&self) -> &HeadsUpStrategy {
        &self.strategy
    }

    /// Returns the values of the strategy, the best response gains and the
    /// exploitability.
    #[must_use]
    pub const fn evaluation(&self) -> &HeadsUpEvaluation {
        &self.evaluation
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
}

/// Returns the index of a class: its position in `HandClass::all()`.
fn index(class: HandClass) -> usize {
    usize::from(class.row()) * 13 + usize::from(class.col())
}

/// Returns the range in which every hand has the frequency of its class.
fn range(frequencies: &[f64]) -> HandRange {
    let entries = HandClass::all()
        .into_iter()
        .zip(frequencies)
        .flat_map(|(class, &frequency)| {
            class
                .combos()
                .into_iter()
                .map(move |combo| (combo, frequency))
        });
    // The frequencies are from 0 to 1 and the hands are valid, so the range
    // can always be built.
    HandRange::from_weights(entries).unwrap_or_else(|_| HandRange::empty())
}

/// Returns the sum of the products of two lists.
///
/// Four partial sums keep the additions independent of each other, which is
/// faster than one running sum. The order of the additions is fixed, so the
/// result is the same on every run.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sums = [0.0; 4];
    let (a_chunks, a_rest) = a.as_chunks::<4>();
    let (b_chunks, b_rest) = b.as_chunks::<4>();
    for (x, y) in a_chunks.iter().zip(b_chunks) {
        sums[0] += x[0] * y[0];
        sums[1] += x[1] * y[1];
        sums[2] += x[2] * y[2];
        sums[3] += x[3] * y[3];
    }
    let rest: f64 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    (sums[0] + sums[1]) + (sums[2] + sums[3]) + rest
}

/// The game as the solver sees it: what each class gains by its aggressive
/// action over folding, for every class of the other player.
struct Model {
    outcomes: Outcomes,
    /// The probability that a player holds each class.
    prior: Vec<f64>,
    /// For the first player's class `a` and the second player's class `b`,
    /// at `a * 169 + b`: the probability of the pair times the first
    /// player's gain from a called all-in over an all-in that wins the
    /// blinds.
    called: Vec<f64>,
    /// For the second player's class `b` and the first player's class `a`,
    /// at `b * 169 + a`: the probability of the pair times the second
    /// player's gain from calling over folding.
    call: Vec<f64>,
}

impl Model {
    fn new(game: &HeadsUpGame) -> Model {
        let outcomes = game.outcomes;
        let classes = HandClass::all();
        let mut prior = vec![0.0; CLASSES];
        let mut called = vec![0.0; CLASSES * CLASSES];
        let mut call = vec![0.0; CLASSES * CLASSES];
        for (a, &hand) in classes.iter().enumerate() {
            for (b, &opponent) in classes.iter().enumerate() {
                let probability = f64::from(hand_pairs(hand, opponent)) / DEALS;
                let tie = preflop_tie(hand, opponent);
                let win = preflop_equity(hand, opponent) - tie / 2.0;
                let lose = 1.0 - win - tie;
                let showdown = |player: usize| {
                    win * outcomes.win[player]
                        + tie * outcomes.tie[player]
                        + lose * outcomes.lose[player]
                };
                prior[a] += probability;
                called[a * CLASSES + b] = probability * (showdown(0) - outcomes.steal[0]);
                call[b * CLASSES + a] = probability * (showdown(1) - outcomes.steal[1]);
            }
        }
        Model {
            outcomes,
            prior,
            called,
            call,
        }
    }

    /// Returns, for each class of the first player, the value of moving
    /// all-in less the value of folding against the calling frequencies.
    /// Both values are weighted by the probability of the class.
    fn all_in_gains(&self, call: &[f64]) -> Vec<f64> {
        let steal = self.outcomes.steal[0] - self.outcomes.fold[0];
        let (rows, _) = self.called.as_chunks::<CLASSES>();
        rows.iter()
            .zip(&self.prior)
            .map(|(row, prior)| prior * steal + dot(row, call))
            .collect()
    }

    /// Returns, for each class of the second player, the value of calling
    /// less the value of folding against the all-in frequencies. Both values
    /// are weighted by the probability that the class faces an all-in.
    fn call_gains(&self, all_in: &[f64]) -> Vec<f64> {
        let (rows, _) = self.call.as_chunks::<CLASSES>();
        rows.iter().map(|row| dot(row, all_in)).collect()
    }

    /// Returns the values and the best response gains of a strategy.
    fn evaluate(&self, all_in: &[f64], call: &[f64]) -> HeadsUpEvaluation {
        let Outcomes { fold, steal, .. } = self.outcomes;
        let mut values = [0.0; 2];
        let mut gains = [0.0; 2];
        // The first player folds or wins the blinds, plus the gain of the
        // all-ins that are called.
        for ((gain, frequency), prior) in
            self.all_in_gains(call).iter().zip(all_in).zip(&self.prior)
        {
            values[0] += prior * fold[0] + frequency * gain;
            values[1] += prior * ((1.0 - frequency) * fold[1] + frequency * steal[1]);
            gains[0] += deviation_gain(*gain, *frequency);
        }
        for (gain, frequency) in self.call_gains(all_in).iter().zip(call) {
            values[1] += frequency * gain;
            gains[1] += deviation_gain(*gain, *frequency);
        }
        HeadsUpEvaluation { values, gains }
    }
}

/// Returns what a class gains by always taking the better action, when the
/// aggressive action is worth `gain` more than folding and is taken with the
/// given frequency. The result is never negative.
fn deviation_gain(gain: f64, frequency: f64) -> f64 {
    if gain > 0.0 {
        (1.0 - frequency) * gain
    } else {
        frequency * -gain
    }
}

/// The accumulated regrets and strategy sums of one player.
struct Regrets {
    /// The accumulated regret of the aggressive action per class.
    act: Vec<f64>,
    /// The accumulated regret of folding per class.
    fold: Vec<f64>,
    /// The sum of the frequencies of the aggressive action per class.
    act_sum: Vec<f64>,
    /// The sum of the frequencies of folding per class.
    fold_sum: Vec<f64>,
    /// The current frequency of the aggressive action per class.
    current: Vec<f64>,
}

impl Regrets {
    fn new() -> Regrets {
        Regrets {
            act: vec![0.0; CLASSES],
            fold: vec![0.0; CLASSES],
            act_sum: vec![0.0; CLASSES],
            fold_sum: vec![0.0; CLASSES],
            current: vec![0.5; CLASSES],
        }
    }

    /// Adds the regrets of an iteration, given the gain of the aggressive
    /// action over folding per class, and adds the current strategy to the
    /// sums. Then sets the current strategy from the new regrets.
    fn update(&mut self, gains: &[f64]) {
        for (class, gain) in gains.iter().enumerate() {
            let frequency = self.current[class];
            self.act[class] += (1.0 - frequency) * gain;
            self.fold[class] -= frequency * gain;
            self.act_sum[class] += frequency;
            self.fold_sum[class] += 1.0 - frequency;
        }
        self.match_regrets();
    }

    /// Discounts the regrets and the sums after an iteration. Then sets the
    /// current strategy from the discounted regrets.
    fn discount(&mut self, factors: DiscountFactors) {
        for regret in self.act.iter_mut().chain(&mut self.fold) {
            *regret *= if *regret > 0.0 {
                factors.positive
            } else {
                factors.negative
            };
        }
        for sum in self.act_sum.iter_mut().chain(&mut self.fold_sum) {
            *sum *= factors.strategy;
        }
        self.match_regrets();
    }

    /// Regret matching: each action is played in proportion to its positive
    /// accumulated regret, or both equally if neither regret is positive.
    fn match_regrets(&mut self) {
        for ((current, act), fold) in self.current.iter_mut().zip(&self.act).zip(&self.fold) {
            let (act, fold) = (act.max(0.0), fold.max(0.0));
            *current = if act + fold > 0.0 {
                act / (act + fold)
            } else {
                0.5
            };
        }
    }

    /// Returns the average frequency of the aggressive action per class.
    /// Before the first iteration it is one half.
    fn average(&self) -> Vec<f64> {
        self.act_sum
            .iter()
            .zip(&self.fold_sum)
            .map(|(act, fold)| {
                if act + fold > 0.0 {
                    act / (act + fold)
                } else {
                    0.5
                }
            })
            .collect()
    }
}

/// Discounted CFR on the two vectors of frequencies.
struct Solver<'a> {
    model: &'a Model,
    discount: Discount,
    players: [Regrets; 2],
    iterations: u64,
    /// The number of iterations as a float, for the discount formulas.
    time: f64,
}

impl<'a> Solver<'a> {
    fn new(model: &'a Model, discount: Discount) -> Solver<'a> {
        Solver {
            model,
            discount,
            players: [Regrets::new(), Regrets::new()],
            iterations: 0,
            time: 0.0,
        }
    }

    /// Runs one iteration: the first player is updated against the second
    /// player's current strategy, then the second player against the first
    /// player's new strategy, then both are discounted.
    fn iterate(&mut self) {
        self.iterations += 1;
        self.time += 1.0;
        let [first, second] = &mut self.players;
        first.update(&self.model.all_in_gains(&second.current));
        second.update(&self.model.call_gains(&first.current));
        let factors = self.discount.factors(self.time);
        first.discount(factors);
        second.discount(factors);
    }

    /// Returns the average strategy.
    fn average(&self) -> HeadsUpStrategy {
        HeadsUpStrategy {
            all_in: self.players[0].average(),
            call: self.players[1].average(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chips(stacks: [f64; 2], small_blind: f64, big_blind: f64, ante: f64) -> HeadsUpGame {
        HeadsUpGame::new(stacks, small_blind, big_blind, ante, StackValue::Chips).unwrap()
    }

    fn error(stacks: [f64; 2], small_blind: f64, big_blind: f64, ante: f64) -> HeadsUpError {
        HeadsUpGame::new(stacks, small_blind, big_blind, ante, StackValue::Chips).unwrap_err()
    }

    #[test]
    fn a_game_keeps_its_input() {
        let game = chips([20.0, 8.0], 0.5, 1.0, 0.25);
        assert_eq!(game.stacks(), [20.0, 8.0]);
        assert_eq!(game.small_blind().to_bits(), 0.5_f64.to_bits());
        assert_eq!(game.big_blind().to_bits(), 1.0_f64.to_bits());
        assert_eq!(game.ante().to_bits(), 0.25_f64.to_bits());
        assert_eq!(*game.stack_value(), StackValue::Chips);
        assert_eq!(StackValue::default(), StackValue::Chips);
    }

    #[test]
    fn outcomes_follow_the_rules() {
        // Stacks 20 and 8, blinds 0.5 and 1, ante 0.25. The effective stack
        // is 8.
        let outcomes = chips([20.0, 8.0], 0.5, 1.0, 0.25).outcomes;
        assert_eq!(outcomes.fold, [19.25, 8.75]);
        assert_eq!(outcomes.steal, [21.25, 6.75]);
        assert_eq!(outcomes.win, [28.0, 0.0]);
        assert_eq!(outcomes.tie, [20.0, 8.0]);
        assert_eq!(outcomes.lose, [12.0, 16.0]);

        // With the shorter stack in the first seat.
        let outcomes = chips([8.0, 20.0], 0.5, 1.0, 0.0).outcomes;
        assert_eq!(outcomes.win, [16.0, 12.0]);
        assert_eq!(outcomes.lose, [0.0, 28.0]);
    }

    #[test]
    fn invalid_stacks_are_rejected() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                error([bad, 10.0], 0.5, 1.0, 0.0),
                HeadsUpError::InvalidStack(0)
            );
            assert_eq!(
                error([10.0, bad], 0.5, 1.0, 0.0),
                HeadsUpError::InvalidStack(1)
            );
        }
    }

    #[test]
    fn invalid_blinds_and_antes_are_rejected() {
        for (small_blind, big_blind) in [
            (-0.5, 1.0),
            (0.5, 0.0),
            (0.5, -1.0),
            (1.5, 1.0),
            (f64::NAN, 1.0),
            (0.5, f64::NAN),
            (0.5, f64::INFINITY),
        ] {
            assert_eq!(
                error([10.0, 10.0], small_blind, big_blind, 0.0),
                HeadsUpError::InvalidBlinds,
                "{small_blind} {big_blind}"
            );
        }
        for ante in [-0.1, f64::NAN, f64::INFINITY] {
            assert_eq!(
                error([10.0, 10.0], 0.5, 1.0, ante),
                HeadsUpError::InvalidAnte
            );
        }
        // The small blind may be 0 or equal to the big blind.
        assert!(HeadsUpGame::new([10.0, 10.0], 0.0, 1.0, 0.0, StackValue::Chips).is_ok());
        assert!(HeadsUpGame::new([10.0, 10.0], 1.0, 1.0, 0.0, StackValue::Chips).is_ok());
    }

    #[test]
    fn a_stack_must_cover_the_big_blind_and_the_ante() {
        assert_eq!(
            error([1.2, 10.0], 0.5, 1.0, 0.25),
            HeadsUpError::StackTooSmall(0)
        );
        assert_eq!(
            error([10.0, 0.9], 0.5, 1.0, 0.0),
            HeadsUpError::StackTooSmall(1)
        );
        // A stack of exactly the big blind plus the ante is allowed.
        assert!(HeadsUpGame::new([1.25, 1.25], 0.5, 1.0, 0.25, StackValue::Chips).is_ok());
    }

    #[test]
    fn an_invalid_tournament_is_rejected() {
        let tournament = |other_stacks: Vec<f64>, payouts: Vec<f64>| {
            let stack_value = StackValue::Icm {
                other_stacks,
                payouts,
            };
            HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, stack_value)
        };
        // The two players of the hand are players 0 and 1 of the tournament.
        assert_eq!(
            tournament(vec![5.0, -1.0], vec![1.0]),
            Err(HeadsUpError::Icm(IcmError::InvalidStack(3)))
        );
        assert_eq!(
            tournament(vec![5.0], vec![3.0, f64::NAN]),
            Err(HeadsUpError::Icm(IcmError::InvalidPayout(1)))
        );
        assert_eq!(
            tournament(vec![1.0; 8], vec![1.0]),
            Err(HeadsUpError::Icm(IcmError::PlayerCount(10)))
        );
        assert!(tournament(vec![1.0; 7], vec![1.0]).is_ok());
        assert!(tournament(vec![0.0], vec![]).is_ok());
    }

    #[test]
    fn values_that_are_not_finite_are_rejected() {
        // The winner's stack is twice the largest float.
        assert_eq!(
            error([f64::MAX, f64::MAX], 0.5, 1.0, 0.0),
            HeadsUpError::NonFiniteValue
        );
    }

    #[test]
    fn errors_have_messages() {
        assert_eq!(
            HeadsUpError::InvalidStack(1).to_string(),
            "the stack of player 1 is not a finite, positive number"
        );
        assert_eq!(
            HeadsUpError::StackTooSmall(0).to_string(),
            "the stack of player 0 does not cover the big blind and the ante"
        );
        assert_eq!(
            HeadsUpError::Icm(IcmError::NoChips).to_string(),
            "the tournament is invalid: no player has chips"
        );
        assert_eq!(
            HeadsUpError::StrategyLength(13).to_string(),
            "a strategy needs 169 frequencies per player, got 13"
        );
        for error in [
            HeadsUpError::InvalidBlinds,
            HeadsUpError::InvalidAnte,
            HeadsUpError::NonFiniteValue,
            HeadsUpError::InvalidFrequency,
        ] {
            assert_ne!(error.to_string(), "");
        }
    }

    #[test]
    fn invalid_strategies_are_rejected() {
        let valid = [0.5; CLASSES];
        assert!(HeadsUpStrategy::new(&valid, &valid).is_ok());
        assert_eq!(
            HeadsUpStrategy::new(&valid[..168], &valid),
            Err(HeadsUpError::StrategyLength(168))
        );
        assert_eq!(
            HeadsUpStrategy::new(&valid, &[]),
            Err(HeadsUpError::StrategyLength(0))
        );
        for bad in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
            let mut frequencies = valid;
            frequencies[100] = bad;
            assert_eq!(
                HeadsUpStrategy::new(&frequencies, &valid),
                Err(HeadsUpError::InvalidFrequency)
            );
            assert_eq!(
                HeadsUpStrategy::new(&valid, &frequencies),
                Err(HeadsUpError::InvalidFrequency)
            );
        }
    }

    #[test]
    fn a_strategy_is_read_by_class_and_as_ranges() {
        let classes = HandClass::all();
        let aces = classes[0];
        let ace_king_suited = classes[1];
        let ace_king_offsuit = classes[13];
        assert_eq!(aces.to_string(), "AA");
        assert_eq!(ace_king_suited.to_string(), "AKs");
        assert_eq!(ace_king_offsuit.to_string(), "AKo");

        let mut all_in = [0.0; CLASSES];
        all_in[0] = 1.0;
        all_in[1] = 0.5;
        let mut call = [0.0; CLASSES];
        call[13] = 0.25;
        let strategy = HeadsUpStrategy::new(&all_in, &call).unwrap();

        assert_eq!(strategy.all_in(aces).to_bits(), 1.0_f64.to_bits());
        assert_eq!(
            strategy.all_in(ace_king_suited).to_bits(),
            0.5_f64.to_bits()
        );
        assert_eq!(
            strategy.call(ace_king_offsuit).to_bits(),
            0.25_f64.to_bits()
        );
        assert_eq!(strategy.call(aces).to_bits(), 0.0_f64.to_bits());

        // Six pairs of aces at full weight and four suited hands at half
        // weight. Twelve offsuit hands at a quarter.
        let range = strategy.all_in_range();
        assert_eq!(range.len(), 10);
        assert_eq!(range.total_weight().to_bits(), 8.0_f64.to_bits());
        assert_eq!(range.to_string(), "AA, AKs:0.5");
        assert_eq!(strategy.call_range().len(), 12);
        assert_eq!(
            strategy.call_range().total_weight().to_bits(),
            3.0_f64.to_bits()
        );
    }

    #[test]
    fn the_classes_have_their_share_of_the_hands() {
        let model = Model::new(&chips([10.0, 10.0], 0.5, 1.0, 0.0));
        let mut total = 0.0;
        for (class, prior) in HandClass::all().into_iter().zip(&model.prior) {
            // 6, 4 or 12 of the 1,326 hands.
            let hands = match class.combo_count() {
                6 => 6.0,
                4 => 4.0,
                _ => 12.0,
            };
            assert!((prior - hands / 1_326.0).abs() < 1e-15, "{class}");
            total += prior;
        }
        assert!((total - 1.0).abs() < 1e-12);
    }

    #[test]
    fn the_sum_of_products_matches_a_running_sum() {
        let a: Vec<f64> = (0..CLASSES)
            .map(|i| f64::from(u8::try_from(i).unwrap()))
            .collect();
        let b: Vec<f64> = a.iter().map(|x| 1.0 / (1.0 + x)).collect();
        let expected: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        assert!((dot(&a, &b) - expected).abs() < 1e-9);
        // The integers 0 to 168 with themselves: 168 * 169 * 337 / 6.
        assert_eq!(dot(&a, &a).to_bits(), 1_594_684.0_f64.to_bits());
        assert_eq!(dot(&[], &[]).to_bits(), 0.0_f64.to_bits());
        assert_eq!(
            dot(&[2.0, 3.0, 4.0], &[5.0, 6.0, 7.0]).to_bits(),
            56.0_f64.to_bits()
        );
    }

    #[test]
    fn regret_matching_follows_the_positive_regrets() {
        let mut regrets = Regrets::new();
        // A gain of 2 for the aggressive action at one half: the regret of
        // acting is 1 and the regret of folding is -1.
        let mut gains = vec![0.0; CLASSES];
        gains[0] = 2.0;
        gains[1] = -4.0;
        regrets.update(&gains);
        assert_eq!((regrets.act[0], regrets.fold[0]), (1.0, -1.0));
        assert_eq!((regrets.act[1], regrets.fold[1]), (-2.0, 2.0));
        assert_eq!(regrets.current[..3], [1.0, 0.0, 0.5]);
        assert_eq!(regrets.average()[..3], [0.5, 0.5, 0.5]);

        // Discounted CFR after the first iteration halves all three sums.
        regrets.discount(Discount::dcfr().factors(1.0));
        assert_eq!((regrets.act[0], regrets.fold[0]), (0.5, -0.5));
        assert_eq!((regrets.act_sum[0], regrets.fold_sum[0]), (0.125, 0.125));
        assert_eq!(regrets.current[..3], [1.0, 0.0, 0.5]);

        // The next strategies enter the average.
        regrets.update(&vec![0.0; CLASSES]);
        assert_eq!(regrets.average()[..2], [0.9, 0.1]);
    }

    #[test]
    fn options_have_documented_defaults() {
        let options = SolveOptions::default();
        assert_eq!(options, SolveOptions::new());
        assert_eq!(options.target().to_bits(), 1e-6_f64.to_bits());
        assert_eq!(options.max_iterations(), 10_000);
        assert_eq!(options.discount(), Discount::dcfr());

        let changed = options
            .with_target(0.5)
            .with_max_iterations(7)
            .with_discount(Discount::cfr_plus());
        assert_eq!(changed.target().to_bits(), 0.5_f64.to_bits());
        assert_eq!(changed.max_iterations(), 7);
        assert_eq!(changed.discount(), Discount::cfr_plus());
    }

    #[test]
    fn other_discounting_schemes_solve_the_game_too() {
        let game = chips([8.0, 8.0], 0.5, 1.0, 0.0);
        for discount in [Discount::cfr_plus(), Discount::cfr()] {
            let options = SolveOptions::new()
                .with_target(1e-3)
                .with_discount(discount);
            let solution = game.solve(&options);
            assert!(solution.converged(), "{discount:?}");
        }
    }
}
