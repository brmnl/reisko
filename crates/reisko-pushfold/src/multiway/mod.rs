//! The push/fold game for two to nine players and its solver.

mod deals;
mod settle;

use std::cell::RefCell;
use std::collections::HashMap;

use reisko_cfr::Discount;
use reisko_ranges::{HandClass, HandRange};

pub use self::deals::Deals;
use self::deals::{RANK_BITS, rank_of};
use self::settle::settle;
use crate::equity_table::class_index;
use crate::heads_up::range;
use crate::regrets::{Regrets, deviation_gain};
use crate::value::ValueError;
use crate::{IcmError, MAX_PLAYERS, StackValue, preflop_equity, preflop_tie};

/// The number of hand classes.
const CLASSES: usize = HandClass::COUNT;

/// The solver measures the gains from deviating after this many iterations.
const CHECK_EVERY: u64 = 10;

/// One value per seat. Seats beyond the number of players are unused.
type Values = [f64; MAX_PLAYERS];

/// The error returned when a push/fold game for several players, or a
/// strategy for it, is invalid.
///
/// Seats are identified by their index in the order in which they act,
/// starting at 0.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MultiwayError {
    /// The number of seats is not between 2 and [`MAX_PLAYERS`].
    #[error("a push/fold game needs 2 to {MAX_PLAYERS} seats, got {0}")]
    PlayerCount(usize),
    /// A stack is not a finite, positive number.
    #[error("the stack of seat {0} is not a finite, positive number")]
    InvalidStack(usize),
    /// A blind is negative or not finite, the big blind is 0, or the small
    /// blind is larger than the big blind.
    #[error("the blinds need 0 <= small blind <= big blind and a positive big blind")]
    InvalidBlinds,
    /// The ante is negative or not a finite number.
    #[error("the ante is negative or not finite")]
    InvalidAnte,
    /// A stack is smaller than the big blind plus the ante.
    #[error("the stack of seat {0} does not cover the big blind and the ante")]
    StackTooSmall(usize),
    /// The tournament of an ICM value function is invalid. The seats of the
    /// game are the first players of the ICM calculation, followed by the
    /// other players.
    #[error("the tournament is invalid: {0}")]
    Icm(#[from] IcmError),
    /// The value of an outcome is not a finite number, because the stacks
    /// are too large.
    #[error("the value of an outcome is not finite")]
    NonFiniteValue,
    /// A seat has no decision after the given all-ins: the seat does not
    /// exist, a seat named as all-in does not act before it, or the last
    /// seat is asked for a decision after everyone folded.
    #[error("seat {0} has no decision after these all-ins")]
    UnknownDecision(usize),
    /// A list of frequencies does not have one entry per hand class.
    #[error("a decision needs {CLASSES} frequencies, got {0}")]
    StrategyLength(usize),
    /// A frequency of a strategy is not a number from 0 to 1.
    #[error("a frequency is not a number from 0 to 1")]
    InvalidFrequency,
    /// A strategy is for a different number of seats than the game.
    #[error("the strategy is for {found} seats, but the game has {expected}")]
    StrategyMismatch {
        /// The number of seats of the game.
        expected: usize,
        /// The number of seats of the strategy.
        found: usize,
    },
}

impl From<ValueError> for MultiwayError {
    fn from(error: ValueError) -> MultiwayError {
        match error {
            ValueError::Icm(error) => MultiwayError::Icm(error),
            ValueError::NonFinite => MultiwayError::NonFiniteValue,
        }
    }
}

/// A push/fold game for two to nine players.
///
/// # Rules
///
/// The seats act once each, in order. The last two seats are the small blind
/// and the big blind. With two seats the first seat is the small blind. Every
/// seat posts the ante, and a stack is the number of chips before blinds and
/// antes are posted.
///
/// - A seat with no all-in before it moves all-in or folds.
/// - A seat with an all-in before it calls all-in or folds.
/// - If every seat before the big blind folds, the big blind wins the pot
///   without a decision.
///
/// A fold loses the blind and the ante. A seat that is all-in commits its
/// whole stack. With unequal stacks the pot is cut into a main pot and side
/// pots: a seat can win from every other seat at most what it committed
/// itself, and chips that no other seat could call go back to their owner.
/// Each pot goes to the best hand among the seats that paid into it, in
/// equal parts if hands tie.
///
/// Each stack must cover the big blind plus the ante. A shorter stack would
/// be all-in by posting, which these rules do not describe. Such a game is
/// rejected.
///
/// # Sampled deals
///
/// The game is too large to list every combination of hands for three or
/// more players. [`MultiwayGame::solve`] and [`MultiwayGame::evaluate`]
/// therefore work on a sample of deals: hole cards for every seat and a
/// board, drawn with a seeded generator. The sampled deals, each equally
/// likely, replace the deck. See [`MultiwayOptions`] for the size of the
/// sample and the seed.
///
/// A showdown of three or more seats is decided by the board of the deal. A
/// showdown of two seats uses the exact values of [`preflop_equity`] and
/// [`preflop_tie`] for the two hand classes instead of the board, which
/// takes the luck of the board out of the most common showdown. These
/// values do not see the cards of the seats that folded, which shifts them
/// slightly. [`MultiwayOptions::with_pair_table`] switches to the board for
/// every showdown.
///
/// Strategies are per [`HandClass`]. All hands of a class play the same way.
///
/// With two seats, [`HeadsUpGame`](crate::HeadsUpGame) solves the same game
/// without a sample and is the better choice. The number of decisions
/// doubles with every seat, so a game with more seats needs more deals for
/// the same quality and more time for each deal.
///
/// # Values
///
/// A [`StackValue`] turns the final stacks into the value each seat
/// maximizes: the chips themselves, or the prize equity in a tournament.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::{MultiwayGame, MultiwayOptions, StackValue};
/// use reisko_ranges::HandClass;
///
/// // Three seats with 10 big blinds each. The blinds are 0.5 and 1.
/// let game = MultiwayGame::new(&[10.0; 3], 0.5, 1.0, 0.0, StackValue::Chips)?;
/// let options = MultiwayOptions::new().with_deals(5_000).with_seed(1);
/// let solution = game.solve(&options);
///
/// // The first seat moves all-in with aces.
/// let aces: HandClass = "AA".parse()?;
/// assert!(solution.strategy().frequency(0, &[], aces) > Some(0.95));
///
/// // The final stacks sum to the chips in play.
/// let evaluation = solution.evaluation();
/// let total: f64 = evaluation.values().iter().sum();
/// assert!((total - 30.0).abs() < 1e-9);
///
/// // Each seat's gain from deviating and each standard error is reported.
/// assert_eq!(evaluation.best_response_gains().len(), 3);
/// assert_eq!(evaluation.standard_errors().len(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct MultiwayGame {
    stacks: Vec<f64>,
    small_blind: f64,
    big_blind: f64,
    ante: f64,
    stack_value: StackValue,
    /// The blind and ante of each seat.
    posted: Vec<f64>,
    pot_value: f64,
}

impl MultiwayGame {
    /// Builds a game from the stacks of the seats in the order in which they
    /// act, the blinds, the ante and the value function. An ante of 0 means
    /// no ante.
    ///
    /// # Errors
    ///
    /// Returns a [`MultiwayError`] if the number of seats is not between 2
    /// and 9, if a stack is not finite and positive, if the blinds or the
    /// ante are invalid, if a stack does not cover the big blind plus the
    /// ante, if the tournament of an ICM value function is invalid, or if
    /// the value of an outcome is not finite.
    pub fn new(
        stacks: &[f64],
        small_blind: f64,
        big_blind: f64,
        ante: f64,
        stack_value: StackValue,
    ) -> Result<MultiwayGame, MultiwayError> {
        let seats = stacks.len();
        if !(2..=MAX_PLAYERS).contains(&seats) {
            return Err(MultiwayError::PlayerCount(seats));
        }
        if let Some(seat) = stacks
            .iter()
            .position(|stack| !(stack.is_finite() && *stack > 0.0))
        {
            return Err(MultiwayError::InvalidStack(seat));
        }
        let blinds_valid = small_blind.is_finite()
            && big_blind.is_finite()
            && small_blind >= 0.0
            && big_blind > 0.0
            && small_blind <= big_blind;
        if !blinds_valid {
            return Err(MultiwayError::InvalidBlinds);
        }
        if !(ante.is_finite() && ante >= 0.0) {
            return Err(MultiwayError::InvalidAnte);
        }
        if let Some(seat) = stacks.iter().position(|&stack| stack < big_blind + ante) {
            return Err(MultiwayError::StackTooSmall(seat));
        }
        // No seat can end with more than all chips, so a finite total keeps
        // every final stack finite.
        if !stacks.iter().sum::<f64>().is_finite() {
            return Err(MultiwayError::NonFiniteValue);
        }

        let mut posted = vec![ante; seats];
        posted[seats - 2] += small_blind;
        posted[seats - 1] += big_blind;
        let mut game = MultiwayGame {
            stacks: stacks.to_vec(),
            small_blind,
            big_blind,
            ante,
            stack_value,
            posted,
            pot_value: 0.0,
        };

        // The two ways to win the blinds and antes without a showdown, for
        // the two blinds. This also checks the value function.
        let folded = game.values(0, &[0; MAX_PLAYERS])?;
        let stolen = game.values(1 << (seats - 2), &[0; MAX_PLAYERS])?;
        game.pot_value = f64::midpoint(
            stolen[seats - 2] - folded[seats - 2],
            folded[seats - 1] - stolen[seats - 1],
        );
        Ok(game)
    }

