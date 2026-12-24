use std::collections::BTreeSet;
use std::thread;

use reisko_cards::Card;
use reisko_cfr::{Discount, DiscountFactors};
use reisko_tree::{Action, NodeId, NodeKind, Position};

use crate::hands::{Hands, Removal, fold_values, showdown_values};
use crate::store::{Block, Rounding, Store};
use crate::{PostflopError, Subgame};

/// A node of the betting tree in the form the solver walks.
#[derive(Debug, Clone)]
pub(crate) enum Step {
    Decision {
        player: Position,
        children: Vec<NodeId>,
        /// Where the node is in the store of the starting street, or in the
        /// store of each branch for a later street.
        offset: Offset,
    },
    /// A fold with the payoff of each player.
    Fold([f64; 2]),
    /// A showdown with each player's payoffs for a win, a tie and a loss.
    Showdown([[f64; 3]; 2]),
    /// The next board card is dealt.
    Chance { child: NodeId },
}

/// The place of a decision node in a store. A branch stores the nodes one
/// card deep once and the nodes two cards deep once per second card, and the
/// branches differ in their number of second cards. So the place is
/// `fixed + scaled * second cards of the branch`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Offset {
    fixed: usize,
    scaled: usize,
    /// The same for the weights of the hands, of which a decision has one
    /// per hand.
    weight_fixed: usize,
    weight_scaled: usize,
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

/// The value of every action of one decision node for every hand of the
/// acting player. See [`Solver::action_values_at`].
#[derive(Debug, Clone, PartialEq)]
pub struct NodeValues {
    player: Position,
    actions: Vec<Action>,
    hands: usize,
    /// Values by action, then by hand.
    values: Vec<f64>,
}

impl NodeValues {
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

    /// Returns the value in chips of the action with the given index for
    /// each hand. The hands are in the order of [`Subgame::hands`].
    ///
    /// Returns `None` if the node has no action with this index.
    #[must_use]
    pub fn action(&self, index: usize) -> Option<&[f64]> {
        (index < self.actions.len())
            .then(|| &self.values[index * self.hands..(index + 1) * self.hands])
    }

    /// Returns the values in chips of all actions for the hand with the
    /// given index, in the order of [`NodeValues::actions`].
    ///
    /// Returns `None` if the acting player has no hand with this index.
    #[must_use]
    pub fn hand(&self, index: usize) -> Option<Vec<f64>> {
        (index < self.hands).then(|| {
            (0..self.actions.len())
                .map(|action| self.values[action * self.hands + index])
                .collect()
        })
    }
}

/// A board as the solver holds it: the contexts from the starting board to
/// the board, and the renamings of suits between the cards that were dealt
/// and the cards that were solved.
struct Located {
    contexts: Vec<usize>,
    renamings: Vec<usize>,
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
/// # Threads
///
/// The first board card after the start of the subgame splits the work into
/// branches that do not share stored values. [`Solver::with_threads`] sets
/// how many threads work on the branches. The result is identical for every
/// number of threads. The default is one thread.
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
    pub(crate) subgame: Subgame,
    discount: Discount,
    pub(crate) steps: Vec<Step>,
    /// The values of the nodes on the starting street.
    pub(crate) root: Store,
    /// The values of the nodes on later streets, one store per branch.
    pub(crate) branches: Vec<Store>,
    iterations: u64,
    /// The number of iterations as a float, for the discount formulas.
    time: f64,
    threads: usize,
    /// Where the choice between a fixed value and playing is in the store of
    /// the starting street, for a re-solve.
    choice: Option<Offset>,
    /// The discount of the last iteration. It is applied to the stored
    /// values of a decision when the next iteration updates them.
    pending: Option<DiscountFactors>,
    /// The decisions with a fixed strategy, by node and board.
    locked: BTreeSet<(NodeId, usize)>,
}

