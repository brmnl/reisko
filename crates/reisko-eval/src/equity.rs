//! All-in equity for two or more hands or ranges.

use std::collections::BTreeMap;

use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};
use reisko_cards::{Card, Rank, Suit};

use crate::{Category, HandValue, evaluate_unchecked};

/// The largest number of players in an equity calculation.
pub const MAX_PLAYERS: usize = 9;

/// The number of attempts to deal card-compatible hands for one sample.
///
/// Six players who all hold queens or better find a deal in about one of
/// 1,750 attempts. The limit is far above that, so that a sample fails
/// only where there is no deal at all or next to none.
const MAX_REJECTIONS: usize = 1_000_000;

/// A two-card hand.
type Hand = [Card; 2];

/// A two-card hand with a weight.
///
/// A range is a list of weighted hands. The weight says how often the hand is
/// played relative to the other hands of the range.
pub type WeightedHand = ([Card; 2], f64);

/// Settings of an equity calculation.
///
/// # Examples
///
/// ```
/// use reisko_eval::EquityOptions;
///
/// let options = EquityOptions::new().with_samples(50_000).with_seed(7);
/// assert_eq!(options.samples(), 50_000);
/// assert_eq!(options.seed(), 7);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EquityOptions {
    samples: u32,
    seed: u64,
    exhaustive_limit: u64,
}

impl Default for EquityOptions {
    fn default() -> EquityOptions {
        EquityOptions {
            samples: 10_000,
            seed: 0,
            exhaustive_limit: 60_000,
        }
    }
}

impl EquityOptions {
    /// Returns the default settings: 10,000 samples, seed 0 and an exhaustive
    /// limit of 60,000 hand evaluations.
    #[must_use]
    pub fn new() -> EquityOptions {
        EquityOptions::default()
    }

    /// Sets the number of Monte Carlo samples.
    #[must_use]
    pub const fn with_samples(mut self, samples: u32) -> EquityOptions {
        self.samples = samples;
        self
    }

    /// Sets the seed of the Monte Carlo sampling.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> EquityOptions {
        self.seed = seed;
        self
    }

    /// Sets the largest number of hand evaluations for which the result is
    /// enumerated exactly. Above it, the result is sampled. Use 0 to always
    /// sample and `u64::MAX` to always enumerate.
    #[must_use]
    pub const fn with_exhaustive_limit(mut self, limit: u64) -> EquityOptions {
        self.exhaustive_limit = limit;
        self
    }

    /// Returns the number of Monte Carlo samples.
    #[must_use]
    pub const fn samples(&self) -> u32 {
        self.samples
    }

    /// Returns the seed of the Monte Carlo sampling.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns the largest number of hand evaluations for exact enumeration.
    #[must_use]
    pub const fn exhaustive_limit(&self) -> u64 {
        self.exhaustive_limit
    }
}

/// How an equity result was computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EquityMethod {
    /// Every combination of hands and remaining board cards was enumerated.
    Exact,
    /// Hands and board cards were sampled with a seeded generator.
    MonteCarlo,
}

/// The equity of one player.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerEquity {
    hands: usize,
    total_weight: f64,
    equity: f64,
    win_rate: f64,
    tie_rate: f64,
    standard_error: f64,
}

impl PlayerEquity {
    /// Returns the number of hands of the player's range that are left after
    /// removing the board and the dead cards.
    #[must_use]
    pub const fn hands(&self) -> usize {
        self.hands
    }

    /// Returns the sum of the weights of those hands.
    #[must_use]
    pub const fn total_weight(&self) -> f64 {
        self.total_weight
    }

    /// Returns the share of the pot that the player wins on average, from 0
    /// to 1. A split pot counts as an equal share for each winner.
    #[must_use]
    pub const fn equity(&self) -> f64 {
        self.equity
    }

    /// Returns how often the player wins the whole pot, from 0 to 1.
    #[must_use]
    pub const fn win_rate(&self) -> f64 {
        self.win_rate
    }

    /// Returns how often the player splits the pot, from 0 to 1.
    #[must_use]
    pub const fn tie_rate(&self) -> f64 {
        self.tie_rate
    }

    /// Returns the standard error of the equity. It is 0 for an exact result.
    #[must_use]
    pub const fn standard_error(&self) -> f64 {
        self.standard_error
    }
}

/// The result of an equity calculation.
#[derive(Debug, Clone, PartialEq)]
pub struct EquityResult {
    players: Vec<PlayerEquity>,
    method: EquityMethod,
    samples: u64,
    seed: Option<u64>,
}

impl EquityResult {
    /// Returns the equity of each player, in the order of the input.
    #[must_use]
    pub fn players(&self) -> &[PlayerEquity] {
        &self.players
    }

