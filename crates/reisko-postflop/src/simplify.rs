use reisko_cards::Card;
use reisko_tree::{Action, NodeId, NodeKind};

use crate::solver::{Step, narrow};
use crate::store::{Rounding, Store};
use crate::{NodeStrategy, Solver, Subgame};

/// A way to make a strategy easier to learn. See [`Solver::simplify`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Simplification {
    /// One bet or raise size per decision.
    ///
    /// At every decision on every board the player keeps the size that the
    /// range uses most, an all-in included. Every hand moves the
    /// probability of the other sizes to this size. Folds, checks and calls
    /// keep their probabilities.
    OneSize,
    /// Pure actions: no mixed frequencies.
    ///
    /// Every hand takes its most likely action with probability 1. Of two
    /// actions with the same probability the first one in the order of the
    /// tree is taken.
    Pure,
    /// Both: one size per decision first, then pure actions.
    OneSizeAndPure,
}

impl Simplification {
    const fn one_size(self) -> bool {
        matches!(
            self,
            Simplification::OneSize | Simplification::OneSizeAndPure
        )
    }

    const fn pure(self) -> bool {
        matches!(self, Simplification::Pure | Simplification::OneSizeAndPure)
    }
}

/// A simplified version of the average strategy of a solver, with its
/// accuracy loss against the full solution. See [`Solver::simplify`].
///
/// # Accuracy loss
///
/// A simplified strategy is easier to exploit than the full one. The
/// accuracy loss is the exploitability of the simplified strategy less the
/// exploitability of the full strategy, both measured with an exact best
/// response. It states how many chips per hand the simplification costs
/// against an opponent who plays perfectly against it.
///
/// The loss is usually positive. It can be slightly negative when the full
/// strategy is far from an equilibrium.
#[derive(Debug, Clone)]
pub struct SimplifiedStrategy {
    simplification: Simplification,
    /// A copy of the solver that holds the simplified strategy as its
    /// average strategy, without regrets.
    solver: Solver,
    values: [f64; 2],
    best_response_values: [f64; 2],
    full_exploitability: f64,
}

impl SimplifiedStrategy {
    /// Returns how the strategy was simplified.
    #[must_use]
    pub const fn simplification(&self) -> Simplification {
        self.simplification
    }

    /// Returns the subgame of the strategy.
    #[must_use]
    pub const fn subgame(&self) -> &Subgame {
        self.solver.subgame()
    }

    /// Returns the simplified strategy of a decision node on the starting
    /// street. See [`Solver::strategy`].
    #[must_use]
    pub fn strategy(&self, node: NodeId) -> Option<NodeStrategy> {
        self.solver.strategy(node)
    }

    /// Returns the simplified strategy of a decision node on a given board.
    /// See [`Solver::strategy_at`].
    #[must_use]
    pub fn strategy_at(&self, node: NodeId, dealt: &[Card]) -> Option<NodeStrategy> {
        self.solver.strategy_at(node, dealt)
    }

    /// Returns the expected result of each player in chips when both follow
    /// the simplified strategy, the player out of position first.
    #[must_use]
    pub const fn values(&self) -> [f64; 2] {
        self.values
    }

    /// Returns the expected result of each player in chips when that player
    /// switches to a best response against the other player's simplified
    /// strategy.
    #[must_use]
    pub const fn best_response_values(&self) -> [f64; 2] {
        self.best_response_values
    }

    /// Returns what each player gains in chips by switching to a best
    /// response against the other player's simplified strategy.
    #[must_use]
    pub fn gains(&self) -> [f64; 2] {
        [
            self.best_response_values[0] - self.values[0],
            self.best_response_values[1] - self.values[1],
        ]
    }

    /// Returns the exploitability of the simplified strategy in chips: the
    /// mean of the two [`SimplifiedStrategy::gains`].
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        let gains = self.gains();
        f64::midpoint(gains[0], gains[1])
    }

    /// Returns the exploitability of the simplified strategy as a share of
    /// the starting pot.
    #[must_use]
    pub fn exploitability_share(&self) -> f64 {
        self.exploitability() / self.subgame().starting_pot()
    }

    /// Returns the exploitability of the full strategy in chips, at the
    /// time of the simplification.
    #[must_use]
    pub const fn full_exploitability(&self) -> f64 {
        self.full_exploitability
    }

    /// Returns the accuracy loss in chips: the exploitability of the
    /// simplified strategy less that of the full strategy.
    #[must_use]
    pub fn accuracy_loss(&self) -> f64 {
        self.exploitability() - self.full_exploitability
    }

    /// Returns the accuracy loss as a share of the starting pot.
    #[must_use]
    pub fn accuracy_loss_share(&self) -> f64 {
        self.accuracy_loss() / self.subgame().starting_pot()
    }
}