    /// Returns the number of seats.
    #[must_use]
    pub fn seats(&self) -> usize {
        self.stacks.len()
    }

    /// Returns the stacks of the seats before the blinds and antes.
    #[must_use]
    pub fn stacks(&self) -> &[f64] {
        &self.stacks
    }

    /// Returns the small blind, which the second to last seat posts.
    #[must_use]
    pub const fn small_blind(&self) -> f64 {
        self.small_blind
    }

    /// Returns the big blind, which the last seat posts.
    #[must_use]
    pub const fn big_blind(&self) -> f64 {
        self.big_blind
    }

    /// Returns the ante that each seat posts.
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
    /// It is measured between the two blinds: for the small blind, the
    /// difference in value between winning the pot with an all-in that
    /// nobody calls and folding to the big blind, and for the big blind the
    /// difference the other way. The result is the mean of the two. With
    /// [`StackValue::Chips`] it is the small blind plus the big blind plus
    /// one ante per seat.
    ///
    /// [`MultiwayOptions`] states its target as a fraction of this value.
    #[must_use]
    pub const fn pot_value(&self) -> f64 {
        self.pot_value
    }

    /// Returns the values and the gains from deviating of a strategy, on the
    /// sample of deals that the options describe. Only the number of deals,
    /// the seed and the choice of showdown values matter.
    ///
    /// Evaluating a solution with another seed shows how it does on deals
    /// that it was not fitted to.
    ///
    /// # Errors
    ///
    /// Returns [`MultiwayError::StrategyMismatch`] if the strategy is for a
    /// different number of seats.
    pub fn evaluate(
        &self,
        strategy: &MultiwayStrategy,
        options: &MultiwayOptions,
    ) -> Result<MultiwayEvaluation, MultiwayError> {
        if strategy.seats != self.seats() {
            return Err(MultiwayError::StrategyMismatch {
                expected: self.seats(),
                found: strategy.seats,
            });
        }
        Ok(Model::sampled(self, options).evaluate(&strategy.frequencies))
    }

    /// Solves the game on the sample of deals that the options describe.
    ///
    /// # Algorithm
    ///
    /// The solver runs Discounted CFR on the sampled game. A decision is a
    /// seat, the set of seats that are all-in before it, and a hand class.
    /// In each iteration every deal is played out under the current
    /// strategy: the solver walks the tree of the actions of all seats and
    /// computes, for each decision on the way, what the aggressive action
    /// (all-in or call) is worth more than a fold, weighted by the
    /// probability that the other seats lead to the decision. The sums over
    /// all deals update the regrets of all seats at once. The current
    /// strategy plays each action in proportion to its positive accumulated
    /// regret, and the accumulated values are discounted as the
    /// [`Discount`] of the options says. Branches that two or more seats
    /// never take are skipped.
    ///
    /// The result is the average strategy.
    ///
    /// # What the result means
    ///
    /// With three or more players a game can have many equilibria with
    /// different values, and regret minimization is not guaranteed to reach
    /// one. The same holds for two players when the values are not
    /// constant-sum. The result therefore states, for every seat, the
    /// largest gain that the seat could make by changing its own strategy
    /// while the others keep theirs. If every gain is zero, the strategy is
    /// a Nash equilibrium of the sampled game.
    ///
    /// The gains are exact for the sampled deals. With few deals the
    /// strategy of a rare situation fits the deals it happened to see, so on
    /// other deals the gains are larger than reported. The
    /// [`MultiwayEvaluation`] states the standard error of each value, and
    /// more deals reduce it.
    ///
    /// # Stopping rule
    ///
    /// Every 10 iterations the solver computes the gains from deviating of
    /// the average strategy. It stops when the largest gain is at most the
    /// target of the options times [`MultiwayGame::pot_value`], or when the
    /// iteration limit is reached. The result states the number of
    /// iterations and whether the target was reached.
    ///
    /// The solver uses no clock. Its only randomness is the seeded sample of
    /// deals. The same game and options always give the same result.
    #[must_use]
    pub fn solve(&self, options: &MultiwayOptions) -> MultiwaySolution {
        Model::sampled(self, options).solve(options)
    }

    /// Returns the values of all seats for the final stacks after the given
    /// seats moved all-in and their hands have the given ranks.
    fn values(&self, all_in: usize, ranks: &[u8]) -> Result<Values, ValueError> {
        let finals = settle(&self.stacks, &self.posted, all_in, ranks);
        let mut values = [0.0; MAX_PLAYERS];
        for (value, seat_value) in values.iter_mut().zip(self.stack_value.values(&finals)?) {
            *value = seat_value;
        }
        Ok(values)
    }

    /// Like [`MultiwayGame::values`] for a game that was built. The value
    /// function was checked then, and final stacks are never negative and
    /// sum to the chips in play, so it cannot fail.
    fn outcome(&self, all_in: usize, ranks: &[u8]) -> Values {
        self.values(all_in, ranks).unwrap_or([0.0; MAX_PLAYERS])
    }
}

/// The options of [`MultiwayGame::solve`] and [`MultiwayGame::evaluate`].
///
/// # Examples
///
/// ```
/// use reisko_cfr::Discount;
/// use reisko_pushfold::MultiwayOptions;
///
/// let options = MultiwayOptions::new();
/// assert_eq!(options.deals(), None);
/// assert_eq!(options.deals_for(3), 50_000);
/// assert_eq!(options.deals_for(6), 400_000);
/// assert_eq!(options.seed(), 0);
/// assert!(options.pair_table());
/// assert_eq!(options.target(), 1e-2);
/// assert_eq!(options.max_iterations(), 200);
/// assert_eq!(options.discount(), Discount::dcfr());
///
/// let precise = MultiwayOptions::new().with_deals(500_000).with_seed(42);
/// assert_eq!(precise.deals(), Some(500_000));
/// assert_eq!(precise.deals_for(3), 500_000);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultiwayOptions {
    /// `None` stands for the default of the number of seats.
    deals: Option<usize>,
    seed: u64,
    pair_table: bool,
    target: f64,
    max_iterations: u64,
    discount: Discount,
}

impl MultiwayOptions {
    /// Returns the default options: the number of deals that
    /// [`MultiwayOptions::default_deals`] gives for the seats of the game,
    /// with seed 0, the equity table for showdowns of two seats, a target
    /// of one hundredth of the value of the blinds and antes, at most 200
    /// iterations, and Discounted CFR with the parameters of
    /// [`Discount::dcfr`].
    ///
    /// The default target is of the size of the error that the default
    /// sample leaves in a game of three seats. A smaller target is only
    /// useful together with more deals.
    #[must_use]
    pub const fn new() -> MultiwayOptions {
        MultiwayOptions {
            deals: None,
            seed: 0,
            pair_table: true,
            target: 1e-2,
            max_iterations: 200,
            discount: Discount::dcfr(),
        }
    }

