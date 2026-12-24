use crate::tree::Node;
use crate::{CfrError, GameTree, Player, Strategy};

impl GameTree {
    /// Returns the expected utility of the first player when both players
    /// follow the strategy.
    ///
    /// # Errors
    ///
    /// Returns [`CfrError::StrategyMismatch`] if the strategy does not belong
    /// to this tree.
    pub fn value(&self, strategy: &Strategy) -> Result<f64, CfrError> {
        self.check(strategy)?;
        Ok(self.value_unchecked(strategy))
    }

    /// Returns the expected utility that a player gets by playing a best
    /// response against the other player's part of the strategy.
    ///
    /// The utility is stated from the view of the given player. The best
    /// response is exact: it chooses the best action at every information set
    /// of the player, given the other player's strategy.
    ///
    /// # Errors
    ///
    /// Returns [`CfrError::StrategyMismatch`] if the strategy does not belong
    /// to this tree.
    pub fn best_response_value(
        &self,
        strategy: &Strategy,
        player: Player,
    ) -> Result<f64, CfrError> {
        self.check(strategy)?;
        Ok(self.best_response_unchecked(strategy, player))
    }

    /// Returns the exploitability of a strategy.
    ///
    /// It is the mean of the two players' best response values. The result
    /// says how much a player gains on average by switching to a best
    /// response. It is never negative, and it is zero exactly for a Nash
    /// equilibrium.
    ///
    /// # Errors
    ///
    /// Returns [`CfrError::StrategyMismatch`] if the strategy does not belong
    /// to this tree.
    pub fn exploitability(&self, strategy: &Strategy) -> Result<f64, CfrError> {
        self.check(strategy)?;
        Ok(self.exploitability_unchecked(strategy))
    }

    pub(crate) fn value_unchecked(&self, strategy: &Strategy) -> f64 {
        let mut values = vec![0.0; self.nodes.len()];
        // Children have larger indices than their parents, so a reverse pass
        // sees every child before its parent.
        for index in (0..self.nodes.len()).rev() {
            values[index] = match self.nodes[index] {
                Node::Terminal { utility } => utility,
                Node::Chance { first_child, count } => self
                    .children_of(first_child, count)
                    .iter()
                    .zip(&self.probabilities[first_child..first_child + count])
                    .map(|(&child, &probability)| probability * values[child])
                    .sum(),
                Node::Decision {
                    info_set,
                    first_child,
                } => {
                    let probabilities = strategy.at(info_set);
                    self.children_of(first_child, probabilities.len())
                        .iter()
                        .zip(probabilities)
                        .map(|(&child, &probability)| probability * values[child])
                        .sum()
                }
            };
        }
        values.first().copied().unwrap_or(0.0)
    }

    pub(crate) fn exploitability_unchecked(&self, strategy: &Strategy) -> f64 {
        let first = self.best_response_unchecked(strategy, Player::First);
        let second = self.best_response_unchecked(strategy, Player::Second);
        f64::midpoint(first, second)
    }

    pub(crate) fn best_response_unchecked(&self, strategy: &Strategy, player: Player) -> f64 {
        // The probability that chance and the other player lead to each
        // state. The responding player's own actions count as certain.
        let mut reach = vec![0.0; self.nodes.len()];
        if let Some(root) = reach.first_mut() {
            *root = 1.0;
        }
        for index in 0..self.nodes.len() {
            match self.nodes[index] {
                Node::Terminal { .. } => {}
                Node::Chance { first_child, count } => {
                    for offset in first_child..first_child + count {
                        reach[self.children[offset]] = reach[index] * self.probabilities[offset];
                    }
                }
                Node::Decision {
                    info_set,
                    first_child,
                } => {
                    let own = self.info_sets[info_set].player == player;
                    for (action, &probability) in strategy.at(info_set).iter().enumerate() {
                        let factor = if own { 1.0 } else { probability };
                        reach[self.children[first_child + action]] = reach[index] * factor;
                    }
                }
            }
        }

        let mut response = BestResponse {
            tree: self,
            strategy,
            player,
            reach,
            best_actions: vec![None; self.info_sets.len()],
            values: vec![None; self.nodes.len()],
        };
        // The information sets of the player, deepest first. A set below
        // another one has all its states below states of that one, so its
        // first state has a larger index, and it is settled first.
        let mut own: Vec<(usize, usize)> = self
            .info_sets
            .iter()
            .enumerate()
            .filter(|(_, info_set)| info_set.player == player)
            .filter_map(|(index, info_set)| Some((*info_set.nodes.iter().min()?, index)))
            .collect();
        own.sort_unstable_by(|first, second| second.cmp(first));
        for (_, info_set) in own {
            response.settle(info_set);
        }
        response.value(0)
    }
}

