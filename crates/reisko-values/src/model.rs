use reisko_pushfold::{hand_pairs, preflop_equity};
use reisko_ranges::HandClass;

use crate::exact;
use crate::{Edge, EdgeValues, PositionValues, ValueError, ValueKind};

const CLASSES: usize = HandClass::COUNT;

/// A simple model of the value of a position: showdown equity with a few
/// stated adjustments.
///
/// The model treats the edge as if all players were all-in: each player
/// gets the share of the pot that the hand wins on average at a showdown
/// against the ranges of the others. It is a model, not a solution. Real
/// play after the edge has betting, in which strong ranges and position win
/// more than their equity and some hands cannot get to a showdown.
///
/// # Two players
///
/// The equity of a hand class against a range is exact. It comes from the
/// table of the 169 classes, and a pair of classes counts with its number of
/// hand pairs without a shared card, which accounts for card removal.
///
/// # Three or more players
///
/// The model multiplies, for each hand class, its equities against each of
/// the other ranges, as if the others were independent. These products are
/// too small on average, because a hand that beats one opponent is more
/// likely to beat the next. The model raises all of them to one power of
/// at most 1, chosen so that the players get the whole pot on average. No
/// hand gets more than the pot. This ignores card removal between the
/// others and the way their hands interact, and is an approximation.
///
/// The approximation favors strong hands, more so with more players. With
/// all hands in every range, the share of the pot before the flop is:
///
/// | Players | Aces, model | Aces, sampled | 32o, model | 32o, sampled |
/// |---|---|---|---|---|
/// | 4 | 0.719 | 0.636 | 0.097 | 0.142 |
/// | 6 | 0.648 | 0.495 | 0.047 | 0.092 |
/// | 9 | 0.581 | 0.350 | 0.022 | 0.059 |
///
/// The sampled shares are showdown equities over 20,000 deals. A test of
/// this crate computes both columns.
///
/// # Adjustments
///
/// - Position, for two players: the player out of position gives up a share
///   of their equity to the player in position. The default is 0.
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
}

impl EquityModel {
    /// Creates the model without adjustments.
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
        }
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

/// Returns the power to which the products of the equities are raised, so
/// that the mean shares of the players sum to one.
///
/// `shares` holds the product of every hand class of every player, and
/// `held` the classes of each range with their part of its hands. The
/// products are at most 1, so a smaller power makes every share larger.
/// The power is at most 1: products that already sum to one or more are
/// left as they are.
fn power(shares: &[Vec<f64>], held: &[Vec<(usize, f64)>]) -> f64 {
    // The logarithms of the products that count.
    let terms: Vec<(f64, f64)> = shares
        .iter()
        .zip(held)
        .flat_map(|(share, held)| held.iter().map(|&(class, part)| (part, share[class])))
        .filter(|&(_, share)| share > 0.0)
        .map(|(part, share)| (part, exact::ln(share)))
        .collect();
    // The sum of the mean shares for a power, and its slope.
    let sum = |power: f64| {
        terms.iter().fold((0.0, 0.0), |(sum, slope), &(part, log)| {
            let raised = part * exact::exp(power * log);
            (sum + raised, slope + raised * log)
        })
    };
    if sum(1.0).0 >= 1.0 || sum(0.0).0 <= 1.0 {
        return 1.0;
    }
    // The sum falls as the power grows. Newton steps from below, kept
    // between the bounds, and halving where a step would leave them.
    let (mut low, mut high) = (0.0, 1.0);
    let mut power = 0.5;
    for _ in 0..60 {
        let (value, slope) = sum(power);
        if (value - 1.0).abs() < 1e-13 {
            break;
        }
        if value > 1.0 {
            low = power;
        } else {
            high = power;
        }
        let step = power - (value - 1.0) / slope;
        power = if slope < 0.0 && step > low && step < high {
            step
        } else {
            f64::midpoint(low, high)
        };
    }
    power
}

/// The default is the model without adjustments.
impl Default for EquityModel {
    fn default() -> EquityModel {
        EquityModel::new()
    }
}

impl PositionValues for EquityModel {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let pot = edge.pot() - (self.rake * edge.pot()).min(self.rake_cap);
        let ranges = edge.ranges();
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

        // Three or more players: the product of the equities against each
        // of the others, raised to one power for all players.
        let against: Vec<Vec<f64>> = ranges.iter().map(|range| self.equities(range)).collect();
        let mut shares: Vec<Vec<f64>> = Vec::with_capacity(ranges.len());
        // For every player: the hand classes of the range with their part
        // of the hands of the range.
        let mut held: Vec<Vec<(usize, f64)>> = Vec::with_capacity(ranges.len());
        for (player, range) in ranges.iter().enumerate() {
            let share: Vec<f64> = (0..CLASSES)
                .map(|class| {
                    against
                        .iter()
                        .enumerate()
                        .filter(|&(other, _)| other != player)
                        .map(|(_, equities)| equities[class])
                        .product()
                })
                .collect();
            let hands: f64 = range
                .iter()
                .zip(&self.hands)
                .map(|(w, count)| w * count)
                .sum();
            held.push(
                range
                    .iter()
                    .zip(&self.hands)
                    .enumerate()
                    .filter(|(_, (weight, _))| **weight > 0.0)
                    .map(|(class, (weight, count))| (class, weight * count / hands))
                    .collect(),
            );
            shares.push(share);
        }
        let power = power(&shares, &held);
        // The mean shares sum to one with the power, up to rounding. One
        // factor makes it exact, and no hand gets more than the pot.
        let raised = |share: f64| {
            if share > 0.0 {
                exact::power(share, power)
            } else {
                0.0
            }
        };
        let total: f64 = shares
            .iter()
            .zip(&held)
            .flat_map(|(share, held)| {
                held.iter()
                    .map(|&(class, part)| part * raised(share[class]))
            })
            .sum();
        let factor = if total > 0.0 { pot / total } else { 0.0 };
        for share in &mut shares {
            for value in share {
                *value = (raised(*value) * factor).min(pot);
            }
        }
        Ok(EdgeValues::new(ValueKind::Model, shares))
    }
}
