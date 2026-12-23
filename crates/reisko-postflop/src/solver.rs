use reisko_cfr::Discount;
use reisko_tree::{Action, NodeId, NodeKind, Position};

use crate::Subgame;
use crate::hands::{Removal, fold_values, showdown_values};

/// A node of the betting tree in the form the solver walks.
#[derive(Debug, Clone)]
enum Step {
    Decision {
        player: Position,
        children: Vec<NodeId>,
        /// The offset of the node in the regret and strategy arrays.
        offset: usize,
    },
    /// A fold with the payoff of each player.
    Fold([f64; 2]),
    /// A showdown with each player's payoffs for a win, a tie and a loss.
    Showdown([[f64; 3]; 2]),
    /// A chance node. River subgames have none.
    Chance,
}

/// The strategy of one decision node: a probability for every action and
/// every hand of the acting player.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeStrategy {
    player: Position,
    actions: Vec<Action>,
    hands: usize,
    /// Probabilities by action, then by hand.
    probabilities: Vec<f64>,
}

impl NodeStrategy {
    /// Returns the player who acts at the node.
    #[must_use]
    pub const fn player(&self) -> Position {
        self.player
    }

    /// Returns the actions of the node, in the order of the tree.
    #[must_use]
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// Returns the probability of each hand to take the action with the
    /// given index. The hands are in the order of [`Subgame::hands`].
    ///
    /// Returns `None` if the node has no action with this index.
    #[must_use]
    pub fn action(&self, index: usize) -> Option<&[f64]> {
        (index < self.actions.len())
            .then(|| &self.probabilities[index * self.hands..(index + 1) * self.hands])
    }

    /// Returns the probabilities of all actions for the hand with the given
    /// index, in the order of [`NodeStrategy::actions`].
    ///
    /// Returns `None` if the acting player has no hand with this index.
    #[must_use]
    pub fn hand(&self, index: usize) -> Option<Vec<f64>> {
        (index < self.hands).then(|| {
            (0..self.actions.len())
                .map(|action| self.probabilities[action * self.hands + index])
                .collect()
        })
    }
}

/// A solver for heads-up postflop subgames.
///
/// The solver runs Discounted CFR on the betting tree of a [`Subgame`]. It
/// works on vectors with one entry per hand, so each visit of a node updates
/// all hands of a player at once. Folds and showdowns are evaluated with
/// card removal in time linear in the number of hands.
///
/// Each iteration updates the player out of position and then the player in
/// position. The average strategy converges to an equilibrium. Its distance
/// from equilibrium is measured by [`Solver::exploitability`], which uses an
/// exact best response.
///
/// The solver uses no randomness and no clock. The same subgame and settings
/// always give the same result.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_cfr::Discount;
/// use reisko_postflop::{Solver, Subgame};
/// use reisko_tree::{BetSizes, BetTree, Position, Street, TreeConfig};
///
/// let hand = |codes: &str| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
///     let cards = Card::parse_list(codes)?;
///     Ok(([cards[0], cards[1]], 1.0))
/// };
/// // The player out of position holds three kings or queen high. The player
/// // in position holds top pair. The pot is 100 and the bet is 100.
/// let config = TreeConfig::new(Street::River, 100, 100)
///     .with_sizes_for(Street::River, Position::OutOfPosition, BetSizes::new(&[1.0], &[]))
///     .with_sizes_for(Street::River, Position::InPosition, BetSizes::none())
///     .with_all_in(false);
/// let subgame = Subgame::new(
///     &Card::parse_list("Ks 7d 4c 3h 2s")?,
///     &[hand("Kc Kd")?, hand("Qh Jh")?],
///     &[hand("Ah Kh")?],
///     BetTree::build(&config)?,
/// )?;
///
/// let mut solver = Solver::new(subgame, Discount::dcfr());
/// solver.run(2_000);
/// assert!(solver.exploitability() < 0.1);
///
/// // Queen high bluffs half the time, and top pair calls half the time.
/// let root = solver.strategy(0).ok_or("the root is a decision")?;
/// let queen_high = root.hand(1).ok_or("the second hand")?;
/// assert!((queen_high[1] - 0.5).abs() < 0.01);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct Solver {
    subgame: Subgame,
    discount: Discount,
    steps: Vec<Step>,
    /// Accumulated regrets by node, action and hand.
    regrets: Vec<f32>,
    /// Sums of the average strategy by node, action and hand.
    strategy_sums: Vec<f32>,
    iterations: u64,
    /// The number of iterations as a float, for the discount formulas.
    time: f64,
}

