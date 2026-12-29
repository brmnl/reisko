use reisko_pushfold::{hand_pairs, preflop_equity};
use reisko_ranges::HandClass;

use crate::sampled;
use crate::{Edge, EdgeValues, PositionValues, ValueError, ValueKind};

const CLASSES: usize = HandClass::COUNT;

/// A simple model of the value of a position: showdown equity with a few
/// stated adjustments.
///
/// The model starts from a showdown, as if all players were all-in at the
/// edge: each player gets the share of the pot that the hand wins on
/// average at a showdown against the ranges of the others. It is a model,
/// not a solution. Real play after the edge has betting, in which strong
/// ranges and position win more than their equity and some hands cannot
/// get to a showdown.
///
/// For two players the showdown share is exact. For three or more players
/// it is sampled with a seed and has a sampling error, which is stated
/// below.
///
/// In a game of three or more players the model does not stop at the
/// showdown share. It moves every share along a line that stands for the
/// betting after the edge: see "The line of a game of three or more
/// players" below. An edge of a game of two players keeps its showdown
/// shares.
///
/// # Two players
///
/// The equity of a hand class against a range is exact. It comes from the
/// table of the 169 classes, and a pair of classes counts with its number of
/// hand pairs without a shared card, which accounts for card removal.
///
/// # Three or more players
///
/// This section and its parts describe the showdown share of a class,
/// before the line. [`EquityModel::without_line`] gives a model whose
/// values are these shares.
///
/// The shares are sampled, because three or more ranges have too many
/// deals to list. For each player the model deals
/// [`EquityModel::DEFAULT_SAMPLES`] times: a hand to each of the others,
/// drawn from the range of that player by its weights, and a board. If two
/// of these hands share a card, the deal is drawn again as a whole, so the
/// hands of the others come as often as their weights and the cards
/// allow. In every deal each hand class of the player gets one of its
/// hands at random. A hand that shares no card with the deal wins the pot,
/// an equal part of it in a tie, or nothing. The share of a class is the
/// mean over these hands. It is the showdown equity of the class against
/// the ranges of the others, with card removal, up to the sampling error.
///
/// - The values of a player depend on the ranges of the others only. A
///   class outside the range of its player has a value too.
/// - Every player is sampled with the same random numbers. If all ranges
///   are equal, all players get the same values.
/// - The players are sampled one by one, so their shares sum to the pot
///   only within the sampling error. "The sum of the shares" below states
///   its size.
/// - A class whose hands share a card with every deal has the value 0. A
///   deal that still has two hands with a shared card after 128 draws is
///   left out. If the ranges of the others allow no deal at all, every
///   class of the player has the value 0.
///
/// ## The sample is seeded
///
/// The same edge and settings give the same values, bit for bit, on every
/// machine and on every thread. [`EquityModel::with_seed`] sets the seed
/// and [`EquityModel::with_samples`] the number of deals per player. The
/// generator is `SplitMix64`. The wins are counted in whole numbers.
///
/// Every deal has its own sequence of numbers, so a small change of a
/// range changes few deals. With all hands for three or for six players,
/// one weight of one of the others at 0.999 changes no value of a player
/// in the cases of a test of this crate, and at 0.99 it moves no share by
/// more than 0.006.
///
/// The boards come from a fixed list of 4,096 boards, which is drawn once
/// with a seed of its own and does not depend on the seed of the model.
/// The strength of every hand on every board of the list is kept in a
/// table of 17 MB. The first edge of three or more players in a process
/// builds it.
///
/// ## The sampling error
///
/// A share `s` that is a mean over `n` hands has a standard error of the
/// square root of `s * (1 - s) / n`. Here `n` is not the number of deals.
/// It is the number of deals in which the hand of the class shares no
/// card with the deal, and it depends on the ranges of the others. The
/// model does not report it.
///
/// - If the others hold all hands, a class counts in about 68 percent of
///   the deals with three players, in 50 percent with six and in 35
///   percent with nine. With the default of 1,000 deals that is 680, 500
///   and 350 deals, and a share from that many deals has a standard error
///   of at most 0.019, 0.022 and 0.027. These bounds hold only where that
///   many deals count.
/// - If the others hold the cards of a class, it counts in fewer deals
///   and its error is larger. Three players, the two others with
///   ace-king suited: kings and aces count in 13 percent of the deals.
///   Over the seeds 0 to 15 the share of the kings was up to 0.132 from a
///   reference of 200,000 deals, and the share of the aces up to 0.073.
///   Two others with aces or kings: ace-king suited and aces count in 17
///   percent of the deals and were up to 0.068 and 0.057 from the
///   reference. Nine players, the others with a fifth of the hands: aces
///   and ace-king suited count in 13 percent of the deals.
/// - With many players whose ranges are narrow and share hands, most
///   draws of the others have a shared card, and a deal is left out after
///   128 draws. This does not move the shares, but fewer deals are left.
///   Of 10,000 deals with the seed 0, the others with the same range:
///
/// | Range of each of the others | Players | Deals left out |
/// |---|---|---|
/// | A fifth of the hands, 290 hands | 7 or fewer, 8, 9 | 0, 2, 295 |
/// | `99+, ATs+, AKo, AQo`, 76 hands | 6 or fewer, 7, 8, 9 | 0, 253, 4,863, 9,027 |
/// | `QQ+, AKs, AKo`, 34 hands | 4 or fewer, 5, 6, 7, 8 | 0, 2, 5,216, 9,836, 10,000 |
///
/// Tests of this crate pin every number of this list.
///
/// Measured with all hands in every range: the distance of the share of a
/// class from a reference, over the 169 classes of a player. The first
/// two columns are for the default number of deals and the seeds 0 to 7,
/// the last two for 256,000 deals and the seed 0. The reference is the
/// equity calculation of `reisko-eval` with 100,000 deals per class, which
/// deals every card anew and has a standard error below 0.0016.
///
/// | Players | Mean distance | Largest distance | With 256,000 deals: mean | Largest |
/// |---|---|---|---|---|
/// | 3 | 0.0141 | 0.062 | 0.0041 | 0.015 |
/// | 6 | 0.0133 | 0.059 | 0.0032 | 0.012 |
/// | 9 | 0.0135 | 0.069 | 0.0027 | 0.010 |
///
/// The last two columns show what more deals reach: the error falls with
/// the square root of the number of deals until the fixed list of boards
/// sets a floor. The ignored test
/// `the_error_of_every_class_is_as_the_documentation_says` computes the
/// table. A test that runs with every change bounds the mean distance by
/// 0.02 and the largest by 0.08 for the default number of deals and the
/// default seed, against the model with 64 times the deals.
///
/// The floor is higher against few hands of the others. With 200,000
/// deals against two others with ace-king suited, kings were 0.017 from
/// the reference and aces 0.018.
///
/// ## The sum of the shares
///
/// The shares of the players are sampled one by one and are not scaled
/// to the pot. With all hands in every range, the default number of deals
/// and the seeds 0 to 15, what the players are paid on average, less the
/// pot, is this share of the pot:
///
/// | Players | Root mean square | Largest |
/// |---|---|---|
/// | 3 | 0.0268 | 0.0577 |
/// | 4 | 0.0230 | 0.0431 |
/// | 6 | 0.0242 | 0.0499 |
/// | 9 | 0.0294 | 0.0770 |
///
/// The mean over the seeds is zero within the noise. Because every player
/// is sampled with the same random numbers, players with equal ranges
/// make the same error, and the errors add up. With a seed of its own for
/// every player the root mean square was 0.0145 for three players and
/// 0.0111 for six. A test of this crate computes these numbers.
///
/// The shares of aces and of three-two offsuit, with the default number
/// of deals and the default seed against 200,000 deals of the reference. A
/// test of this crate computes both columns.
///
/// | Players | Aces, model | Aces, reference | 32o, model | 32o, reference |
/// |---|---|---|---|---|
/// | 3 | 0.761 | 0.735 | 0.195 | 0.198 |
/// | 4 | 0.636 | 0.635 | 0.152 | 0.140 |
/// | 6 | 0.468 | 0.491 | 0.096 | 0.089 |
/// | 9 | 0.332 | 0.347 | 0.050 | 0.062 |
///
/// The time for an edge grows with the number of players and with the
/// number of deals. The benchmark `model` of this crate measures it, and
/// `docs/BENCHMARKS.md` in the repository states the numbers.
///
/// # The line of a game of three or more players
///
/// A showdown share says what a hand wins if all five cards come for
/// free. Play after the flop is not like that: a strong hand also wins
/// bets, and a weak hand pays bets or folds before the showdown. With
/// showdown shares alone, a player who closes the betting of a pot of
/// three calls with nearly every hand, because nearly every hand has the
/// share that the price of the call asks for.
///
/// So in a game of three or more players the model moves the showdown
/// share of every hand class along a line through the equal share of the
/// pot:
///
/// ```text
/// depth = smallest stack behind / pot
/// k     = slope * depth / (depth + 0.15)
/// d     = position shift * depth / (depth + 1.0)
/// seat  = 2 * place / (players - 1) - 1
/// share = showdown share + k * (showdown share - 1 / players) + d * seat
/// ```
///
/// The result is limited to 0 and 1, and it is multiplied with the pot
/// after the rake. The depth is counted with the stack and the pot of the
/// edge as they are given, so with the pot before the rake.
///
/// - **The slope.** The default is 0.5, [`EquityModel::DEFAULT_SLOPE`]. A
///   class above the equal share of the pot gets more than its showdown
///   share, and a class below it gets less. The line reads as a larger
///   pot: the pot grows by the part `k` through later betting, every
///   player pays an equal part of the growth, and the showdown decides
///   the larger pot.
/// - **The position shift.** The default is 0.05,
///   [`EquityModel::DEFAULT_POSITION_SHIFT`]. `place` counts the players
///   of the edge from 0 for the first to act, so `seat` runs from -1 for
///   the first seat to 1 for the last in equal steps. The last seat gains
///   0.05 of the pot, the first seat loses 0.05, and a seat in the middle
///   of three keeps its share.
/// - **The stack.** Both fade with a short stack behind. The slope has
///   half of its size with 0.15 pots behind and the shift with one pot
///   behind, [`EquityModel::SLOPE_HALF_STACK`] and
///   [`EquityModel::SHIFT_HALF_STACK`]. Without a stack behind, as in a
///   main pot with a player who is all-in, a class keeps its showdown
///   share in every bit. A stack so large, or a pot so small, that the
///   depth is too large for a number counts as a depth without a bound:
///   the slope and the shift have their full size, and the values are
///   finite.
/// - **A pot of several.** A caller that cuts the chips into a main pot
///   and side pots gives each of them as an edge of its own. The depth of
///   such an edge is its stack over its own pot, not over all chips of the
///   hand.
/// - **The game decides, not the pot.** An [`Edge`] states the players of
///   its game: see [`Edge::in_game_of`]. An edge of two players in a game
///   of three or more, a flop after a fold, is on the line too, with the
///   exact equity as the showdown share and one half as the equal share.
///   So one game is valued by one rule. An edge of a game of two players
///   is not on the line. A solve of two players has the same values, bit
///   for bit, whatever the slope and the shift are.
/// - **Other sources.** The line belongs to this model. A source that
///   reads solved values from a pack returns them as they are stored, in
///   any game. Where such a source asks this model for a hand class that
///   its pack does not hold, that class is on the line if the game of the
///   edge has three or more players.
/// - **The pot.** The shifts of the seats sum to zero, and the slope
///   turns around the equal share. So what the players of an edge are
///   paid on average over their ranges is as far from the pot as before,
///   times `1 + k`, as long as no share is at a limit. The values of a
///   player still depend on the ranges of the others only.
/// - **No hand, no value.** A class that fits no hand of the others, or
///   that was dealt no hand in the sample, keeps the value 0.
/// - **Off.** A slope of 0 and a shift of 0 give the showdown shares in
///   the same bits: [`EquityModel::without_line`].
/// - **The arithmetic** is additions, multiplications, divisions and
///   comparisons, which every platform rounds the same way.
///
/// [`EquityModel::realized_share`] is the line for one share.
///
/// ## Where the numbers come from
///
/// The line is fitted to solved flops of two players, in which the big
/// blind called a raise of the button. Decision record 0028 in
/// `docs/decisions` of the repository has the measurements. Over all 169
/// hand classes the solved values rose with the showdown share with a
/// slope of 0.36 to 0.62 above one. The player in position got 0.06 to
/// 0.11 of the pot more than the line through one half, and the player
/// out of position 0.02 to 0.05 less, so the two were 0.08 to 0.15 of the
/// pot apart. The default shift puts them 0.10 apart with a deep stack:
/// the first seat loses 0.05 and the last gains 0.05. These fits were
/// measured once with programs that are not in the repository.
///
/// Three ignored tests of `reisko-study`, whose names start with
/// `the_line_is_closer_to_solved_flops_than_the_showdown_share`, solve
/// six such flops with 1 and with 17.73 pots behind, and with the raiser
/// out of position, with every hand class in both ranges. They compare
/// the solved share of the pot of a class with its showdown share and
/// with the line for two players. Over the classes of a range the mean
/// distance was 0.053 to 0.130 of the pot on the line and 0.078 to 0.166
/// for the showdown share, and the line was the closer one for both
/// players of every spot. So the line is closer to solved play of two
/// players than the showdown share is, and it is still far from it.
///
/// ## What is not verified
///
/// The project has no solver for three or more players after the flop.
/// The line was fitted to games of two players in small betting trees, and
/// its use for three or more players is an extrapolation. Whether the
/// slope, the equal share as the center and the shift of a middle seat are
/// right for three or more players cannot be checked in this repository.
/// The strategies of a solve follow the slope closely: see decision record
/// 0028.
///
/// # Adjustments
///
/// - The line, in a game of three or more players: see above. The
///   defaults are a slope of 0.5 and a position shift of 0.05.
/// - The position edge, for an edge of two players: the player out of
///   position gives up a share of their equity to the player in position.
///   The default is 0. In a game of three or more players it is applied
///   first, and the line then moves the shares that it leaves. Both move
///   value to the player in position, so with a position edge the two add
///   up.
/// - Rake: a share of the pot up to a cap is taken before the pot is
///   divided. The default is no rake.
///
/// # Examples
///
/// ```
/// use reisko_ranges::HandClass;
/// use reisko_values::{Edge, EquityModel, PositionValues, class_index};
///
/// let aces = class_index("AA".parse()?);
/// let kings = class_index("KK".parse()?);
/// let mut first = vec![0.0; HandClass::COUNT];
/// let mut second = vec![0.0; HandClass::COUNT];
/// first[aces] = 1.0;
/// second[kings] = 1.0;
///
/// // Aces against kings win 81.95 percent of a pot of 100.
/// let edge = Edge::new(100.0, 0.0, &[&first, &second])?;
/// let values = EquityModel::new().values(&edge)?;
/// let value = values.player(0).ok_or("the first player")?[aces];
/// assert!((value - 81.95).abs() < 0.01);
///
/// // With a third player who holds queens, the share of the aces is
/// // sampled. It is about two thirds of the pot. Nobody has a stack
/// // behind, so the showdown decides.
/// let mut third = vec![0.0; HandClass::COUNT];
/// third[class_index("QQ".parse()?)] = 1.0;
/// let edge = Edge::new(100.0, 0.0, &[&first, &second, &third])?;
/// let model = EquityModel::new().with_samples(4_000)?.with_seed(1);
/// let values = model.values(&edge)?;
/// let value = values.player(0).ok_or("the first player")?[aces];
/// assert!((value - 67.0).abs() < 4.0);
/// // The same model gives the same values again.
/// assert_eq!(model.values(&edge)?, values);
///
/// // With 1,000 chips behind, the aces are on the line of the game of
/// // three: they are far above the equal share and worth more than their
/// // showdown share. Without the line they keep that share.
/// let deep = Edge::new(100.0, 1_000.0, &[&first, &second, &third])?;
/// let on_line = model.values(&deep)?.player(0).ok_or("the first player")?[aces];
/// assert!(on_line > value + 5.0);
/// let plain = model.clone().without_line().values(&deep)?;
/// assert_eq!(plain.player(0).ok_or("the first player")?[aces], value);
///
/// // Aces against kings after a fold of the third player: an edge of two
/// // players in a game of three. It is on the line too.
/// let two = Edge::new(100.0, 1_000.0, &[&first, &second])?;
/// let plain = model.values(&two)?.player(0).ok_or("the first player")?[aces];
/// assert!((plain - 81.95).abs() < 0.01);
/// let inside = model.values(&two.in_game_of(3)?)?;
/// assert!(inside.player(0).ok_or("the first player")?[aces] > plain + 5.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct EquityModel {
    position_edge: f64,
    rake: f64,
    rake_cap: f64,
    /// For each pair of classes at `hand * 169 + other`: the number of hand
    /// pairs without a shared card.
    pairs: Vec<f64>,
    /// The same number times the equity of the first class.
    wins: Vec<f64>,
    /// The number of hands of each class.
    hands: Vec<f64>,
    /// The number of sampled deals per player of an edge with three or
    /// more players.
    samples: u32,
    /// The seed of the sampled deals.
    seed: u64,
    /// The slope of the line of a game of three or more players, before
    /// it fades with the stack.
    slope: f64,
    /// The shift of the first and of the last seat on that line, before
    /// it fades with the stack.
    position_shift: f64,
}