    /// Returns how the result was computed.
    #[must_use]
    pub const fn method(&self) -> EquityMethod {
        self.method
    }

    /// Returns the number of outcomes that were evaluated: all of them for an
    /// exact result, or the number of samples.
    #[must_use]
    pub const fn samples(&self) -> u64 {
        self.samples
    }

    /// Returns the seed of a sampled result, or `None` for an exact result.
    #[must_use]
    pub const fn seed(&self) -> Option<u64> {
        self.seed
    }

    /// Returns `true` if the result was enumerated exactly.
    #[must_use]
    pub fn is_exact(&self) -> bool {
        self.method == EquityMethod::Exact
    }
}

/// The error returned when an equity calculation cannot be run.
///
/// Players are identified by their index in the input, starting at 0.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EquityError {
    /// The number of players is not between 2 and [`MAX_PLAYERS`].
    #[error("equity needs 2 to {MAX_PLAYERS} players, got {0}")]
    PlayerCount(usize),
    /// The board does not have 0, 3, 4 or 5 cards.
    #[error("the board must have 0, 3, 4 or 5 cards, got {0}")]
    BoardSize(usize),
    /// A card occurs more than once among the board and the dead cards.
    #[error("duplicate card among the board and the dead cards: {0}")]
    DuplicateCard(Card),
    /// The number of samples is 0.
    #[error("the number of samples must be positive")]
    NoSamples,
    /// A hand of a player has the same card twice.
    #[error("player {0} has a hand with the same card twice")]
    InvalidHand(usize),
    /// A weight of a player's hand is negative or not a finite number.
    #[error("player {0} has a weight that is negative or not finite")]
    InvalidWeight(usize),
    /// A hand occurs more than once in a player's range.
    #[error("player {0} has the same hand more than once")]
    DuplicateHand(usize),
    /// A player has no hands left after removing the board and the dead
    /// cards.
    #[error("player {0} has no hands left after removing the board and the dead cards")]
    EmptyRange(usize),
    /// Two players are each fixed to one hand and the hands share a card.
    #[error("two players hold the same card")]
    SharedCard,
    /// The ranges overlap so much that no compatible hands can be dealt:
    /// enumeration found no deal, or a sample found none in a million
    /// attempts and the ranges are too large to list their deals. Also
    /// returned if the weights of the hands that can be dealt together are
    /// too small to add up to a number above 0.
    ///
    /// A sample draws a hand for every player and starts again if two
    /// hands share a card. Where fewer than about one draw in 100,000 fits,
    /// samples start to fail. If there are at most 200,000 ways to give
    /// every player a hand, the deals are then listed and drawn from the
    /// list, and sampling always succeeds. With more ways and deals that
    /// rare, such as nine players with the same few pairs, this error is
    /// returned, and only after many attempts.
    #[error("the ranges overlap too heavily to deal compatible hands")]
    Incompatible,
    /// Too few cards are left to complete the board.
    #[error("too few cards are left to complete the board")]
    NotEnoughCards,
}