impl Solver {
    /// Creates a solver for a subgame. No iteration has run yet, so the
    /// average strategy plays every action with equal probability.
    #[must_use]
    pub fn new(subgame: Subgame, discount: Discount) -> Solver {
        let tree = subgame.tree();
        let mut steps = Vec::with_capacity(tree.len());
        let mut total = 0;
        for (id, node) in tree.nodes().iter().enumerate() {
            steps.push(match node.kind() {
                NodeKind::Decision {
                    player, children, ..
                } => {
                    let offset = total;
                    total += children.len() * subgame.hands[player.index()].len();
                    Step::Decision {
                        player: *player,
                        children: children.clone(),
                        offset,
                    }
                }
                NodeKind::Fold { .. } => Step::Fold(tree.payoffs(id, None).unwrap_or([0.0; 2])),
                NodeKind::Showdown => {
                    let payoffs = |winner| tree.payoffs(id, winner).unwrap_or([0.0; 2]);
                    let first = payoffs(Some(Position::OutOfPosition));
                    let second = payoffs(Some(Position::InPosition));
                    let split = payoffs(None);
                    Step::Showdown([
                        [first[0], split[0], second[0]],
                        [second[1], split[1], first[1]],
                    ])
                }
                NodeKind::Chance { .. } => Step::Chance,
            });
        }
        Solver {
            subgame,
            discount,
            steps,
            regrets: vec![0.0; total],
            strategy_sums: vec![0.0; total],
            iterations: 0,
            time: 0.0,
        }
    }

    /// Returns the subgame the solver works on.
    #[must_use]
    pub const fn subgame(&self) -> &Subgame {
        &self.subgame
    }

    /// Returns the number of iterations run so far.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Runs the given number of iterations.
    pub fn run(&mut self, iterations: u64) {
        for _ in 0..iterations {
            self.iterations += 1;
            self.time += 1.0;
            for player in Position::ALL {
                let own = self.subgame.hands[player.index()].weights.clone();
                let other = self.subgame.hands[player.opponent().index()]
                    .weights
                    .clone();
                self.update(0, player, &own, &other);
            }
            let factors = self.discount.factors(self.time);
            for regret in &mut self.regrets {
                let factor = if *regret > 0.0 {
                    factors.positive
                } else {
                    factors.negative
                };
                *regret = narrow(f64::from(*regret) * factor);
            }
            for sum in &mut self.strategy_sums {
                *sum = narrow(f64::from(*sum) * factors.strategy);
            }
        }
    }

    /// Returns the average strategy of a decision node, or `None` if the node
    /// is not a decision.
    ///
    /// A hand that never reached the node plays every action with equal
    /// probability.
    #[must_use]
    pub fn strategy(&self, node: NodeId) -> Option<NodeStrategy> {
        let Step::Decision {
            player,
            children,
            offset,
        } = self.steps.get(node)?
        else {
            return None;
        };
        let NodeKind::Decision { actions, .. } = self.subgame.tree().node(node)?.kind() else {
            return None;
        };
        let hands = self.subgame.hands[player.index()].len();
        let sums = &self.strategy_sums[*offset..*offset + children.len() * hands];
        Some(NodeStrategy {
            player: *player,
            actions: actions.clone(),
            hands,
            probabilities: normalized(sums, children.len(), hands),
        })
    }

    /// Returns the expected result of each player in chips when both follow
    /// the average strategy, the player out of position first.
    ///
    /// The values are relative to the start of the subgame and include the
    /// starting pot, so without rake they sum to the starting pot.
    #[must_use]
    pub fn values(&self) -> [f64; 2] {
        Position::ALL.map(|player| self.evaluate(player, false))
    }