/// The line of one edge: the settings of the model after they faded with
/// the stack behind.
#[derive(Debug, Clone, Copy)]
struct Line {
    /// How far a share moves away from the equal share, as a multiple of
    /// its distance from it.
    slope: f64,
    /// What the last seat gains and the first seat loses, as a share of
    /// the pot.
    shift: f64,
    /// The equal share of the pot: one divided by the players of the edge.
    equal: f64,
    /// The place of the last seat: the players of the edge less one.
    last: f64,
}

impl Line {
    /// Returns a setting after it faded with a stack behind in pots: the
    /// setting times the stack, divided by the sum of the stack and the
    /// half value.
    ///
    /// The stack of a valid edge divided by its pot can be too large for
    /// a number, with a huge stack or a tiny pot. Such a depth has no
    /// bound, and the setting keeps its full size, which is the limit of
    /// the rule. So every valid edge gets a finite line, and a setting of
    /// 0 stays 0.
    fn faded(setting: f64, stack_to_pot: f64, half: f64) -> f64 {
        let faded = setting * stack_to_pot / (stack_to_pot + half);
        if faded.is_finite() { faded } else { setting }
    }

    /// Returns the line of an edge with a number of players and a stack
    /// behind in pots, or `None` if the line does not move any share:
    /// with a slope and a shift of 0, and with no stack behind.
    fn new(slope: f64, shift: f64, players: usize, stack_to_pot: f64) -> Option<Line> {
        let slope = Line::faded(slope, stack_to_pot, EquityModel::SLOPE_HALF_STACK);
        let shift = Line::faded(shift, stack_to_pot, EquityModel::SHIFT_HALF_STACK);
        if slope == 0.0 && shift == 0.0 {
            return None;
        }
        let players = f64::from(u8::try_from(players).ok()?);
        Some(Line {
            slope,
            shift,
            equal: 1.0 / players,
            last: players - 1.0,
        })
    }

