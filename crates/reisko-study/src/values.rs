use reisko_cards::Card;
use reisko_ranges::HandClass;
use reisko_reader::{HandPlace, Lookup, ReaderError};
use reisko_store::{BlockKind, FrequencyBlock, ValueBlock};
use reisko_tree::Position;
use reisko_values::{Edge, EdgeValues, PositionValues, ValueError, ValueKind, class_index};

use crate::evaluate::NotCovered;
use crate::library::{DecisionPoint, Library, StudyError};

const CLASSES: usize = HandClass::COUNT;

/// The number of flops of a deck: three cards of 52.
const FLOPS: f64 = 22_100.0;

/// The hands of a player with a number for each, such as a value.
type Valued = Vec<([Card; 2], f64)>;

/// The result of [`Library::root_values`].
#[derive(Debug, Clone, PartialEq)]
pub enum RootValues {
    /// The value of every hand of the range of each player that fits the
    /// flop, at the start of the flop: first the player out of position.
    Covered([Vec<([Card; 2], f64)>; 2]),
    /// The pack does not cover the flop.
    NotCovered(NotCovered),
}

/// What a pack holds for the hands of a player at a decision.
struct Rows {
    /// By hand: the weight in the range, the frequencies of the actions
    /// and the value of the hand, which is the mean of the action values.
    hands: Vec<([Card; 2], f64, Vec<f64>, f64)>,
}

impl Library {
    /// Returns `true` if the pack holds a flop. The flop is given with its
    /// actual cards.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] if the cards of the flop are not all
    /// different or the pack cannot be read.
    pub fn holds(&self, flop: [Card; 3]) -> Result<bool, StudyError> {
        // Any hand that the flop does not block leads to the blocks of the
        // flop.
        let mut free = Card::all().filter(|card| !flop.contains(card));
        let (Some(first), Some(second)) = (free.next(), free.next()) else {
            return Ok(false);
        };
        let place = HandPlace::locate(flop, [first, second])?;
        let key = place.key(0, BlockKind::FREQUENCIES)?;
        Ok(!matches!(self.reader().block(&key)?, Lookup::NotCovered))
    }

    /// Reads the frequencies and the values of a decision for every hand
    /// of the range of the player who acts that fits the flop.
    fn rows(
        &self,
        flop: [Card; 3],
        point: &DecisionPoint,
    ) -> Result<Result<Rows, NotCovered>, StudyError> {
        let held: Vec<([Card; 2], f64, HandPlace)> = self
            .job()
            .range(point.player())
            .iter()
            .filter(|(_, weight)| *weight > 0.0)
            .filter_map(|(hand, weight)| Some((hand, weight, HandPlace::locate(flop, hand).ok()?)))
            .collect();
        let Some((_, _, any)) = held.first() else {
            // No hand of the range fits the flop. The flop is still
            // covered only if the pack holds it.
            return Ok(if self.holds(flop)? {
                Ok(Rows { hands: Vec::new() })
            } else {
                Err(NotCovered::Flop)
            });
        };
        let node = u32::try_from(point.node()).unwrap_or(u32::MAX);
        let mut blocks = Vec::with_capacity(2);
        for kind in [BlockKind::FREQUENCIES, BlockKind::VALUES] {
            match self.reader().block(&any.key(node, kind)?)? {
                Lookup::Found(bytes) => blocks.push(bytes),
                Lookup::NotCovered => return Ok(Err(NotCovered::Flop)),
                Lookup::Unsupported => return Ok(Err(NotCovered::Unsupported)),
            }
        }
        let decode = |error| StudyError::Reader(ReaderError::Block(error));
        let frequencies = FrequencyBlock::parse(&blocks[0]).map_err(decode)?;
        let values = ValueBlock::parse(&blocks[1]).map_err(decode)?;
        let mut hands = Vec::with_capacity(held.len());
        for (hand, weight, place) in held {
            let taken = frequencies.hand(place.position()).map_err(decode)?;
            let worth = values.hand(place.position()).map_err(decode)?;
            for found in [taken.len(), worth.len()] {
                if found != point.actions().len() {
                    return Err(StudyError::Shape {
                        node: point.node(),
                        expected: point.actions().len(),
                        found,
                    });
                }
            }
            let value = taken
                .iter()
                .zip(&worth)
                .map(|(taken, worth)| taken * worth)
                .sum();
            hands.push((hand, weight, taken, value));
        }
        Ok(Ok(Rows { hands }))
    }

