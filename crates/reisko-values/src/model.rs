use reisko_pushfold::{hand_pairs, preflop_equity};
use reisko_ranges::HandClass;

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
/// the other ranges, as if the others were independent. It then scales the
/// shares of all players by one factor, so that the players get the whole
/// pot on average. This ignores card removal between the others and the
/// way their hands interact, and is an approximation.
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
        // of the others.
        let against: Vec<Vec<f64>> = ranges.iter().map(|range| self.equities(range)).collect();
        let mut shares: Vec<Vec<f64>> = Vec::with_capacity(ranges.len());
        let mut total = 0.0;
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
            // The mean share of the player over the hands of the range.
            let (mut hands, mut sum) = (0.0, 0.0);
            for ((weight, count), share) in range.iter().zip(&self.hands).zip(&share) {
                hands += weight * count;
                sum += weight * count * share;
            }
            total += sum / hands;
            shares.push(share);
        }
        // One factor for all players, so that their mean shares sum to one.
        let factor = if total > 0.0 { pot / total } else { 0.0 };
        for share in &mut shares {
            for value in share {
                *value *= factor;
            }
        }
        Ok(EdgeValues::new(ValueKind::Model, shares))
    }
}
