use std::collections::BTreeMap;

use reisko_cards::{Card, canonical_flops};
use reisko_tree::{Action, NodeId, Position};

use crate::evaluate::NotCovered;
use crate::flop_type::FlopType;
use crate::library::{Library, StudyError};
use crate::range_view::Viewed;

/// Sums over hands and flops at a decision, from which frequencies and
/// mean values follow.
///
/// A hand counts with its weight at the decision times the number of
/// actual flops that its flop stands for. Totals of several flops are the
/// sums of the totals of the flops.
#[derive(Debug, Clone, PartialEq)]
pub struct Totals {
    weight: f64,
    taken: Vec<f64>,
    value: f64,
}

impl Totals {
    fn new(actions: usize) -> Totals {
        Totals {
            weight: 0.0,
            taken: vec![0.0; actions],
            value: 0.0,
        }
    }

    fn add(&mut self, other: &Totals) {
        self.weight += other.weight;
        self.value += other.value;
        for (taken, other) in self.taken.iter_mut().zip(&other.taken) {
            *taken += other;
        }
    }

    /// Returns the sum of the weights of the hands.
    #[must_use]
    pub const fn weight(&self) -> f64 {
        self.weight
    }

    /// Returns, for every action, the sum of the weights of the hands
    /// times how often they take the action.
    #[must_use]
    pub fn taken(&self) -> &[f64] {
        &self.taken
    }

    /// Returns how often the action with the given index is taken, or
    /// `None` if there is no such action or no hand has a weight.
    #[must_use]
    pub fn frequency(&self, action: usize) -> Option<f64> {
        let taken = *self.taken.get(action)?;
        (self.weight > 0.0).then(|| taken / self.weight)
    }

    /// Returns the mean value of a hand at the decision in chips, or
    /// `None` if no hand has a weight. See
    /// [`Evaluation::value`](crate::Evaluation::value).
    #[must_use]
    pub fn mean_value(&self) -> Option<f64> {
        (self.weight > 0.0).then(|| self.value / self.weight)
    }
}

/// One flop of a report.
#[derive(Debug, Clone, PartialEq)]
pub struct FlopLine {
    flop: [Card; 3],
    stands_for: u32,
    flop_type: FlopType,
    totals: Totals,
}

impl FlopLine {
    /// Returns the cards of the flop, as the pack holds them.
    #[must_use]
    pub const fn flop(&self) -> [Card; 3] {
        self.flop
    }

    /// Returns the number of actual flops that this flop stands for: the
    /// flops that differ from it only by the names of the suits.
    #[must_use]
    pub const fn stands_for(&self) -> u32 {
        self.stands_for
    }

    /// Returns the type of the flop.
    #[must_use]
    pub const fn flop_type(&self) -> FlopType {
        self.flop_type
    }

    /// Returns the sums of the flop. They include the number of flops that
    /// the flop stands for.
    #[must_use]
    pub const fn totals(&self) -> &Totals {
        &self.totals
    }
}

/// A report across the flops of a pack at one decision: how often each
/// action is taken, and the mean value, by flop and in total.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    node: NodeId,
    player: Position,
    pot: u32,
    actions: Vec<Action>,
    flops: Vec<FlopLine>,
}

impl Report {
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

    /// Returns the flops of the pack, in the order of their cards.
    #[must_use]
    pub fn flops(&self) -> &[FlopLine] {
        &self.flops
    }

    /// Returns the sums over all flops.
    #[must_use]
    pub fn total(&self) -> Totals {
        self.over(|_| true)
    }

    /// Returns the sums over the flops whose type a condition accepts,
    /// such as all monotone flops.
    #[must_use]
    pub fn over(&self, accepts: impl Fn(&FlopType) -> bool) -> Totals {
        let mut totals = Totals::new(self.actions.len());
        for line in &self.flops {
            if accepts(&line.flop_type) {
                totals.add(&line.totals);
            }
        }
        totals
    }
}

/// The result of [`Library::report`].
#[derive(Debug, Clone, PartialEq)]
pub enum Reported {
    /// The pack covers the decision.
    Covered(Report),
    /// The pack does not cover the decision.
    NotCovered(NotCovered),
}

impl Reported {
    /// Returns the report, or `None` if the decision is not covered.
    #[must_use]
    pub fn covered(self) -> Option<Report> {
        match self {
            Reported::Covered(report) => Some(report),
            Reported::NotCovered(_) => None,
        }
    }
}

impl Library {
    /// Returns the flops that the pack holds, in the order of their cards,
    /// each with the number of actual flops that it stands for.
    #[must_use]
    pub fn flops(&self) -> Vec<([Card; 3], u32)> {
        let mut held: BTreeMap<[u8; 3], u32> = BTreeMap::new();
        for entry in self.reader().entries() {
            held.entry(entry.key().flop()).or_insert(0);
        }
        for flop in canonical_flops() {
            if let Some(count) = held.get_mut(&flop.cards().map(Card::id)) {
                *count = u32::from(flop.multiplicity());
            }
        }
        held.into_iter()
            .filter_map(|(ids, count)| {
                let [first, second, third] = ids.map(Card::from_id);
                // A flop of a pack is in its canonical form. One that is
                // not stands for itself.
                Some(([first?, second?, third?], count.max(1)))
            })
            .collect()
    }

    /// Returns the report across all flops of the pack at the decision
    /// that a line of actions from the start of the flop leads to.
    ///
    /// A hand counts with its weight at the decision, as in
    /// [`Library::range_view`], times the number of actual flops that its
    /// flop stands for. The report does not weigh a flop with how often
    /// the other player takes the line on it.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Library::range_view`].
    pub fn report(&self, line: &[Action]) -> Result<Reported, StudyError> {
        let mut report: Option<Report> = None;
        for (flop, stands_for) in self.flops() {
            let view = match self.range_view(flop, line)? {
                Viewed::Covered(view) => view,
                Viewed::NotCovered(reason) => return Ok(Reported::NotCovered(reason)),
            };
            let count = f64::from(stands_for);
            let mut totals = Totals::new(view.actions().len());
            for row in view.hands() {
                let weight = count * row.weight();
                totals.weight += weight;
                for ((taken, frequency), value) in totals
                    .taken
                    .iter_mut()
                    .zip(row.frequencies())
                    .zip(row.values())
                {
                    *taken += weight * frequency;
                    totals.value += weight * frequency * value;
                }
            }
            let report = report.get_or_insert_with(|| Report {
                node: view.node(),
                player: view.player(),
                pot: view.pot(),
                actions: view.actions().to_vec(),
                flops: Vec::new(),
            });
            report.flops.push(FlopLine {
                flop,
                stands_for,
                flop_type: FlopType::of(flop),
                totals,
            });
        }
        // A pack without a flop covers nothing.
        Ok(report.map_or(Reported::NotCovered(NotCovered::Flop), Reported::Covered))
    }
}
