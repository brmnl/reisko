use crate::{Position, Street, TreeError};

/// The largest bet or raise size, as a multiple of the pot.
const MAX_SIZE: f64 = 100.0;

/// The bet and raise sizes of one player on one street, as fractions of the
/// pot.
///
/// A bet of size `f` puts `f` times the pot into the pot. A raise of size `f`
/// first matches the bet to face and then adds `f` times the pot as it is
/// after that call. Amounts are rounded to whole chips, and half a chip is
/// rounded up: 0.7 of a pot of 45 is 31.5 and gives 32, like 0.1 of it is
/// 4.5 and gives 5. A size with up to six decimals is multiplied as a
/// decimal number, so the result is that of the decimal product for every
/// pot. A number within the rounding of float arithmetic of such a decimal,
/// like the sum of 0.1 and 0.2, counts as that decimal. Any other size,
/// such as five sixths written as 0.8333333333333333, is multiplied as a
/// binary number: its product with a pot of 9 is a hair below 7.5 and gives
/// 7. Write such a size with up to six decimals to have it rounded as a
/// decimal.
///
/// # Examples
///
/// ```
/// use reisko_tree::BetSizes;
///
/// // Bet a third or three quarters of the pot. Raise by half the pot.
/// let sizes = BetSizes::new(&[0.33, 0.75], &[0.5]);
/// assert_eq!(sizes.bets(), [0.33, 0.75]);
/// assert_eq!(sizes.raises(), [0.5]);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BetSizes {
    bets: Vec<f64>,
    raises: Vec<f64>,
}

impl BetSizes {
    /// Creates sizes from bet fractions and raise fractions. The values are
    /// checked when the tree is built.
    #[must_use]
    pub fn new(bets: &[f64], raises: &[f64]) -> BetSizes {
        BetSizes {
            bets: bets.to_vec(),
            raises: raises.to_vec(),
        }
    }

    /// Returns sizes without any bet or raise. With them a player can only
    /// check, call, fold or, if the tree allows it, move all-in.
    #[must_use]
    pub fn none() -> BetSizes {
        BetSizes::default()
    }

    /// Returns the bet sizes as fractions of the pot.
    #[must_use]
    pub fn bets(&self) -> &[f64] {
        &self.bets
    }

    /// Returns the raise sizes as fractions of the pot after a call.
    #[must_use]
    pub fn raises(&self) -> &[f64] {
        &self.raises
    }

    fn validate(&self) -> Result<(), TreeError> {
        let valid = self
            .bets
            .iter()
            .chain(&self.raises)
            .all(|&size| size.is_finite() && size > 0.0 && size <= MAX_SIZE);
        if valid {
            Ok(())
        } else {
            Err(TreeError::InvalidSize)
        }
    }
}

/// The rake: the share of the pot that the house takes.
///
/// # Examples
///
/// ```
/// use reisko_tree::Rake;
///
/// // 5 percent, at most 300 chips, and nothing if no flop was dealt.
/// let rake = Rake::new(0.05, 300, true)?;
/// assert_eq!(rake.amount(2_000, true), 100);
/// assert_eq!(rake.amount(20_000, true), 300);
/// assert_eq!(rake.amount(2_000, false), 0);
/// # Ok::<(), reisko_tree::TreeError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rake {
    rate: f64,
    cap: u32,
    no_flop_no_drop: bool,
}

impl Rake {
    /// No rake.
    pub const NONE: Rake = Rake {
        rate: 0.0,
        cap: 0,
        no_flop_no_drop: false,
    };

    /// Creates a rake from its rate, its cap in chips and the rule "no flop,
    /// no drop", under which a pot that ends before the flop pays no rake.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::InvalidRake`] if the rate is not a number from 0
    /// to 1.
    pub fn new(rate: f64, cap: u32, no_flop_no_drop: bool) -> Result<Rake, TreeError> {
        if rate.is_finite() && (0.0..=1.0).contains(&rate) {
            Ok(Rake {
                rate,
                cap,
                no_flop_no_drop,
            })
        } else {
            Err(TreeError::InvalidRake)
        }
    }

    /// Returns the rate, from 0 to 1.
    #[must_use]
    pub const fn rate(&self) -> f64 {
        self.rate
    }