/// The state of one best response computation.
///
/// The best action of an information set is the one with the highest sum of
/// values over its states, each weighted by the probability that chance and
/// the other player lead there. The value of a state below depends on the
/// best actions of deeper information sets only, because the game has perfect
/// recall. The sets are therefore settled from the deepest up, and no
/// function calls itself: the memory in use does not grow with the shape of
/// the tree beyond a list of the states on one path and their children.
struct BestResponse<'a> {
    tree: &'a GameTree,
    strategy: &'a Strategy,
    player: Player,
    reach: Vec<f64>,
    best_actions: Vec<Option<usize>>,
    values: Vec<Option<f64>>,
}

impl BestResponse<'_> {
    /// Returns the value of a state for the responding player. The
    /// information sets of the player below the state are settled.
    fn value(&mut self, start: usize) -> f64 {
        let tree = self.tree;
        let strategy = self.strategy;
        // The states whose values are still needed. A state stays in the
        // list until its children have values.
        let mut pending = vec![start];
        while let Some(&index) = pending.last() {
            if self.values[index].is_some() {
                pending.pop();
                continue;
            }
            // The places of the children that the value is made of.
            let children = match tree.nodes[index] {
                Node::Terminal { .. } => 0..0,
                Node::Chance { first_child, count } => first_child..first_child + count,
                Node::Decision {
                    info_set,
                    first_child,
                } => {
                    if tree.info_sets[info_set].player == self.player {
                        // A set that is not settled counts with its first
                        // action. The order of the sets rules this out.
                        let action = self.best_actions[info_set].unwrap_or(0);
                        first_child + action..first_child + action + 1
                    } else {
                        first_child..first_child + strategy.at(info_set).len()
                    }
                }
            };
            let waiting = pending.len();
            for offset in children.clone() {
                let child = tree.children[offset];
                if self.values[child].is_none() {
                    pending.push(child);
                }
            }
            if pending.len() > waiting {
                continue;
            }
            let of = |offset: usize| self.values[tree.children[offset]].unwrap_or(0.0);
            let value = match tree.nodes[index] {
                Node::Terminal { utility } => match self.player {
                    Player::First => utility,
                    Player::Second => -utility,
                },
                Node::Chance { .. } => {
                    let mut sum = 0.0;
                    for offset in children {
                        sum += tree.probabilities[offset] * of(offset);
                    }
                    sum
                }
                Node::Decision { info_set, .. } => {
                    if tree.info_sets[info_set].player == self.player {
                        of(children.start)
                    } else {
                        let mut sum = 0.0;
                        for (offset, &probability) in children.zip(strategy.at(info_set)) {
                            sum += probability * of(offset);
                        }
                        sum
                    }
                }
            };
            self.values[index] = Some(value);
            pending.pop();
        }
        self.values[start].unwrap_or(0.0)
    }

    /// Chooses the best action of an information set of the responding
    /// player. Ties go to the action with the lowest index. The sets of the
    /// player below this one are settled.
    fn settle(&mut self, info_set: usize) {
        let tree = self.tree;
        let mut best = (0, f64::NEG_INFINITY);
        for action in 0..tree.info_sets[info_set].actions {
            let mut total = 0.0;
            for &node in &tree.info_sets[info_set].nodes {
                if let Node::Decision { first_child, .. } = tree.nodes[node] {
                    total += self.reach[node] * self.value(tree.children[first_child + action]);
                }
            }
            if total > best.1 {
                best = (action, total);
            }
        }
        self.best_actions[info_set] = Some(best.0);
    }
}

#[cfg(test)]
mod tests {
    use crate::games::KuhnPoker;
    use crate::{CfrError, GameTree, Limits, Player};

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    fn tree() -> GameTree {
        GameTree::build(&KuhnPoker, Limits::new()).unwrap()
    }

