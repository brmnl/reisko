use reisko_cards::Card;
use reisko_ranges::HandClass;
use reisko_reader::{HandPlace, Lookup, ReaderError};
use reisko_store::{BlockKind, FrequencyBlock, ValueBlock};
use reisko_tree::{Action, NodeId, Position};

use crate::category::{Group, HandCategory};
use crate::evaluate::{NotCovered, ReferenceKind};
use crate::library::{DecisionPoint, Library, StudyError};

/// A hand of a range view: what the stored strategy does with it at the
/// decision.
#[derive(Debug, Clone, PartialEq)]
pub struct HandRow {
    hand: [Card; 2],
    weight: f64,
    frequencies: Vec<f64>,
    values: Vec<f64>,
    category: HandCategory,
}

impl HandRow {
    pub(crate) const fn new(
        hand: [Card; 2],
        weight: f64,
        frequencies: Vec<f64>,
        values: Vec<f64>,
        category: HandCategory,
    ) -> HandRow {
        HandRow {
            hand,
            weight,
            frequencies,
            values,
            category,
        }
    }

    /// Returns the cards of the hand.
    #[must_use]
    pub const fn hand(&self) -> [Card; 2] {
        self.hand
    }

    /// Returns the weight of the hand at the decision: its weight in the
    /// range of the situation times how often the player takes the actions
    /// of the line with it.
    #[must_use]
    pub const fn weight(&self) -> f64 {
        self.weight
    }

    /// Returns how often the hand takes each action of the decision.
    #[must_use]
    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Returns the value of each action for the hand in chips. See
    /// [`ActionResult::value`](crate::ActionResult::value).
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Returns the category of the hand on the board of the decision.
    #[must_use]
    pub const fn category(&self) -> HandCategory {
        self.category
    }
}

/// A hand class of a range view: the mean of its hands, weighted with
/// their weights at the decision.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassRow {
    class: HandClass,
    weight: f64,
    hands: usize,
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

impl ClassRow {
    /// Returns the hand class.
    #[must_use]
    pub const fn class(&self) -> HandClass {
        self.class
    }

    /// Returns the sum of the weights of the hands of the class.
    #[must_use]
    pub const fn weight(&self) -> f64 {
        self.weight
    }

    /// Returns the number of hands of the class in the view.
    #[must_use]
    pub const fn hands(&self) -> usize {
        self.hands
    }

    /// Returns how often the class takes each action: the mean over its
    /// hands, weighted with their weights. If no hand of the class has a
    /// weight, it is the plain mean.
    #[must_use]
    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Returns the value of each action for the class in chips, as a mean
    /// like the frequencies.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }
}

/// How a range takes an action.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionSummary {
    action: Action,
    frequency: f64,
    groups: [f64; 3],
}

impl ActionSummary {
    /// Returns the action.
    #[must_use]
    pub const fn action(&self) -> Action {
        self.action
    }

    /// Returns how often the range takes the action, from 0 to 1.
    #[must_use]
    pub const fn frequency(&self) -> f64 {
        self.frequency
    }

    /// Returns the share of a group among the hands that take the action.
    /// The shares of the three groups sum to one, or all are 0 if the
    /// range never takes the action.
    #[must_use]
    pub const fn share(&self, group: Group) -> f64 {
        self.groups[group.index()]
    }
}

/// The view of a range at a decision: every hand of the player who acts
/// with its frequencies, its values and its category, and the same by hand
/// class.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeView {
    kind: ReferenceKind,
    node: NodeId,
    player: Position,
    pot: u32,
    actions: Vec<Action>,
    hands: Vec<HandRow>,
    classes: Vec<ClassRow>,
}

impl RangeView {
    /// Puts a view together from the rows of its hands.
    pub(crate) fn assemble(
        kind: ReferenceKind,
        (node, player, pot): (NodeId, Position, u32),
        actions: Vec<Action>,
        hands: Vec<HandRow>,
    ) -> RangeView {
        let classes = classes(&hands, actions.len());
        RangeView {
            kind,
            node,
            player,
            pot,
            actions,
            hands,
            classes,
        }
    }

    /// Returns the kind of strategy that the view shows: the stored
    /// solution for a decision of the flop, and the kind of the live solve
    /// for a decision of the turn or the river. See
    /// [`TurnSolve::kind`](crate::TurnSolve::kind).
    #[must_use]
    pub const fn kind(&self) -> ReferenceKind {
        self.kind
    }