    /// Returns the largest rake in chips.
    #[must_use]
    pub const fn cap(&self) -> u32 {
        self.cap
    }

    /// Returns `true` if a pot that ends before the flop pays no rake.
    #[must_use]
    pub const fn no_flop_no_drop(&self) -> bool {
        self.no_flop_no_drop
    }

    /// Returns the rake in chips for a pot: the rate times the pot, rounded
    /// down, and at most the cap. `saw_flop` says whether a flop was dealt.
    ///
    /// A rate with up to six decimals is multiplied as a decimal number:
    /// 7.25 percent of 400 is 29, although the same product of binary
    /// floats comes out a hair below it. A rate with more decimals is
    /// multiplied as a binary number. See [`BetSizes`].
    #[must_use]
    pub fn amount(&self, pot: u32, saw_flop: bool) -> u32 {
        if self.no_flop_no_drop && !saw_flop {
            return 0;
        }
        Product::new(self.rate, pot).floored().min(self.cap)
    }
}

/// The default is [`Rake::NONE`].
impl Default for Rake {
    fn default() -> Rake {
        Rake::NONE
    }
}

/// Converts a chip amount to whole chips. Values outside the range of `u32`
/// are clamped, and a value that is not a number becomes 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to the range of u32 first"
)]
pub(crate) fn to_chips(value: f64) -> u32 {
    if value.is_nan() {
        0
    } else {
        value.clamp(0.0, f64::from(u32::MAX)) as u32
    }
}

/// A share times a chip count, computed as a decimal number where the
/// share is one.
///
/// Shares such as 0.67 or 0.7 have no exact binary form, so their product
/// with a chip count can come out a hair off the number that it equals in
/// decimal, and be rounded or compared the wrong way. A share that is a
/// whole number of millionths is therefore multiplied as a whole number,
/// and the product is exact for every chip count. Any other share, such as
/// a third written with sixteen digits, is multiplied as a float.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Product {
    /// The product in millionths of a chip.
    Millionths(u128),
    /// The product as a float.
    Float(f64),
}

/// The number of millionths in one.
const MILLION: u128 = 1_000_000;

impl Product {
    /// Multiplies a share with a chip count.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the number was checked to be whole, not negative and below 10^18"
    )]
    pub(crate) fn new(share: f64, chips: u32) -> Product {
        let scaled = share * 1e6;
        let whole = scaled.round();
        // The share times a million is a whole number up to the rounding
        // of the multiplication.
        let is_decimal = whole.is_finite()
            && (0.0..=1e18).contains(&whole)
            && (scaled - whole).abs() <= whole * 4.0 * f64::EPSILON;
        if is_decimal {
            Product::Millionths(whole as u128 * u128::from(chips))
        } else {
            Product::Float(share * f64::from(chips))
        }
    }

    /// Returns the product rounded to whole chips. Half a chip is rounded
    /// up.
    pub(crate) fn rounded(self) -> u32 {
        match self {
            Product::Millionths(product) => {
                u32::try_from((product + MILLION / 2) / MILLION).unwrap_or(u32::MAX)
            }
            Product::Float(product) => to_chips(product.round()),
        }
    }

    /// Returns the product rounded down to whole chips.
    pub(crate) fn floored(self) -> u32 {
        match self {
            Product::Millionths(product) => u32::try_from(product / MILLION).unwrap_or(u32::MAX),
            Product::Float(product) => to_chips(product.floor()),
        }
    }

    /// Returns `true` if a chip count is at least the product.
    pub(crate) fn is_reached_by(self, chips: u32) -> bool {
        match self {
            Product::Millionths(product) => u128::from(chips) * MILLION >= product,
            Product::Float(product) => f64::from(chips) >= product,
        }
    }
}