    #[test]
    fn uniform_play_in_kuhn_poker() {
        let tree = tree();
        let uniform = tree.uniform_strategy();
        // By hand, per deal (first player's card, second player's card), with
        // every action played half the time: the lines check-check (1/4) and
        // bet-call (1/4) and check-bet-call (1/8) go to showdown for 1, 2 and
        // 2 chips. Bet-fold (1/4) wins 1 for the first player and
        // check-bet-fold (1/8) loses 1. For a deal the first player wins at
        // showdown: 1/4 + 2/4 + 2/8 + 1/4 - 1/8 = 9/8. For a deal the first
        // player loses at showdown: -1/4 - 2/4 - 2/8 + 1/4 - 1/8 = -7/8.
        // Three of the six deals are won, so the value is
        // (9/8 - 7/8) / 2 = 1/8.
        assert!(close(tree.value(&uniform).unwrap(), 0.125));
    }

    #[test]
    fn best_responses_to_uniform_play_in_kuhn_poker() {
        let tree = tree();
        let uniform = tree.uniform_strategy();
        let first = tree.best_response_value(&uniform, Player::First).unwrap();
        let second = tree.best_response_value(&uniform, Player::Second).unwrap();
        // A best response is at least as good as the uniform strategy itself.
        assert!(first >= 0.125);
        assert!(second >= -0.125);
        // By hand for the first player against uniform play. Betting wins 1
        // when the second player folds (half the time) and otherwise goes to
        // showdown for 2: 3/2 with the better card, -1/2 with the worse.
        // Checking leads to a showdown for 1 half the time and to a bet half
        // the time, which is called for 2 or folded for -1.
        // King: bet 3/2, or check 1/2 * 1 + 1/2 * 2 = 3/2. Value 3/2 per deal.
        // Queen: bet 3/2 - 1/2 = 1 over both deals. Check and call
        // (1/2 + 2/2) + (-1/2 - 2/2) = 0. So bet: 3/2 and -1/2.
        // Jack: bet -1/2 per deal, check -1/2 - 1/2 = -1. So bet: -1/2 twice.
        // Mean over the six deals: (3/2 + 3/2 + 3/2 - 1/2 - 1/2 - 1/2) / 6
        // = 3 / 6 = 1/2.
        assert!(close(first, 0.5));
        assert!(close(tree.exploitability(&uniform).unwrap(), 11.0 / 24.0));
        // By hand for the second player against uniform play. Facing a bet
        // (the first player bets half the time with every card), calling
        // wins 2 against a lower card and loses 2 against a higher card,
        // folding loses 1. After a check, betting wins 1 when the first
        // player folds (half the time) and otherwise goes to showdown for 2,
        // checking goes to showdown for 1.
        //
        // King: call the bet (+2), bet after a check (1/2 + 2/2 = 3/2
        // against 1 for checking). Value per deal: 1/2 * 2 + 1/2 * 3/2 = 7/4.
        // Queen against a jack: call +2, bet 3/2. Queen against a king: call
        // -2 or fold -1, bet 1/2 - 2/2 = -1/2 or check -1. The choice at an
        // information set is the same against both cards:
        //   facing a bet: call 2 - 2 = 0, fold -1 - 1 = -2, so call;
        //   after a check: bet 3/2 - 1/2 = 1, check 1 - 1 = 0, so bet.
        // Value: against a jack 7/4, against a king 1/2 * -2 + 1/2 * -1/2
        // = -5/4.
        // Jack: facing a bet, call -2 - 2, fold -1 - 1, so fold; after a
        // check, bet -1/2 - 1/2 = -1, check -1 - 1 = -2, so bet. Value per
        // deal: 1/2 * -1 + 1/2 * -1/2 = -3/4.
        // Mean over the six deals: (7/4 + 7/4 + 7/4 - 5/4 - 3/4 - 3/4) / 6
        // = (10/4) / 6 = 5/12.
        assert!(close(second, 5.0 / 12.0));
    }

    #[test]
    fn a_strategy_of_another_tree_is_rejected() {
        let tree = tree();
        let other = self::tree().uniform_strategy();
        assert_eq!(tree.value(&other), Err(CfrError::StrategyMismatch));
        assert_eq!(
            tree.best_response_value(&other, Player::First),
            Err(CfrError::StrategyMismatch)
        );
        assert_eq!(tree.exploitability(&other), Err(CfrError::StrategyMismatch));
    }
}