/// Computes the all-in equity of two to nine players.
///
/// Each player is a range: a list of two-card hands with weights. A single
/// hand is a range of one. `board` holds 0, 3, 4 or 5 known board cards, and
/// `dead` holds further cards that are out of play.
///
/// The result is exact when the number of hand evaluations needed, the hand
/// combinations times the possible boards times the players, is at most
/// [`EquityOptions::exhaustive_limit`]. Otherwise it is sampled with a seeded
/// generator, and each player's equity carries a standard error. The same
/// input and options always give the same result.
///
/// Hand combinations are weighted by the product of the players' weights
/// over the combinations that share no card. This accounts for card removal.
/// Hands that contain a board or dead card are dropped, and so are hands with
/// weight 0. A split pot gives each winner an equal share. The order of the
/// hands inside a range does not matter.
///
/// # Errors
///
/// Returns an [`EquityError`] if the number of players, the board size or
/// the number of samples is invalid, if cards or hands are duplicated, if a
/// weight is negative or not finite, if a player has no hands left, or if no
/// card-compatible hands can be dealt.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_eval::{EquityOptions, equity};
///
/// let hand = |codes: &str| -> Result<Vec<([Card; 2], f64)>, reisko_cards::ParseCardError> {
///     let cards = Card::parse_list(codes)?;
///     Ok(vec![([cards[0], cards[1]], 1.0)])
/// };
///
/// // A flush draw with two overcards against a pair on the turn:
/// // 15 of the 44 river cards win.
/// let board = Card::parse_list("2h 7h 9c Js")?;
/// let result = equity(&[hand("Ah Kh")?, hand("Qc Qd")?], &board, &[], &EquityOptions::new())?;
/// assert!(result.is_exact());
/// assert_eq!(result.samples(), 44);
/// assert!((result.players()[0].equity() - 15.0 / 44.0).abs() < 1e-12);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn equity<P: AsRef<[WeightedHand]>>(
    players: &[P],
    board: &[Card],
    dead: &[Card],
    options: &EquityOptions,
) -> Result<EquityResult, EquityError> {
    if !(2..=MAX_PLAYERS).contains(&players.len()) {
        return Err(EquityError::PlayerCount(players.len()));
    }
    if ![0, 3, 4, 5].contains(&board.len()) {
        return Err(EquityError::BoardSize(board.len()));
    }
    let mut known = 0u64;
    for card in board.iter().chain(dead) {
        if known & card.mask() != 0 {
            return Err(EquityError::DuplicateCard(*card));
        }
        known |= card.mask();
    }
    if options.samples == 0 {
        return Err(EquityError::NoSamples);
    }

    let mut available = Vec::with_capacity(players.len());
    for (index, player) in players.iter().enumerate() {
        let hands = available_hands(player.as_ref(), known, index)?;
        if hands.is_empty() {
            return Err(EquityError::EmptyRange(index));
        }
        available.push(hands);
    }

    // Players with exactly one hand must not share a card.
    let mut fixed = 0u64;
    for hands in &available {
        if let [(hand, _)] = hands[..] {
            let mask = hand_mask(hand);
            if fixed & mask != 0 {
                return Err(EquityError::SharedCard);
            }
            fixed |= mask;
        }
    }

    let runout = 5 - board.len();
    let free = Card::COUNT
        .saturating_sub(count_cards(known))
        .saturating_sub(2 * available.len());
    if free < runout {
        return Err(EquityError::NotEnoughCards);
    }

    let calculation = Calculation {
        available,
        board,
        known,
        runout,
        free,
    };
    if calculation.evaluations_estimate() <= u128::from(options.exhaustive_limit) {
        calculation.enumerate()
    } else {
        calculation.simulate(options.samples, options.seed)
    }
}

/// Validates one player's range and returns the hands that are still
/// possible, in canonical order from high to low.
fn available_hands(
    hands: &[WeightedHand],
    known: u64,
    player: usize,
) -> Result<Vec<WeightedHand>, EquityError> {
    let mut by_hand: BTreeMap<Hand, f64> = BTreeMap::new();
    for &([a, b], weight) in hands {
        if a == b {
            return Err(EquityError::InvalidHand(player));
        }
        if !weight.is_finite() || weight < 0.0 {
            return Err(EquityError::InvalidWeight(player));
        }
        let hand = if a > b { [a, b] } else { [b, a] };
        if by_hand.insert(hand, weight).is_some() {
            return Err(EquityError::DuplicateHand(player));
        }
    }
    Ok(by_hand
        .into_iter()
        .rev()
        .filter(|&(hand, weight)| weight > 0.0 && known & hand_mask(hand) == 0)
        .collect())
}

fn hand_mask(hand: Hand) -> u64 {
    hand[0].mask() | hand[1].mask()
}

fn count_cards(mask: u64) -> usize {
    usize::try_from(mask.count_ones()).unwrap_or(usize::MAX)
}

struct Calculation<'a> {
    /// The possible hands of each player.
    available: Vec<Vec<WeightedHand>>,
    board: &'a [Card],
    /// The board and the dead cards.
    known: u64,
    /// The number of board cards still to come.
    runout: usize,
    /// The number of cards left once every player holds a hand.
    free: usize,
}