/// The description of a heads-up betting tree after the flop.
///
/// Both players start the subgame with the same number of chips behind, the
/// effective stack. All amounts are in chips. Choose the chip so that the
/// sizes you care about are whole numbers, for example 100 chips per big
/// blind.
///
/// # Defaults
///
/// [`TreeConfig::new`] sets these defaults. Each can be changed.
///
/// | Setting | Default |
/// |---|---|
/// | Bet sizes | 33% and 75% of the pot, for both players on every street |
/// | Raise sizes | 50% and 100% of the pot |
/// | All-in as an extra size | yes |
/// | Raises per street | 3 |
/// | All-in threshold | 0.67 |
/// | Donk bets | not allowed |
/// | Aggressor before the subgame | none |
/// | Minimum bet | 1 chip |
/// | Rake | none |
/// | Node limit | 10,000,000 |
/// | Memory limit | none |
///
/// # Examples
///
/// ```
/// use reisko_tree::{BetSizes, Position, Street, TreeConfig};
///
/// // A river subgame with a pot of 1,000 chips and 2,000 behind. The player
/// // in position was the last to bet on the turn.
/// let config = TreeConfig::new(Street::River, 1_000, 2_000)
///     .with_sizes(&BetSizes::new(&[0.5, 1.0], &[1.0]))
///     .with_max_raises(2)
///     .with_previous_aggressor(Some(Position::InPosition));
/// assert_eq!(config.effective_stack(), 2_000);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct TreeConfig {
    pub(crate) start_street: Street,
    pub(crate) starting_pot: u32,
    pub(crate) effective_stack: u32,
    /// Sizes by street and position.
    pub(crate) sizes: [[BetSizes; 2]; 3],
    pub(crate) add_all_in: bool,
    pub(crate) max_raises: u8,
    pub(crate) all_in_threshold: f64,
    pub(crate) allow_donk: bool,
    pub(crate) previous_aggressor: Option<Position>,
    pub(crate) min_bet: u32,
    pub(crate) rake: Rake,
    pub(crate) max_nodes: usize,
    pub(crate) max_memory: Option<u64>,
}

impl TreeConfig {
    /// Creates a configuration with the default settings for a subgame that
    /// starts on the given street with the given pot and effective stack.
    #[must_use]
    pub fn new(start_street: Street, starting_pot: u32, effective_stack: u32) -> TreeConfig {
        let default_sizes = BetSizes::new(&[0.33, 0.75], &[0.5, 1.0]);
        TreeConfig {
            start_street,
            starting_pot,
            effective_stack,
            sizes: std::array::from_fn(|_| [default_sizes.clone(), default_sizes.clone()]),
            add_all_in: true,
            max_raises: 3,
            all_in_threshold: 0.67,
            allow_donk: false,
            previous_aggressor: None,
            min_bet: 1,
            rake: Rake::NONE,
            max_nodes: 10_000_000,
            max_memory: None,
        }
    }

    /// Sets the same sizes for both players on every street.
    #[must_use]
    pub fn with_sizes(mut self, sizes: &BetSizes) -> TreeConfig {
        self.sizes = std::array::from_fn(|_| [sizes.clone(), sizes.clone()]);
        self
    }

    /// Sets the sizes of one player on one street.
    #[must_use]
    pub fn with_sizes_for(
        mut self,
        street: Street,
        position: Position,
        sizes: BetSizes,
    ) -> TreeConfig {
        self.sizes[street.index()][position.index()] = sizes;
        self
    }

    /// Sets whether all-in is offered as an extra bet and raise size.
    #[must_use]
    pub const fn with_all_in(mut self, add_all_in: bool) -> TreeConfig {
        self.add_all_in = add_all_in;
        self
    }

    /// Sets the largest number of raises per street. The opening bet does not
    /// count. With 0, a bet can only be called or folded to.
    #[must_use]
    pub const fn with_max_raises(mut self, max_raises: u8) -> TreeConfig {
        self.max_raises = max_raises;
        self
    }

    /// Sets the all-in threshold. A bet or raise that would put in at least
    /// this share of the player's remaining chips becomes an all-in. With 1,
    /// only a bet of all remaining chips is an all-in.
    ///
    /// A threshold with up to six decimals is compared as a decimal number:
    /// with 0.67, a bet of 1,005 chips out of 1,500 is an all-in. A
    /// threshold with more decimals is compared as a binary number. See
    /// [`BetSizes`].
    #[must_use]
    pub const fn with_all_in_threshold(mut self, threshold: f64) -> TreeConfig {
        self.all_in_threshold = threshold;
        self
    }

    /// Sets whether the player out of position may bet into the player who
    /// was the last to bet or raise on the street before.
    #[must_use]
    pub const fn with_donk_bets(mut self, allow_donk: bool) -> TreeConfig {
        self.allow_donk = allow_donk;
        self
    }