    /// Returns the default number of sampled deals for a game with the
    /// given number of seats: 50,000 for up to three seats, twice as many
    /// for each further seat, and at most 400,000.
    ///
    /// | Seats | Deals |
    /// |---|---|
    /// | 3 | 50,000 |
    /// | 4 | 100,000 |
    /// | 5 | 200,000 |
    /// | 6 to 9 | 400,000 |
    ///
    /// A game with more seats has more decisions, and each of them sees a
    /// smaller part of the deals. With the sample of three seats, a solve
    /// of six or nine seats does not reach the default target within the
    /// default limit of iterations.
    #[must_use]
    pub const fn default_deals(seats: usize) -> usize {
        match seats {
            0..=3 => 50_000,
            4 => 100_000,
            5 => 200_000,
            _ => 400_000,
        }
    }

    /// Sets the number of sampled deals, in place of the default for the
    /// number of seats. Fewer than 2 are treated as 2.
    ///
    /// The time of an iteration and the memory grow in proportion to the
    /// number of deals. The standard errors fall with its square root.
    #[must_use]
    pub const fn with_deals(mut self, deals: usize) -> MultiwayOptions {
        self.deals = Some(if deals < 2 { 2 } else { deals });
        self
    }

    /// Sets the seed of the generator that draws the deals.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> MultiwayOptions {
        self.seed = seed;
        self
    }

    /// Chooses the values of a showdown of two seats: the exact equity table
    /// of the two hand classes if `true`, the board of the deal if `false`.
    ///
    /// The table leaves out the cards of the seats that folded, which is a
    /// small systematic error. The board has no such error but a larger
    /// standard error.
    #[must_use]
    pub const fn with_pair_table(mut self, pair_table: bool) -> MultiwayOptions {
        self.pair_table = pair_table;
        self
    }

    /// Sets the target for the largest gain from deviating, as a fraction of
    /// [`MultiwayGame::pot_value`].
    ///
    /// A target that is negative or not a number is never reached, so the
    /// solver runs to the iteration limit.
    #[must_use]
    pub const fn with_target(mut self, target: f64) -> MultiwayOptions {
        self.target = target;
        self
    }

    /// Sets the largest number of iterations. With 0 the result is the
    /// strategy that plays every action half of the time.
    #[must_use]
    pub const fn with_max_iterations(mut self, max_iterations: u64) -> MultiwayOptions {
        self.max_iterations = max_iterations;
        self
    }

    /// Sets the discounting scheme of the regret minimization.
    #[must_use]
    pub const fn with_discount(mut self, discount: Discount) -> MultiwayOptions {
        self.discount = discount;
        self
    }

    /// Returns the number of sampled deals that was set, or `None` if the
    /// options leave it to the default for the number of seats.
    #[must_use]
    pub const fn deals(&self) -> Option<usize> {
        self.deals
    }

    /// Returns the number of deals that a game with the given number of
    /// seats is sampled with: the number that was set, or
    /// [`MultiwayOptions::default_deals`].
    #[must_use]
    pub const fn deals_for(&self, seats: usize) -> usize {
        match self.deals {
            Some(deals) => deals,
            None => MultiwayOptions::default_deals(seats),
        }
    }

    /// Returns the seed of the generator that draws the deals.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns `true` if showdowns of two seats use the equity table.
    #[must_use]
    pub const fn pair_table(&self) -> bool {
        self.pair_table
    }

    /// Returns the target for the largest gain from deviating, as a fraction
    /// of the value of the blinds and antes.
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

/// The default is [`MultiwayOptions::new`].
impl Default for MultiwayOptions {
    fn default() -> MultiwayOptions {
        MultiwayOptions::new()
    }
}

/// A strategy for all seats of a push/fold game.
///
/// A decision is identified by a seat and the seats that are all-in before
/// it. For each decision the strategy holds, per hand class, how often the
/// seat takes the aggressive action: it moves all-in if no seat is all-in
/// yet, and calls otherwise. The rest of the time the seat folds. Lists of
/// frequencies are in the order of [`HandClass::all`].
///
/// The last seat, the big blind, has no decision when no seat is all-in.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::MultiwayStrategy;
/// use reisko_ranges::HandClass;
///
/// // Three seats that fold everything.
/// let mut strategy = MultiwayStrategy::constant(3, 0.0)?;
///
/// // The small blind calls an all-in of the first seat with every hand.
/// strategy.set(1, &[0], &[1.0; 169])?;
/// let kings: HandClass = "KK".parse()?;
/// assert_eq!(strategy.frequency(1, &[0], kings), Some(1.0));
/// assert_eq!(strategy.frequency(1, &[], kings), Some(0.0));
///
/// // The big blind has no decision after two folds.
/// assert_eq!(strategy.frequency(2, &[], kings), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct MultiwayStrategy {
    seats: usize,
    /// One block of frequencies per decision, in the order of
    /// `decision_index`.
    frequencies: Vec<f64>,
}

impl MultiwayStrategy {
    /// Builds the strategy in which every hand class takes the aggressive
    /// action with the same frequency at every decision.
    ///
    /// # Errors
    ///
    /// Returns [`MultiwayError::PlayerCount`] if the number of seats is not
    /// between 2 and 9, and [`MultiwayError::InvalidFrequency`] if the
    /// frequency is not a number from 0 to 1.
    pub fn constant(seats: usize, frequency: f64) -> Result<MultiwayStrategy, MultiwayError> {
        if !(2..=MAX_PLAYERS).contains(&seats) {
            return Err(MultiwayError::PlayerCount(seats));
        }
        if !(0.0..=1.0).contains(&frequency) {
            return Err(MultiwayError::InvalidFrequency);
        }
        Ok(MultiwayStrategy {
            seats,
            frequencies: vec![frequency; decision_count(seats)],
        })
    }

    /// Returns the number of seats.
    #[must_use]
    pub const fn seats(&self) -> usize {
        self.seats
    }

    /// Sets the frequencies of one decision: `seat` acts after exactly the
    /// seats in `all_in` moved all-in or called. The frequencies are in the
    /// order of [`HandClass::all`].
    ///
    /// # Errors
    ///
    /// Returns [`MultiwayError::UnknownDecision`] if the seat has no such
    /// decision, [`MultiwayError::StrategyLength`] if the list does not have
    /// 169 entries, and [`MultiwayError::InvalidFrequency`] if an entry is
    /// not a number from 0 to 1.
    pub fn set(
        &mut self,
        seat: usize,
        all_in: &[usize],
        frequencies: &[f64],
    ) -> Result<(), MultiwayError> {
        let Some(decision) = decision_index(self.seats, seat, all_in) else {
            return Err(MultiwayError::UnknownDecision(seat));
        };
        if frequencies.len() != CLASSES {
            return Err(MultiwayError::StrategyLength(frequencies.len()));
        }
        if !frequencies
            .iter()
            .all(|frequency| (0.0..=1.0).contains(frequency))
        {
            return Err(MultiwayError::InvalidFrequency);
        }
        self.frequencies[decision * CLASSES..][..CLASSES].copy_from_slice(frequencies);
        Ok(())
    }

    /// Returns how often a seat takes the aggressive action with a hand
    /// class, after exactly the seats in `all_in` moved all-in or called.
    ///
    /// Returns `None` if the seat has no such decision.
    #[must_use]
    pub fn frequency(&self, seat: usize, all_in: &[usize], hand: HandClass) -> Option<f64> {
        self.frequencies(seat, all_in)
            .map(|frequencies| frequencies[class_index(hand)])
    }

    /// Returns the frequencies of one decision for all classes, in the order
    /// of [`HandClass::all`].
    ///
    /// Returns `None` if the seat has no such decision.
    #[must_use]
    pub fn frequencies(&self, seat: usize, all_in: &[usize]) -> Option<&[f64]> {
        let decision = decision_index(self.seats, seat, all_in)?;
        Some(&self.frequencies[decision * CLASSES..][..CLASSES])
    }

    /// Returns the hands with which a seat takes the aggressive action at
    /// one decision, as a range. The weight of a hand is the frequency of
    /// its class.
    ///
    /// Returns `None` if the seat has no such decision.
    #[must_use]
    pub fn range(&self, seat: usize, all_in: &[usize]) -> Option<HandRange> {
        self.frequencies(seat, all_in).map(range)
    }
}