    /// Returns the share on the line for a showdown share of the seat at a
    /// place, counted from 0 for the first seat to act.
    fn share(&self, share: f64, place: usize) -> f64 {
        let place = u8::try_from(place).map_or(self.last, f64::from);
        // From -1 for the first seat to 1 for the last, in equal steps.
        let moved = self.shift * (2.0 * place / self.last - 1.0);
        (share + self.slope * (share - self.equal) + moved).clamp(0.0, 1.0)
    }
}

impl EquityModel {
    /// The number of deals that are sampled for each player of an edge with
    /// three or more players, unless [`EquityModel::with_samples`] sets
    /// another number.
    ///
    /// With 1,000 deals and ranges of the others that hold all hands, the
    /// standard error of a share is at most 0.019 to 0.027 of the pot,
    /// depending on the number of players. A class whose cards the others
    /// hold, and any class against many players with narrow ranges, rests
    /// on fewer deals and has a larger error: see the sampling error in
    /// the documentation of [`EquityModel`].
    ///
    /// The number was chosen by what the error does to a preflop solution
    /// of three players at 100 big blinds: another seed of the model then
    /// moves a frequency of the first decision by 0.01 on average, less
    /// than half of what another seed of the 50,000 deals of the solver
    /// moves it. An ignored test of `reisko-preflop` repeats this, and
    /// decision record 0027 in `docs/decisions` of the repository has the
    /// measurements.
    pub const DEFAULT_SAMPLES: u32 = 1_000;