    /// Sets the player who was the last to bet or raise before the subgame
    /// starts. It matters only when donk bets are not allowed.
    #[must_use]
    pub const fn with_previous_aggressor(mut self, aggressor: Option<Position>) -> TreeConfig {
        self.previous_aggressor = aggressor;
        self
    }

    /// Sets the smallest bet and the smallest raise increment in chips.
    #[must_use]
    pub const fn with_min_bet(mut self, min_bet: u32) -> TreeConfig {
        self.min_bet = min_bet;
        self
    }

    /// Sets the rake.
    #[must_use]
    pub const fn with_rake(mut self, rake: Rake) -> TreeConfig {
        self.rake = rake;
        self
    }

    /// Sets the largest number of nodes. A tree above it is not built.
    #[must_use]
    pub const fn with_max_nodes(mut self, max_nodes: usize) -> TreeConfig {
        self.max_nodes = max_nodes;
        self
    }

    /// Sets the largest estimated memory of a solve in bytes, or `None` for
    /// no limit. See [`TreeStats::memory_estimate`].
    ///
    /// [`TreeStats::memory_estimate`]: crate::TreeStats::memory_estimate
    #[must_use]
    pub const fn with_max_memory(mut self, max_memory: Option<u64>) -> TreeConfig {
        self.max_memory = max_memory;
        self
    }

    /// Returns the street on which the subgame starts.
    #[must_use]
    pub const fn start_street(&self) -> Street {
        self.start_street
    }

    /// Returns the pot at the start of the subgame in chips.
    #[must_use]
    pub const fn starting_pot(&self) -> u32 {
        self.starting_pot
    }

    /// Returns the chips each player has behind at the start of the subgame.
    #[must_use]
    pub const fn effective_stack(&self) -> u32 {
        self.effective_stack
    }

    /// Returns the sizes of one player on one street.
    #[must_use]
    pub fn sizes(&self, street: Street, position: Position) -> &BetSizes {
        &self.sizes[street.index()][position.index()]
    }

    /// Returns the rake.
    #[must_use]
    pub const fn rake(&self) -> Rake {
        self.rake
    }

    /// Returns `true` if all-in is offered as an extra bet and raise size.
    #[must_use]
    pub const fn all_in(&self) -> bool {
        self.add_all_in
    }

    /// Returns the largest number of raises per street.
    #[must_use]
    pub const fn max_raises(&self) -> u8 {
        self.max_raises
    }

    /// Returns the all-in threshold.
    #[must_use]
    pub const fn all_in_threshold(&self) -> f64 {
        self.all_in_threshold
    }

    /// Returns `true` if donk bets are allowed.
    #[must_use]
    pub const fn donk_bets(&self) -> bool {
        self.allow_donk
    }

    /// Returns the player who was the last to bet or raise before the
    /// subgame.
    #[must_use]
    pub const fn previous_aggressor(&self) -> Option<Position> {
        self.previous_aggressor
    }

    /// Returns the smallest bet and raise increment in chips.
    #[must_use]
    pub const fn min_bet(&self) -> u32 {
        self.min_bet
    }

    /// Returns the largest number of nodes.
    #[must_use]
    pub const fn max_nodes(&self) -> usize {
        self.max_nodes
    }

    /// Returns the largest estimated memory of a solve in bytes, if any.
    #[must_use]
    pub const fn max_memory(&self) -> Option<u64> {
        self.max_memory
    }