    /// Returns the value of every hand of both players at the start of a
    /// flop, in chips: what the hand gets on average when both players
    /// follow the stored strategy. It is counted from the start of the flop
    /// and includes the pot at that point, like the values of the actions.
    ///
    /// The player out of position acts first, so the pack holds the value
    /// of its hands at the start of the flop. For a hand of the player in
    /// position the value is the mean of its values at the decisions that
    /// follow, weighted with how often the first player takes each action
    /// with the hands that the hand does not block.
    ///
    /// `flop` holds the actual cards. A hand that is blocked by every hand
    /// of the other player has the value 0.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] if the cards of the flop are not all
    /// different or the pack cannot be read, and [`StudyError::Shape`] if
    /// the pack does not fit its own settings.
    pub fn root_values(&self, flop: [Card; 3]) -> Result<RootValues, StudyError> {
        if flop[0] == flop[1] || flop[0] == flop[2] || flop[1] == flop[2] {
            return Err(StudyError::Reader(ReaderError::InvalidCards));
        }
        let Some(root) = self.at(0) else {
            return Ok(RootValues::NotCovered(NotCovered::AfterTheFlop));
        };
        let first = match self.rows(flop, root)? {
            Ok(rows) => rows,
            Err(reason) => return Ok(RootValues::NotCovered(reason)),
        };
        let mut values: [Valued; 2] = [Vec::new(), Vec::new()];
        values[root.player().index()] = first
            .hands
            .iter()
            .map(|(hand, _, _, value)| (*hand, *value))
            .collect();

        // The other player: one decision behind every action of the first.
        let other = root.player().opponent();
        let mut sums: Vec<([Card; 2], f64, f64)> = Vec::new();
        for (action, &child) in root.children().iter().enumerate() {
            let Some(point) = self.at(child).filter(|point| point.player() == other) else {
                // The flop ends with this action for the other player.
                continue;
            };
            let rows = match self.rows(flop, point)? {
                Ok(rows) => rows,
                Err(reason) => return Ok(RootValues::NotCovered(reason)),
            };
            for (index, (hand, _, _, value)) in rows.hands.iter().enumerate() {
                // How often the first player takes the action with the
                // hands that this hand does not block.
                let (mut taken, mut fitting) = (0.0, 0.0);
                for (held, weight, frequencies, _) in &first.hands {
                    if !held.iter().any(|card| hand.contains(card)) {
                        fitting += weight;
                        taken += weight * frequencies[action];
                    }
                }
                if sums.len() <= index {
                    sums.push((*hand, 0.0, 0.0));
                }
                sums[index].1 += taken * value;
                sums[index].2 = fitting;
            }
        }
        values[other.index()] = sums
            .into_iter()
            .map(|(hand, sum, fitting)| (hand, if fitting > 0.0 { sum / fitting } else { 0.0 }))
            .collect();
        Ok(RootValues::Covered(values))
    }

    /// Adds the hands of one flop to the sums of the hand classes of both
    /// players: for every class the sum of the weighted values and the sum
    /// of the weights. `values` holds the values of the hands at the start
    /// of the flop, and `count` is the number of actual flops that the flop
    /// stands for.
    pub(crate) fn add_flop(
        &self,
        values: &[Valued; 2],
        count: f64,
        sums: &mut [Vec<(f64, f64)>; 2],
    ) {
        for (position, own) in [Position::OutOfPosition, Position::InPosition]
            .into_iter()
            .zip(values)
        {
            let range = self.job().range(position);
            let other = self.job().range(position.opponent());
            // The hands of the other player on this flop.
            let others = &values[position.opponent().index()];
            for &(hand, value) in own {
                // The value of a hand is a mean over the hands of the
                // other player that it does not block. A hand counts
                // with the weight of these hands, so that the mean
                // over flops is again a mean over deals.
                let fitting: f64 = others
                    .iter()
                    .filter(|(held, _)| !held.iter().any(|card| hand.contains(card)))
                    .map(|(held, _)| other.weight(*held))
                    .sum();
                let weight = count * range.weight(hand) * fitting;
                let slot = &mut sums[position.index()][class_index(HandClass::of(hand))];
                slot.0 += weight * value;
                slot.1 += weight;
            }
        }
    }

    /// Reads the position values of the pack: the value of every hand
    /// class of both players at the start of the flop, as the mean over
    /// the flops of the pack. See [`LibraryValues`].
    ///
    /// `fallback` answers what the pack does not cover.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Library::root_values`].
    pub fn position_values<'a>(
        &self,
        fallback: &'a (dyn PositionValues + Sync),
    ) -> Result<LibraryValues<'a>, StudyError> {
        let mut sums = [vec![(0.0, 0.0); CLASSES], vec![(0.0, 0.0); CLASSES]];
        let mut held = 0.0;
        for (flop, stands_for) in self.flops() {
            let RootValues::Covered(values) = self.root_values(flop)? else {
                continue;
            };
            let count = f64::from(stands_for);
            held += count;
            self.add_flop(&values, count, &mut sums);
        }
        let config = self.job().tree().config();
        Ok(LibraryValues {
            classes: sums.map(|sums| {
                sums.into_iter()
                    .map(|(sum, weight)| (weight > 0.0).then(|| sum / weight))
                    .collect()
            }),
            pot: f64::from(config.starting_pot()),
            stack: f64::from(config.effective_stack()),
            coverage: held / FLOPS,
            minimum_coverage: 1.0,
            tolerance: 0.02,
            fallback,
        })
    }
}