/// The values of a strategy and what each seat could gain by deviating.
///
/// All numbers are in the unit of the [`StackValue`] of the game: chips, or
/// the unit of the payouts. All lists have one entry per seat.
#[derive(Debug, Clone, PartialEq)]
pub struct MultiwayEvaluation {
    values: Vec<f64>,
    gains: Vec<f64>,
    standard_errors: Vec<f64>,
}

impl MultiwayEvaluation {
    /// Returns the expected value of each seat's final stack when all seats
    /// follow the strategy, as the mean over the sampled deals.
    ///
    /// With [`StackValue::Chips`] the values sum to the chips in play.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Returns the standard error of each value.
    ///
    /// It is the standard deviation of the seat's value over the sampled
    /// deals, divided by the square root of the number of deals. It says how
    /// far the value of this strategy on the sample is expected to be from
    /// its value on all deals. It does not cover the fit of a solved
    /// strategy to its own sample, and not the small shift from the equity
    /// table for showdowns of two seats.
    #[must_use]
    pub fn standard_errors(&self) -> &[f64] {
        &self.standard_errors
    }

    /// Returns the largest gain that each seat can make by changing its own
    /// strategy while all other seats keep theirs. A gain is never negative.
    ///
    /// The gain is that of a best response, which is exact on the sampled
    /// deals: at each decision, each hand class takes the better of its two
    /// actions against the strategies of the others.
    #[must_use]
    pub fn best_response_gains(&self) -> &[f64] {
        &self.gains
    }

    /// Returns the value that each seat gets with a best response while all
    /// other seats keep the strategy.
    #[must_use]
    pub fn best_response_values(&self) -> Vec<f64> {
        self.values
            .iter()
            .zip(&self.gains)
            .map(|(value, gain)| value + gain)
            .collect()
    }

    /// Returns the largest of the gains of all seats.
    ///
    /// It is zero exactly when the strategy is a Nash equilibrium of the
    /// sampled game.
    #[must_use]
    pub fn largest_gain(&self) -> f64 {
        self.gains.iter().copied().fold(0.0, f64::max)
    }
}

/// The result of [`MultiwayGame::solve`].
#[derive(Debug, Clone, PartialEq)]
pub struct MultiwaySolution {
    strategy: MultiwayStrategy,
    evaluation: MultiwayEvaluation,
    iterations: u64,
    converged: bool,
}

impl MultiwaySolution {
    /// Returns the strategy of all seats.
    #[must_use]
    pub const fn strategy(&self) -> &MultiwayStrategy {
        &self.strategy
    }

    /// Returns the values of the strategy, their standard errors and the
    /// gains from deviating.
    #[must_use]
    pub const fn evaluation(&self) -> &MultiwayEvaluation {
        &self.evaluation
    }

    /// Returns the number of iterations that were run.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Returns `true` if the target for the largest gain was reached.
    #[must_use]
    pub const fn converged(&self) -> bool {
        self.converged
    }
}

/// Returns the number of frequencies of a strategy: one per hand class for
/// every position of `decision_index`.
fn decision_count(seats: usize) -> usize {
    ((1 << seats) - 1) * CLASSES
}

/// Returns the position of a decision in a strategy: `seat` acts after the
/// seats in the bit set `all_in` moved all-in.
///
/// Seat `s` can see `2^s` sets, so its decisions start at `2^s - 1`. The
/// position of the last seat after no all-in is not used.
const fn slot(seat: usize, all_in: usize) -> usize {
    (1 << seat) - 1 + all_in
}

/// Returns the position of the decision of `seat` after the seats in
/// `all_in` moved all-in, or `None` if there is no such decision.
fn decision_index(seats: usize, seat: usize, all_in: &[usize]) -> Option<usize> {
    if seat >= seats {
        return None;
    }
    let mut mask = 0;
    for &other in all_in {
        if other >= seat {
            return None;
        }
        mask |= 1 << other;
    }
    (mask != 0 || seat + 1 != seats).then_some(slot(seat, mask))
}

/// The sums of one pass over all deals.
struct Totals {
    /// For each decision and class: the value of the aggressive action less
    /// the value of a fold for the acting seat, weighted by the probability
    /// that the deals and the other seats lead to the decision.
    gains: Vec<f64>,
    /// The mean value of each seat.
    values: Values,
    /// The sum of the squared value of each seat over the deals.
    squares: Values,
}

/// The showdowns that have been settled so far.
#[derive(Default)]
struct Showdowns {
    /// The position in `values` for a set of seats and the packed ranks of
    /// their hands among each other.
    index: HashMap<(usize, u64), usize>,
    values: Vec<Values>,
}

/// The sampled game as the solver sees it.
struct Model<'a> {
    game: &'a MultiwayGame,
    seats: usize,
    deals: Deals,
    /// The probability of each deal.
    weights: Vec<f64>,
    /// `true` if the deals are a random sample with equal weights.
    sampled: bool,
    /// For each deal and each pair of seats: the probabilities that the
    /// lower seat wins and that the two tie, from the equity table. Empty
    /// if showdowns of two seats use the board.
    pair_odds: Vec<[f64; 2]>,
    /// The position of the pair of seats `low < high` in the block of a
    /// deal in `pair_odds` and in `pairs`, at `low * seats + high`.
    pair_slots: Vec<usize>,
    /// The values when every seat folds.
    all_fold: Values,
    /// The values when one seat moves all-in and all others fold.
    single: Vec<Values>,
    /// The values when two seats are all-in and the lower seat wins, ties
    /// or loses.
    pairs: Vec<[Values; 3]>,
    /// For each deal: the position in `showdowns` of the showdown of all
    /// seats. Empty if no such showdown is decided by the board.
    full: Vec<usize>,
    /// The settled showdowns of all seats.
    showdowns: Vec<Values>,
    /// The showdowns of some of the seats, settled when they first occur.
    partial: RefCell<Showdowns>,
}

impl<'a> Model<'a> {
    /// Builds the model of a game on a seeded sample of deals.
    fn sampled(game: &'a MultiwayGame, options: &MultiwayOptions) -> Model<'a> {
        let deals = Deals::sample(game.seats(), options.deals_for(game.seats()), options.seed);
        let mut count = 0.0;
        for _ in 0..deals.len() {
            count += 1.0;
        }
        let weights = vec![1.0 / count; deals.len()];
        Model::new(game, deals, weights, true, options.pair_table)
    }

    fn new(
        game: &'a MultiwayGame,
        deals: Deals,
        weights: Vec<f64>,
        sampled: bool,
        pair_table: bool,
    ) -> Model<'a> {
        let seats = game.seats();
        let no_ranks = [0; MAX_PLAYERS];
        let single = (0..seats)
            .map(|seat| game.outcome(1 << seat, &no_ranks))
            .collect();

        let mut pair_slots = vec![0; seats * seats];
        let mut pairs = Vec::new();
        for low in 0..seats {
            for high in low + 1..seats {
                let all_in = (1 << low) | (1 << high);
                let mut ranks = no_ranks;
                ranks[high] = 1;
                let win = game.outcome(all_in, &ranks);
                let tie = game.outcome(all_in, &no_ranks);
                ranks[high] = 0;
                ranks[low] = 1;
                let lose = game.outcome(all_in, &ranks);
                pair_slots[low * seats + high] = pairs.len();
                pairs.push([win, tie, lose]);
            }
        }

        let mut pair_odds = Vec::new();
        if pair_table {
            pair_odds.reserve(deals.len() * pairs.len());
            let classes = HandClass::all();
            for deal in 0..deals.len() {
                for low in 0..seats {
                    for high in low + 1..seats {
                        let hand = classes[deals.class_at(deal, low)];
                        let opponent = classes[deals.class_at(deal, high)];
                        let tie = preflop_tie(hand, opponent);
                        pair_odds.push([preflop_equity(hand, opponent) - tie / 2.0, tie]);
                    }
                }
            }
        }

        // The showdown of all seats is settled once per deal, so that the
        // passes over the deals find it without a search.
        let mut everyone = Showdowns::default();
        let mut full = Vec::new();
        if seats > 2 || !pair_table {
            let all_in = (1 << seats) - 1;
            full = deals
                .ranks
                .iter()
                .map(|&ranks| everyone.position(game, ranks, all_in))
                .collect();
        }

        Model {
            game,
            seats,
            deals,
            weights,
            sampled,
            pair_odds,
            pair_slots,
            all_fold: game.outcome(0, &no_ranks),
            single,
            pairs,
            full,
            showdowns: everyone.values,
            partial: RefCell::default(),
        }
    }