impl Calculation<'_> {
    /// Returns an upper bound of the hand evaluations that enumeration needs.
    fn evaluations_estimate(&self) -> u128 {
        let assignments = self.available.iter().fold(1u128, |product, hands| {
            product.saturating_mul(hands.len() as u128)
        });
        assignments
            .saturating_mul(binomial(self.free as u128, self.runout as u128))
            .saturating_mul(self.available.len() as u128)
    }

    fn enumerate(&self) -> Result<EquityResult, EquityError> {
        let mut tally = Tally::new(self.available.len());
        let mut hands = Vec::with_capacity(self.available.len());
        // The weights of each player are scaled by a power of two that
        // brings the largest one near 1. Equities do not depend on the
        // scale, a power of two changes no bit of a result, and the
        // product of the weights of a deal then cannot leave the range of
        // the numbers because all weights are tiny or huge.
        let scaled: Vec<Vec<WeightedHand>> =
            self.available.iter().map(|hands| near_one(hands)).collect();
        each_assignment(
            &scaled,
            &mut hands,
            self.known,
            1.0,
            &mut |hands, used, weight| {
                let stub: Vec<Card> = Card::all().filter(|card| used & card.mask() == 0).collect();
                let mut runout = Vec::with_capacity(self.runout);
                for_each_combination(&stub, self.runout, 0, &mut runout, &mut |runout| {
                    tally.add(hands, self.board, runout, weight);
                });
            },
        );
        if tally.count == 0 || !(tally.total > 0.0 && tally.total.is_finite()) {
            return Err(EquityError::Incompatible);
        }
        Ok(tally.result(&self.available, EquityMethod::Exact, None))
    }

    fn simulate(&self, samples: u32, seed: u64) -> Result<EquityResult, EquityError> {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        // The weights are scaled as for the enumeration, so that their sums
        // stay in the range of the numbers. A power of two changes no draw.
        let scaled: Vec<Vec<WeightedHand>> =
            self.available.iter().map(|hands| near_one(hands)).collect();
        let cumulative: Vec<Vec<f64>> = scaled
            .iter()
            .map(|hands| {
                hands
                    .iter()
                    .scan(0.0, |sum, &(_, weight)| {
                        *sum += weight;
                        Some(*sum)
                    })
                    .collect()
            })
            .collect();
        let deck: Vec<Card> = Card::all().collect();
        let mut tally = Tally::new(self.available.len());
        let mut hands = Vec::with_capacity(self.available.len());
        let mut runout = Vec::with_capacity(self.runout);
        // The deals that can be dealt at all, listed once a sample has found
        // none by drawing.
        let mut listed: Option<Listed> = None;
        for _ in 0..samples {
            let drawn = match &listed {
                None => self.sample_hands(&mut rng, &cumulative, &mut hands),
                Some(_) => Err(EquityError::Incompatible),
            };
            let mut used = match drawn {
                Ok(used) => used,
                Err(error) => {
                    // Drawing fails where deals are rare: the ranges fit
                    // together in few ways, or only with hands of a tiny
                    // weight. If the ranges are small, all deals are listed
                    // and the rest of the samples are drawn from the list,
                    // with the same probabilities.
                    let deals = match listed.take() {
                        Some(deals) => deals,
                        None => Listed::new(&scaled, self.known).ok_or(error)?,
                    };
                    let used = deals.draw(&mut rng, self.known, &mut hands);
                    listed = Some(deals);
                    used
                }
            };
            runout.clear();
            // Enough free cards are left, so this loop ends.
            while runout.len() < self.runout {
                let card = deck[rng.random_range(0..deck.len())];
                if used & card.mask() == 0 {
                    used |= card.mask();
                    runout.push(card);
                }
            }
            tally.add(&hands, self.board, &runout, 1.0);
        }
        Ok(tally.result(&self.available, EquityMethod::MonteCarlo, Some(seed)))
    }

    /// Draws every player's hand independently, in proportion to its weight,
    /// and retries on any shared card.
    ///
    /// The result is a draw over the compatible assignments weighted by the
    /// product of the weights, which is what enumeration computes.
    fn sample_hands(
        &self,
        rng: &mut ChaCha8Rng,
        cumulative: &[Vec<f64>],
        hands: &mut Vec<Hand>,
    ) -> Result<u64, EquityError> {
        'attempt: for _ in 0..MAX_REJECTIONS {
            hands.clear();
            let mut used = self.known;
            for (candidates, cumulative) in self.available.iter().zip(cumulative) {
                let total = cumulative.last().copied().unwrap_or(0.0);
                let target = rng.random::<f64>() * total;
                let index = cumulative
                    .partition_point(|&sum| sum <= target)
                    .min(candidates.len().saturating_sub(1));
                let Some(&(hand, _)) = candidates.get(index) else {
                    return Err(EquityError::Incompatible);
                };
                let mask = hand_mask(hand);
                if used & mask != 0 {
                    continue 'attempt;
                }
                used |= mask;
                hands.push(hand);
            }
            return Ok(used);
        }
        Err(EquityError::Incompatible)
    }
}

/// Calls `visit` for every card-compatible assignment of hands, with the
/// cards in use and the product of the weights of the chosen hands.
fn each_assignment(
    available: &[Vec<WeightedHand>],
    hands: &mut Vec<Hand>,
    used: u64,
    weight: f64,
    visit: &mut dyn FnMut(&[Hand], u64, f64),
) {
    let Some(candidates) = available.get(hands.len()) else {
        visit(hands, used, weight);
        return;
    };
    for &(hand, hand_weight) in candidates {
        let mask = hand_mask(hand);
        if used & mask != 0 {
            continue;
        }
        hands.push(hand);
        each_assignment(available, hands, used | mask, weight * hand_weight, visit);
        hands.pop();
    }
}

