use std::cmp::Ordering;

use reisko_cards::{Card, SuitPermutation};
use reisko_postflop::{PostflopError, Subgame};
use reisko_tree::{Action, NodeId, NodeKind};

use crate::canonical::{compare_listed, renamed_hand};

/// A strategy that a player is declared to follow at one decision of the
/// turn or the river: a node lock.
///
/// [`Library::solve_turn_locked`] fixes the decision to this strategy and
/// solves the rest of the turn and the river around it. An application
/// uses this to study play against a player who is known, or assumed, to
/// play in a certain way: one who never folds to a bet on the turn, or
/// one who bets the river with strong hands only.
///
/// The decision is named by its line, in the sizes of the tree: the
/// actions since the start of the turn, and for a decision of the river
/// the river card and the actions since the start of the river. A lock on
/// the river holds for that river card only. Of two locks for the same
/// decision, the later one in the list counts.
///
/// The river card and the listed hands are the actual cards, like the flop
/// and the turn card of the solve. The solve renames them together with
/// its board. See the section on the order of the suits of
/// [`TurnSolve`](crate::TurnSolve).
///
/// # Examples
///
/// ```
/// use reisko_study::Lock;
/// use reisko_tree::Action;
///
/// // The player who faces a bet of 50 on the turn folds 40 percent of the
/// // time and calls otherwise, with every hand. The frequencies are in
/// // the order of the actions of the decision.
/// let lock = Lock::spread(&[Action::Bet(50)], &[0.4, 0.6]);
/// assert_eq!(lock.turn_line(), [Action::Bet(50)]);
/// assert_eq!(lock.river(), None);
/// ```
///
/// [`Library::solve_turn_locked`]: crate::Library::solve_turn_locked
#[derive(Debug, Clone, PartialEq)]
pub struct Lock {
    turn_line: Vec<Action>,
    river: Option<Card>,
    river_line: Vec<Action>,
    hands: Vec<([Card; 2], Vec<f64>)>,
    others: Vec<f64>,
}

impl Lock {
    /// Creates a lock that spreads the same frequencies over the range:
    /// every hand takes each action of the decision with the given
    /// frequency.
    ///
    /// `turn_line` holds the actions since the start of the turn that lead
    /// to the decision. `frequencies` holds one number per action of the
    /// decision, in the order of the actions. They sum to one.
    #[must_use]
    pub fn spread(turn_line: &[Action], frequencies: &[f64]) -> Lock {
        Lock::exact(turn_line, &[], frequencies)
    }

    /// Creates a lock that states the frequencies of single hands.
    ///
    /// `hands` holds hands with their frequencies, one number per action
    /// of the decision. `others` holds the frequencies of every hand that
    /// is not listed. A listed hand that the player cannot hold at the
    /// decision is ignored: the stored strategy may never bring it there.
    /// A hand that is listed twice has the frequencies of its last entry.
    /// Every entry needs one number per action, also an entry that is
    /// ignored.
    #[must_use]
    pub fn exact(turn_line: &[Action], hands: &[([Card; 2], Vec<f64>)], others: &[f64]) -> Lock {
        Lock {
            turn_line: turn_line.to_vec(),
            river: None,
            river_line: Vec::new(),
            hands: hands.to_vec(),
            others: others.to_vec(),
        }
    }

    /// Moves the lock to a decision of the river: the line of the turn
    /// leads to the river, `river` is the river card, and `river_line`
    /// holds the actions since the start of the river.
    #[must_use]
    pub fn on_river(mut self, river: Card, river_line: &[Action]) -> Lock {
        self.river = Some(river);
        self.river_line = river_line.to_vec();
        self
    }

    /// Returns the actions since the start of the turn.
    #[must_use]
    pub fn turn_line(&self) -> &[Action] {
        &self.turn_line
    }

    /// Returns the river card, if the decision is on the river.
    #[must_use]
    pub const fn river(&self) -> Option<Card> {
        self.river
    }

    /// Returns the actions since the start of the river.
    #[must_use]
    pub fn river_line(&self) -> &[Action] {
        &self.river_line
    }

    /// Returns the hands that have frequencies of their own.
    #[must_use]
    pub fn hands(&self) -> &[([Card; 2], Vec<f64>)] {
        &self.hands
    }

    /// Returns the frequencies of the hands that are not listed.
    #[must_use]
    pub fn others(&self) -> &[f64] {
        &self.others
    }

    /// Returns the lock with the suits of its river card and of its listed
    /// hands renamed. Each hand has its higher card first, and the hands
    /// are in ascending order. Entries for the same hand keep their order,
    /// because the last one counts.
    pub(crate) fn renamed(&self, permutation: SuitPermutation) -> Lock {
        let mut hands: Vec<([Card; 2], Vec<f64>)> = self
            .hands
            .iter()
            .map(|(hand, own)| (renamed_hand(permutation, *hand), own.clone()))
            .collect();
        // The sort is stable.
        hands.sort_by_key(|(hand, _)| *hand);
        Lock {
            turn_line: self.turn_line.clone(),
            river: self.river.map(|card| permutation.apply(card)),
            river_line: self.river_line.clone(),
            hands,
            others: self.others.clone(),
        }
    }

    /// Compares two renamings of one lock, as [`Lock::renamed`] returns
    /// them: by the river card, and then by the listed hands with their
    /// frequencies. The lines and the frequencies of the other hands have
    /// no cards, so they are the same in both.
    pub(crate) fn compare(&self, other: &Lock) -> Ordering {
        self.river.cmp(&other.river).then_with(|| {
            compare_listed(&self.hands, &other.hands, |own, their| {
                own.iter()
                    .zip(their)
                    .map(|(own, their)| own.total_cmp(their))
                    .find(|order| order.is_ne())
                    .unwrap_or_else(|| own.len().cmp(&their.len()))
            })
        })
    }

    /// Returns the strategy of the lock for the solver: a probability for
    /// every action and every hand of the player at the node, by action
    /// and then by hand.
    pub(crate) fn strategy(
        &self,
        subgame: &Subgame,
        node: NodeId,
        dealt: &[Card],
    ) -> Result<Vec<f64>, PostflopError> {
        let Some(NodeKind::Decision {
            player, actions, ..
        }) = subgame.tree().node(node).map(reisko_tree::Node::kind)
        else {
            return Err(PostflopError::NoSuchDecision);
        };
        let count = actions.len();
        // A list of another length is refused here. The solver would read
        // a longer one as far as it needs and not notice.
        if self.others.len() != count || self.hands.iter().any(|(_, own)| own.len() != count) {
            return Err(PostflopError::InvalidStrategy);
        }
        let held = subgame.hands(*player);
        let mut strategy = vec![0.0; count * held.len()];
        for (index, hand) in held.iter().enumerate() {
            let same = |listed: &[Card; 2]| {
                (listed[0] == hand[0] && listed[1] == hand[1])
                    || (listed[0] == hand[1] && listed[1] == hand[0])
            };
            // A hand with the river card cannot be held at the decision.
            // An entry for it is ignored like one for a hand outside the
            // range.
            let can_hold = !hand.iter().any(|card| dealt.contains(card));
            let frequencies = self
                .hands
                .iter()
                .rev()
                .find(|(listed, _)| can_hold && same(listed))
                .map_or(&self.others, |(_, own)| own);
            for (action, frequency) in frequencies.iter().enumerate() {
                strategy[action * held.len() + index] = *frequency;
            }
        }
        Ok(strategy)
    }
}