    /// Runs the regret minimization until the largest gain from deviating
    /// reaches the target of the options or the iteration limit is hit.
    fn solve(&self, options: &MultiwayOptions) -> MultiwaySolution {
        let target = options.target * self.game.pot_value;
        let mut regrets = Regrets::new(decision_count(self.seats));
        let mut iterations = 0;
        let mut time = 0.0;
        loop {
            let frequencies = regrets.average();
            let evaluation = self.evaluate(&frequencies);
            let converged = evaluation.largest_gain() <= target;
            if converged || iterations >= options.max_iterations {
                return MultiwaySolution {
                    strategy: MultiwayStrategy {
                        seats: self.seats,
                        frequencies,
                    },
                    evaluation,
                    iterations,
                    converged,
                };
            }
            for _ in 0..CHECK_EVERY.min(options.max_iterations - iterations) {
                iterations += 1;
                time += 1.0;
                let totals = self.play(&regrets.current);
                regrets.update(&totals.gains);
                regrets.discount(options.discount.factors(time));
            }
        }
    }

    /// Returns the values of all seats at the end of a hand in which the
    /// seats in `all_in` are all-in.
    fn terminal(&self, deal: usize, all_in: usize) -> Values {
        match all_in.count_ones() {
            0 => self.all_fold,
            1 => self.single[all_in.trailing_zeros() as usize],
            2 if !self.pair_odds.is_empty() => {
                let low = all_in.trailing_zeros() as usize;
                let high = (all_in & (all_in - 1)).trailing_zeros() as usize;
                let pair = self.pair_slots[low * self.seats + high];
                let [win, tie] = self.pair_odds[deal * self.pairs.len() + pair];
                let loss = 1.0 - win - tie;
                let [first, split, second] = &self.pairs[pair];
                let mut values = [0.0; MAX_PLAYERS];
                for seat in 0..self.seats {
                    values[seat] = win * first[seat] + tie * split[seat] + loss * second[seat];
                }
                values
            }
            _ if all_in + 1 == 1 << self.seats => self.showdowns[self.full[deal]],
            _ => {
                let mut partial = self.partial.borrow_mut();
                let position = partial.position(self.game, self.deals.ranks[deal], all_in);
                partial.values[position]
            }
        }
    }

    /// Plays every deal under a strategy.
    fn play(&self, frequencies: &[f64]) -> Totals {
        let mut totals = Totals {
            gains: vec![0.0; frequencies.len()],
            values: [0.0; MAX_PLAYERS],
            squares: [0.0; MAX_PLAYERS],
        };
        for (deal, &weight) in self.weights.iter().enumerate() {
            let mut walk = Walk {
                model: self,
                frequencies,
                gains: &mut totals.gains,
                deal,
                weight,
            };
            let values = walk.visit(0, 0, 1.0);
            for seat in 0..self.seats {
                totals.values[seat] += weight * values[seat];
                totals.squares[seat] += values[seat] * values[seat];
            }
        }
        totals
    }

    /// Returns the values, standard errors and gains from deviating of a
    /// strategy.
    fn evaluate(&self, frequencies: &[f64]) -> MultiwayEvaluation {
        let totals = self.play(frequencies);
        let mut gains = vec![0.0; self.seats];
        for (seat, gain) in gains.iter_mut().enumerate() {
            // The decisions of a seat are next to each other.
            let decisions = slot(seat, 0) * CLASSES..slot(seat + 1, 0) * CLASSES;
            for decision in decisions {
                *gain += deviation_gain(totals.gains[decision], frequencies[decision]);
            }
        }

        let mut count = 0.0;
        for _ in 0..self.deals.len() {
            count += 1.0;
        }
        let standard_errors = (0..self.seats)
            .map(|seat| {
                if !self.sampled {
                    return 0.0;
                }
                let mean = totals.values[seat];
                let variance = (totals.squares[seat] - count * mean * mean) / (count - 1.0);
                (variance.max(0.0) / count).sqrt()
            })
            .collect();
        MultiwayEvaluation {
            values: totals.values[..self.seats].to_vec(),
            gains,
            standard_errors,
        }
    }
}

impl Showdowns {
    /// Returns the position in `values` of the showdown of the seats in
    /// `all_in` for hands with the given packed ranks. Settles the showdown
    /// if it is new.
    fn position(&mut self, game: &MultiwayGame, ranks: u64, all_in: usize) -> usize {
        // The ranks of the seats among each other, without gaps, so that
        // equal showdowns share one entry.
        let members = || (0..game.seats()).filter(|seat| (all_in >> seat) & 1 == 1);
        let mut present = 0u16;
        for seat in members() {
            present |= 1 << rank_of(ranks, seat);
        }
        let mut packed = 0;
        for seat in members() {
            let below = present & ((1 << rank_of(ranks, seat)) - 1);
            packed |= u64::from(below.count_ones()) << (seat * RANK_BITS);
        }
        if let Some(&position) = self.index.get(&(all_in, packed)) {
            return position;
        }

        let mut among = [0; MAX_PLAYERS];
        for seat in members() {
            among[seat] = rank_of(packed, seat);
        }
        let position = self.values.len();
        self.values.push(game.outcome(all_in, &among));
        self.index.insert((all_in, packed), position);
        position
    }
}

/// The walk through the actions of one deal.
struct Walk<'a> {
    model: &'a Model<'a>,
    frequencies: &'a [f64],
    gains: &'a mut [f64],
    deal: usize,
    /// The probability of the deal.
    weight: f64,
}