    /// Returns the number of the decision node in the betting tree.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// Returns the player who acts.
    #[must_use]
    pub const fn player(&self) -> Position {
        self.player
    }

    /// Returns the chips in the pot at the decision.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns the actions of the decision.
    #[must_use]
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// Returns the hands of the range of the player that fit the flop, in
    /// the order of the range: highest hand first.
    #[must_use]
    pub fn hands(&self) -> &[HandRow] {
        &self.hands
    }

    /// Returns the hand classes that have a hand in the view, in the order
    /// of `HandClass::all`.
    #[must_use]
    pub fn classes(&self) -> &[ClassRow] {
        &self.classes
    }

    /// Returns the hands of a group.
    pub fn group(&self, group: Group) -> impl Iterator<Item = &HandRow> {
        self.hands
            .iter()
            .filter(move |row| row.category.group() == group)
    }

    /// Returns the sum of the weights of all hands.
    #[must_use]
    pub fn weight(&self) -> f64 {
        self.hands.iter().map(|row| row.weight).sum()
    }

    /// Returns, for every action, how often the range takes it and which
    /// share of the hands that take it belongs to each group. A hand
    /// counts with its weight.
    #[must_use]
    pub fn summary(&self) -> Vec<ActionSummary> {
        let weight = self.weight();
        self.actions
            .iter()
            .enumerate()
            .map(|(index, &action)| {
                let mut groups = [0.0; 3];
                for row in &self.hands {
                    groups[row.category.group().index()] += row.weight * row.frequencies[index];
                }
                let taken: f64 = groups.iter().sum();
                if taken > 0.0 {
                    for share in &mut groups {
                        *share /= taken;
                    }
                }
                ActionSummary {
                    action,
                    frequency: if weight > 0.0 { taken / weight } else { 0.0 },
                    groups,
                }
            })
            .collect()
    }
}

/// The result of [`Library::range_view`].
#[derive(Debug, Clone, PartialEq)]
pub enum Viewed {
    /// The pack covers the decision.
    Covered(RangeView),
    /// The pack does not cover the decision.
    NotCovered(NotCovered),
}

impl Viewed {
    /// Returns the view, or `None` if the decision is not covered.
    #[must_use]
    pub fn covered(self) -> Option<RangeView> {
        match self {
            Viewed::Covered(view) => Some(view),
            Viewed::NotCovered(_) => None,
        }
    }
}

/// Returns the rows of the hand classes from the rows of the hands.
fn classes(hands: &[HandRow], actions: usize) -> Vec<ClassRow> {
    let mut rows = Vec::new();
    for class in HandClass::all() {
        let of_class: Vec<&HandRow> = hands
            .iter()
            .filter(|row| HandClass::of(row.hand) == class)
            .collect();
        if of_class.is_empty() {
            continue;
        }
        let weight: f64 = of_class.iter().map(|row| row.weight).sum();
        // Without any weight, every hand counts the same.
        let part = |row: &HandRow| if weight > 0.0 { row.weight } else { 1.0 };
        let total: f64 = of_class.iter().map(|row| part(row)).sum();
        let mean = |numbers: fn(&HandRow) -> &[f64]| -> Vec<f64> {
            (0..actions)
                .map(|index| {
                    let sum: f64 = of_class
                        .iter()
                        .map(|row| part(row) * numbers(row)[index])
                        .sum();
                    sum / total
                })
                .collect()
        };
        rows.push(ClassRow {
            class,
            weight,
            hands: of_class.len(),
            frequencies: mean(|row| &row.frequencies),
            values: mean(|row| &row.values),
        });
    }
    rows
}

impl Library {
    /// Reads the block of one kind of a decision on a flop. `place` is the
    /// place of any hand on the flop.
    fn block_of(
        &self,
        place: &HandPlace,
        point: &DecisionPoint,
        kind: BlockKind,
    ) -> Result<Result<Vec<u8>, NotCovered>, StudyError> {
        let node = u32::try_from(point.node()).unwrap_or(u32::MAX);
        Ok(match self.reader().block(&place.key(node, kind)?)? {
            Lookup::Found(bytes) => Ok(bytes),
            Lookup::NotCovered => Err(NotCovered::Flop),
            Lookup::Unsupported => Err(NotCovered::Unsupported),
        })
    }

