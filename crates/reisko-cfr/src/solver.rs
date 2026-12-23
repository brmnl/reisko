use std::sync::Arc;

use crate::tree::Node;
use crate::{Discount, GameTree, Player, Strategy};

/// The outcome of [`Solver::run_until`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveReport {
    iterations: u64,
    exploitability: f64,
    converged: bool,
}

impl SolveReport {
    /// Returns the total number of iterations the solver has run.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Returns the exploitability of the average strategy at the end.
    #[must_use]
    pub const fn exploitability(&self) -> f64 {
        self.exploitability
    }

    /// Returns `true` if the target exploitability was reached.
    #[must_use]
    pub const fn converged(&self) -> bool {
        self.converged
    }
}

/// Counterfactual regret minimization for a [`GameTree`].
///
/// Each iteration updates the first player and then the second player. An
/// update walks the whole tree, adds the counterfactual regret of every
/// action to the accumulated regrets, and adds the current strategy to the
/// sums of the average strategy. The current strategy plays each action in
/// proportion to its positive accumulated regret. After each iteration the
/// accumulated values are discounted as the [`Discount`] says.
///
/// The average strategy converges to a Nash equilibrium. The solver uses no
/// randomness, so the same game and settings always give the same result.
///
/// # Examples
///
/// ```
/// use reisko_cfr::games::KuhnPoker;
/// use reisko_cfr::{Discount, GameTree, Limits, Solver};
///
/// let tree = GameTree::build(&KuhnPoker, Limits::new())?;
/// let mut solver = Solver::new(tree, Discount::dcfr());
/// solver.run(1_000);
///
/// // The first player loses 1/18 of a chip per hand at equilibrium.
/// assert!((solver.value() + 1.0 / 18.0).abs() < 1e-3);
/// assert!(solver.exploitability() < 1e-3);
/// # Ok::<(), reisko_cfr::CfrError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Solver {
    tree: GameTree,
    discount: Discount,
    /// Accumulated regrets, one per action.
    regrets: Vec<f64>,
    /// Sums of the average strategy, one per action.
    strategy_sums: Vec<f64>,
    /// The current strategy, one probability per action.
    current: Vec<f64>,
    iterations: u64,
    /// The number of iterations as a float, for the discount formulas.
    time: f64,
    // Scratch space with one entry per state.
    reach_own: Vec<f64>,
    reach_other: Vec<f64>,
    values: Vec<f64>,
}

impl Solver {
    /// Creates a solver for a tree. No iteration has run yet, so the average
    /// strategy is uniform.
    #[must_use]
    pub fn new(tree: GameTree, discount: Discount) -> Solver {
        let actions = tree.layout.total_actions();
        let nodes = tree.nodes.len();
        let mut solver = Solver {
            tree,
            discount,
            regrets: vec![0.0; actions],
            strategy_sums: vec![0.0; actions],
            current: vec![0.0; actions],
            iterations: 0,
            time: 0.0,
            reach_own: vec![0.0; nodes],
            reach_other: vec![0.0; nodes],
            values: vec![0.0; nodes],
        };
        solver.match_regrets();
        solver
    }

    /// Returns the tree the solver works on.
    #[must_use]
    pub fn tree(&self) -> &GameTree {
        &self.tree
    }

    /// Returns the discounting scheme.
    #[must_use]
    pub fn discount(&self) -> Discount {
        self.discount
    }

    /// Returns the number of iterations run so far.
    #[must_use]
    pub fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Runs the given number of iterations.
    pub fn run(&mut self, iterations: u64) {
        for _ in 0..iterations {
            self.iterations += 1;
            self.time += 1.0;
            for player in Player::ALL {
                self.match_regrets();
                self.update(player);
            }
            self.apply_discount();
        }
        self.match_regrets();
    }

    /// Runs until the exploitability of the average strategy is at most
    /// `target` or the solver has run `max_iterations` in total.
    ///
    /// The exploitability is computed after every `check_every` iterations.
    /// A value of 0 is treated as 1.
    pub fn run_until(&mut self, target: f64, max_iterations: u64, check_every: u64) -> SolveReport {
        let step = check_every.max(1);
        loop {
            let exploitability = self.exploitability();
            let converged = exploitability <= target;
            if converged || self.iterations >= max_iterations {
                return SolveReport {
                    iterations: self.iterations,
                    exploitability,
                    converged,
                };
            }
            self.run(step.min(max_iterations - self.iterations));
        }
    }