impl Solver {
    /// Returns a simplified version of the average strategy.
    ///
    /// The solver itself is not changed and can go on running. The result
    /// holds its own copy of the strategy, which needs half the memory of
    /// the solver, and reports its accuracy loss against the full strategy
    /// as it is now. Two best responses are computed for that, which costs
    /// about as much as four iterations.
    ///
    /// A hand that never reached a decision plays every action with equal
    /// probability in the full strategy. It is simplified like any other
    /// hand, except that with pure actions it takes the first action.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_cards::Card;
    /// use reisko_cfr::Discount;
    /// use reisko_postflop::{Simplification, Solver, Subgame};
    /// use reisko_tree::{BetTree, Street, TreeConfig};
    ///
    /// let hand = |codes: &str| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
    ///     let cards = Card::parse_list(codes)?;
    ///     Ok(([cards[0], cards[1]], 1.0))
    /// };
    /// let subgame = Subgame::new(
    ///     &Card::parse_list("Ks 7d 4c 3h 2s")?,
    ///     &[hand("Kc Kd")?, hand("Ah Qh")?, hand("Qh Jh")?],
    ///     &[hand("Ad Kh")?, hand("7h 7c")?, hand("9h 8h")?],
    ///     BetTree::build(&TreeConfig::new(Street::River, 100, 200))?,
    /// )?;
    /// let mut solver = Solver::new(subgame, Discount::dcfr());
    /// solver.run(300);
    ///
    /// let pure = solver.simplify(Simplification::Pure);
    /// // Every hand takes one action.
    /// let root = pure.strategy(0).ok_or("the root is a decision")?;
    /// let first = root.hand(0).ok_or("the first hand")?;
    /// assert!(first.iter().all(|&probability| probability == 0.0 || probability == 1.0));
    /// // The loss is the difference between the two exploitabilities.
    /// let loss = pure.exploitability() - solver.exploitability();
    /// assert!((pure.accuracy_loss() - loss).abs() < 1e-9);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn simplify(&self, simplification: Simplification) -> SimplifiedStrategy {
        let mut solver = self.clone();
        // The copy is only read, so it needs no regrets.
        for store in std::iter::once(&mut solver.root).chain(&mut solver.branches) {
            store.regrets = store.regrets.none();
        }
        let plan = self.plan();
        let tree = self.subgame.tree();
        for (node, step) in self.steps.iter().enumerate() {
            let Step::Decision {
                player,
                children,
                offset,
            } = step
            else {
                continue;
            };
            let Some(tree_node) = tree.node(node) else {
                continue;
            };
            let NodeKind::Decision { actions, .. } = tree_node.kind() else {
                continue;
            };
            let street = tree_node.street();
            let depth = self.subgame.depth_of(street);
            let hands = self.subgame.hands[player.index()].len();
            for (index, context) in self.subgame.contexts.iter().enumerate() {
                if context.dealt.count_ones() as usize != depth {
                    continue;
                }
                // A locked decision is a strategy that the player is known
                // to follow. It is not the solver's to simplify.
                if self.is_locked_at(node, index) {
                    continue;
                }
                let store: Option<&mut Store> = match context.branch {
                    Some(branch) => solver.branches.get_mut(branch),
                    None => Some(&mut solver.root),
                };
                let range = plan.range(*offset, index, children.len(), hands);
                if let Some(store) = store {
                    let rounding = Rounding {
                        salt: 0,
                        hands,
                        alike: context
                            .lowest
                            .as_ref()
                            .map(|lowest| lowest[player.index()].as_slice()),
                    };
                    store.sums.modify(&range, rounding, |sums| {
                        simplify_node(sums, actions, hands, simplification);
                    });
                }
            }
        }
        let (values, best_response_values) = solver.outcomes();
        SimplifiedStrategy {
            simplification,
            solver,
            values,
            best_response_values,
            full_exploitability: self.exploitability(),
        }
    }
}

/// Simplifies the strategy sums of one decision on one board. The sums are
/// stored by action, then by hand.
fn simplify_node(
    sums: &mut [f32],
    actions: &[Action],
    hands: usize,
    simplification: Simplification,
) {
    // The size that the range uses most. The sums weight every hand by how
    // often it reaches the decision. The first size wins a tie.
    let sizes: Vec<usize> = (0..actions.len())
        .filter(|&action| actions[action].is_aggressive())
        .collect();
    let mut kept = None;
    let mut most = f64::NEG_INFINITY;
    for &size in &sizes {
        let total: f64 = sums[size * hands..(size + 1) * hands]
            .iter()
            .map(|&sum| f64::from(sum))
            .sum();
        if total > most {
            most = total;
            kept = Some(size);
        }
    }
    for hand in 0..hands {
        let reached = (0..actions.len()).any(|action| sums[action * hands + hand] > 0.0);
        if !reached {
            // The hand never reached the decision, so the full strategy
            // plays every action with equal probability.
            for action in 0..actions.len() {
                sums[action * hands + hand] = 1.0;
            }
        }
        if let (true, Some(kept)) = (simplification.one_size(), kept) {
            for &size in &sizes {
                if size != kept {
                    let moved =
                        f64::from(sums[kept * hands + hand]) + f64::from(sums[size * hands + hand]);
                    sums[kept * hands + hand] = narrow(moved);
                    sums[size * hands + hand] = 0.0;
                }
            }
        }
        if simplification.pure() {
            // A hand that never reached the decision takes the first action.
            let mut best = 0;
            for action in 1..actions.len() {
                if reached && sums[action * hands + hand] > sums[best * hands + hand] {
                    best = action;
                }
            }
            for action in 0..actions.len() {
                sums[action * hands + hand] = if action == best { 1.0 } else { 0.0 };
            }
        }
    }
}