    /// The largest number of sampled deals per player.
    pub const MAX_SAMPLES: u32 = 1_000_000;

    /// The slope of the line of a game of three or more players, unless
    /// [`EquityModel::with_slope`] sets another one. See the line in the
    /// documentation of [`EquityModel`] for where the number comes from.
    pub const DEFAULT_SLOPE: f64 = 0.5;

    /// The largest slope.
    pub const MAX_SLOPE: f64 = 2.0;

    /// The position shift of the line of a game of three or more players,
    /// unless [`EquityModel::with_position_shift`] sets another one: the
    /// last seat gains this share of the pot, and the first seat loses it.
    pub const DEFAULT_POSITION_SHIFT: f64 = 0.05;

    /// The largest position shift.
    pub const MAX_POSITION_SHIFT: f64 = 0.5;

    /// The stack behind, in pots, at which the slope has half of its
    /// size. The slope is multiplied with the stack in pots divided by the
    /// sum of that stack and this number.
    pub const SLOPE_HALF_STACK: f64 = 0.15;

    /// The stack behind, in pots, at which the position shift has half of
    /// its size.
    pub const SHIFT_HALF_STACK: f64 = 1.0;

    /// Creates the model with its default settings: no position edge, no
    /// rake, and the default sample and line.
    #[must_use]
    pub fn new() -> EquityModel {
        let classes = HandClass::all();
        let mut pairs = Vec::with_capacity(CLASSES * CLASSES);
        let mut wins = Vec::with_capacity(CLASSES * CLASSES);
        for &hand in &classes {
            for &other in &classes {
                let count = f64::from(hand_pairs(hand, other));
                pairs.push(count);
                wins.push(count * preflop_equity(hand, other));
            }
        }
        let hands = classes
            .iter()
            .map(|class| f64::from(u8::try_from(class.combos().len()).unwrap_or(0)))
            .collect();
        EquityModel {
            position_edge: 0.0,
            rake: 0.0,
            rake_cap: f64::INFINITY,
            pairs,
            wins,
            hands,
            samples: EquityModel::DEFAULT_SAMPLES,
            seed: 0,
            slope: EquityModel::DEFAULT_SLOPE,
            position_shift: EquityModel::DEFAULT_POSITION_SHIFT,
        }
    }