/// Returns the hands with their weights times the power of two that
/// brings the largest weight to at least one half and below 1.
fn near_one(hands: &[WeightedHand]) -> Vec<WeightedHand> {
    let mut scaled = hands.to_vec();
    loop {
        let largest = scaled.iter().map(|&(_, weight)| weight).fold(0.0, f64::max);
        if !(largest > 0.0 && largest.is_finite()) || (0.5..1.0).contains(&largest) {
            return scaled;
        }
        // One step covers a factor of at most 2 to the power of 996, so
        // that the scale itself stays a number. The smallest and the
        // largest weights need a second step.
        let mut scale = 1.0;
        while largest * scale >= 1.0 && scale > 1e-300 {
            scale *= 0.5;
        }
        while largest * scale < 0.5 && scale < 1e300 {
            scale *= 2.0;
        }
        for (_, weight) in &mut scaled {
            *weight *= scale;
        }
    }
}

/// The largest number of ways to give every player a hand, shared cards
/// or not, for which all deals are listed when drawing finds none.
const MAX_LISTED: u128 = 200_000;

/// All deals of hands that share no card, with the running sum of the
/// products of their weights.
struct Listed {
    deals: Vec<Hand>,
    players: usize,
    cumulative: Vec<f64>,
}

impl Listed {
    /// Lists the deals, or returns `None` if there are too many ways to
    /// give every player a hand, or no deal with a weight above 0.
    fn new(available: &[Vec<WeightedHand>], known: u64) -> Option<Listed> {
        let ways = available.iter().fold(1u128, |product, hands| {
            product.saturating_mul(hands.len() as u128)
        });
        if ways > MAX_LISTED {
            return None;
        }
        let mut deals = Vec::new();
        let mut cumulative = Vec::new();
        let mut total = 0.0;
        let mut hands = Vec::with_capacity(available.len());
        each_assignment(
            available,
            &mut hands,
            known,
            1.0,
            &mut |hands, _, weight| {
                if weight > 0.0 {
                    total += weight;
                    deals.extend_from_slice(hands);
                    cumulative.push(total);
                }
            },
        );
        (total > 0.0 && total.is_finite()).then_some(Listed {
            deals,
            players: available.len(),
            cumulative,
        })
    }

    /// Draws a deal in proportion to the product of its weights. Returns
    /// the cards in use.
    fn draw(&self, rng: &mut ChaCha8Rng, known: u64, hands: &mut Vec<Hand>) -> u64 {
        let total = self.cumulative.last().copied().unwrap_or(0.0);
        let target = rng.random::<f64>() * total;
        let index = self
            .cumulative
            .partition_point(|&sum| sum <= target)
            .min(self.cumulative.len().saturating_sub(1));
        hands.clear();
        hands.extend_from_slice(&self.deals[index * self.players..(index + 1) * self.players]);
        hands
            .iter()
            .fold(known, |used, &hand| used | hand_mask(hand))
    }
}

/// Returns the number of ways to choose `k` of `n` items.
fn binomial(n: u128, k: u128) -> u128 {
    if k > n {
        return 0;
    }
    (1..=k).fold(1, |product, i| product * (n - k + i) / i)
}

/// Calls `visit` for every combination of `size` cards of the pool.
fn for_each_combination(
    pool: &[Card],
    size: usize,
    start: usize,
    chosen: &mut Vec<Card>,
    visit: &mut dyn FnMut(&[Card]),
) {
    if chosen.len() == size {
        visit(chosen);
        return;
    }
    for (index, &card) in pool.iter().enumerate().skip(start) {
        if pool.len() - index < size - chosen.len() {
            break;
        }
        chosen.push(card);
        for_each_combination(pool, size, index + 1, chosen, visit);
        chosen.pop();
    }
}

/// Weighted sums over evaluated outcomes. Monte Carlo samples have weight 1,
/// because the weights are applied when sampling. Enumeration weights each
/// assignment.
struct Tally {
    wins: Vec<f64>,
    ties: Vec<f64>,
    shares: Vec<f64>,
    squares: Vec<f64>,
    /// The number of outcomes evaluated.
    count: u64,
    /// The sum of the outcome weights.
    total: f64,
    values: Vec<HandValue>,
}

impl Tally {
    fn new(players: usize) -> Tally {
        Tally {
            wins: vec![0.0; players],
            ties: vec![0.0; players],
            shares: vec![0.0; players],
            squares: vec![0.0; players],
            count: 0,
            total: 0.0,
            values: vec![HandValue::new(Category::HighCard, &[]); players],
        }
    }