impl Solver {
    /// Creates a solver for a subgame. No iteration has run yet, so the
    /// average strategy plays every action with equal probability.
    #[must_use]
    pub fn new(subgame: Subgame, discount: Discount) -> Solver {
        let tree = subgame.tree();
        let start = tree.config().start_street();
        let mut steps = Vec::with_capacity(tree.len());
        // The length of the store of the starting street and of a branch
        // store, as offsets behind the last node.
        let mut root_len = Offset::default();
        let mut branch_len = Offset::default();
        for (id, node) in tree.nodes().iter().enumerate() {
            steps.push(match node.kind() {
                NodeKind::Decision {
                    player, children, ..
                } => {
                    let hands = subgame.hands[player.index()].len();
                    let size = children.len() * hands;
                    let offset = if node.street() == start {
                        let offset = root_len;
                        root_len.fixed += size;
                        root_len.weight_fixed += hands;
                        offset
                    } else {
                        let offset = branch_len;
                        if subgame.depth_of(node.street()) == 1 {
                            branch_len.fixed += size;
                            branch_len.weight_fixed += hands;
                        } else {
                            branch_len.scaled += size;
                            branch_len.weight_scaled += hands;
                        }
                        offset
                    };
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
                NodeKind::Chance { child } => Step::Chance { child: *child },
            });
        }
        let branches = subgame
            .rivers
            .iter()
            .map(|rivers| {
                Store::zeroed(
                    subgame.storage(),
                    branch_len.fixed + branch_len.scaled * rivers,
                    branch_len.weight_fixed + branch_len.weight_scaled * rivers,
                )
            })
            .collect();
        // A re-solve stores one more decision with two actions: take the
        // fixed value, or play.
        let choice = subgame.fixed.as_ref().map(|fixed| {
            let offset = root_len;
            root_len.fixed += 2 * fixed.values.len();
            root_len.weight_fixed += fixed.values.len();
            offset
        });
        let root = Store::zeroed(subgame.storage(), root_len.fixed, root_len.weight_fixed);
        Solver {
            subgame,
            discount,
            steps,
            root,
            branches,
            iterations: 0,
            time: 0.0,
            threads: 1,
            choice,
            pending: None,
            locked: BTreeSet::new(),
        }
    }

    /// Creates a solver if its memory stays within a limit.
    ///
    /// # Errors
    ///
    /// Returns [`PostflopError::MemoryLimit`] if [`Subgame::memory_bytes`] is
    /// above `max_bytes`. Nothing is allocated in that case.
    pub fn with_memory_limit(
        subgame: Subgame,
        discount: Discount,
        max_bytes: u64,
    ) -> Result<Solver, PostflopError> {
        let needed = subgame.memory_bytes();
        if needed > max_bytes {
            return Err(PostflopError::MemoryLimit {
                needed,
                limit: max_bytes,
            });
        }
        Ok(Solver::new(subgame, discount))
    }

    /// Sets the number of threads that work on the branches of the subgame.
    /// A value of 0 is treated as 1. The result of a solve does not depend
    /// on it.
    #[must_use]
    pub fn with_threads(mut self, threads: usize) -> Solver {
        self.threads = threads.max(1);
        self
    }

    /// Returns the number of threads.
    #[must_use]
    pub const fn threads(&self) -> usize {
        self.threads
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

    pub(crate) fn plan(&self) -> Plan<'_> {
        Plan {
            subgame: &self.subgame,
            steps: &self.steps,
            threads: self.threads,
            choice: self.choice,
            pending: self.pending,
            iteration: self.iterations,
            locked: &self.locked,
        }
    }

    /// Runs the given number of iterations.
    pub fn run(&mut self, iterations: u64) {
        for _ in 0..iterations {
            self.iterations += 1;
            self.time += 1.0;
            for player in Position::ALL {
                let plan = Plan {
                    subgame: &self.subgame,
                    steps: &self.steps,
                    threads: self.threads,
                    choice: self.choice,
                    pending: self.pending,
                    iteration: self.iterations,
                    locked: &self.locked,
                };
                plan.update_root(&mut self.root, &mut self.branches, player);
            }
            // The discount of this iteration is applied when the next one
            // updates the stored values. Until then they are too large by
            // the same factor for all positive regrets of a decision and
            // for all its strategy sums, which changes no strategy.
            self.pending = Some(self.discount.factors(self.time));
        }
    }

    /// Returns the average strategy of a decision node on the starting
    /// street, or `None` if the node is not such a decision.
    ///
    /// A hand that never reached the node plays every action with equal
    /// probability.
    #[must_use]
    pub fn strategy(&self, node: NodeId) -> Option<NodeStrategy> {
        self.strategy_at(node, &[])
    }

    /// Returns the average strategy of a decision node on a given board.
    ///
    /// `dealt` holds the cards that were dealt after the start of the
    /// subgame on the way to the node, in order: nothing for a node on the
    /// starting street, one card for a node one street later, and two cards
    /// for a river node of a flop subgame.
    ///
    /// Returns `None` if the node is not a decision, if the number of cards
    /// does not fit the street of the node, or if a card is on the board
    /// already. Hands that contain a dealt card cannot be held on this board.
    /// Their probabilities carry no meaning.
    #[must_use]
    pub fn strategy_at(&self, node: NodeId, dealt: &[Card]) -> Option<NodeStrategy> {
        let Step::Decision {
            player,
            children,
            offset,
        } = self.steps.get(node)?
        else {
            return None;
        };
        let tree_node = self.subgame.tree().node(node)?;
        let NodeKind::Decision { actions, .. } = tree_node.kind() else {
            return None;
        };
        let Located {
            contexts,
            renamings,
        } = self.locate(tree_node.street(), dealt)?;
        let context = contexts.last().copied()?;
        let hands = self.subgame.hands[player.index()].len();
        let store = self.store_of(context)?;
        let range = self.plan().range(*offset, context, children.len(), hands);
        let solved = normalized(&store.sums.read(&range), children.len(), hands);
        let probabilities = if renamings.is_empty() {
            solved
        } else {
            self.renamed(*player, &renamings, &solved)
        };
        Some(NodeStrategy {
            player: *player,
            actions: actions.clone(),
            hands,
            probabilities,
        })
    }

    /// Finds the board that the solver holds for the cards dealt on the way
    /// to a node of the given street. Returns `None` if the number of cards
    /// does not fit the street or if a card is on the board already.
    ///
    /// With suit isomorphism the board that was solved can differ from the
    /// board that was dealt by a renaming of suits. The renamings are
    /// collected on the way and applied to the next cards.
    fn locate(&self, street: reisko_tree::Street, dealt: &[Card]) -> Option<Located> {
        if self.subgame.depth_of(street) != dealt.len() {
            return None;
        }
        let symmetries = &self.subgame.symmetries;
        let mut contexts = vec![0];
        let mut renamings: Vec<usize> = Vec::new();
        for card in dealt {
            let card = renamings.iter().fold(*card, |card, &symmetry| {
                symmetries[symmetry].permutation.apply(card)
            });
            let current = &self.subgame.contexts[*contexts.last()?];
            let (child, symmetry) =
                current
                    .children
                    .iter()
                    .zip(&current.members)
                    .find_map(|(&child, members)| {
                        members
                            .iter()
                            .find(|(mask, _)| *mask == card.mask())
                            .map(|&(_, symmetry)| (child, symmetry))
                    })?;
            contexts.push(child);
            if symmetry != 0 {
                renamings.push(symmetry);
            }
        }
        Some(Located {
            contexts,
            renamings,
        })
    }

    /// Returns numbers by action and hand for the hands as they were dealt,
    /// from numbers for the hands as they were solved.
    fn renamed(&self, player: Position, renamings: &[usize], solved: &[f64]) -> Vec<f64> {
        let hands = self.subgame.hands[player.index()].len();
        let symmetries = &self.subgame.symmetries;
        let mut numbers = Vec::with_capacity(solved.len());
        for row in solved.chunks_exact(hands) {
            for hand in 0..hands {
                let image = renamings.iter().fold(hand, |hand, &symmetry| {
                    symmetries[symmetry].hands[player.index()][hand]
                });
                numbers.push(row[image]);
            }
        }
        numbers
    }

    /// Returns the value of every action of a decision node on the starting
    /// street for every hand of the acting player, or `None` if the node is
    /// not such a decision. See [`Solver::action_values_at`].
    #[must_use]
    pub fn action_values(&self, node: NodeId) -> Option<NodeValues> {
        self.action_values_at(node, &[])
    }

    /// Returns the value of every action of a decision node on a given
    /// board for every hand of the acting player.
    ///
    /// The value of an action for a hand is the expected result in chips of
    /// the player who holds the hand at the node, takes the action and
    /// follows the average strategy afterward, while the other player
    /// follows the average strategy throughout. Like [`Solver::values`] it
    /// is relative to the start of the subgame and includes the starting
    /// pot. The value of the hand at the node is the sum of the action
    /// values weighted with [`Solver::strategy_at`].
    ///
    /// The expectation runs over the hands with which the other player
    /// reaches the node and that share no card with the hand or the board,
    /// and over the cards still to come. If the other player reaches the
    /// node with no such hand, the values are 0. Hands that contain a dealt
    /// card cannot be held on this board. Their values are 0.
    ///
    /// `dealt` is as in [`Solver::strategy_at`]. Returns `None` in the same
    /// cases.
    #[must_use]
    pub fn action_values_at(&self, node: NodeId, dealt: &[Card]) -> Option<NodeValues> {
        let Step::Decision {
            player, children, ..
        } = self.steps.get(node)?
        else {
            return None;
        };
        let player = *player;
        let tree_node = self.subgame.tree().node(node)?;
        let NodeKind::Decision { actions, .. } = tree_node.kind() else {
            return None;
        };
        let located = self.locate(tree_node.street(), dealt)?;
        let solved = self.values_from(node, children, &located, player, false)?;
        Some(NodeValues {
            player,
            actions: actions.clone(),
            hands: self.subgame.hands[player.index()].len(),
            values: self.renamed(player, &located.renamings, &solved),
        })
    }

    /// Returns the value of every hand of a player at a node on a given
    /// board.
    ///
    /// The value of a hand is the expected result in chips of the player
    /// who holds the hand at the node, when both players follow the average
    /// strategy from there on. The node can be any node of the tree, and the
    /// player either of the two. The expectation and the special cases are
    /// those of [`Solver::action_values_at`].
    ///
    /// These are the values that a later re-solve of the subgame below the
    /// node needs: what each hand of a player can expect there under the
    /// stored solution.
    ///
    /// `dealt` is as in [`Solver::strategy_at`]. Returns `None` if there is
    /// no node with this identifier, if the number of cards does not fit the
    /// street of the node, or if a card is on the board already.
    #[must_use]
    pub fn hand_values_at(
        &self,
        node: NodeId,
        dealt: &[Card],
        player: Position,
    ) -> Option<Vec<f64>> {
        let tree_node = self.subgame.tree().node(node)?;
        let located = self.locate(tree_node.street(), dealt)?;
        let solved = self.values_from(node, &[node], &located, player, false)?;
        Some(self.renamed(player, &located.renamings, &solved))
    }

    /// Returns the best response value of every hand of a player at a node
    /// on a given board.
    ///
    /// It is the value of [`Solver::hand_values_at`] with one difference:
    /// from the node on, the player follows a best response against the
    /// other player's average strategy instead of the average strategy. A
    /// best response value is never below the value of the hand.
    ///
    /// `dealt` is as in [`Solver::strategy_at`]. Returns `None` in the same
    /// cases as [`Solver::hand_values_at`].
    #[must_use]
    pub fn best_response_hand_values_at(
        &self,
        node: NodeId,
        dealt: &[Card],
        player: Position,
    ) -> Option<Vec<f64>> {
        let tree_node = self.subgame.tree().node(node)?;
        let located = self.locate(tree_node.street(), dealt)?;
        let solved = self.values_from(node, &[node], &located, player, true)?;
        Some(self.renamed(player, &located.renamings, &solved))
    }

    /// Returns the weight of every hand with which a player comes to a node
    /// on a given board.
    ///
    /// It is the weight of the hand in the range times the probabilities of
    /// the player's own actions on the way, under the average strategy.
    /// Hands that contain a dealt card have the weight 0. These weights are
    /// the range of the player in the game below the node.
    ///
    /// `dealt` is as in [`Solver::strategy_at`]. Returns `None` in the same
    /// cases as [`Solver::hand_values_at`].
    #[must_use]
    pub fn reach_at(&self, node: NodeId, dealt: &[Card], player: Position) -> Option<Vec<f64>> {
        let tree_node = self.subgame.tree().node(node)?;
        let located = self.locate(tree_node.street(), dealt)?;
        let mut solved = self.reach_to(node, &located.contexts, player)?;
        // The solver works with weights times a power of two. The weights
        // are returned in the scale of the range that was given.
        let [first, second] = self.subgame.hands[player.index()].scale;
        for weight in &mut solved {
            *weight = *weight / second / first;
        }
        Some(self.renamed(player, &located.renamings, &solved))
    }

    /// Returns the weight of every hand with which a player comes to a node,
    /// for the hands as they were solved: the range weights times the
    /// probabilities of the player's own actions on the way, and 0 for the
    /// hands that contain a dealt card. `contexts` are the boards on the way.
    fn reach_to(&self, node: NodeId, contexts: &[usize], player: Position) -> Option<Vec<f64>> {
        let hands = &self.subgame.hands[player.index()];
        let plan = self.plan();
        let mut reach = hands.weights.clone();
        // In a re-solve the player with the fixed values comes to the
        // subgame with the hands that play.
        if let Some((fixed, offset)) = self.subgame.fixed.as_ref().zip(self.choice)
            && fixed.player == player
        {
            let strategy = normalized(
                &self.root.sums.read(&choice_block(offset, hands.len())),
                2,
                hands.len(),
            );
            for (reach, probability) in reach.iter_mut().zip(&strategy[hands.len()..]) {
                *reach *= probability;
            }
        }
        let mut depth = 0;
        for (ancestor, taken) in self.path(node)? {
            match &self.steps[ancestor] {
                Step::Decision {
                    player: acting,
                    children,
                    offset,
                } if *acting == player => {
                    let at = *contexts.get(depth)?;
                    let range = plan.range(*offset, at, children.len(), hands.len());
                    let strategy = normalized(
                        &self.store_of(at)?.sums.read(&range),
                        children.len(),
                        hands.len(),
                    );
                    let probabilities = strategy.chunks_exact(hands.len()).nth(taken)?;
                    for (reach, probability) in reach.iter_mut().zip(probabilities) {
                        *reach *= probability;
                    }
                }
                Step::Chance { .. } => {
                    let next = *contexts.get(depth + 1)?;
                    let card = plan.dealt_card(*contexts.get(depth)?, next);
                    reach = without(&reach, hands, card);
                    depth += 1;
                }
                Step::Decision { .. } | Step::Fold(_) | Step::Showdown(_) => {}
            }
        }
        Some(reach)
    }

    /// Returns the value of every hand of a player from each of the given
    /// nodes on, target by target, for the hands as they were solved. The
    /// targets are `node` itself or its children, and the other player
    /// comes to them as to `node`. With `best_response` the player follows
    /// a best response from the target on.
    fn values_from(
        &self,
        node: NodeId,
        targets: &[NodeId],
        located: &Located,
        player: Position,
        best_response: bool,
    ) -> Option<Vec<f64>> {
        let contexts = &located.contexts;
        let context = contexts.last().copied()?;
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let plan = self.plan();
        let reach = self.reach_to(node, contexts, player.opponent())?;
        let depth = contexts.len() - 1;

        let branches = (depth == 0).then_some(self.branches.as_slice());
        let store = self.store_of(context)?;
        let removal = Removal::new(other, &reach);
        let board = self.subgame.contexts[context].dealt;
        let mut solved = Vec::with_capacity(targets.len() * own.len());
        for &target in targets {
            let below = plan.walk(store, branches, (target, context), player, &reach);
            let below = if best_response {
                below.best
            } else {
                below.average
            };
            for (hand, value) in below.iter().enumerate() {
                let weight = removal.compatible(own, hand, &reach);
                let held = own.masks[hand] & board == 0;
                solved.push(if held && weight > 0.0 {
                    value / weight
                } else {
                    0.0
                });
            }
        }
        Some(solved)
    }

    /// Fixes the strategy of a decision node on a board: node locking.
    ///
    /// `strategy` holds a probability for every action and every hand of the
    /// acting player, by action and then by hand, like the strategy that
    /// [`Solver::strategy_at`] returns. The probabilities of a hand must sum
    /// to one. `dealt` is as in [`Solver::strategy_at`].
    ///
    /// Iterations leave a locked decision as it is and adapt everything
    /// else, so a solve finds how both players should play around a
    /// strategy that one of them is known to follow. [`Solver::strategy_at`]
    /// returns the locked strategy, within the steps of the storage: a
    /// 32-bit float with [`Storage::Full`](crate::Storage::Full), and steps
    /// of 1/65,535 with [`Storage::Compact`](crate::Storage::Compact).
    /// [`Solver::simplify`] leaves a locked decision as it is. The best
    /// response of the player who is
    /// locked does not change locked decisions, so
    /// [`Solver::exploitability`] measures the rest of the game. The gain of
    /// the other player is that player's full best response gain.
    ///
    /// A lock is for one board. With suit isomorphism one solved board
    /// stands for several, and a lock on one of them would silently apply to
    /// the others. A subgame that uses suit symmetries is therefore refused.
    /// Build it with [`Subgame::with_isomorphism`] switched off.
    ///
    /// # Errors
    ///
    /// Returns [`PostflopError::NoSuchDecision`] if the node is not a
    /// decision or the board does not fit it,
    /// [`PostflopError::InvalidStrategy`] if the strategy has the wrong
    /// length, a probability that is negative or not finite, or a hand
    /// whose probabilities do not sum to one, and
    /// [`PostflopError::LockWithIsomorphism`] if the subgame uses suit
    /// symmetries.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_cards::Card;
    /// use reisko_cfr::Discount;
    /// use reisko_postflop::{Solver, Subgame};
    /// use reisko_tree::{BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};
    ///
    /// let hand = |codes: &str, weight: f64| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
    ///     let cards = Card::parse_list(codes)?;
    ///     Ok(([cards[0], cards[1]], weight))
    /// };
    /// // Three kings a quarter of the time and queen high otherwise, against
    /// // top pair. The pot is 100 and the only bet is 50.
    /// let config = TreeConfig::new(Street::River, 100, 100_000)
    ///     .with_sizes_for(Street::River, Position::OutOfPosition, BetSizes::new(&[0.5], &[]))
    ///     .with_sizes_for(Street::River, Position::InPosition, BetSizes::none())
    ///     .with_all_in(false);
    /// let subgame = Subgame::new(
    ///     &Card::parse_list("Ks 7d 4c 3h 2s")?,
    ///     &[hand("Kc Kd", 0.25)?, hand("Qh Jh", 0.75)?],
    ///     &[hand("Ah Kh", 1.0)?],
    ///     BetTree::build(&config)?,
    /// )?;
    /// let facing_bet = match subgame.tree().nodes()[0].kind() {
    ///     NodeKind::Decision { children, .. } => children[1],
    ///     _ => return Err("the root is a decision".into()),
    /// };
    ///
    /// // Top pair is known to call every bet.
    /// let mut solver = Solver::new(subgame, Discount::dcfr());
    /// solver.lock_all_hands(facing_bet, &[], &[0.0, 1.0])?;
    /// solver.run(500);
    ///
    /// // Against that, queen high stops bluffing.
    /// let root = solver.strategy(0).ok_or("the root is a decision")?;
    /// assert!(root.hand(1).ok_or("the second hand")?[1] < 0.01);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn lock(
        &mut self,
        node: NodeId,
        dealt: &[Card],
        strategy: &[f64],
    ) -> Result<(), PostflopError> {
        if self.subgame.symmetry_count() > 1 {
            return Err(PostflopError::LockWithIsomorphism);
        }
        let (player, actions, block, context) = self
            .decision_at(node, dealt)
            .ok_or(PostflopError::NoSuchDecision)?;
        let hands = self.subgame.hands[player.index()].len();
        let valid = strategy.len() == actions * hands
            && strategy
                .iter()
                .all(|probability| probability.is_finite() && *probability >= 0.0)
            && (0..hands).all(|hand| {
                let sum: f64 = (0..actions)
                    .map(|action| strategy[action * hands + hand])
                    .sum();
                (sum - 1.0).abs() <= 1e-6
            });
        if !valid {
            return Err(PostflopError::InvalidStrategy);
        }
        let rounding = Rounding {
            salt: 0,
            hands,
            alike: None,
        };
        let store = match self.subgame.contexts[context].branch {
            Some(branch) => self.branches.get_mut(branch),
            None => Some(&mut self.root),
        }
        .ok_or(PostflopError::NoSuchDecision)?;
        store.sums.modify(&block, rounding, |sums| {
            for (sum, probability) in sums.iter_mut().zip(strategy) {
                *sum = narrow(*probability);
            }
        });
        self.locked.insert((node, context));
        Ok(())
    }