    /// Sets the slope of the line of a game of three or more players, from
    /// 0 to [`EquityModel::MAX_SLOPE`]. With a slope of 0 and a position
    /// shift of 0 every hand class gets its showdown share.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::InvalidSetting`] if the slope is not a number
    /// from 0 to [`EquityModel::MAX_SLOPE`].
    pub fn with_slope(mut self, slope: f64) -> Result<EquityModel, ValueError> {
        if !(0.0..=EquityModel::MAX_SLOPE).contains(&slope) {
            return Err(ValueError::InvalidSetting);
        }
        self.slope = slope;
        Ok(self)
    }

    /// Sets the position shift of the line of a game of three or more
    /// players: the share of the pot that the last seat gains and the
    /// first seat loses, from 0 to [`EquityModel::MAX_POSITION_SHIFT`].
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::InvalidSetting`] if the shift is not a number
    /// from 0 to [`EquityModel::MAX_POSITION_SHIFT`].
    pub fn with_position_shift(mut self, shift: f64) -> Result<EquityModel, ValueError> {
        if !(0.0..=EquityModel::MAX_POSITION_SHIFT).contains(&shift) {
            return Err(ValueError::InvalidSetting);
        }
        self.position_shift = shift;
        Ok(self)
    }

    /// Sets the slope and the position shift to 0, so that every hand
    /// class gets its showdown share in every game.
    #[must_use]
    pub const fn without_line(mut self) -> EquityModel {
        self.slope = 0.0;
        self.position_shift = 0.0;
        self
    }

    /// Returns the slope of the line of a game of three or more players,
    /// before it fades with the stack.
    #[must_use]
    pub const fn slope(&self) -> f64 {
        self.slope
    }

    /// Returns the position shift of the line of a game of three or more
    /// players, before it fades with the stack.
    #[must_use]
    pub const fn position_shift(&self) -> f64 {
        self.position_shift
    }

    /// Returns the share of the pot on the line of this model for a
    /// showdown share: what [`PositionValues::values`] gives a hand class
    /// with that showdown share in a game of three or more players, as a
    /// share of the pot after the rake.
    ///
    /// `players` is the number of players of the edge, `place` the place
    /// of the seat among them, from 0 for the first to act, and
    /// `stack_to_pot` the smallest stack behind divided by the pot.
    ///
    /// Returns `None` if the edge does not have 2 to 9 players, if the
    /// place is not below the number of players, if the share is not a
    /// number from 0 to 1, or if the stack is negative or not finite.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_values::EquityModel;
    ///
    /// let model = EquityModel::new();
    /// // The middle seat of three with the equal share stays where it is.
    /// let third = 1.0 / 3.0;
    /// assert_eq!(model.realized_share(third, 3, 1, 13.0), Some(third));
    /// // A share below the equal share is worth less, and more so for
    /// // the first seat than for the last.
    /// let first = model.realized_share(0.2, 3, 0, 13.0).ok_or("a share")?;
    /// let last = model.realized_share(0.2, 3, 2, 13.0).ok_or("a share")?;
    /// assert!(first < last && last < 0.2);
    /// // Without a stack behind, the share is the showdown share.
    /// assert_eq!(model.realized_share(0.2, 3, 0, 0.0), Some(0.2));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn realized_share(
        &self,
        share: f64,
        players: usize,
        place: usize,
        stack_to_pot: f64,
    ) -> Option<f64> {
        let valid = (2..=9).contains(&players)
            && place < players
            && (0.0..=1.0).contains(&share)
            && stack_to_pot.is_finite()
            && stack_to_pot >= 0.0;
        if !valid {
            return None;
        }
        let line = Line::new(self.slope, self.position_shift, players, stack_to_pot);
        Some(line.map_or(share, |line| line.share(share, place)))
    }

    /// Returns the line of an edge, or `None` if the edge keeps its
    /// showdown shares: in a game of two players, and where the line does
    /// not move any share.
    fn line(&self, edge: &Edge<'_>) -> Option<Line> {
        if edge.game_players() < 3 {
            return None;
        }
        let stack_to_pot = edge.stack() / edge.pot();
        Line::new(
            self.slope,
            self.position_shift,
            edge.players(),
            stack_to_pot,
        )
    }

    /// Sets the share of their equity that the player out of position gives
    /// up to the player in position, from 0 to 1. It applies to edges with
    /// two players.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::InvalidSetting`] if the share is not a number
    /// from 0 to 1.
    pub fn with_position_edge(mut self, share: f64) -> Result<EquityModel, ValueError> {
        if !(0.0..=1.0).contains(&share) {
            return Err(ValueError::InvalidSetting);
        }
        self.position_edge = share;
        Ok(self)
    }

    /// Sets the rake: a share of the pot from 0 to 1, taken up to a cap in
    /// chips before the pot is divided.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::InvalidSetting`] if the share is not a number
    /// from 0 to 1 or the cap is negative or not a number.
    pub fn with_rake(mut self, share: f64, cap: f64) -> Result<EquityModel, ValueError> {
        if !(0.0..=1.0).contains(&share) || cap.is_nan() || cap < 0.0 {
            return Err(ValueError::InvalidSetting);
        }
        self.rake = share;
        self.rake_cap = cap;
        Ok(self)
    }

    /// Sets the number of deals that are sampled for each player of an
    /// edge with three or more players, from 1 to
    /// [`EquityModel::MAX_SAMPLES`]. The time for an edge grows in
    /// proportion to it, and the sampling error falls with its square root.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::InvalidSetting`] if the number is 0 or above
    /// [`EquityModel::MAX_SAMPLES`].
    pub fn with_samples(mut self, samples: u32) -> Result<EquityModel, ValueError> {
        if !(1..=EquityModel::MAX_SAMPLES).contains(&samples) {
            return Err(ValueError::InvalidSetting);
        }
        self.samples = samples;
        Ok(self)
    }

    /// Sets the seed of the sampled deals of edges with three or more
    /// players. The default is 0.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> EquityModel {
        self.seed = seed;
        self
    }

    /// Returns the number of deals that are sampled for each player of an
    /// edge with three or more players.
    #[must_use]
    pub const fn samples(&self) -> u32 {
        self.samples
    }

    /// Returns the seed of the sampled deals.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns the share of their equity that the player out of position
    /// gives up.
    #[must_use]
    pub const fn position_edge(&self) -> f64 {
        self.position_edge
    }

    /// Returns the rake as a share of the pot and its cap in chips.
    #[must_use]
    pub const fn rake(&self) -> (f64, f64) {
        (self.rake, self.rake_cap)
    }

    /// Returns the equity of every hand class against a range, and 0 for a
    /// class that fits no hand of the range.
    fn equities(&self, range: &[f64]) -> Vec<f64> {
        self.against(range).0
    }

    /// Returns the equity of every hand class against a range, and whether
    /// the class fits a hand of the range. The equity of a class that fits
    /// no hand is 0.
    fn against(&self, range: &[f64]) -> (Vec<f64>, Vec<bool>) {
        // Only the classes of the range with a weight take part. Leaving
        // out the others does not change the sums.
        let held: Vec<(usize, f64)> = range
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, weight)| weight > 0.0)
            .collect();
        let rows = self
            .pairs
            .as_chunks::<CLASSES>()
            .0
            .iter()
            .zip(self.wins.as_chunks::<CLASSES>().0.iter());
        rows.map(|(pairs, wins)| {
            let (mut fitting, mut won) = (0.0, 0.0);
            for &(class, weight) in &held {
                fitting += pairs[class] * weight;
                won += wins[class] * weight;
            }
            if fitting > 0.0 {
                (won / fitting, true)
            } else {
                (0.0, false)
            }
        })
        .unzip()
    }
}