    /// Returns the average strategy, which converges to an equilibrium.
    ///
    /// An information set that was never reached plays every action with
    /// equal probability.
    #[must_use]
    pub fn average_strategy(&self) -> Strategy {
        Strategy::from_weights(Arc::clone(&self.tree.layout), &self.strategy_sums)
    }

    /// Returns the strategy of the latest iteration.
    #[must_use]
    pub fn current_strategy(&self) -> Strategy {
        Strategy::from_weights(Arc::clone(&self.tree.layout), &self.current)
    }

    /// Returns the exploitability of the average strategy. See
    /// [`GameTree::exploitability`].
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        self.tree.exploitability_unchecked(&self.average_strategy())
    }

    /// Returns the expected utility of the first player when both players
    /// follow the average strategy.
    #[must_use]
    pub fn value(&self) -> f64 {
        self.tree.value_unchecked(&self.average_strategy())
    }

    /// Sets the current strategy of every information set from its
    /// accumulated regrets: each action is played in proportion to its
    /// positive regret, or all actions equally if no regret is positive.
    fn match_regrets(&mut self) {
        let layout = Arc::clone(&self.tree.layout);
        for info_set in 0..layout.keys.len() {
            let range = layout.range(info_set);
            let regrets = &self.regrets[range.clone()];
            let current = &mut self.current[range];
            let positive: f64 = regrets.iter().map(|regret| regret.max(0.0)).sum();
            if positive > 0.0 {
                for (probability, regret) in current.iter_mut().zip(regrets) {
                    *probability = regret.max(0.0) / positive;
                }
            } else {
                let mut count = 0.0;
                for _ in current.iter() {
                    count += 1.0;
                }
                for probability in current.iter_mut() {
                    *probability = 1.0 / count;
                }
            }
        }
    }

    /// Updates the regrets and the strategy sums of one player with the
    /// current strategy.
    fn update(&mut self, player: Player) {
        let tree = &self.tree;
        let layout = &tree.layout;

        // Forward pass: the probability that the player's own actions lead to
        // each state, and the probability that chance and the other player
        // do.
        if let (Some(own), Some(other)) = (self.reach_own.first_mut(), self.reach_other.first_mut())
        {
            *own = 1.0;
            *other = 1.0;
        }
        for index in 0..tree.nodes.len() {
            let (own, other) = (self.reach_own[index], self.reach_other[index]);
            match tree.nodes[index] {
                Node::Terminal { .. } => {}
                Node::Chance { first_child, count } => {
                    for offset in first_child..first_child + count {
                        let child = tree.children[offset];
                        self.reach_own[child] = own;
                        self.reach_other[child] = other * tree.probabilities[offset];
                    }
                }
                Node::Decision {
                    info_set,
                    first_child,
                } => {
                    let acting = tree.info_sets[info_set].player == player;
                    for (action, &probability) in
                        self.current[layout.range(info_set)].iter().enumerate()
                    {
                        let child = tree.children[first_child + action];
                        if acting {
                            self.reach_own[child] = own * probability;
                            self.reach_other[child] = other;
                        } else {
                            self.reach_own[child] = own;
                            self.reach_other[child] = other * probability;
                        }
                    }
                }
            }
        }

        // Backward pass: the value of each state for the player under the
        // current strategy.
        for index in (0..tree.nodes.len()).rev() {
            self.values[index] = match tree.nodes[index] {
                Node::Terminal { utility } => match player {
                    Player::First => utility,
                    Player::Second => -utility,
                },
                Node::Chance { first_child, count } => (first_child..first_child + count)
                    .map(|offset| tree.probabilities[offset] * self.values[tree.children[offset]])
                    .sum(),
                Node::Decision {
                    info_set,
                    first_child,
                } => self.current[layout.range(info_set)]
                    .iter()
                    .enumerate()
                    .map(|(action, &probability)| {
                        probability * self.values[tree.children[first_child + action]]
                    })
                    .sum(),
            };
        }

        // Regrets and strategy sums of the player's information sets.
        for (index, info_set) in tree.info_sets.iter().enumerate() {
            if info_set.player != player {
                continue;
            }
            let range = layout.range(index);
            for &node in &info_set.nodes {
                let Node::Decision { first_child, .. } = tree.nodes[node] else {
                    continue;
                };
                let weight = self.reach_other[node];
                let node_value = self.values[node];
                for (action, regret) in self.regrets[range.clone()].iter_mut().enumerate() {
                    let action_value = self.values[tree.children[first_child + action]];
                    *regret += weight * (action_value - node_value);
                }
            }
            // The player's own reach is the same for every state of the
            // information set, because the game has perfect recall.
            let own = info_set
                .nodes
                .first()
                .map_or(0.0, |&node| self.reach_own[node]);
            for (sum, &probability) in self.strategy_sums[range.clone()]
                .iter_mut()
                .zip(&self.current[range])
            {
                *sum += own * probability;
            }
        }
    }

    /// Discounts the accumulated regrets and strategy sums after an
    /// iteration.
    fn apply_discount(&mut self) {
        let factors = self.discount.factors(self.time);
        for regret in &mut self.regrets {
            *regret *= if *regret > 0.0 {
                factors.positive
            } else {
                factors.negative
            };
        }
        for sum in &mut self.strategy_sums {
            *sum *= factors.strategy;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;
    use crate::games::KuhnPoker;

    fn solver(discount: Discount) -> Solver {
        Solver::new(
            GameTree::build(&KuhnPoker, Limits::new()).unwrap(),
            discount,
        )
    }

    #[test]
    fn a_new_solver_plays_uniformly() {
        let solver = solver(Discount::dcfr());
        assert_eq!(solver.iterations(), 0);
        assert_eq!(solver.average_strategy(), solver.tree().uniform_strategy());
        assert_eq!(solver.current_strategy(), solver.tree().uniform_strategy());
        assert_eq!(solver.discount(), Discount::dcfr());
    }

    #[test]
    fn strategies_sum_to_one_after_every_iteration() {
        let mut solver = solver(Discount::dcfr());
        for _ in 0..50 {
            solver.run(1);
            for strategy in [solver.average_strategy(), solver.current_strategy()] {
                for (key, probabilities) in strategy.iter() {
                    let sum: f64 = probabilities.iter().sum();
                    assert!((sum - 1.0).abs() < 1e-12, "{key}");
                    assert!(probabilities.iter().all(|&p| (0.0..=1.0).contains(&p)));
                }
            }
        }
        assert_eq!(solver.iterations(), 50);
    }

    #[test]
    fn runs_are_reproducible_and_can_be_split() {
        let mut once = solver(Discount::dcfr());
        once.run(200);
        let mut split = solver(Discount::dcfr());
        split.run(120);
        split.run(80);
        let mut again = solver(Discount::dcfr());
        again.run(200);

        let probabilities = |solver: &Solver| -> Vec<f64> {
            solver
                .average_strategy()
                .iter()
                .flat_map(|(_, probabilities)| probabilities.to_vec())
                .collect()
        };
        assert_eq!(probabilities(&once), probabilities(&again));
        assert_eq!(probabilities(&once), probabilities(&split));
    }

    #[test]
    fn run_until_stops_at_the_target_or_the_limit() {
        let mut converging = solver(Discount::dcfr());
        let report = converging.run_until(0.01, 10_000, 10);
        assert!(report.converged());
        assert!(report.exploitability() <= 0.01);
        assert!(report.iterations() < 10_000);
        assert_eq!(report.iterations(), converging.iterations());
        assert_eq!(report.iterations() % 10, 0);

        let mut limited = solver(Discount::dcfr());
        let report = limited.run_until(0.0, 25, 10);
        assert!(!report.converged());
        assert_eq!(report.iterations(), 25);

        // A check interval of 0 is treated as 1.
        let mut stepwise = solver(Discount::dcfr());
        let report = stepwise.run_until(0.2, 100, 0);
        assert!(report.converged());
    }
}