    /// Returns the view of the range of the player who acts at a decision
    /// of a flop.
    ///
    /// `flop` holds the actual cards and `line` the actions since the start
    /// of the flop. The view has every hand of the range of the situation
    /// that shares no card with the flop. A hand counts with its weight at
    /// the decision: its weight in the range times how often the stored
    /// strategy takes the earlier actions of the player on the line with
    /// it.
    ///
    /// A line with an action that the tree does not have is not covered.
    /// Sizes are not translated here.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] if the cards of the flop are not all
    /// different or the pack cannot be read, and [`StudyError::Shape`] if
    /// the pack does not fit its own settings.
    pub fn range_view(&self, flop: [Card; 3], line: &[Action]) -> Result<Viewed, StudyError> {
        // The decisions on the line, each with the action taken there.
        if flop[0] == flop[1] || flop[0] == flop[2] || flop[1] == flop[2] {
            return Err(StudyError::Reader(ReaderError::InvalidCards));
        }
        let Some(mut point) = self.at(0) else {
            return Ok(Viewed::NotCovered(NotCovered::AfterTheFlop));
        };
        let mut earlier = Vec::with_capacity(line.len());
        for (place, played) in line.iter().enumerate() {
            let Some(index) = point.actions().iter().position(|action| action == played) else {
                return Ok(Viewed::NotCovered(NotCovered::Line(place)));
            };
            earlier.push((point, index));
            let Some(next) = self.at(point.children()[index]) else {
                return Ok(Viewed::NotCovered(NotCovered::AfterTheFlop));
            };
            point = next;
        }
        // The hands of the range that can be held on the flop.
        let held: Vec<([Card; 2], f64, HandCategory, HandPlace)> = self
            .job()
            .range(point.player())
            .iter()
            .filter(|(_, weight)| *weight > 0.0)
            .filter_map(|(hand, weight)| {
                let category = HandCategory::on_flop(flop, hand)?;
                let place = HandPlace::locate(flop, hand).ok()?;
                Some((hand, weight, category, place))
            })
            .collect();
        let mut hands = Vec::with_capacity(held.len());
        // No hand of the range fits the flop: the view is empty, if the
        // pack holds the flop at all.
        if held.is_empty() && !self.holds(flop)? {
            return Ok(Viewed::NotCovered(NotCovered::Flop));
        }
        if let Some((_, _, _, any)) = held.first() {
            // Every block is read once: those of the earlier decisions of
            // the player on the line, and the two of this decision.
            let mut before = Vec::new();
            for &(earlier, index) in &earlier {
                if earlier.player() == point.player() {
                    match self.block_of(any, earlier, BlockKind::FREQUENCIES)? {
                        Ok(bytes) => before.push((bytes, index, earlier)),
                        Err(reason) => return Ok(Viewed::NotCovered(reason)),
                    }
                }
            }
            let frequencies = match self.block_of(any, point, BlockKind::FREQUENCIES)? {
                Ok(bytes) => bytes,
                Err(reason) => return Ok(Viewed::NotCovered(reason)),
            };
            let values = match self.block_of(any, point, BlockKind::VALUES)? {
                Ok(bytes) => bytes,
                Err(reason) => return Ok(Viewed::NotCovered(reason)),
            };
            let shape = |node: &DecisionPoint, found: usize| {
                if found == node.actions().len() {
                    Ok(())
                } else {
                    Err(StudyError::Shape {
                        node: node.node(),
                        expected: node.actions().len(),
                        found,
                    })
                }
            };
            let decode = |error| StudyError::Reader(ReaderError::Block(error));
            let frequencies = FrequencyBlock::parse(&frequencies).map_err(decode)?;
            let values = ValueBlock::parse(&values).map_err(decode)?;
            for (hand, weight, category, place) in &held {
                let mut reach = *weight;
                for (bytes, index, earlier) in &before {
                    let block = FrequencyBlock::parse(bytes).map_err(decode)?;
                    let taken = block.hand(place.position()).map_err(decode)?;
                    shape(earlier, taken.len())?;
                    reach *= taken[*index];
                }
                let frequencies = frequencies.hand(place.position()).map_err(decode)?;
                let values = values.hand(place.position()).map_err(decode)?;
                shape(point, frequencies.len())?;
                shape(point, values.len())?;
                hands.push(HandRow {
                    hand: *hand,
                    weight: reach,
                    frequencies,
                    values,
                    category: *category,
                });
            }
        }
        let classes = classes(&hands, point.actions().len());
        Ok(Viewed::Covered(RangeView {
            kind: ReferenceKind::Stored,
            node: point.node(),
            player: point.player(),
            pot: point.pot(),
            actions: point.actions().to_vec(),
            hands,
            classes,
        }))
    }
}