    /// Returns the expected result of each player in chips when that player
    /// switches to a best response against the other player's average
    /// strategy.
    #[must_use]
    pub fn best_response_values(&self) -> [f64; 2] {
        Position::ALL.map(|player| self.evaluate(player, true))
    }

    /// Returns the exploitability of the average strategy in chips.
    ///
    /// It is the mean of what the two players gain by switching to a best
    /// response. It is never negative, and it is zero exactly for an
    /// equilibrium.
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        let values = self.values();
        let best = self.best_response_values();
        f64::midpoint(best[0] - values[0], best[1] - values[1])
    }

    /// Returns the exploitability as a share of the starting pot.
    #[must_use]
    pub fn exploitability_share(&self) -> f64 {
        self.exploitability() / self.subgame.starting_pot()
    }

    /// Returns the expected result in chips of every hand of a player when
    /// both players follow the average strategy, in the order of
    /// [`Subgame::hands`].
    ///
    /// The value of a hand is an average over the other player's hands that
    /// share no card with it, weighted by their range weights. A hand that is
    /// blocked by every hand of the other player has the value 0.
    #[must_use]
    pub fn hand_values(&self, player: Position) -> Vec<f64> {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let values = self.walk(0, player, &other.weights, false);
        let removal = Removal::new(other, &other.weights);
        values
            .iter()
            .enumerate()
            .map(|(index, &value)| {
                let weight = removal.compatible(own, index, &other.weights);
                if weight > 0.0 { value / weight } else { 0.0 }
            })
            .collect()
    }

    /// Returns the value of the game for a player, averaged over both ranges.
    fn evaluate(&self, player: Position, best_response: bool) -> f64 {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let values = self.walk(0, player, &other.weights, best_response);
        let total: f64 = values
            .iter()
            .zip(&own.weights)
            .map(|(value, weight)| value * weight)
            .sum();
        total / self.subgame.normalizer
    }

    /// Returns the value of a terminal node for every hand of a player.
    fn terminal(&self, node: NodeId, player: Position, reach_other: &[f64]) -> Option<Vec<f64>> {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let mut values = vec![0.0; own.len()];
        match &self.steps[node] {
            Step::Fold(payoffs) => {
                fold_values(
                    payoffs[player.index()],
                    own,
                    other,
                    reach_other,
                    &mut values,
                );
            }
            Step::Showdown(payoffs) => {
                showdown_values(
                    payoffs[player.index()],
                    own,
                    other,
                    reach_other,
                    &mut values,
                );
            }
            Step::Chance => {}
            Step::Decision { .. } => return None,
        }
        Some(values)
    }

    /// One CFR update of a player below a node.
    ///
    /// `reach_own` and `reach_other` hold, per hand, the range weight times
    /// the probability that the player's own actions lead to the node.
    /// Returns the counterfactual value of every hand of the player.
    fn update(
        &mut self,
        node: NodeId,
        player: Position,
        reach_own: &[f64],
        reach_other: &[f64],
    ) -> Vec<f64> {
        if let Some(values) = self.terminal(node, player, reach_other) {
            return values;
        }
        let Step::Decision {
            player: acting,
            children,
            offset,
        } = self.steps[node].clone()
        else {
            return Vec::new();
        };
        let hands = self.subgame.hands[acting.index()].len();
        let actions = children.len();
        let strategy = matched(
            &self.regrets[offset..offset + actions * hands],
            actions,
            hands,
        );

        if acting != player {
            // The other player acts: their strategy scales their reach.
            let mut values = vec![0.0; reach_own.len()];
            for (action, &child) in children.iter().enumerate() {
                let probabilities = &strategy[action * hands..(action + 1) * hands];
                let reach: Vec<f64> = reach_other
                    .iter()
                    .zip(probabilities)
                    .map(|(reach, probability)| reach * probability)
                    .collect();
                let below = self.update(child, player, reach_own, &reach);
                for (value, below) in values.iter_mut().zip(below) {
                    *value += below;
                }
            }
            return values;
        }

        let mut values = vec![0.0; hands];
        let mut action_values = Vec::with_capacity(actions);
        for (action, &child) in children.iter().enumerate() {
            let probabilities = &strategy[action * hands..(action + 1) * hands];
            let reach: Vec<f64> = reach_own
                .iter()
                .zip(probabilities)
                .map(|(reach, probability)| reach * probability)
                .collect();
            let below = self.update(child, player, &reach, reach_other);
            for ((value, below), probability) in values.iter_mut().zip(&below).zip(probabilities) {
                *value += below * probability;
            }
            action_values.push(below);
        }
        for (action, below) in action_values.iter().enumerate() {
            let start = offset + action * hands;
            let probabilities = &strategy[action * hands..(action + 1) * hands];
            for hand in 0..hands {
                let regret = &mut self.regrets[start + hand];
                *regret = narrow(f64::from(*regret) + below[hand] - values[hand]);
                let sum = &mut self.strategy_sums[start + hand];
                *sum = narrow(f64::from(*sum) + reach_own[hand] * probabilities[hand]);
            }
        }
        values
    }

    /// Returns the counterfactual value of every hand of a player below a
    /// node when the other player follows the average strategy. The player
    /// follows the average strategy too, or a best response.
    fn walk(
        &self,
        node: NodeId,
        player: Position,
        reach_other: &[f64],
        best_response: bool,
    ) -> Vec<f64> {
        if let Some(values) = self.terminal(node, player, reach_other) {
            return values;
        }
        let Step::Decision {
            player: acting,
            children,
            offset,
        } = &self.steps[node]
        else {
            return Vec::new();
        };
        let hands = self.subgame.hands[acting.index()].len();
        let actions = children.len();
        let strategy = normalized(
            &self.strategy_sums[*offset..*offset + actions * hands],
            actions,
            hands,
        );
        let own_hands = self.subgame.hands[player.index()].len();

        if *acting != player {
            let mut values = vec![0.0; own_hands];
            for (action, &child) in children.iter().enumerate() {
                let probabilities = &strategy[action * hands..(action + 1) * hands];
                let reach: Vec<f64> = reach_other
                    .iter()
                    .zip(probabilities)
                    .map(|(reach, probability)| reach * probability)
                    .collect();
                let below = self.walk(child, player, &reach, best_response);
                for (value, below) in values.iter_mut().zip(below) {
                    *value += below;
                }
            }
            return values;
        }

        let mut values = vec![
            if best_response {
                f64::NEG_INFINITY
            } else {
                0.0
            };
            hands
        ];
        for (action, &child) in children.iter().enumerate() {
            let below = self.walk(child, player, reach_other, best_response);
            let probabilities = &strategy[action * hands..(action + 1) * hands];
            for ((value, below), probability) in values.iter_mut().zip(below).zip(probabilities) {
                if best_response {
                    // A hand is an information set of its own, so the best
                    // response picks the best action hand by hand.
                    *value = value.max(below);
                } else {
                    *value += below * probability;
                }
            }
        }
        values
    }
}