    fn add(&mut self, hands: &[Hand], board: &[Card], runout: &[Card], weight: f64) {
        let mut cards = [Card::new(Rank::Two, Suit::Clubs); 7];
        let community = (board.len() + runout.len()).min(5);
        for (slot, &card) in cards[2..2 + community]
            .iter_mut()
            .zip(board.iter().chain(runout))
        {
            *slot = card;
        }
        for (value, hand) in self.values.iter_mut().zip(hands) {
            cards[..2].copy_from_slice(hand);
            *value = evaluate_unchecked(&cards[..2 + community]);
        }
        let Some(best) = self.values.iter().copied().max() else {
            return;
        };
        let mut winners = 0u32;
        for &value in &self.values {
            if value == best {
                winners += 1;
            }
        }
        let share = 1.0 / f64::from(winners);
        for (index, &value) in self.values.iter().enumerate() {
            if value == best {
                if winners == 1 {
                    self.wins[index] += weight;
                } else {
                    self.ties[index] += weight;
                }
                self.shares[index] += weight * share;
                self.squares[index] += weight * share * share;
            }
        }
        self.count += 1;
        self.total += weight;
    }

    fn result(
        &self,
        available: &[Vec<WeightedHand>],
        method: EquityMethod,
        seed: Option<u64>,
    ) -> EquityResult {
        let total = self.total;
        let players = available
            .iter()
            .enumerate()
            .map(|(index, hands)| {
                let equity = self.shares[index] / total;
                let standard_error = match method {
                    EquityMethod::Exact => 0.0,
                    EquityMethod::MonteCarlo => {
                        ((self.squares[index] / total - equity * equity).max(0.0) / total).sqrt()
                    }
                };
                PlayerEquity {
                    hands: hands.len(),
                    total_weight: hands.iter().map(|&(_, weight)| weight).sum(),
                    equity,
                    win_rate: self.wins[index] / total,
                    tie_rate: self.ties[index] / total,
                    standard_error,
                }
            })
            .collect();
        EquityResult {
            players,
            method,
            samples: self.count,
            seed,
        }
    }
}

#[cfg(test)]
mod tests {
    use reisko_ranges::HandRange;

    use super::*;

    fn ranges(players: &[&str]) -> Vec<Vec<WeightedHand>> {
        players
            .iter()
            .map(|notation| notation.parse::<HandRange>().unwrap().iter().collect())
            .collect()
    }

    fn calc(
        players: &[&str],
        board: &str,
        options: EquityOptions,
    ) -> Result<EquityResult, EquityError> {
        equity(
            &ranges(players),
            &Card::parse_list(board).unwrap(),
            &[],
            &options,
        )
    }

    fn seeded(seed: u64) -> EquityOptions {
        EquityOptions::new().with_seed(seed)
    }