    /// Fixes the strategy of a decision node on a board to the same
    /// probabilities for every hand: one probability per action. See
    /// [`Solver::lock`].
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Solver::lock`].
    pub fn lock_all_hands(
        &mut self,
        node: NodeId,
        dealt: &[Card],
        probabilities: &[f64],
    ) -> Result<(), PostflopError> {
        let (player, ..) = self
            .decision_at(node, dealt)
            .ok_or(PostflopError::NoSuchDecision)?;
        let hands = self.subgame.hands[player.index()].len();
        let strategy: Vec<f64> = probabilities
            .iter()
            .flat_map(|&probability| std::iter::repeat_n(probability, hands))
            .collect();
        self.lock(node, dealt, &strategy)
    }

    /// Removes the lock of a decision node on a board. Returns `true` if
    /// the decision was locked.
    ///
    /// The decision keeps the strategy it was locked to as its average
    /// strategy so far, and later iterations adapt it again.
    pub fn unlock(&mut self, node: NodeId, dealt: &[Card]) -> bool {
        self.decision_at(node, dealt)
            .is_some_and(|(.., context)| self.locked.remove(&(node, context)))
    }

    /// Returns `true` if the strategy of a decision node on a board is
    /// fixed.
    #[must_use]
    pub fn is_locked(&self, node: NodeId, dealt: &[Card]) -> bool {
        self.decision_at(node, dealt)
            .is_some_and(|(.., context)| self.is_locked_at(node, context))
    }

    /// Returns `true` if a decision is locked on the board with the given
    /// number.
    pub(crate) fn is_locked_at(&self, node: NodeId, context: usize) -> bool {
        self.locked.contains(&(node, context))
    }

    /// Returns the acting player, the number of actions, the block and the
    /// board of a decision node, or `None` if the node is not a decision or
    /// the dealt cards do not fit it.
    fn decision_at(&self, node: NodeId, dealt: &[Card]) -> Option<(Position, usize, Block, usize)> {
        let Step::Decision {
            player,
            children,
            offset,
        } = self.steps.get(node)?
        else {
            return None;
        };
        let street = self.subgame.tree().node(node)?.street();
        let context = self.locate(street, dealt)?.contexts.last().copied()?;
        let hands = self.subgame.hands[player.index()].len();
        let block = self.plan().range(*offset, context, children.len(), hands);
        Some((*player, children.len(), block, context))
    }

    /// Returns the store that holds the values of a board.
    fn store_of(&self, context: usize) -> Option<&Store> {
        match self.subgame.contexts[context].branch {
            Some(branch) => self.branches.get(branch),
            None => Some(&self.root),
        }
    }

    /// Returns the way from the root to a node: every node before it with
    /// the index of the action or card taken there.
    fn path(&self, node: NodeId) -> Option<Vec<(NodeId, usize)>> {
        fn search(
            steps: &[Step],
            at: NodeId,
            target: NodeId,
            path: &mut Vec<(NodeId, usize)>,
        ) -> bool {
            if at == target {
                return true;
            }
            let children: &[NodeId] = match &steps[at] {
                Step::Decision { children, .. } => children,
                Step::Chance { child } => std::slice::from_ref(child),
                Step::Fold(_) | Step::Showdown(_) => &[],
            };
            for (index, &child) in children.iter().enumerate() {
                path.push((at, index));
                if search(steps, child, target, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        search(&self.steps, 0, node, &mut path).then_some(path)
    }

    /// Returns the expected result of each player in chips when both follow
    /// the average strategy, the player out of position first.
    ///
    /// The values are relative to the start of the subgame and include the
    /// starting pot, so without rake they sum to the starting pot.
    ///
    /// In a safe re-solve, see [`Subgame::with_fixed_values`], the values
    /// are those of the larger game with the choice to end the hand. The
    /// player with the fixed values gets the fixed value for the hands that
    /// end the hand, and the other player gets nothing against them. So the
    /// values do not sum to the pot, and they are not what the players win
    /// in the subgame. The same holds for [`Solver::hand_values`] and for
    /// the values of a [`SolveReport`](crate::SolveReport). The gains and
    /// the exploitability are those of the larger game too, and that is
    /// what the re-solve minimizes.
    #[must_use]
    pub fn values(&self) -> [f64; 2] {
        self.outcomes().0
    }

    /// Returns the expected result of each player in chips when that player
    /// switches to a best response against the other player's average
    /// strategy.
    #[must_use]
    pub fn best_response_values(&self) -> [f64; 2] {
        self.outcomes().1
    }

    /// Returns the values and the best response values of both players.
    ///
    /// One walk of the tree per player gives both numbers of that player:
    /// the two share every node of the other player and every terminal
    /// node.
    pub(crate) fn outcomes(&self) -> ([f64; 2], [f64; 2]) {
        let mut values = [0.0; 2];
        let mut best = [0.0; 2];
        for player in Position::ALL {
            let own = &self.subgame.hands[player.index()];
            let pair = self.root_values(player);
            let weighted = |values: &[f64]| -> f64 {
                let total: f64 = values
                    .iter()
                    .zip(&own.weights)
                    .map(|(value, weight)| value * weight)
                    .sum();
                total / self.subgame.normalizer
            };
            values[player.index()] = weighted(&pair.average);
            best[player.index()] = weighted(&pair.best);
        }
        (values, best)
    }

    /// Returns what each player gains in chips by switching to a best
    /// response against the other player's average strategy, the player out
    /// of position first. A gain is never negative.
    #[must_use]
    pub fn gains(&self) -> [f64; 2] {
        let (values, best) = self.outcomes();
        [best[0] - values[0], best[1] - values[1]]
    }

    /// Returns the exploitability of the average strategy in chips.
    ///
    /// It is the mean of the two [`Solver::gains`]. It is never negative,
    /// and it is zero exactly when no player can gain by changing their
    /// strategy, which is a Nash equilibrium.
    ///
    /// # Rake
    ///
    /// With rake the game is not zero-sum: the two values sum to less than
    /// the starting pot, and by a different amount in every line of play.
    /// The exploitability keeps its meaning as the mean gain from a best
    /// response. CFR is proven to converge to an equilibrium for zero-sum
    /// games only. With rake, read the reported exploitability to see how
    /// close a solve came.
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        let gains = self.gains();
        f64::midpoint(gains[0], gains[1])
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
        let values = self.root_values(player).average;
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

    /// Returns the counterfactual values of every hand of a player at the
    /// root.
    fn root_values(&self, player: Position) -> Pair {
        self.plan().walk_root(&self.root, &self.branches, player)
    }
}

/// The counterfactual values of every hand of a player when the other
/// player follows the average strategy.
struct Pair {
    /// The values when the player follows the average strategy too.
    average: Vec<f64>,
    /// The values when the player follows a best response.
    best: Vec<f64>,
}

/// The parts of a solver that a visit only reads. The stores are passed
/// separately, so that threads can write to different branches.
pub(crate) struct Plan<'a> {
    subgame: &'a Subgame,
    steps: &'a [Step],
    threads: usize,
    choice: Option<Offset>,
    pending: Option<DiscountFactors>,
    /// The number of the iteration, which decides the rounding of compact
    /// numbers together with their place.
    iteration: u64,
    locked: &'a BTreeSet<(NodeId, usize)>,
}

impl Plan<'_> {
    /// Returns how the stored regrets or strategy sums of a decision of a
    /// player on a board are rounded in this iteration.
    fn rounding(&self, context: usize, player: Position, sums: bool) -> Rounding<'_> {
        Rounding {
            salt: self.iteration.wrapping_mul(2).wrapping_add(u64::from(sums)),
            hands: self.subgame.hands[player.index()].len(),
            alike: self.subgame.contexts[context]
                .lowest
                .as_ref()
                .map(|lowest| lowest[player.index()].as_slice()),
        }
    }

    /// Returns the factor that the discount of the last iteration applies
    /// to a stored regret.
    fn regret_discount(&self, regret: f32) -> f64 {
        match self.pending {
            Some(factors) if regret > 0.0 => factors.positive,
            Some(factors) => factors.negative,
            None => 1.0,
        }
    }

    /// Returns the factor that the discount of the last iteration applies
    /// to a stored strategy sum.
    fn sum_discount(&self) -> f64 {
        self.pending.map_or(1.0, |factors| factors.strategy)
    }

    /// One CFR update of a player from the start of the subgame.
    ///
    /// In a re-solve one player first chooses for each hand between a fixed
    /// value and playing the subgame. The choice is a decision with two
    /// actions, stored behind the decisions of the starting street.
    fn update_root(&self, root: &mut Store, branches: &mut [Store], player: Position) {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let Some((fixed, offset)) = self.subgame.fixed.as_ref().zip(self.choice) else {
            self.update(
                root,
                Some(branches),
                (0, 0),
                player,
                &own.weights,
                &other.weights,
            );
            return;
        };
        let hands = fixed.values.len();
        let range = choice_block(offset, hands);
        let strategy = matched(&root.regrets.read(range.numbers.clone()), 2, hands);
        let (end, play) = strategy.split_at(hands);
        let scaled = |weights: &[f64]| -> Vec<f64> {
            weights
                .iter()
                .zip(play)
                .map(|(weight, probability)| weight * probability)
                .collect()
        };
        if player != fixed.player {
            // The other player comes to the subgame with the hands that
            // play.
            self.update(
                root,
                Some(branches),
                (0, 0),
                player,
                &own.weights,
                &scaled(&other.weights),
            );
            return;
        }
        let playing = self.update(
            root,
            Some(branches),
            (0, 0),
            player,
            &scaled(&own.weights),
            &other.weights,
        );
        // The fixed value counts against the hands of the other player that
        // fit the hand, like every value of an update.
        let removal = Removal::new(other, &other.weights);
        let ending: Vec<f64> = (0..hands)
            .map(|hand| fixed.values[hand] * removal.compatible(own, hand, &other.weights))
            .collect();
        root.regrets.modify(
            range.numbers.clone(),
            self.rounding(0, player, false),
            |regrets| {
                for hand in 0..hands {
                    let value = end[hand] * ending[hand] + play[hand] * playing[hand];
                    for (action, below) in [ending[hand], playing[hand]].into_iter().enumerate() {
                        let regret = &mut regrets[action * hands + hand];
                        let kept = f64::from(*regret) * self.regret_discount(*regret);
                        *regret = narrow(kept + below - value);
                    }
                }
            },
        );
        let discount = self.sum_discount();
        root.sums
            .modify(&range, self.rounding(0, player, true), |sums| {
                for ((sum, weight), probability) in sums
                    .iter_mut()
                    .zip(own.weights.iter().cycle())
                    .zip(&strategy)
                {
                    *sum = narrow(f64::from(*sum) * discount + weight * probability);
                }
            });
    }

    /// Returns the values of every hand of a player from the start of the
    /// subgame, with the choice of a re-solve. See [`Plan::update_root`].
    fn walk_root(&self, root: &Store, branches: &[Store], player: Position) -> Pair {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let Some((fixed, offset)) = self.subgame.fixed.as_ref().zip(self.choice) else {
            return self.walk(root, Some(branches), (0, 0), player, &other.weights);
        };
        let hands = fixed.values.len();
        let strategy = normalized(&root.sums.read(&choice_block(offset, hands)), 2, hands);
        let (end, play) = strategy.split_at(hands);
        if player != fixed.player {
            let reach: Vec<f64> = other
                .weights
                .iter()
                .zip(play)
                .map(|(weight, probability)| weight * probability)
                .collect();
            return self.walk(root, Some(branches), (0, 0), player, &reach);
        }
        let mut pair = self.walk(root, Some(branches), (0, 0), player, &other.weights);
        let removal = Removal::new(other, &other.weights);
        for hand in 0..hands {
            let ending = fixed.values[hand] * removal.compatible(own, hand, &other.weights);
            pair.average[hand] = end[hand] * ending + play[hand] * pair.average[hand];
            pair.best[hand] = pair.best[hand].max(ending);
        }
        pair
    }

    /// Returns where the values of a decision node on a board are in its
    /// store.
    pub(crate) fn range(
        &self,
        offset: Offset,
        context: usize,
        actions: usize,
        hands: usize,
    ) -> Block {
        let context = &self.subgame.contexts[context];
        let rivers = context
            .branch
            .and_then(|branch| self.subgame.rivers.get(branch))
            .copied()
            .unwrap_or(0);
        let block = actions * hands;
        let start = offset.fixed + offset.scaled * rivers + context.within * block;
        let weights = offset.weight_fixed + offset.weight_scaled * rivers + context.within * hands;
        Block {
            numbers: start..start + block,
            weights: weights..weights + hands,
        }
    }

    /// Returns the bit of the card that leads from a board to a next board.
    fn dealt_card(&self, context: usize, next: usize) -> u64 {
        self.subgame.contexts[next].dealt & !self.subgame.contexts[context].dealt
    }

    /// Returns the probability of each next card of a board. Both players
    /// hold two cards, so the card comes from the deck without the board and
    /// four more cards.
    fn deal_probability(&self, context: usize) -> f64 {
        let cards = 48_u32
            .saturating_sub(u32::try_from(self.subgame.contexts[context].board_len).unwrap_or(48));
        1.0 / f64::from(cards.max(1))
    }

    /// Calls `work` with every branch store and its index, on the configured
    /// number of threads. Returns the results in the order of the branches.
    fn fan_out<S: Send, R: Send, W>(&self, branches: &mut [S], work: W) -> Vec<R>
    where
        W: Fn(&mut S, usize) -> R + Sync,
    {
        let threads = self.threads.min(branches.len()).max(1);
        if threads == 1 {
            return branches
                .iter_mut()
                .enumerate()
                .map(|(index, store)| work(store, index))
                .collect();
        }
        let count = branches.len();
        let size = count.div_ceil(threads);
        let work = &work;
        thread::scope(|scope| {
            let handles: Vec<_> = branches
                .chunks_mut(size)
                .enumerate()
                .map(|(chunk, stores)| {
                    scope.spawn(move || {
                        stores
                            .iter_mut()
                            .enumerate()
                            .map(|(index, store)| work(store, chunk * size + index))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            let mut results = Vec::with_capacity(count);
            for handle in handles {
                match handle.join() {
                    Ok(part) => results.extend(part),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            results
        })
    }

    /// Adds the values below every next card and scales them by the
    /// probability of a card. `below` holds the values of a player for every
    /// next card that is solved.
    ///
    /// A card that is not solved has the values of the card that stands for
    /// it, with the hands renamed by the symmetry between the two. This
    /// holds because the reach of both players is symmetric too: the
    /// strategies start symmetric and every update keeps them so. See
    /// [`Plan::even_out`].
    fn merge(&self, context: usize, player: Position, mut below: Vec<Vec<f64>>) -> Vec<f64> {
        let own = &self.subgame.hands[player.index()];
        let current = &self.subgame.contexts[context];
        let mut values = vec![0.0; own.len()];
        for ((&next, below), members) in current
            .children
            .iter()
            .zip(&mut below)
            .zip(&current.members)
        {
            // A hand that holds the card is not dealt on this board.
            let card = self.dealt_card(context, next);
            for (below, &mask) in below.iter_mut().zip(&own.masks) {
                if mask & card != 0 {
                    *below = 0.0;
                }
            }
            for &(_, symmetry) in members {
                if symmetry == 0 {
                    for (value, below) in values.iter_mut().zip(below.iter()) {
                        *value += below;
                    }
                } else {
                    let renamed = &self.subgame.symmetries[symmetry].hands[player.index()];
                    for (value, &image) in values.iter_mut().zip(renamed) {
                        *value += below[image];
                    }
                }
            }
        }
        let probability = self.deal_probability(context);
        for value in &mut values {
            *value *= probability;
        }
        values
    }

    /// Returns the value of a showdown for every hand of a player. Before
    /// the river the remaining cards are dealt first.
    fn showdown(
        &self,
        context: usize,
        player: Position,
        payoffs: [f64; 3],
        reach_other: &[f64],
    ) -> Vec<f64> {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        if let Some(sweeps) = &self.subgame.contexts[context].sweeps {
            let mut values = vec![0.0; own.len()];
            showdown_values(payoffs, &sweeps[player.index()], reach_other, &mut values);
            return values;
        }
        let below: Vec<Vec<f64>> = self.subgame.contexts[context]
            .children
            .iter()
            .map(|&next| {
                let card = self.dealt_card(context, next);
                self.showdown(next, player, payoffs, &without(reach_other, other, card))
            })
            .collect();
        self.merge(context, player, below)
    }

    /// Returns the value of a terminal node for every hand of a player, or
    /// `None` if the node is not terminal.
    fn terminal(
        &self,
        node: NodeId,
        context: usize,
        player: Position,
        reach_other: &[f64],
    ) -> Option<Vec<f64>> {
        match &self.steps[node] {
            Step::Fold(payoffs) => {
                let own = &self.subgame.hands[player.index()];
                let other = &self.subgame.hands[player.opponent().index()];
                let mut values = vec![0.0; own.len()];
                fold_values(
                    payoffs[player.index()],
                    own,
                    other,
                    reach_other,
                    &mut values,
                );
                Some(values)
            }
            Step::Showdown(payoffs) => {
                Some(self.showdown(context, player, payoffs[player.index()], reach_other))
            }
            Step::Decision { .. } | Step::Chance { .. } => None,
        }
    }

    /// Gives every hand the value of the lowest hand among the hands that
    /// a symmetry of the board maps it to.
    ///
    /// These hands are in the same situation, so their values are equal up
    /// to rounding. Making them equal bit for bit keeps regrets, strategies
    /// and reach exactly symmetric. Without this, rounding could break a tie
    /// between two actions differently for two such hands, and the values
    /// that a card takes over from an equivalent card would no longer fit.
    fn even_out(&self, context: usize, player: Position, values: &mut [f64]) {
        if let Some(lowest) = &self.subgame.contexts[context].lowest {
            for (hand, &low) in lowest[player.index()].iter().enumerate() {
                if low != hand {
                    values[hand] = values[low];
                }
            }
        }
    }

    /// One CFR update of a player below a node on a board. See
    /// [`Plan::update_node`].
    fn update(
        &self,
        store: &mut Store,
        branches: Option<&mut [Store]>,
        at: (NodeId, usize),
        player: Position,
        reach_own: &[f64],
        reach_other: &[f64],
    ) -> Vec<f64> {
        let mut values = self.update_node(store, branches, at, player, reach_own, reach_other);
        self.even_out(at.1, player, &mut values);
        values
    }

    /// Returns the values of every hand of a player below a node on a board.
    /// See [`Plan::walk_node`].
    fn walk(
        &self,
        store: &Store,
        branches: Option<&[Store]>,
        at: (NodeId, usize),
        player: Position,
        reach_other: &[f64],
    ) -> Pair {
        let mut pair = self.walk_node(store, branches, at, player, reach_other);
        self.even_out(at.1, player, &mut pair.average);
        self.even_out(at.1, player, &mut pair.best);
        pair
    }

    /// Stores the result of an update of a decision of the player: the
    /// regret of every action and the strategy that was played.
    ///
    /// `at` is the block of the decision, the board and the player. `values`
    /// holds the value of every action and the value of the node, per hand.
    /// `mixed` holds the strategy and the reach of the player.
    fn record(
        &self,
        store: &mut Store,
        at: (Block, usize, Position),
        values: (&[Vec<f64>], &[f64]),
        mixed: (&[f64], &[f64]),
    ) {
        let (range, context, player) = at;
        let (action_values, values) = values;
        let (strategy, reach_own) = mixed;
        let hands = values.len();
        // Plain loops over the hands of one action, so that the compiler
        // can work on several hands at once. The discount of the last
        // iteration is applied to the stored values on the way.
        store.regrets.modify(
            range.numbers.clone(),
            self.rounding(context, player, false),
            |regrets| {
                for (regrets, below) in regrets.chunks_exact_mut(hands).zip(action_values) {
                    for ((regret, below), value) in regrets.iter_mut().zip(below).zip(values) {
                        let kept = f64::from(*regret) * self.regret_discount(*regret);
                        *regret = narrow(kept + below - value);
                    }
                }
            },
        );
        let discount = self.sum_discount();
        store
            .sums
            .modify(&range, self.rounding(context, player, true), |sums| {
                let rows = sums
                    .chunks_exact_mut(hands)
                    .zip(strategy.chunks_exact(hands));
                for (sums, probabilities) in rows {
                    for ((sum, reach), probability) in
                        sums.iter_mut().zip(reach_own).zip(probabilities)
                    {
                        *sum = narrow(f64::from(*sum) * discount + reach * probability);
                    }
                }
            });
    }

    /// One CFR update of a player below a node on a board.
    ///
    /// `at` is the node and the board context. `store` holds the values of
    /// the street of the node. `branches` holds the stores of the branches
    /// while the visit is still on the starting street.
    ///
    /// `reach_own` and `reach_other` hold, per hand, the range weight times
    /// the probability that the player's own actions lead to the node. Hands
    /// that contain a dealt card have a reach of 0. Returns the
    /// counterfactual value of every hand of the player.
    fn update_node(
        &self,
        store: &mut Store,
        mut branches: Option<&mut [Store]>,
        at: (NodeId, usize),
        player: Position,
        reach_own: &[f64],
        reach_other: &[f64],
    ) -> Vec<f64> {
        let (node, context) = at;
        if let Some(values) = self.terminal(node, context, player, reach_other) {
            return values;
        }
        let own_hands = &self.subgame.hands[player.index()];
        let other_hands = &self.subgame.hands[player.opponent().index()];
        let (acting, children, offset) = match &self.steps[node] {
            Step::Decision {
                player,
                children,
                offset,
            } => (*player, children, *offset),
            Step::Chance { child } => {
                let nexts = &self.subgame.contexts[context].children;
                let visit = |store: &mut Store, index: usize| {
                    let next = nexts[index];
                    let card = self.dealt_card(context, next);
                    self.update(
                        store,
                        None,
                        (*child, next),
                        player,
                        &without(reach_own, own_hands, card),
                        &without(reach_other, other_hands, card),
                    )
                };
                let below = match branches {
                    // The first card after the start: one store per card.
                    Some(branches) => self.fan_out(branches, visit),
                    // A later card: all cards share the store of the branch.
                    None => (0..nexts.len()).map(|index| visit(store, index)).collect(),
                };
                return self.merge(context, player, below);
            }
            Step::Fold(_) | Step::Showdown(_) => return Vec::new(),
        };
        let hands = self.subgame.hands[acting.index()].len();
        let actions = children.len();
        let range = self.range(offset, context, actions, hands);
        // A locked decision plays its fixed strategy and learns nothing.
        let locked = !self.locked.is_empty() && self.locked.contains(&(node, context));
        let strategy = if locked {
            normalized(&store.sums.read(&range), actions, hands)
        } else {
            matched(&store.regrets.read(range.numbers.clone()), actions, hands)
        };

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
                let below = self.update(
                    store,
                    branches.as_deref_mut(),
                    (child, context),
                    player,
                    reach_own,
                    &reach,
                );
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
            let below = self.update(
                store,
                branches.as_deref_mut(),
                (child, context),
                player,
                &reach,
                reach_other,
            );
            for ((value, below), probability) in values.iter_mut().zip(&below).zip(probabilities) {
                *value += below * probability;
            }
            action_values.push(below);
        }
        if !locked {
            self.record(
                store,
                (range, context, player),
                (&action_values, &values),
                (&strategy, reach_own),
            );
        }
        values
    }

    /// Returns the counterfactual values of every hand of a player below a
    /// node on a board when the other player follows the average strategy:
    /// the values when the player follows the average strategy too, and the
    /// values when the player follows a best response.
    ///
    /// Both sets of values see the same reach of the other player, so they
    /// are equal at terminal nodes and differ only through the player's own
    /// decisions.
    ///
    /// `at`, `store` and `branches` are as in [`Plan::update_node`].
    fn walk_node(
        &self,
        store: &Store,
        branches: Option<&[Store]>,
        at: (NodeId, usize),
        player: Position,
        reach_other: &[f64],
    ) -> Pair {
        let (node, context) = at;
        if let Some(values) = self.terminal(node, context, player, reach_other) {
            return Pair {
                best: values.clone(),
                average: values,
            };
        }
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let (acting, children, offset) = match &self.steps[node] {
            Step::Decision {
                player,
                children,
                offset,
            } => (*player, children, *offset),
            Step::Chance { child } => {
                let nexts = &self.subgame.contexts[context].children;
                let visit = |store: &Store, index: usize| {
                    let next = nexts[index];
                    let card = self.dealt_card(context, next);
                    self.walk(
                        store,
                        None,
                        (*child, next),
                        player,
                        &without(reach_other, other, card),
                    )
                };
                let below: Vec<Pair> = match branches {
                    Some(branches) => {
                        let mut stores: Vec<&Store> = branches.iter().collect();
                        self.fan_out(&mut stores, |store, index| visit(store, index))
                    }
                    None => (0..nexts.len()).map(|index| visit(store, index)).collect(),
                };
                let (average, best) = below
                    .into_iter()
                    .map(|pair| (pair.average, pair.best))
                    .unzip();
                return Pair {
                    average: self.merge(context, player, average),
                    best: self.merge(context, player, best),
                };
            }
            Step::Fold(_) | Step::Showdown(_) => {
                return Pair {
                    average: Vec::new(),
                    best: Vec::new(),
                };
            }
        };
        let hands = self.subgame.hands[acting.index()].len();
        let actions = children.len();
        let block = self.range(offset, context, actions, hands);
        let strategy = normalized(&store.sums.read(&block), actions, hands);

        if acting != player {
            let mut pair = Pair {
                average: vec![0.0; own.len()],
                best: vec![0.0; own.len()],
            };
            for (action, &child) in children.iter().enumerate() {
                let probabilities = &strategy[action * hands..(action + 1) * hands];
                let reach: Vec<f64> = reach_other
                    .iter()
                    .zip(probabilities)
                    .map(|(reach, probability)| reach * probability)
                    .collect();
                let below = self.walk(store, branches, (child, context), player, &reach);
                for (value, below) in pair.average.iter_mut().zip(below.average) {
                    *value += below;
                }
                for (value, below) in pair.best.iter_mut().zip(below.best) {
                    *value += below;
                }
            }
            return pair;
        }

        self.walk_own(
            store,
            branches,
            at,
            player,
            reach_other,
            (children, &strategy),
        )
    }

    /// Returns the values of every hand of a player at a decision of that
    /// player, from the values below each action. `mixed` holds the
    /// children and the average strategy of the decision.
    fn walk_own(
        &self,
        store: &Store,
        branches: Option<&[Store]>,
        at: (NodeId, usize),
        player: Position,
        reach_other: &[f64],
        mixed: (&[NodeId], &[f64]),
    ) -> Pair {
        let (node, context) = at;
        let (children, strategy) = mixed;
        let hands = self.subgame.hands[player.index()].len();
        let locked = !self.locked.is_empty() && self.locked.contains(&(node, context));
        let mut pair = Pair {
            average: vec![0.0; hands],
            best: vec![if locked { 0.0 } else { f64::NEG_INFINITY }; hands],
        };
        for (action, &child) in children.iter().enumerate() {
            let below = self.walk(store, branches, (child, context), player, reach_other);
            let probabilities = &strategy[action * hands..(action + 1) * hands];
            for ((value, below), probability) in pair
                .average
                .iter_mut()
                .zip(below.average)
                .zip(probabilities)
            {
                *value += below * probability;
            }
            if locked {
                // A locked decision is not the player's to change.
                for ((value, below), probability) in
                    pair.best.iter_mut().zip(below.best).zip(probabilities)
                {
                    *value += below * probability;
                }
                continue;
            }
            // A hand on a board is an information set of its own, so the
            // best response picks the best action hand by hand.
            for (value, below) in pair.best.iter_mut().zip(below.best) {
                *value = value.max(below);
            }
        }
        pair
    }
}

/// Returns the block of the choice of a re-solve in the store of the
/// starting street: two actions per hand.
fn choice_block(offset: Offset, hands: usize) -> Block {
    Block {
        numbers: offset.fixed..offset.fixed + 2 * hands,
        weights: offset.weight_fixed..offset.weight_fixed + hands,
    }
}

/// Returns a copy of the reach with 0 for every hand that contains the card.
fn without(reach: &[f64], hands: &Hands, card: u64) -> Vec<f64> {
    reach
        .iter()
        .zip(&hands.masks)
        .map(|(&reach, &mask)| if mask & card == 0 { reach } else { 0.0 })
        .collect()
}

/// Stores a value as a 32-bit float.
#[expect(
    clippy::cast_possible_truncation,
    reason = "regrets and strategy sums are stored with 32 bits to halve the memory"
)]
pub(crate) fn narrow(value: f64) -> f32 {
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
    // Plain loops over the hands of one action, so that the compiler can
    // work on several hands at once.
    let mut totals = vec![0.0; hands];
    for row in stored.chunks_exact(hands) {
        for (total, &value) in totals.iter_mut().zip(row) {
            *total += weight(value);
        }
    }
    // One division per hand instead of one per hand and action.
    for total in &mut totals {
        *total = if *total > 0.0 { 1.0 / *total } else { 0.0 };
    }
    let mut strategy = Vec::with_capacity(actions * hands);
    for row in stored.chunks_exact(hands) {
        strategy.extend(row.iter().zip(&totals).map(|(&value, &inverse)| {
            if inverse > 0.0 {
                weight(value) * inverse
            } else {
                uniform
            }
        }));
    }
    strategy
}

#[cfg(test)]
mod tests {
    use reisko_tree::{BetTree, Street, TreeConfig};

    use super::*;

    #[test]
    fn evening_out_gives_equivalent_hands_the_same_value() {
        let hand = |codes: &str| {
            let cards = Card::parse_list(codes).unwrap();
            ([cards[0], cards[1]], 1.0)
        };
        // Three spades on the board, so diamonds, clubs and hearts are
        // alike. The hands in canonical order: the ace and queen of spades,
        // then queen-jack of hearts, of diamonds and of clubs.
        let subgame = Subgame::new(
            &Card::parse_list("Ks 7s 4s").unwrap(),
            &[hand("As Qs"), hand("Qd Jd"), hand("Qc Jc"), hand("Qh Jh")],
            &[hand("Td Tc"), hand("Td Th"), hand("Tc Th")],
            BetTree::build(&TreeConfig::new(Street::Flop, 100, 200)).unwrap(),
        )
        .unwrap();
        assert_eq!(subgame.symmetry_count(), 6);
        let solver = Solver::new(subgame, Discount::dcfr());
        let plan = solver.plan();
        let evened = |context: usize| {
            let mut values = [1.0, 2.0, 3.0, 4.0];
            plan.even_out(context, Position::OutOfPosition, &mut values);
            values
        };

        // On the flop the three suited hands are in the same situation.
        assert_eq!(evened(0), [1.0, 2.0, 2.0, 2.0]);
        // The first turn card is the two of clubs. Only diamonds and hearts
        // are alike after it.
        let turn = solver.subgame.contexts[0].children[0];
        assert_eq!(evened(turn), [1.0, 2.0, 2.0, 4.0]);
        // After the two of diamonds on the river no two suits are alike.
        let river = solver.subgame.contexts[turn].children[0];
        assert_eq!(evened(river), [1.0, 2.0, 3.0, 4.0]);
        // The other player's three hands are alike on the flop.
        let mut values = [1.0, 2.0, 3.0];
        plan.even_out(0, Position::InPosition, &mut values);
        assert_eq!(values, [1.0, 1.0, 1.0]);
    }
}