/// Stores a value as a 32-bit float.
#[expect(
    clippy::cast_possible_truncation,
    reason = "regrets and strategy sums are stored with 32 bits to halve the memory"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// Returns the current strategy from accumulated regrets, by action and then
/// by hand: each action in proportion to its positive regret, or all actions
/// equally if no regret is positive.
fn matched(regrets: &[f32], actions: usize, hands: usize) -> Vec<f64> {
    proportional(regrets, actions, hands, |regret| f64::from(regret).max(0.0))
}

/// Returns the average strategy from strategy sums, by action and then by
/// hand.
fn normalized(sums: &[f32], actions: usize, hands: usize) -> Vec<f64> {
    proportional(sums, actions, hands, f64::from)
}

fn proportional(
    stored: &[f32],
    actions: usize,
    hands: usize,
    weight: impl Fn(f32) -> f64,
) -> Vec<f64> {
    let mut uniform = 0.0;
    for _ in 0..actions {
        uniform += 1.0;
    }
    let uniform = 1.0 / uniform;
    let mut strategy = vec![0.0; actions * hands];
    for hand in 0..hands {
        let total: f64 = (0..actions)
            .map(|action| weight(stored[action * hands + hand]))
            .sum();
        for action in 0..actions {
            let index = action * hands + hand;
            strategy[index] = if total > 0.0 {
                weight(stored[index]) / total
            } else {
                uniform
            };
        }
    }
    strategy
}