/// The default is the model with its default settings.
impl Default for EquityModel {
    fn default() -> EquityModel {
        EquityModel::new()
    }
}

impl PositionValues for EquityModel {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let pot = edge.pot() - (self.rake * edge.pot()).min(self.rake_cap);
        let ranges = edge.ranges();
        let line = self.line(edge);
        if let ([first, second], Some(line)) = (ranges, line) {
            // Two players in a game of three or more: the exact equities
            // with the position edge, moved along the line of the game.
            let kept = 1.0 - self.position_edge;
            let on_line = |(equities, fits): (Vec<f64>, Vec<bool>), place: usize| {
                let share = |equity: f64| {
                    if place == 0 {
                        kept * equity
                    } else {
                        1.0 - kept * (1.0 - equity)
                    }
                };
                equities
                    .iter()
                    .zip(fits)
                    .map(|(equity, fits)| {
                        if fits {
                            pot * line.share(share(*equity), place)
                        } else {
                            0.0
                        }
                    })
                    .collect()
            };
            let out_of_position = on_line(self.against(second), 0);
            let in_position = on_line(self.against(first), 1);
            return Ok(EdgeValues::new(
                ValueKind::Model,
                vec![out_of_position, in_position],
            ));
        }
        if let [first, second] = ranges {
            // Exact equities. The player out of position keeps a part of
            // their equity, and the player in position gets the rest of the
            // pot against every hand.
            let kept = 1.0 - self.position_edge;
            let out_of_position = self
                .equities(second)
                .iter()
                .map(|equity| pot * kept * equity)
                .collect();
            let (equities, fits) = self.against(first);
            let in_position = equities
                .iter()
                .zip(fits)
                .map(|(equity, fits)| {
                    if fits {
                        pot * (1.0 - kept * (1.0 - equity))
                    } else {
                        0.0
                    }
                })
                .collect();
            return Ok(EdgeValues::new(
                ValueKind::Model,
                vec![out_of_position, in_position],
            ));
        }

        // Three or more players: the share of the pot that every class
        // wins at a showdown in sampled deals, moved along the line. A
        // class that was dealt no hand has the value 0.
        let shares = sampled::counted_shares(ranges, &self.hands, self.samples, self.seed)
            .into_iter()
            .enumerate()
            .map(|(place, shares)| {
                shares
                    .iter()
                    .map(|share| match (share, &line) {
                        (None, _) => 0.0,
                        (Some(share), None) => pot * share,
                        (Some(share), Some(line)) => pot * line.share(*share, place),
                    })
                    .collect()
            })
            .collect();
        Ok(EdgeValues::new(ValueKind::Model, shares))
    }
}
