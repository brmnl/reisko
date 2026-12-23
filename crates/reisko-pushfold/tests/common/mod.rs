//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

/// A deliberately simple reference for ICM used as a test oracle.
///
/// It is slow, because it lists every finishing order, and it shares no code
/// with the function under test.
pub(crate) mod naive {
    /// Returns the ICM equity of each player by listing every finishing
    /// order with its probability.
    pub(crate) fn icm(stacks: &[f64], payouts: &[f64]) -> Vec<f64> {
        let mut equities = vec![0.0; stacks.len()];
        let mut order = Vec::new();
        visit(stacks, payouts, &mut order, 1.0, &mut equities);
        equities
    }

    /// Extends the finishing order `order`, which has the given probability,
    /// by every player that is left. A complete order pays each player.
    fn visit(
        stacks: &[f64],
        payouts: &[f64],
        order: &mut Vec<usize>,
        probability: f64,
        equities: &mut [f64],
    ) {
        let waiting: Vec<usize> = (0..stacks.len())
            .filter(|player| !order.contains(player))
            .collect();
        if waiting.is_empty() {
            for (place, &player) in order.iter().enumerate() {
                equities[player] += probability * payouts.get(place).copied().unwrap_or(0.0);
            }
            return;
        }
        let total: f64 = waiting.iter().map(|&player| stacks[player]).sum();
        let count = f64::from(u8::try_from(waiting.len()).unwrap_or(u8::MAX));
        for &player in &waiting {
            // Players without chips are equally likely to take the next
            // place once no player with chips is left.
            let chance = if total > 0.0 {
                stacks[player] / total
            } else {
                1.0 / count
            };
            if chance > 0.0 {
                order.push(player);
                visit(stacks, payouts, order, probability * chance, equities);
                order.pop();
            }
        }
    }
}

/// The heads-up push/fold game written out for the generic CFR engine.
pub(crate) mod explicit {
    use reisko_cfr::{Game, Player, StateKind};
    use reisko_pushfold::hand_pairs;
    use reisko_ranges::HandClass;

    /// The number of ordered pairs of hands without a shared card.
    const DEALS: f64 = 1_624_350.0;

    /// The actions of both players, in the order of the generic game.
    pub(crate) const FOLD: usize = 0;
    pub(crate) const ACT: usize = 1;

    /// A heads-up push/fold game as a game tree with one state per pair of
    /// hand classes and action.
    ///
    /// Chance deals a pair of classes. The first player folds or moves
    /// all-in, and after an all-in the second player folds or calls. A
    /// player's information set is their class. The generic engine walks
    /// every pair of classes separately and shares no code with the solver
    /// under test.
    ///
    /// The utilities are those of the first player, and the second player
    /// gets the negative. The showdown is one terminal state with the
    /// expected utility over all boards.
    pub(crate) struct Explicit {
        classes: Vec<HandClass>,
        fold: f64,
        steal: f64,
        /// The utility of a showdown for each pair of class indices.
        showdown: Vec<f64>,
    }

    /// Where a hand stands after the deal.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Phase {
        FirstToAct,
        FirstFolded,
        SecondToAct,
        SecondFolded,
        Called,
    }

    impl Explicit {
        /// Builds the game from the utility of the first player when the
        /// first player folds, when the second player folds to an all-in,
        /// and at a showdown between two classes.
        pub(crate) fn new(
            fold: f64,
            steal: f64,
            showdown: impl Fn(HandClass, HandClass) -> f64,
        ) -> Explicit {
            let classes = HandClass::all();
            let showdown = classes
                .iter()
                .flat_map(|&hand| classes.iter().map(move |&opponent| (hand, opponent)))
                .map(|(hand, opponent)| showdown(hand, opponent))
                .collect();
            Explicit {
                classes,
                fold,
                steal,
                showdown,
            }
        }

        /// Returns the key of the first player's information set.
        pub(crate) fn all_in_key(class: HandClass) -> String {
            format!("all-in:{class}")
        }

        /// Returns the key of the second player's information set.
        pub(crate) fn call_key(class: HandClass) -> String {
            format!("call:{class}")
        }
    }

    impl Game for Explicit {
        /// The index of the deal, if the hands are dealt, and the phase.
        type State = (Option<usize>, Phase);

        fn initial_state(&self) -> Self::State {
            (None, Phase::FirstToAct)
        }

        fn kind(&self, state: &Self::State) -> StateKind {
            let count = self.classes.len();
            let &(Some(deal), phase) = state else {
                return StateKind::Chance {
                    probabilities: self
                        .classes
                        .iter()
                        .flat_map(|&hand| {
                            self.classes
                                .iter()
                                .map(move |&opponent| f64::from(hand_pairs(hand, opponent)) / DEALS)
                        })
                        .collect(),
                };
            };
            match phase {
                Phase::FirstToAct => StateKind::Decision {
                    player: Player::First,
                    actions: 2,
                    info_set: Explicit::all_in_key(self.classes[deal / count]),
                },
                Phase::SecondToAct => StateKind::Decision {
                    player: Player::Second,
                    actions: 2,
                    info_set: Explicit::call_key(self.classes[deal % count]),
                },
                Phase::FirstFolded => StateKind::Terminal { utility: self.fold },
                Phase::SecondFolded => StateKind::Terminal {
                    utility: self.steal,
                },
                Phase::Called => StateKind::Terminal {
                    utility: self.showdown[deal],
                },
            }
        }

        fn next_state(&self, state: &Self::State, index: usize) -> Self::State {
            let &(Some(deal), phase) = state else {
                return (Some(index), Phase::FirstToAct);
            };
            let next = match (phase, index) {
                (Phase::FirstToAct, FOLD) => Phase::FirstFolded,
                (Phase::FirstToAct, _) => Phase::SecondToAct,
                (Phase::SecondToAct, FOLD) => Phase::SecondFolded,
                (Phase::SecondToAct, _) => Phase::Called,
                (other, _) => other,
            };
            (Some(deal), next)
        }
    }
}
