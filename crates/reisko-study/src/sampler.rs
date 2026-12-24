use std::collections::BTreeMap;

use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};
use reisko_cards::{Card, Rank};
use reisko_tree::{Action, NodeId, Position};

use crate::evaluate::Spot;
use crate::flop_type::FlopType;
use crate::library::{Library, StudyError};
use crate::range_view::Viewed;

/// Which spots a sampler may select. Every condition that is not set
/// accepts everything.
///
/// # Examples
///
/// ```
/// use reisko_study::SpotFilter;
/// use reisko_tree::{Action, Position};
///
/// // Decisions of the player in position after a check, on flops with a
/// // pair, where the two best actions are within 2 percent of the pot.
/// let filter = SpotFilter::new()
///     .with_position(Position::InPosition)
///     .with_lines(&[vec![Action::Check]])
///     .with_paired(true)
///     .with_gap(0.0, 0.02);
/// assert_eq!(filter.position(), Some(Position::InPosition));
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpotFilter {
    position: Option<Position>,
    lines: Option<Vec<Vec<Action>>>,
    paired: Option<bool>,
    monotone: Option<bool>,
    connected: Option<bool>,
    high_card: Option<(Rank, Rank)>,
    gap: Option<(f64, f64)>,
}

impl SpotFilter {
    /// Creates a filter that accepts every spot.
    #[must_use]
    pub fn new() -> SpotFilter {
        SpotFilter::default()
    }

    /// Accepts only decisions of one player.
    #[must_use]
    pub const fn with_position(mut self, position: Position) -> SpotFilter {
        self.position = Some(position);
        self
    }

    /// Accepts only decisions after one of the given lines of actions from
    /// the start of the flop.
    #[must_use]
    pub fn with_lines(mut self, lines: &[Vec<Action>]) -> SpotFilter {
        self.lines = Some(lines.to_vec());
        self
    }

    /// Accepts only flops with a pair, or only flops without one.
    #[must_use]
    pub const fn with_paired(mut self, paired: bool) -> SpotFilter {
        self.paired = Some(paired);
        self
    }

    /// Accepts only flops of one suit, or only flops of two or three suits.
    #[must_use]
    pub const fn with_monotone(mut self, monotone: bool) -> SpotFilter {
        self.monotone = Some(monotone);
        self
    }

    /// Accepts only connected flops, or only flops that are not connected.
    /// See [`FlopType::is_connected`].
    #[must_use]
    pub const fn with_connected(mut self, connected: bool) -> SpotFilter {
        self.connected = Some(connected);
        self
    }

    /// Accepts only flops whose highest card is from `lowest` to `highest`.
    #[must_use]
    pub const fn with_high_card(mut self, lowest: Rank, highest: Rank) -> SpotFilter {
        self.high_card = Some((lowest, highest));
        self
    }

    /// Accepts only hands for which the gap between the values of the two
    /// best actions is from `smallest` to `largest`, as shares of the pot
    /// at the decision. A small gap is a difficult spot. A decision with
    /// one action has no gap and is not accepted.
    #[must_use]
    pub const fn with_gap(mut self, smallest: f64, largest: f64) -> SpotFilter {
        self.gap = Some((smallest, largest));
        self
    }

    /// Returns the player whose decisions are accepted, if set.
    #[must_use]
    pub const fn position(&self) -> Option<Position> {
        self.position
    }

    /// Returns the lines that are accepted, if set.
    #[must_use]
    pub fn lines(&self) -> Option<&[Vec<Action>]> {
        self.lines.as_deref()
    }

    /// Returns the bounds of the gap, if set.
    #[must_use]
    pub const fn gap(&self) -> Option<(f64, f64)> {
        self.gap
    }

    /// Returns `true` if the filter accepts a flop of the given type.
    #[must_use]
    pub fn accepts_flop(&self, flop_type: &FlopType) -> bool {
        self.paired
            .is_none_or(|paired| paired == flop_type.is_paired())
            && self
                .monotone
                .is_none_or(|monotone| monotone == flop_type.is_monotone())
            && self
                .connected
                .is_none_or(|connected| connected == flop_type.is_connected())
            && self
                .high_card
                .is_none_or(|(lowest, highest)| (lowest..=highest).contains(&flop_type.high_card()))
    }
}

/// A spot that a sampler selected.
#[derive(Debug, Clone, PartialEq)]
pub struct SampledSpot {
    spot: Spot,
    node: NodeId,
    flop_type: FlopType,
    gap: Option<f64>,
}

impl SampledSpot {
    /// Returns the spot: the flop as the pack holds it, the line and the
    /// hand. It can be given to [`Library::evaluate`].
    #[must_use]
    pub const fn spot(&self) -> &Spot {
        &self.spot
    }

    /// Returns the number of the decision node in the betting tree.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// Returns the type of the flop.
    #[must_use]
    pub const fn flop_type(&self) -> FlopType {
        self.flop_type
    }

    /// Returns the gap between the values of the two best actions for the
    /// hand, as a share of the pot at the decision, or `None` if the
    /// decision has one action.
    #[must_use]
    pub const fn gap(&self) -> Option<f64> {
        self.gap
    }
}

/// A hand that can be selected at a decision of a flop.
struct Candidate {
    hand: [Card; 2],
    weight: f64,
    gap: Option<f64>,
}