impl Walk<'_> {
    /// Returns the values of all seats from the point at which `seat` acts
    /// after the seats in `all_in` moved all-in. Adds the gain of the
    /// aggressive action over a fold for every decision below.
    ///
    /// `reach` is the probability that the seats before lead here. It is 0
    /// once a seat took an action that it never takes. The values below such
    /// a point still count for that seat's own decision, so the walk goes
    /// on, but it skips every further action that is never taken.
    fn visit(&mut self, seat: usize, all_in: usize, reach: f64) -> Values {
        let model = self.model;
        if seat == model.seats || (all_in == 0 && seat + 1 == model.seats) {
            return model.terminal(self.deal, all_in);
        }
        let decision = slot(seat, all_in) * CLASSES + model.deals.class_at(self.deal, seat);
        let frequency = self.frequencies[decision];
        let skipped = [0.0; MAX_PLAYERS];
        let act = if frequency > 0.0 || reach > 0.0 {
            self.visit(seat + 1, all_in | (1 << seat), reach * frequency)
        } else {
            skipped
        };
        let fold = if frequency < 1.0 || reach > 0.0 {
            self.visit(seat + 1, all_in, reach * (1.0 - frequency))
        } else {
            skipped
        };
        if reach > 0.0 {
            self.gains[decision] += self.weight * reach * (act[seat] - fold[seat]);
        }
        let mut values = [0.0; MAX_PLAYERS];
        for other in 0..model.seats {
            values[other] = frequency * act[other] + (1.0 - frequency) * fold[other];
        }
        values
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::deals::pack_ranks;
    use super::*;
    use crate::{HeadsUpGame, HeadsUpStrategy, SolveOptions, hand_pairs};

    fn chips(stacks: &[f64], ante: f64) -> MultiwayGame {
        MultiwayGame::new(stacks, 0.5, 1.0, ante, StackValue::Chips).unwrap()
    }

    fn error(stacks: &[f64], small_blind: f64, big_blind: f64, ante: f64) -> MultiwayError {
        MultiwayGame::new(stacks, small_blind, big_blind, ante, StackValue::Chips).unwrap_err()
    }

    fn class(label: &str) -> usize {
        class_index(label.parse().unwrap())
    }

    fn assert_close(actual: &[f64], expected: &[f64], tolerance: f64) {
        assert_eq!(actual.len(), expected.len(), "{actual:?} vs {expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= tolerance, "{actual:?} vs {expected:?}");
        }
    }

    /// The model of a game of two seats on the complete list of class pairs
    /// with their exact probabilities, in place of a sample.
    fn every_class_pair(game: &MultiwayGame) -> Model<'_> {
        let classes = HandClass::all();
        let mut deals = Deals {
            seats: 2,
            classes: Vec::new(),
            ranks: Vec::new(),
        };
        let mut weights = Vec::new();
        for (first, &hand) in classes.iter().enumerate() {
            for (second, &opponent) in classes.iter().enumerate() {
                deals.classes.extend([first, second]);
                deals.ranks.push(0);
                weights.push(f64::from(hand_pairs(hand, opponent)) / 1_624_350.0);
            }
        }
        Model::new(game, deals, weights, false, true)
    }

    /// The model of a game on hand-made deals. Each deal lists the class and
    /// the strength of the hand of every seat. All deals are equally likely.
    fn hand_made<'a>(
        game: &'a MultiwayGame,
        hands: &[&[(&str, u8)]],
        pair_table: bool,
    ) -> Model<'a> {
        let mut deals = Deals {
            seats: game.seats(),
            classes: Vec::new(),
            ranks: Vec::new(),
        };
        for deal in hands {
            deals
                .classes
                .extend(deal.iter().map(|&(label, _)| class(label)));
            let strengths: Vec<u8> = deal.iter().map(|&(_, strength)| strength).collect();
            deals.ranks.push(pack_ranks(&strengths));
        }
        let weight = 1.0 / f64::from(u8::try_from(hands.len()).unwrap());
        let weights = vec![weight; hands.len()];
        Model::new(game, deals, weights, false, pair_table)
    }

    /// The values of all seats from a point of a deal, computed without
    /// skipping any branch.
    fn plain_values(
        model: &Model<'_>,
        frequencies: &[f64],
        deal: usize,
        seat: usize,
        all_in: usize,
    ) -> Values {
        if seat == model.seats || (all_in == 0 && seat + 1 == model.seats) {
            return model.terminal(deal, all_in);
        }
        let frequency =
            frequencies[slot(seat, all_in) * CLASSES + model.deals.class_at(deal, seat)];
        let act = plain_values(model, frequencies, deal, seat + 1, all_in | (1 << seat));
        let fold = plain_values(model, frequencies, deal, seat + 1, all_in);
        let mut values = [0.0; MAX_PLAYERS];
        for other in 0..model.seats {
            values[other] = frequency * act[other] + (1.0 - frequency) * fold[other];
        }
        values
    }

    /// The gains of all decisions by their definition: for every deal and
    /// every decision, the probability that the earlier seats lead to it
    /// times the difference of the two action values.
    fn plain_gains(model: &Model<'_>, frequencies: &[f64]) -> Vec<f64> {
        let mut gains = vec![0.0; frequencies.len()];
        for (deal, weight) in model.weights.iter().enumerate() {
            for seat in 0..model.seats {
                for all_in in 0..1usize << seat {
                    if all_in == 0 && seat + 1 == model.seats {
                        continue;
                    }
                    let mut reach = 1.0;
                    for earlier in 0..seat {
                        let before = all_in & ((1 << earlier) - 1);
                        let decision =
                            slot(earlier, before) * CLASSES + model.deals.class_at(deal, earlier);
                        reach *= if (all_in >> earlier) & 1 == 1 {
                            frequencies[decision]
                        } else {
                            1.0 - frequencies[decision]
                        };
                    }
                    let act =
                        plain_values(model, frequencies, deal, seat + 1, all_in | (1 << seat));
                    let fold = plain_values(model, frequencies, deal, seat + 1, all_in);
                    let decision = slot(seat, all_in) * CLASSES + model.deals.class_at(deal, seat);
                    gains[decision] += weight * reach * (act[seat] - fold[seat]);
                }
            }
        }
        gains
    }

    #[test]
    fn decisions_are_numbered_seat_by_seat() {
        // Seat 0 has one decision, seat 1 has two, and seat 2 has four
        // places of which the first is not a decision when it is the last
        // seat.
        assert_eq!(decision_index(3, 0, &[]), Some(0));
        assert_eq!(decision_index(3, 1, &[]), Some(1));
        assert_eq!(decision_index(3, 1, &[0]), Some(2));
        assert_eq!(decision_index(3, 2, &[]), None);
        assert_eq!(decision_index(3, 2, &[0]), Some(4));
        assert_eq!(decision_index(3, 2, &[1]), Some(5));
        assert_eq!(decision_index(3, 2, &[1, 0]), Some(6));
        assert_eq!(decision_index(3, 2, &[0, 0, 1]), Some(6));
        assert_eq!(decision_count(3), 7 * 169);

        // With a fourth seat, seat 2 can also open the betting.
        assert_eq!(decision_index(4, 2, &[]), Some(3));
        assert_eq!(decision_index(4, 3, &[0, 1, 2]), Some(14));
        assert_eq!(decision_count(4), 15 * 169);

        // A seat cannot act after itself or after a later seat.
        assert_eq!(decision_index(3, 1, &[1]), None);
        assert_eq!(decision_index(3, 1, &[2]), None);
        assert_eq!(decision_index(3, 3, &[0]), None);
    }

    #[test]
    fn a_game_keeps_its_input_and_knows_the_pot() {
        let game = chips(&[20.0, 8.0, 12.5], 0.25);
        assert_eq!(game.seats(), 3);
        assert_eq!(game.stacks(), [20.0, 8.0, 12.5]);
        assert_eq!(game.small_blind().to_bits(), 0.5_f64.to_bits());
        assert_eq!(game.big_blind().to_bits(), 1.0_f64.to_bits());
        assert_eq!(game.ante().to_bits(), 0.25_f64.to_bits());
        assert_eq!(*game.stack_value(), StackValue::Chips);
        // The first seat posts the ante, the others a blind and the ante.
        assert_eq!(game.posted, [0.25, 0.75, 1.25]);
        // The pot is 0.5 + 1 + 3 * 0.25.
        assert!((game.pot_value() - 2.25).abs() < 1e-12);

        // With two seats the pot is that of the heads-up game.
        let game = chips(&[20.0, 8.0], 0.25);
        let heads_up = HeadsUpGame::new([20.0, 8.0], 0.5, 1.0, 0.25, StackValue::Chips).unwrap();
        assert_eq!(game.posted, [0.75, 1.25]);
        assert!((game.pot_value() - heads_up.pot_value()).abs() < 1e-12);
    }

    #[test]
    fn invalid_games_are_rejected() {
        assert_eq!(error(&[10.0], 0.5, 1.0, 0.0), MultiwayError::PlayerCount(1));
        assert_eq!(error(&[], 0.5, 1.0, 0.0), MultiwayError::PlayerCount(0));
        assert_eq!(
            error(&[10.0; 10], 0.5, 1.0, 0.0),
            MultiwayError::PlayerCount(10)
        );
        assert!(MultiwayGame::new(&[10.0; 9], 0.5, 1.0, 0.0, StackValue::Chips).is_ok());
        assert!(MultiwayGame::new(&[10.0; 2], 0.5, 1.0, 0.0, StackValue::Chips).is_ok());

        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                error(&[10.0, bad, 10.0], 0.5, 1.0, 0.0),
                MultiwayError::InvalidStack(1)
            );
        }
        for (small_blind, big_blind) in [(-0.5, 1.0), (0.5, 0.0), (1.5, 1.0), (f64::NAN, 1.0)] {
            assert_eq!(
                error(&[10.0; 3], small_blind, big_blind, 0.0),
                MultiwayError::InvalidBlinds
            );
        }
        for ante in [-0.1, f64::NAN, f64::INFINITY] {
            assert_eq!(
                error(&[10.0; 3], 0.5, 1.0, ante),
                MultiwayError::InvalidAnte
            );
        }
        // Every seat must cover the big blind and the ante, also a seat
        // that posts no blind.
        assert_eq!(
            error(&[1.2, 10.0, 10.0], 0.5, 1.0, 0.25),
            MultiwayError::StackTooSmall(0)
        );
        assert!(MultiwayGame::new(&[1.25; 3], 0.5, 1.0, 0.25, StackValue::Chips).is_ok());
        assert_eq!(
            error(&[f64::MAX; 3], 0.5, 1.0, 0.0),
            MultiwayError::NonFiniteValue
        );
    }

    #[test]
    fn an_invalid_tournament_is_rejected() {
        let tournament = |seats: usize, other_stacks: Vec<f64>, payouts: Vec<f64>| {
            let stack_value = StackValue::Icm {
                other_stacks,
                payouts,
            };
            MultiwayGame::new(&vec![10.0; seats], 0.5, 1.0, 0.0, stack_value)
        };
        // The seats are the first players of the tournament.
        assert_eq!(
            tournament(3, vec![5.0, -1.0], vec![1.0]),
            Err(MultiwayError::Icm(IcmError::InvalidStack(4)))
        );
        assert_eq!(
            tournament(3, vec![], vec![3.0, f64::NAN]),
            Err(MultiwayError::Icm(IcmError::InvalidPayout(1)))
        );
        assert_eq!(
            tournament(6, vec![1.0; 4], vec![1.0]),
            Err(MultiwayError::Icm(IcmError::PlayerCount(10)))
        );
        assert!(tournament(6, vec![1.0; 3], vec![1.0]).is_ok());
        assert!(tournament(9, vec![], vec![5.0, 3.0, 2.0]).is_ok());
    }

    #[test]
    fn errors_have_messages() {
        assert_eq!(
            MultiwayError::PlayerCount(12).to_string(),
            "a push/fold game needs 2 to 9 seats, got 12"
        );
        assert_eq!(
            MultiwayError::StackTooSmall(4).to_string(),
            "the stack of seat 4 does not cover the big blind and the ante"
        );
        assert_eq!(
            MultiwayError::UnknownDecision(2).to_string(),
            "seat 2 has no decision after these all-ins"
        );
        assert_eq!(
            MultiwayError::StrategyMismatch {
                expected: 3,
                found: 4
            }
            .to_string(),
            "the strategy is for 4 seats, but the game has 3"
        );
        assert_eq!(
            MultiwayError::Icm(IcmError::NoChips).to_string(),
            "the tournament is invalid: no player has chips"
        );
        for error in [
            MultiwayError::InvalidStack(0),
            MultiwayError::InvalidBlinds,
            MultiwayError::InvalidAnte,
            MultiwayError::NonFiniteValue,
            MultiwayError::StrategyLength(3),
            MultiwayError::InvalidFrequency,
        ] {
            assert_ne!(error.to_string(), "");
        }
    }

    #[test]
    fn options_have_documented_defaults() {
        let options = MultiwayOptions::default();
        assert_eq!(options, MultiwayOptions::new());
        assert_eq!(options.deals(), None);
        let defaults: Vec<usize> = (2..=9).map(|seats| options.deals_for(seats)).collect();
        assert_eq!(
            defaults,
            [
                50_000, 50_000, 100_000, 200_000, 400_000, 400_000, 400_000, 400_000
            ]
        );
        assert_eq!(options.seed(), 0);
        assert!(options.pair_table());
        assert_eq!(options.target().to_bits(), 1e-2_f64.to_bits());
        assert_eq!(options.max_iterations(), 200);
        assert_eq!(options.discount(), Discount::dcfr());

        let changed = options
            .with_deals(7)
            .with_seed(9)
            .with_pair_table(false)
            .with_target(0.5)
            .with_max_iterations(3)
            .with_discount(Discount::cfr_plus());
        assert_eq!(changed.deals(), Some(7));
        assert_eq!(changed.deals_for(9), 7);
        assert_eq!(changed.seed(), 9);
        assert!(!changed.pair_table());
        assert_eq!(changed.target().to_bits(), 0.5_f64.to_bits());
        assert_eq!(changed.max_iterations(), 3);
        assert_eq!(changed.discount(), Discount::cfr_plus());
        // At least two deals, so that a standard error exists.
        assert_eq!(options.with_deals(0).deals(), Some(2));
        assert_eq!(options.with_deals(1).deals(), Some(2));
    }

    #[test]
    fn a_strategy_is_set_and_read_by_decision() {
        let mut strategy = MultiwayStrategy::constant(3, 0.25).unwrap();
        assert_eq!(strategy.seats(), 3);
        let aces: HandClass = "AA".parse().unwrap();
        assert_eq!(strategy.frequency(0, &[], aces), Some(0.25));
        assert_eq!(strategy.frequency(2, &[0, 1], aces), Some(0.25));
        assert_eq!(strategy.frequency(2, &[], aces), None);
        assert_eq!(strategy.frequencies(1, &[0]).map(<[f64]>::len), Some(169));
        assert!(strategy.frequencies(3, &[]).is_none());
        assert!(strategy.range(1, &[1]).is_none());

        // Aces at full weight and ace-king suited at half weight.
        let mut frequencies = [0.0; 169];
        frequencies[0] = 1.0;
        frequencies[1] = 0.5;
        strategy.set(2, &[1], &frequencies).unwrap();
        assert_eq!(strategy.frequency(2, &[1], aces), Some(1.0));
        assert_eq!(strategy.frequency(2, &[0], aces), Some(0.25));
        let range = strategy.range(2, &[1]).unwrap();
        assert_eq!(range.to_string(), "AA, AKs:0.5");
        assert_eq!(strategy.range(0, &[]).unwrap().len(), 1_326);

        assert_eq!(
            strategy.set(2, &[], &frequencies),
            Err(MultiwayError::UnknownDecision(2))
        );
        assert_eq!(
            strategy.set(0, &[], &frequencies[..5]),
            Err(MultiwayError::StrategyLength(5))
        );
        frequencies[7] = 1.5;
        assert_eq!(
            strategy.set(0, &[], &frequencies),
            Err(MultiwayError::InvalidFrequency)
        );

        assert_eq!(
            MultiwayStrategy::constant(1, 0.5),
            Err(MultiwayError::PlayerCount(1))
        );
        assert_eq!(
            MultiwayStrategy::constant(10, 0.5),
            Err(MultiwayError::PlayerCount(10))
        );
        for bad in [-0.1, 1.1, f64::NAN] {
            assert_eq!(
                MultiwayStrategy::constant(3, bad),
                Err(MultiwayError::InvalidFrequency)
            );
        }
    }

    #[test]
    fn a_strategy_for_other_seats_is_rejected() {
        let game = chips(&[10.0; 3], 0.0);
        let strategy = MultiwayStrategy::constant(4, 0.5).unwrap();
        assert_eq!(
            game.evaluate(&strategy, &MultiwayOptions::new().with_deals(10)),
            Err(MultiwayError::StrategyMismatch {
                expected: 3,
                found: 4
            })
        );
    }

    #[test]
    fn the_end_of_a_hand_follows_the_rules() {
        // Three seats with 10 chips each and blinds of 0.5 and 1. One deal:
        // aces, kings and queens, and the board keeps them in this order.
        let game = chips(&[10.0; 3], 0.0);
        let model = hand_made(&game, &[&[("AA", 3), ("KK", 2), ("QQ", 1)]], true);

        // Everyone folds, and an all-in that nobody calls.
        assert_close(&model.terminal(0, 0b000)[..3], &[10.0, 9.5, 10.5], 1e-12);
        assert_close(&model.terminal(0, 0b001)[..3], &[11.5, 9.5, 9.0], 1e-12);
        assert_close(&model.terminal(0, 0b010)[..3], &[10.0, 11.0, 9.0], 1e-12);

        // Aces against kings with the big blind's chip in the pot: 21 for
        // the winner, or 10.5 each. The table gives the three chances.
        let (aces, kings) = ("AA".parse().unwrap(), "KK".parse().unwrap());
        let tie = preflop_tie(aces, kings);
        let win = preflop_equity(aces, kings) - tie / 2.0;
        let lose = 1.0 - win - tie;
        let expected = [win * 21.0 + tie * 10.5, lose * 21.0 + tie * 10.5, 9.0];
        assert_close(&model.terminal(0, 0b011)[..3], &expected, 1e-12);

        // All three: the board decides, and the aces win everything.
        assert_close(&model.terminal(0, 0b111)[..3], &[30.0, 0.0, 0.0], 1e-12);

        // Without the table the board also decides between two seats.
        let model = hand_made(&game, &[&[("AA", 3), ("KK", 2), ("QQ", 1)]], false);
        assert_close(&model.terminal(0, 0b011)[..3], &[21.0, 0.0, 9.0], 1e-12);
        assert_close(&model.terminal(0, 0b110)[..3], &[10.0, 20.0, 0.0], 1e-12);
    }

    #[test]
    fn showdowns_of_some_seats_use_their_order_among_each_other() {
        // Four seats with stacks 10, 20, 30 and 40. The last two seats post
        // blinds of 0.5 and 1. The strengths of the hands are 1, 4, 2 and 3.
        let game = chips(&[10.0, 20.0, 30.0, 40.0], 0.0);
        let deal: &[(&str, u8)] = &[("72o", 1), ("AA", 4), ("KK", 2), ("QQ", 3)];
        let model = hand_made(&game, &[deal], false);

        // Seats 0, 1 and 2 are all-in, and the big blind folded 1. Seat 1
        // has the best hand: it wins the main pot of 31 and the side pot of
        // 20, and seat 2 keeps its last 10.
        assert_close(
            &model.terminal(0, 0b0111)[..4],
            &[0.0, 51.0, 10.0, 39.0],
            1e-12,
        );
        // Seats 0, 2 and 3: seat 1 folded and had posted nothing. Seat 3 has
        // the best hand of the three and wins 30 + 40 + 10.
        assert_close(
            &model.terminal(0, 0b1101)[..4],
            &[0.0, 20.0, 0.0, 80.0],
            1e-12,
        );
        // The same showdown is settled once.
        let settled = model.partial.borrow().values.len();
        let _ = model.terminal(0, 0b1101);
        assert_eq!(model.partial.borrow().values.len(), settled);
    }

    #[test]
    fn strategies_that_ignore_the_cards_have_known_values() {
        let game = chips(&[10.0, 12.0, 15.0], 0.25);
        let options = MultiwayOptions::new().with_deals(500);

        // Everyone folds: the big blind wins the small blind and two antes
        // in every deal, so the standard errors are zero.
        let folds = MultiwayStrategy::constant(3, 0.0).unwrap();
        let evaluation = game.evaluate(&folds, &options).unwrap();
        assert_close(evaluation.values(), &[9.75, 11.25, 16.0], 1e-9);
        assert_close(evaluation.standard_errors(), &[0.0; 3], 1e-9);

        // The first seat always moves all-in and nobody calls: it wins the
        // 0.75 and 1.25 that the blinds posted.
        let mut steals = folds.clone();
        steals.set(0, &[], &[1.0; 169]).unwrap();
        let evaluation = game.evaluate(&steals, &options).unwrap();
        assert_close(evaluation.values(), &[12.0, 11.25, 13.75], 1e-9);

        // The blinds could gain by calling with their best hands, and the
        // first seat already wins the pot every time.
        let gains = evaluation.best_response_gains();
        assert!(gains[0].abs() < 1e-12, "{gains:?}");
        assert!(gains[1] > 0.0 && gains[2] > 0.0, "{gains:?}");
        assert!((evaluation.largest_gain() - gains[1].max(gains[2])).abs() < 1e-15);
        let best = evaluation.best_response_values();
        assert!((best[1] - (11.25 + gains[1])).abs() < 1e-12);
    }

    #[test]
    fn two_seats_with_every_class_pair_are_the_heads_up_game() {
        for (stacks, ante) in [([10.0, 10.0], 0.0), ([20.0, 8.0], 0.25), ([3.0, 40.0], 0.0)] {
            let game = chips(&stacks, ante);
            let model = every_class_pair(&game);
            let heads_up = HeadsUpGame::new(stacks, 0.5, 1.0, ante, StackValue::Chips).unwrap();

            // Frequencies that differ from class to class and from seat to
            // seat.
            let pattern = |step: usize| -> Vec<f64> {
                (0..169usize)
                    .map(|class| f64::from(u8::try_from(class * step % 11).unwrap()) / 10.0)
                    .collect()
            };
            for (all_in, call) in [(pattern(3), pattern(7)), (pattern(1), vec![1.0; 169])] {
                let mut frequencies = vec![0.5; decision_count(2)];
                frequencies[..169].copy_from_slice(&all_in);
                frequencies[2 * 169..].copy_from_slice(&call);
                let evaluation = model.evaluate(&frequencies);
                let expected = heads_up.evaluate(&HeadsUpStrategy::new(&all_in, &call).unwrap());
                assert_close(evaluation.values(), &expected.values(), 1e-11);
                assert_close(
                    evaluation.best_response_gains(),
                    &expected.best_response_gains(),
                    1e-11,
                );
                assert_close(evaluation.standard_errors(), &[0.0, 0.0], 0.0);
            }
        }
    }

    #[test]
    fn two_seats_with_every_class_pair_reach_the_heads_up_equilibrium() {
        let game = chips(&[10.0, 10.0], 0.0);
        let options = MultiwayOptions::new()
            .with_target(1e-4)
            .with_max_iterations(2_000);
        let solution = every_class_pair(&game).solve(&options);
        assert!(solution.converged(), "{} iterations", solution.iterations());

        // The strategy is as close to an equilibrium of the heads-up game
        // as the solver says.
        let strategy = HeadsUpStrategy::new(
            solution.strategy().frequencies(0, &[]).unwrap(),
            solution.strategy().frequencies(1, &[0]).unwrap(),
        )
        .unwrap();
        let heads_up = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, StackValue::Chips).unwrap();
        let evaluation = heads_up.evaluate(&strategy);
        let gains = evaluation.best_response_gains();
        assert_close(solution.evaluation().best_response_gains(), &gains, 1e-11);
        assert!(gains[0].max(gains[1]) <= 1e-4 * 1.5);

        // Both solvers find the value of the game. Each value is within
        // twice the exploitability of it.
        let exact = heads_up.solve(&SolveOptions::new());
        let tolerance = 2.0 * (evaluation.exploitability() + exact.evaluation().exploitability());
        let difference = (evaluation.values()[0] - exact.evaluation().values()[0]).abs();
        assert!(
            difference <= tolerance + 1e-12,
            "{difference} above {tolerance}"
        );
    }

    #[test]
    fn every_seat_all_in_with_equal_stacks_is_a_fair_game() {
        // Everyone is all-in in every deal. With equal stacks the seats are
        // interchangeable, so each expects to keep its stack. The values
        // are within four standard errors of that.
        let game = chips(&[10.0; 4], 0.0);
        let strategy = MultiwayStrategy::constant(4, 1.0).unwrap();
        let options = MultiwayOptions::new().with_deals(40_000).with_seed(11);
        let evaluation = game.evaluate(&strategy, &options).unwrap();
        for (value, error) in evaluation.values().iter().zip(evaluation.standard_errors()) {
            assert!(*error > 0.05 && *error < 0.12, "{error}");
            assert!(
                (value - 10.0).abs() < 4.0 * error,
                "{value} with error {error}"
            );
        }
        let total: f64 = evaluation.values().iter().sum();
        assert!((total - 40.0).abs() < 1e-9);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn the_walk_matches_the_definition_of_the_gains(
            seats in 2usize..=5,
            choices in vec(prop_oneof![Just(0.0), Just(1.0), Just(0.3), 0.0..=1.0], 31 * 169),
            seed in 0u64..1_000,
            pair_table in any::<bool>(),
            ante in prop_oneof![Just(0.0), Just(0.125)],
        ) {
            // Many frequencies are exactly 0 or 1, so the walk skips
            // branches that the plain computation visits.
            let stacks: Vec<f64> = [10.0, 4.0, 25.0, 7.5, 13.0][..seats].to_vec();
            let game = chips(&stacks, ante);
            let frequencies = &choices[..decision_count(seats)];
            let options = MultiwayOptions::new()
                .with_deals(40)
                .with_seed(seed)
                .with_pair_table(pair_table);
            let model = Model::sampled(&game, &options);
            let totals = model.play(frequencies);

            let expected = plain_gains(&model, frequencies);
            for (gain, expected) in totals.gains.iter().zip(&expected) {
                prop_assert!((gain - expected).abs() <= 1e-12, "{gain} vs {expected}");
            }
            let mut values = [0.0; MAX_PLAYERS];
            for (deal, weight) in model.weights.iter().enumerate() {
                let deal_values = plain_values(&model, frequencies, deal, 0, 0);
                for seat in 0..seats {
                    values[seat] += weight * deal_values[seat];
                }
            }
            for seat in 0..seats {
                prop_assert!((totals.values[seat] - values[seat]).abs() <= 1e-12);
            }
            // The chips are conserved.
            let total: f64 = totals.values[..seats].iter().sum();
            prop_assert!((total - stacks.iter().sum::<f64>()).abs() <= 1e-9);
        }
    }
}