/// Position values from a pack: what the hand classes of both players are
/// worth at the start of the flop of the situation of the pack.
///
/// # What the values are
///
/// The value of a hand class is the mean of the values of its hands at the
/// start of the flop, over the deals of the pack: a hand on a flop counts
/// with the number of actual flops that the flop stands for, with its
/// weight in the range of the job, and with the weight of the hands of the
/// other player that fit it and the flop. So a flop that leaves the other
/// player few hands counts less, as it comes up less often against that
/// range.
///
/// The values belong to the ranges of the job. An edge with other ranges
/// gets the same values, although the play after the flop would differ.
/// Solving preflop and the libraries in turn until the ranges stop
/// changing is how the two are brought together, and that loop is not part
/// of this type.
///
/// # What an edge gets
///
/// - An edge of two players whose stack divided by its pot is within the
///   tolerance of that of the job gets the stored values, scaled to the
///   pot of the edge. The tolerance is 2 percent unless it is changed.
/// - A hand class that the pack has no value for, because the range of
///   the job does not hold it, gets the value of the fallback source. The
///   fallback is asked only if the edge holds such a class.
/// - The result is labeled as solved if every hand class with a weight in
///   the ranges of the edge has a stored value, and as a model otherwise.
/// - Any other edge, and every edge if the pack holds a smaller share of
///   the flops than the minimum, is answered by the fallback source alone.
///   The minimum is all flops unless it is changed.
#[derive(Clone)]
pub struct LibraryValues<'a> {
    classes: [Vec<Option<f64>>; 2],
    pot: f64,
    stack: f64,
    coverage: f64,
    minimum_coverage: f64,
    tolerance: f64,
    fallback: &'a (dyn PositionValues + Sync),
}

impl std::fmt::Debug for LibraryValues<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LibraryValues")
            .field("pot", &self.pot)
            .field("stack", &self.stack)
            .field("coverage", &self.coverage)
            .field("minimum_coverage", &self.minimum_coverage)
            .field("tolerance", &self.tolerance)
            .finish_non_exhaustive()
    }
}

impl LibraryValues<'_> {
    /// Sets the smallest share of the 22,100 flops that the pack must hold
    /// to be used, from 0 to 1.
    #[must_use]
    pub const fn with_minimum_coverage(mut self, share: f64) -> Self {
        self.minimum_coverage = share;
        self
    }

    /// Sets how far the stack divided by the pot of an edge may be from
    /// that of the job, as a share of the latter.
    #[must_use]
    pub const fn with_tolerance(mut self, tolerance: f64) -> Self {
        self.tolerance = tolerance;
        self
    }

    /// Returns the share of the 22,100 flops that the pack holds.
    #[must_use]
    pub const fn coverage(&self) -> f64 {
        self.coverage
    }

    /// Returns the pot of the job at the start of the flop, in chips.
    #[must_use]
    pub const fn pot(&self) -> f64 {
        self.pot
    }

    /// Returns the stack of the job at the start of the flop, in chips.
    #[must_use]
    pub const fn stack(&self) -> f64 {
        self.stack
    }

    /// Returns the stored value of a hand class of a player in the chips
    /// of the job, or `None` if the pack has no value for it.
    #[must_use]
    pub fn class(&self, position: Position, class: HandClass) -> Option<f64> {
        self.classes[position.index()][class_index(class)]
    }

    /// Returns `true` if the pack answers an edge, alone or together with
    /// the fallback source.
    fn answers(&self, edge: &Edge<'_>) -> bool {
        let wanted = self.stack / self.pot;
        let found = edge.stack() / edge.pot();
        edge.players() == 2
            && self.coverage >= self.minimum_coverage
            && (found - wanted).abs() <= self.tolerance * wanted
    }
}

impl PositionValues for LibraryValues<'_> {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        if !self.answers(edge) {
            return self.fallback.values(edge);
        }
        let scale = edge.pot() / self.pot;
        // The fallback is asked only if a hand class that the edge holds
        // has no stored value.
        let needed = self
            .classes
            .iter()
            .zip(edge.ranges())
            .any(|(stored, range)| {
                stored
                    .iter()
                    .zip(*range)
                    .any(|(stored, weight)| stored.is_none() && *weight > 0.0)
            });
        let other = if needed {
            Some(self.fallback.values(edge)?)
        } else {
            None
        };
        let kind = if needed {
            ValueKind::Model
        } else {
            ValueKind::Solved
        };
        let mut values = Vec::with_capacity(2);
        for (player, stored) in self.classes.iter().enumerate() {
            let filled = other.as_ref().and_then(|other| other.player(player));
            // A class without a stored value and without a weight in the
            // edge is not asked for. It gets the value of the fallback if
            // there is one, and 0 otherwise.
            values.push(
                stored
                    .iter()
                    .enumerate()
                    .map(|(class, stored)| {
                        stored.map_or_else(
                            || filled.map_or(0.0, |filled| filled[class]),
                            |value| value * scale,
                        )
                    })
                    .collect(),
            );
        }
        Ok(EdgeValues::new(kind, values))
    }
}