    /// Checks the configuration.
    pub(crate) fn validate(&self) -> Result<(), TreeError> {
        if self.starting_pot == 0 {
            return Err(TreeError::EmptyPot);
        }
        let total = u64::from(self.starting_pot) + 2 * u64::from(self.effective_stack);
        if total > u64::from(u32::MAX) {
            return Err(TreeError::ChipOverflow);
        }
        for sizes in self.sizes.iter().flatten() {
            sizes.validate()?;
        }
        let threshold = self.all_in_threshold;
        if !(threshold.is_finite() && threshold > 0.0 && threshold <= 1.0) {
            return Err(TreeError::InvalidThreshold);
        }
        if self.min_bet == 0 {
            return Err(TreeError::InvalidMinimumBet);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rake_is_rounded_down_and_capped() {
        let rake = Rake::new(0.05, 300, true).unwrap();
        assert_eq!(rake.amount(0, true), 0);
        assert_eq!(rake.amount(19, true), 0);
        assert_eq!(rake.amount(20, true), 1);
        assert_eq!(rake.amount(1_999, true), 99);
        assert_eq!(rake.amount(6_000, true), 300);
        assert_eq!(rake.amount(u32::MAX, true), 300);
        assert_eq!(rake.amount(6_000, false), 0);
        assert_eq!(
            Rake::new(0.05, 300, false).unwrap().amount(6_000, false),
            300
        );
        assert_eq!(Rake::NONE.amount(6_000, true), 0);
        assert_eq!(Rake::default(), Rake::NONE);
        assert_eq!(rake.rate(), 0.05);
        assert_eq!(rake.cap(), 300);
        assert!(rake.no_flop_no_drop());
    }

    #[test]
    fn invalid_rake_rates_are_rejected() {
        for rate in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
            assert_eq!(Rake::new(rate, 100, false), Err(TreeError::InvalidRake));
        }
        assert!(Rake::new(0.0, 0, false).is_ok());
        assert!(Rake::new(1.0, u32::MAX, false).is_ok());
    }

    #[test]
    fn chip_conversion_is_clamped() {
        assert_eq!(to_chips(-1.0), 0);
        assert_eq!(to_chips(f64::NAN), 0);
        assert_eq!(to_chips(12.0), 12);
        assert_eq!(to_chips(1e30), u32::MAX);
        assert_eq!(to_chips(f64::INFINITY), u32::MAX);
    }

    #[test]
    fn configurations_are_validated() {
        let config = || TreeConfig::new(Street::Flop, 100, 1_000);
        assert_eq!(config().validate(), Ok(()));
        assert_eq!(
            TreeConfig::new(Street::Flop, 0, 1_000).validate(),
            Err(TreeError::EmptyPot)
        );
        assert_eq!(
            TreeConfig::new(Street::Flop, 100, u32::MAX / 2).validate(),
            Err(TreeError::ChipOverflow)
        );
        assert!(
            TreeConfig::new(Street::Flop, 1, (u32::MAX - 1) / 2)
                .validate()
                .is_ok()
        );
        for size in [0.0, -0.5, 100.5, f64::NAN, f64::INFINITY] {
            assert_eq!(
                config().with_sizes(&BetSizes::new(&[size], &[])).validate(),
                Err(TreeError::InvalidSize)
            );
            assert_eq!(
                config()
                    .with_sizes_for(
                        Street::River,
                        Position::InPosition,
                        BetSizes::new(&[0.5], &[size])
                    )
                    .validate(),
                Err(TreeError::InvalidSize)
            );
        }
        for threshold in [0.0, -0.1, 1.01, f64::NAN] {
            assert_eq!(
                config().with_all_in_threshold(threshold).validate(),
                Err(TreeError::InvalidThreshold)
            );
        }
        assert!(config().with_all_in_threshold(1.0).validate().is_ok());
        assert_eq!(
            config().with_min_bet(0).validate(),
            Err(TreeError::InvalidMinimumBet)
        );
    }

    #[test]
    fn sizes_can_differ_by_street_and_position() {
        let config = TreeConfig::new(Street::Flop, 100, 1_000).with_sizes_for(
            Street::Turn,
            Position::InPosition,
            BetSizes::none(),
        );
        assert_eq!(
            config.sizes(Street::Turn, Position::InPosition),
            &BetSizes::none()
        );
        assert_eq!(
            config.sizes(Street::Turn, Position::OutOfPosition).bets(),
            [0.33, 0.75]
        );
        assert_eq!(config.start_street(), Street::Flop);
        assert_eq!(config.starting_pot(), 100);
        assert_eq!(config.rake(), Rake::NONE);
        assert!(config.all_in());
        assert_eq!(config.max_raises(), 3);
        assert!((config.all_in_threshold() - 0.67).abs() < 1e-12);
        assert!(!config.donk_bets());
        assert_eq!(config.previous_aggressor(), None);
        assert_eq!(config.min_bet(), 1);
        assert_eq!(config.max_nodes(), 10_000_000);
        assert_eq!(config.max_memory(), None);
    }
}