/// Returns the gap between the two highest values as a share of a pot.
fn gap(values: &[f64], pot: u32) -> Option<f64> {
    let mut best = f64::NEG_INFINITY;
    let mut second = f64::NEG_INFINITY;
    for &value in values {
        if value > best {
            second = best;
            best = value;
        } else if value > second {
            second = value;
        }
    }
    (values.len() >= 2).then(|| (best - second) / f64::from(pot.max(1)))
}

/// Returns an index with a probability in proportion to its weight, or
/// `None` if no weight is positive.
fn pick(rng: &mut ChaCha8Rng, weights: impl Iterator<Item = f64> + Clone) -> Option<usize> {
    let total: f64 = weights.clone().sum();
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    let mut left = rng.random_range(0.0..total);
    let mut last = None;
    for (index, weight) in weights.enumerate() {
        if weight > 0.0 {
            if left < weight {
                return Some(index);
            }
            left -= weight;
            last = Some(index);
        }
    }
    // Rounding can leave a rest after the last weight.
    last
}

impl Library {
    /// Selects spots from the pack: decisions of the flop with a hand of
    /// the player who acts.
    ///
    /// A spot is drawn in three steps. A flop of the pack that the filter
    /// accepts is drawn with a probability in proportion to the number of
    /// actual flops that it stands for. A decision that the filter accepts
    /// is drawn with equal probability. A hand that the filter accepts is
    /// drawn in proportion to its weight at the decision, which is its
    /// weight in the range times how often the player takes the line with
    /// it. A draw without such a hand is made again.
    ///
    /// The same pack, filter, count and seed give the same spots. The
    /// result has fewer spots than asked for if the filter accepts no spot
    /// or too few draws find a hand: the sampler gives up after 20 draws
    /// per spot asked for, and 100 more.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Library::range_view`].
    pub fn sample(
        &self,
        filter: &SpotFilter,
        count: usize,
        seed: u64,
    ) -> Result<Vec<SampledSpot>, StudyError> {
        let flops: Vec<([Card; 3], u32)> = self
            .flops()
            .into_iter()
            .filter(|(flop, _)| filter.accepts_flop(&FlopType::of(*flop)))
            .collect();
        let decisions: Vec<usize> = (0..self.decisions().len())
            .filter(|&index| {
                let point = &self.decisions()[index];
                filter
                    .position
                    .is_none_or(|position| position == point.player())
                    && filter
                        .lines
                        .as_ref()
                        .is_none_or(|lines| lines.iter().any(|line| line == point.line()))
            })
            .collect();
        // The count may be far larger than what the filter accepts.
        let mut spots = Vec::with_capacity(count.min(1_024));
        if flops.is_empty() || decisions.is_empty() {
            return Ok(spots);
        }
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut candidates: BTreeMap<(usize, usize), Vec<Candidate>> = BTreeMap::new();
        let mut draws = count.saturating_mul(20).saturating_add(100);
        while spots.len() < count && draws > 0 {
            draws -= 1;
            let weights = flops.iter().map(|(_, stands_for)| f64::from(*stands_for));
            let Some(flop_index) = pick(&mut rng, weights) else {
                break;
            };
            let decision = decisions[rng.random_range(0..decisions.len())];
            let (flop, _) = flops[flop_index];
            let point = &self.decisions()[decision];
            let hands = match candidates.entry((flop_index, decision)) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let found = match self.range_view(flop, point.line())? {
                        Viewed::Covered(view) => view
                            .hands()
                            .iter()
                            .map(|row| Candidate {
                                hand: row.hand(),
                                weight: row.weight(),
                                gap: gap(row.values(), view.pot()),
                            })
                            .filter(|candidate| {
                                filter.gap.is_none_or(|(smallest, largest)| {
                                    candidate
                                        .gap
                                        .is_some_and(|gap| (smallest..=largest).contains(&gap))
                                })
                            })
                            .collect(),
                        Viewed::NotCovered(_) => Vec::new(),
                    };
                    entry.insert(found)
                }
            };
            let Some(hand) = pick(&mut rng, hands.iter().map(|candidate| candidate.weight)) else {
                continue;
            };
            spots.push(SampledSpot {
                spot: Spot::new(flop, hands[hand].hand).after(point.line()),
                node: point.node(),
                flop_type: FlopType::of(flop),
                gap: hands[hand].gap,
            });
        }
        Ok(spots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gap_is_between_the_two_highest_values() {
        assert_eq!(gap(&[10.0, 30.0, 25.0], 100), Some(0.05));
        assert_eq!(gap(&[30.0, 30.0, 25.0], 100), Some(0.0));
        assert_eq!(gap(&[-5.0, -7.0], 50), Some(0.04));
        assert_eq!(gap(&[12.0], 100), None);
        assert_eq!(gap(&[], 100), None);
    }

    #[test]
    fn an_index_is_picked_in_proportion_to_its_weight() {
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let weights = [0.0, 3.0, 0.0, 1.0];
        let mut counts = [0u32; 4];
        for _ in 0..4_000 {
            counts[pick(&mut rng, weights.iter().copied()).unwrap()] += 1;
        }
        // An index without weight is never picked. The others are picked
        // about 3,000 and 1,000 times. The standard deviation is 27.
        assert_eq!((counts[0], counts[2]), (0, 0));
        assert!((2_850..3_150).contains(&counts[1]), "{counts:?}");
        assert_eq!(pick(&mut rng, [0.0, 0.0].into_iter()), None);
        assert_eq!(pick(&mut rng, std::iter::empty()), None);
    }
}