    fn equities(result: &EquityResult) -> Vec<f64> {
        result.players().iter().map(PlayerEquity::equity).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn turn_equity_is_exact_outs_over_rivers() {
        // AhKh vs QcQd on 2h 7h 9c Js: 9 hearts + 3 aces + 3 kings = 15 outs of 44.
        let result = calc(&["AhKh", "QcQd"], "2h7h9cJs", EquityOptions::new()).unwrap();
        assert!(result.is_exact());
        assert_eq!(result.method(), EquityMethod::Exact);
        assert_eq!(result.samples(), 44);
        assert_eq!(result.seed(), None);
        assert!(close(result.players()[0].equity(), 15.0 / 44.0));
        assert!(close(result.players()[1].equity(), 29.0 / 44.0));
        assert!(close(result.players()[0].win_rate(), 15.0 / 44.0));
        assert!(close(result.players()[0].tie_rate(), 0.0));
        assert!(close(result.players()[0].standard_error(), 0.0));
    }

    #[test]
    fn river_hand_vs_range() {
        let result = calc(&["AsAh", "KK"], "2c3d4h9sTc", EquityOptions::new()).unwrap();
        assert_eq!(result.samples(), 6);
        assert!(close(result.players()[0].equity(), 1.0));
        assert!(close(result.players()[1].equity(), 0.0));
    }

    #[test]
    fn split_pot_when_both_play_the_board() {
        let result = calc(&["AhKd", "AcKs"], "2c3d4h5s6c", EquityOptions::new()).unwrap();
        assert!(equities(&result).iter().all(|&equity| close(equity, 0.5)));
        assert!(
            result
                .players()
                .iter()
                .all(|player| close(player.tie_rate(), 1.0) && close(player.win_rate(), 0.0))
        );
    }

    #[test]
    fn card_removal() {
        let result = calc(&["AsAh", "KK"], "Kd7c2h", EquityOptions::new()).unwrap();
        assert_eq!(result.players()[1].hands(), 3);
        assert!(close(result.players()[1].total_weight(), 3.0));
        assert_eq!(result.samples(), 3 * 990);
    }

    #[test]
    fn dead_cards_are_removed_from_ranges_and_runouts() {
        // Without the two remaining queens as outs, the pair of kings wins
        // every river.
        let board = Card::parse_list("2c7d9hJs").unwrap();
        let dead = Card::parse_list("QhQs").unwrap();
        let result = equity(
            &ranges(&["KsKh", "QcQd"]),
            &board,
            &dead,
            &EquityOptions::new(),
        )
        .unwrap();
        assert_eq!(result.samples(), 42);
        assert!(close(result.players()[0].equity(), 1.0));
    }

    #[test]
    fn preflop_monte_carlo_is_within_error_of_the_exact_value_and_reproducible() {
        // The exact value comes from the enumeration of all 1,712,304 boards
        // in tests/equity_exact.rs.
        let exact = 0.812_55;
        let result = calc(&["AsAh", "KdKc"], "", seeded(42)).unwrap();
        assert_eq!(result.method(), EquityMethod::MonteCarlo);
        assert_eq!(result.seed(), Some(42));
        assert_eq!(result.samples(), 10_000);
        let player = &result.players()[0];
        assert!(player.standard_error() > 0.0);
        assert!((player.equity() - exact).abs() < 4.0 * player.standard_error());
        assert_eq!(result, calc(&["AsAh", "KdKc"], "", seeded(42)).unwrap());
        assert_ne!(result, calc(&["AsAh", "KdKc"], "", seeded(43)).unwrap());
    }

    #[test]
    fn range_vs_range_preflop() {
        let result = calc(&["AA", "KK"], "", seeded(7)).unwrap();
        assert!((result.players()[0].equity() - 0.82).abs() < 0.015);
    }

    #[test]
    fn multiway_equities_sum_to_one() {
        let result = calc(&["AsAh", "KK", "random"], "Ts9s2d", seeded(1)).unwrap();
        let total: f64 = equities(&result).iter().sum();
        assert!((total - 1.0).abs() < 1e-9);
    }

    #[test]
    fn nine_players_are_supported() {
        let players = ["random"; 9];
        let result = calc(&players, "", seeded(5).with_samples(2_000)).unwrap();
        assert_eq!(result.players().len(), 9);
        let total: f64 = equities(&result).iter().sum();
        assert!((total - 1.0).abs() < 1e-9);
        // Nine equal ranges each win about one ninth.
        for player in result.players() {
            assert!((player.equity() - 1.0 / 9.0).abs() < 6.0 * player.standard_error());
        }
    }

    #[test]
    fn invalid_input() {
        let options = EquityOptions::new();
        assert_eq!(
            calc(&["AsAh"], "", options),
            Err(EquityError::PlayerCount(1))
        );
        assert_eq!(
            calc(&["AA"; 10], "", options),
            Err(EquityError::PlayerCount(10))
        );
        assert_eq!(
            calc(&["AsAh", "KK"], "2c3d", options),
            Err(EquityError::BoardSize(2))
        );
        assert_eq!(
            calc(&["AsAh", "KK"], "2c2c3d", options),
            Err(EquityError::DuplicateCard(
                Card::parse_list("2c").unwrap()[0]
            ))
        );
        assert_eq!(
            calc(&["AsKs", "AsQd"], "", options),
            Err(EquityError::SharedCard)
        );
        assert_eq!(
            calc(&["AsKs", "AA"], "AcAdAh", options),
            Err(EquityError::EmptyRange(1))
        );
        assert_eq!(
            calc(&["AsAh", "KK"], "", options.with_samples(0)),
            Err(EquityError::NoSamples)
        );
    }

    #[test]
    fn invalid_hands_and_weights() {
        let options = EquityOptions::new();
        let [ace, king, queen, jack] = Card::parse_list("AsKsQsJs").unwrap()[..] else {
            panic!("four cards");
        };
        let fixed = vec![([queen, jack], 1.0)];
        let run = |hands: Vec<WeightedHand>| equity(&[fixed.clone(), hands], &[], &[], &options);

        assert_eq!(
            run(vec![([ace, ace], 1.0)]),
            Err(EquityError::InvalidHand(1))
        );
        assert_eq!(
            run(vec![([ace, king], -0.5)]),
            Err(EquityError::InvalidWeight(1))
        );
        assert_eq!(
            run(vec![([ace, king], f64::NAN)]),
            Err(EquityError::InvalidWeight(1))
        );
        assert_eq!(
            run(vec![([ace, king], f64::INFINITY)]),
            Err(EquityError::InvalidWeight(1))
        );
        assert_eq!(
            run(vec![([ace, king], 1.0), ([king, ace], 0.5)]),
            Err(EquityError::DuplicateHand(1))
        );
        // A weight of 0 removes the hand.
        assert_eq!(
            run(vec![([ace, king], 0.0)]),
            Err(EquityError::EmptyRange(1))
        );
        assert_eq!(run(vec![]), Err(EquityError::EmptyRange(1)));
    }

    #[test]
    fn too_many_dead_cards_leave_no_board() {
        let dead: Vec<Card> = Card::all().take(45).collect();
        let players = ranges(&["AsAh", "KsKh"]);
        assert_eq!(
            equity(&players, &[], &dead, &EquityOptions::new()),
            Err(EquityError::NotEnoughCards)
        );
        // Exactly five free cards are enough for one board.
        let dead: Vec<Card> = Card::all().take(43).collect();
        let result = equity(&players, &[], &dead, &EquityOptions::new()).unwrap();
        assert_eq!(result.samples(), 1);
    }

    #[test]
    fn overlapping_ranges_without_a_compatible_deal_are_rejected() {
        // Both players can only hold hands that contain the ace of spades.
        let exact = calc(
            &["AsKs, AsQs", "AsJs, AsTs"],
            "",
            EquityOptions::new().with_exhaustive_limit(u64::MAX),
        );
        assert_eq!(exact, Err(EquityError::Incompatible));
        let sampled = calc(
            &["AsKs, AsQs", "AsJs, AsTs"],
            "",
            EquityOptions::new().with_exhaustive_limit(0),
        );
        assert_eq!(sampled, Err(EquityError::Incompatible));
    }

    /// With a fixed opponent and no shared cards, the equity of a weighted
    /// range is the weighted average of the exact equities of its hands.
    #[test]
    fn weighted_range_is_the_weighted_average_of_its_combos() {
        let board = "2c 7d 9h";
        let exact = |hand: &str| {
            calc(&[hand, "QdQc"], board, EquityOptions::new())
                .unwrap()
                .players()[0]
                .equity()
        };
        let (aces, kings) = (exact("AsAh"), exact("KsKh"));
        let result = calc(&["AsAh, KsKh:0.5", "QdQc"], board, EquityOptions::new()).unwrap();
        assert!(result.is_exact());
        let expected = (aces + 0.5 * kings) / 1.5;
        assert!(close(result.players()[0].equity(), expected));
        assert!(close(result.players()[1].equity(), 1.0 - expected));
        assert_eq!(result.players()[0].hands(), 2);
        assert!(close(result.players()[0].total_weight(), 1.5));
    }

    #[test]
    fn full_weights_change_nothing_and_monte_carlo_matches_enumeration() {
        // Same seed, same samples: weights of 1 must give identical results.
        let plain = calc(&["QQ+, AK", "random"], "Ks 7d 2c", seeded(3)).unwrap();
        let weighted = calc(&["QQ+:1, AK:1", "random"], "Ks 7d 2c", seeded(3)).unwrap();
        assert_eq!(plain.players(), weighted.players());

        let players = ["QQ+, AKs:0.25, AKo:0.5", "JJ-99:0.5, AQs"];
        let exact = calc(
            &players,
            "Ks 7d 2c",
            EquityOptions::new().with_exhaustive_limit(50_000_000),
        )
        .unwrap();
        assert!(exact.is_exact());
        let sampled = calc(
            &players,
            "Ks 7d 2c",
            seeded(9).with_samples(40_000).with_exhaustive_limit(0),
        )
        .unwrap();
        for (exact, sampled) in exact.players().iter().zip(sampled.players()) {
            assert!(
                (exact.equity() - sampled.equity()).abs() < 4.0 * sampled.standard_error(),
                "{} vs {} with standard error {}",
                exact.equity(),
                sampled.equity(),
                sampled.standard_error()
            );
        }
    }

    #[test]
    fn the_order_of_hands_in_a_range_does_not_matter() {
        let board = Card::parse_list("Ks 7d 2c").unwrap();
        let players = ranges(&["QQ+, AK:0.5", "JJ-99, AQs"]);
        let mut reversed = players.clone();
        for hands in &mut reversed {
            hands.reverse();
            for (hand, _) in hands.iter_mut() {
                hand.reverse();
            }
        }
        for options in [
            EquityOptions::new().with_exhaustive_limit(u64::MAX),
            seeded(11).with_exhaustive_limit(0),
        ] {
            assert_eq!(
                equity(&players, &board, &[], &options),
                equity(&reversed, &board, &[], &options)
            );
        }
    }

    #[test]
    fn binomial_coefficients() {
        assert_eq!(binomial(52, 5), 2_598_960);
        assert_eq!(binomial(48, 5), 1_712_304);
        assert_eq!(binomial(45, 2), 990);
        assert_eq!(binomial(5, 0), 1);
        assert_eq!(binomial(3, 5), 0);
    }
}
