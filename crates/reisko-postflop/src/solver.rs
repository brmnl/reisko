use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};
use std::thread;

use reisko_cards::Card;
use reisko_cfr::{Discount, DiscountFactors};
use reisko_tree::{Action, NodeId, NodeKind, Position};

use crate::hands::{
    Hands, Removal, TRAIL, facing_reach, fold_values, showdown_and_facing, showdown_values,
};
use crate::real::{Real, Work};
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
/// how many threads work on the branches. The default is one thread.
///
/// The threads take the next branch from a shared queue, the largest branch
/// first. With suit isomorphism the branches differ in size, and the queue
/// keeps every thread at work until all branches are done. The threads are
/// started once for each update of a player and once for each walk that
/// computes values. The thread that calls the solver is one of them.
///
/// The result is identical for every number of threads. A branch reads and
/// writes only its own stored values, and the values below the branches are
/// added up in the order of the cards, whichever thread computed them.
///
/// A subgame that starts on the river has no branches and uses one thread.
///
/// The solver uses no randomness and no clock. The same subgame and settings
/// always give the same result.
///
/// # Precision
///
/// An iteration computes with 32-bit numbers: the reach, the values and the
/// strategies of the hands. It uses only operations that every processor
/// rounds the same way, in a fixed order, so the result is the same on
/// every machine. The stored regrets and strategy sums have 32 bits, or 16
/// with compact storage.
///
/// Everything that the solver reports is computed with 64-bit numbers from
/// the stored strategy: the values, the best response, the exploitability
/// and the values of hands and actions. So the accuracy that a solve
/// states does not depend on the rounding of its iterations.
///
/// A reach below the smallest 32-bit number counts as no reach in an
/// iteration: a hand whose weight is more than 44 powers of ten below the
/// largest weight of its range learns nothing. Its reported values are
/// exact.
///
/// The 32 bits put a floor under the exploitability that a solve can
/// reach. It was measured near 0.0002 percent of the starting pot on a game
/// of a few hands, far below the targets of stored data and of live
/// solves. A solve to a target below the floor of its game runs to its
/// iteration limit, and its report states that it did not converge.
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
    /// For every node, the working memory that a walk below it needs. See
    /// [`stack_lens`].
    stack_lens: Vec<usize>,
    /// The working memory of the iterations.
    work: Workspace<Work>,
    /// The last predicted check of the exploitability: its iteration and
    /// what it found, in chips. The next check is predicted from it. See
    /// [`Solver::solve`].
    pub(crate) checked: Option<(u64, f64)>,
    /// The iteration from which the schedule of the predicted checks
    /// counts: that of the last lock or unlock of a decision, or 0. A
    /// remembered check from before it predicts nothing.
    pub(crate) check_origin: u64,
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
        let hands = subgame.hands[0].len().max(subgame.hands[1].len());
        Solver {
            stack_lens: stack_lens(&steps, hands),
            work: Workspace::default(),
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
            checked: None,
            check_origin: 0,
        }
    }

    /// Creates a solver if the memory of its stored values stays within a
    /// limit.
    ///
    /// The limit counts [`Subgame::memory_bytes`], the stored values of
    /// the solve, and nothing else. It does not count what a solve holds on
    /// top of them: the tables of the subgame, which exist before this
    /// call, and the working memory of the iterations and of the checks of
    /// the exploitability. The working memory grows with the number of
    /// threads, which [`Solver::with_threads`] sets after this call, so the
    /// same subgame and limit are accepted for every number of threads.
    /// [`Subgame::memory_bytes`] says what comes on top and has measured
    /// sizes. A caller with a budget for the whole process leaves room for
    /// it.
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
            stack_lens: &self.stack_lens,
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
                    stack_lens: &self.stack_lens,
                    threads: self.threads,
                    choice: self.choice,
                    pending: self.pending,
                    iteration: self.iterations,
                    locked: &self.locked,
                };
                plan.update_root(&mut self.root, &mut self.branches, &mut self.work, player);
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
                    for (reach, &mask) in reach.iter_mut().zip(&hands.masks) {
                        if mask & card != 0 {
                            *reach = 0.0;
                        }
                    }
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
            let below = plan.walk_from(store, branches, (target, context, player), &reach);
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
        self.restart_checks();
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
        let unlocked = self
            .decision_at(node, dealt)
            .is_some_and(|(.., context)| self.locked.remove(&(node, context)));
        if unlocked {
            self.restart_checks();
        }
        unlocked
    }

    /// Lets the schedule of the predicted checks count its iterations from
    /// here. The game has changed, so the exploitability starts from
    /// another level. A check from before this iteration predicts nothing
    /// then: the next check is at the next multiple of 10.
    fn restart_checks(&mut self) {
        self.check_origin = self.iterations;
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
    stack_lens: &'a [usize],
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

    /// Returns the factors that the discount of the last iteration applies
    /// to a stored regret above 0 and to any other stored regret.
    fn regret_discounts(&self) -> (f64, f64) {
        self.pending
            .map_or((1.0, 1.0), |factors| (factors.positive, factors.negative))
    }

    /// Returns the factor that the discount of the last iteration applies
    /// to a stored strategy sum.
    fn sum_discount(&self) -> f64 {
        self.pending.map_or(1.0, |factors| factors.strategy)
    }

    /// Returns the length of the stacks of a walk from the root: the values
    /// at the root and what the visits take.
    fn stack_len(&self) -> usize {
        let hands = &self.subgame.hands;
        2 * hands[0].len().max(hands[1].len()) + self.stack_lens.first().copied().unwrap_or(0)
    }

    /// One CFR update of a player from the start of the subgame.
    ///
    /// In a re-solve one player first chooses for each hand between a fixed
    /// value and playing the subgame. The choice is a decision with two
    /// actions, stored behind the decisions of the starting street.
    fn update_root(
        &self,
        root: &mut Store,
        branches: &mut [Store],
        work: &mut Workspace<Work>,
        player: Position,
    ) {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        work.prepare(self.stack_len(), self.threads);
        let (playing, stack) = work.main.split_at_mut(own.len());
        let shared = &mut work.shared;
        let at = (0, 0, player);
        let Some((fixed, offset)) = self.subgame.fixed.as_ref().zip(self.choice) else {
            let reach = (own.working.as_slice(), other.working.as_slice());
            self.update_start((root, branches), shared, at, reach, playing, stack);
            return;
        };
        let hands = fixed.values.len();
        let range = choice_block(offset, hands);
        let strategy = matched(&root.regrets.read(range.numbers.clone()), 2, hands);
        let (end, play) = strategy.split_at(hands);
        let scaled = |weights: &[f64]| -> Vec<Work> {
            weights
                .iter()
                .zip(play)
                .map(|(weight, probability)| Work::of(weight * probability))
                .collect()
        };
        if player != fixed.player {
            // The other player comes to the subgame with the hands that
            // play.
            let reach_other = scaled(&other.weights);
            let reach = (own.working.as_slice(), reach_other.as_slice());
            self.update_start((root, branches), shared, at, reach, playing, stack);
            return;
        }
        let reach_own = scaled(&own.weights);
        let reach = (reach_own.as_slice(), other.working.as_slice());
        self.update_start((root, branches), shared, at, reach, playing, stack);
        // The fixed value counts against the hands of the other player that
        // fit the hand, like every value of an update.
        let removal = Removal::new(other, &other.weights);
        let ending: Vec<f64> = (0..hands)
            .map(|hand| fixed.values[hand] * removal.compatible(own, hand, &other.weights))
            .collect();
        let (positive, negative) = self.regret_discounts();
        root.regrets.modify(
            range.numbers.clone(),
            self.rounding(0, player, false),
            |regrets| {
                for hand in 0..hands {
                    // The value of playing comes from the walk with its 32
                    // bits. The choice itself is computed with 64 bits.
                    let going_on = playing[hand].wide();
                    let value = end[hand] * ending[hand] + play[hand] * going_on;
                    for (action, below) in [ending[hand], going_on].into_iter().enumerate() {
                        let regret = &mut regrets[action * hands + hand];
                        let discount = if *regret > 0.0 { positive } else { negative };
                        *regret = narrow(f64::from(*regret) * discount + below - value);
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

    /// One CFR update of a player below a node of the starting street, with
    /// the branches below the first dealt card.
    ///
    /// The update has three steps:
    ///
    /// 1. [`Plan::collect_update`] finds the lines below the node that reach
    ///    the first dealt card, and the reach of both players at each.
    /// 2. [`Plan::share`] computes the values below every first card for
    ///    all these lines, on the configured number of threads.
    /// 3. [`Plan::update`] walks the starting street. Where a line reaches
    ///    the first dealt card, [`Plan::gather`] adds up the values of the
    ///    second step.
    ///
    /// The steps compute what one walk in the order of the tree computes,
    /// number by number. The strategy of a decision of the starting street
    /// is read in the first step and again in the third. Nothing changes it
    /// in between: the second step writes to the stores of the branches,
    /// and the third step changes the stored numbers of a decision only
    /// after it has read them. A branch stores the decisions of every line
    /// apart, so the lines of a branch do not depend on each other.
    ///
    /// `stores` holds the store of the starting street and the stores of
    /// the branches. `at`, `reach`, `values` and `stack` are as in
    /// [`Plan::update_node`].
    fn update_start(
        &self,
        stores: (&mut Store, &mut [Store]),
        shared: &mut Shared<Work>,
        at: (NodeId, usize, Position),
        reach: (&[Work], &[Work]),
        values: &mut [Work],
        stack: &mut [Work],
    ) {
        let (root, branches) = stores;
        let (_, context, player) = at;
        let hands = self.subgame.hands[player.index()].len();
        let Shared {
            stacks,
            lines,
            rows,
        } = shared;
        lines.clear();
        // A subgame that starts on the river has no branches.
        if !branches.is_empty() {
            self.collect_update(root, at, reach, stack, lines);
        }
        let count = lines.nodes.len();
        let rows = fit(rows, branches.len() * count * hands);
        // The reach of both players at a line, one list behind the other.
        let both = hands + self.subgame.hands[player.opponent().index()].len();
        let visit = |store: &mut Store, index: usize, rows: &mut [Work], stack: &mut [Work]| {
            let reaches = lines.reach.chunks_exact(both.max(1));
            let lines = lines.nodes.iter().zip(reaches);
            for ((&line, reach), below) in lines.zip(rows.chunks_exact_mut(hands.max(1))) {
                if let Step::Chance { child } = self.steps[line] {
                    let at = (child, context, index, player);
                    self.update_card(store, at, reach.split_at(hands), below, stack);
                }
            }
        };
        self.share(branches, (rows, count * hands), (stack, stacks), visit);
        let mut fork = Fork {
            lines: &lines.nodes,
            rows,
        };
        self.update(root, Some(&mut fork), at, reach, values, stack);
    }

    /// Finds the lines below a node of the starting street that reach the
    /// first dealt card: adds the node of each to `lines`, in the order of
    /// the tree, and behind it the reach of the player and the reach of the
    /// other player there.
    ///
    /// The reach is computed as [`Plan::player_acts`] and
    /// [`Plan::other_acts`] compute it: from the same stored numbers, with
    /// the same operations. `store` is the store of the starting street.
    /// The other arguments are as in [`Plan::update_node`].
    fn collect_update(
        &self,
        store: &Store,
        at: (NodeId, usize, Position),
        reach: (&[Work], &[Work]),
        stack: &mut [Work],
        lines: &mut Lines<Work>,
    ) {
        let (node, context, player) = at;
        match &self.steps[node] {
            Step::Decision {
                player: acting,
                children,
                offset,
            } => {
                let Acting {
                    strategy,
                    scaled,
                    stack,
                    ..
                } = self.acting(store, at, (*acting, children, *offset), stack);
                let rows = strategy.chunks_exact(scaled.len().max(1));
                for (&child, probabilities) in children.iter().zip(rows) {
                    // No line goes on below a fold or a showdown.
                    if matches!(self.steps[child], Step::Fold(_) | Step::Showdown(_)) {
                        continue;
                    }
                    let at = (child, context, player);
                    let reach = if *acting == player {
                        scale(reach.0, probabilities, scaled);
                        (&*scaled, reach.1)
                    } else {
                        scale(reach.1, probabilities, scaled);
                        (reach.0, &*scaled)
                    };
                    self.collect_update(store, at, reach, stack, lines);
                }
            }
            Step::Chance { .. } => {
                lines.nodes.push(node);
                lines.reach.extend_from_slice(reach.0);
                lines.reach.extend_from_slice(reach.1);
            }
            Step::Fold(_) | Step::Showdown(_) => {}
        }
    }

    /// One CFR update of a player below one next card of a board.
    ///
    /// `at` is the node below the card, the board before the card, the
    /// index of the card among the next cards that are solved, and the
    /// player. `reach` holds the reach of the player and of the other
    /// player before the card. `below` gets the values of the hands of the
    /// player.
    fn update_card(
        &self,
        store: &mut Store,
        at: (NodeId, usize, usize, Position),
        reach: (&[Work], &[Work]),
        below: &mut [Work],
        stack: &mut [Work],
    ) {
        let (child, context, index, player) = at;
        let own_hands = &self.subgame.hands[player.index()];
        let other_hands = &self.subgame.hands[player.opponent().index()];
        let next = self.subgame.contexts[context].children[index];
        let card = self.dealt_card(context, next);
        let (kept_own, stack) = stack.split_at_mut(own_hands.len());
        let (kept_other, stack) = stack.split_at_mut(other_hands.len());
        without(reach.0, own_hands, card, kept_own);
        without(reach.1, other_hands, card, kept_other);
        let at = (child, next, player);
        self.update(store, None, at, (kept_own, kept_other), below, stack);
    }

    /// Returns the values of every hand of a player from the start of the
    /// subgame, with the choice of a re-solve. See [`Plan::update_root`].
    fn walk_root(&self, root: &Store, branches: &[Store], player: Position) -> Pair {
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let at = (0, 0, player);
        let Some((fixed, offset)) = self.subgame.fixed.as_ref().zip(self.choice) else {
            return self.walk_from(root, Some(branches), at, &other.weights);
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
            return self.walk_from(root, Some(branches), at, &reach);
        }
        let mut pair = self.walk_from(root, Some(branches), at, &other.weights);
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

    /// Deals the next card of a board: adds the values below every next
    /// card and scales them by the probability of a card.
    ///
    /// `at` is the board and the player. `values` gets the values of the
    /// player, as one list with a value for every hand or as two such
    /// lists. `visit` writes the values below one next card that is solved.
    /// It gets the store, the index of the card, the place for the values
    /// and a stack.
    ///
    /// The first card after the start is not dealt here. Its values are
    /// computed for all lines at once and added up by [`Plan::gather`].
    fn deal<S, R: Real>(
        &self,
        store: &mut S,
        at: (usize, Position),
        values: &mut [R],
        stack: &mut [R],
        visit: impl Fn(&mut S, usize, &mut [R], &mut [R]),
    ) {
        let (context, player) = at;
        let count = self.subgame.contexts[context].children.len();
        let width = values.len();
        values.fill(R::ZERO);
        if count == 0 || width == 0 {
            return;
        }
        let (below, stack) = stack.split_at_mut(width);
        for index in 0..count {
            visit(store, index, below, stack);
            self.add_below((context, index, player), below, values);
        }
        let probability = R::of(self.deal_probability(context));
        for value in values {
            *value *= probability;
        }
    }

    /// Deals the first card after the start of the subgame at a line of the
    /// starting street: adds the values below every first card and scales
    /// them by the probability of a card.
    ///
    /// The values below the cards are in `fork`. [`Plan::share`] computed
    /// them before this walk. They are added up in the order of the cards,
    /// whichever thread computed them. So the result does not depend on the
    /// number of threads. `at` is the node of the line, the board and the
    /// player. `values` is as in [`Plan::deal`].
    fn gather<R: Real>(
        &self,
        fork: &mut Fork<'_, R>,
        at: (NodeId, usize, Position),
        values: &mut [R],
    ) {
        let (node, context, player) = at;
        let width = values.len();
        values.fill(R::ZERO);
        // The first step found every line that this walk comes to.
        let Some(line) = fork.lines.iter().position(|&line| line == node) else {
            return;
        };
        if width == 0 {
            return;
        }
        let cards = fork.rows.chunks_exact_mut(fork.lines.len() * width);
        for (index, rows) in cards.enumerate() {
            let below = &mut rows[line * width..(line + 1) * width];
            self.add_below((context, index, player), below, values);
        }
        let probability = R::of(self.deal_probability(context));
        for value in values {
            *value *= probability;
        }
    }

    /// Calls `visit` once for every branch below the first dealt card: with
    /// the store of the branch, the index of its card, its part of `rows`
    /// and a stack.
    ///
    /// `rows` holds the same count of numbers for every branch, and comes
    /// with that count. `stacks` holds the stack of the calling thread and
    /// the stacks of the other threads.
    ///
    /// The threads take the next branch from a shared queue, the largest
    /// branch first, until the queue is empty. So no thread waits while
    /// another still has several branches to go, whatever the sizes of the
    /// branches are and however the system gives the threads time. The
    /// calling thread takes branches too. The threads are started once for
    /// all lines of the starting street, not once for every line.
    ///
    /// A visit reads and writes only the store and the rows of its branch.
    /// So the result does not depend on which thread takes which branch, or
    /// in which order.
    fn share<S: Send, R: Real>(
        &self,
        stores: &mut [S],
        rows: (&mut [R], usize),
        stacks: (&mut [R], &mut [Vec<R>]),
        visit: impl Fn(&mut S, usize, &mut [R], &mut [R]) + Sync,
    ) {
        let (rows, stride) = rows;
        let (stack, others) = stacks;
        if rows.is_empty() {
            return;
        }
        let threads = self.threads.min(stores.len()).min(others.len() + 1);
        let branches = stores.iter_mut().zip(rows.chunks_exact_mut(stride.max(1)));
        if threads <= 1 {
            for (index, (store, rows)) in branches.enumerate() {
                visit(store, index, rows, stack);
            }
            return;
        }
        // The size of a branch is its number of boards with two dealt
        // cards.
        let size = |index: usize| self.subgame.rivers.get(index).copied().unwrap_or(0);
        let queue = Queue::new(branches, size);
        let serve = |stack: &mut [R]| {
            while let Some((index, (store, rows))) = queue.take() {
                visit(store, index, rows, stack);
            }
        };
        let serve = &serve;
        thread::scope(|scope| {
            for stack in others.iter_mut().take(threads - 1) {
                scope.spawn(move || serve(stack));
            }
            serve(stack);
        });
    }

    /// Adds the values below one next card of a board to the values of the
    /// board. `at` is the board, the index of the card among the next cards
    /// that are solved, and the player. `below` and `values` hold one or two
    /// lists with a value for every hand of the player.
    ///
    /// A card that is not solved has the values of the card that stands for
    /// it, with the hands renamed by the symmetry between the two. This
    /// holds because the reach of both players is symmetric too: the
    /// strategies start symmetric and every update keeps them so. See
    /// [`Plan::even_out`].
    fn add_below<R: Real>(&self, at: (usize, usize, Position), below: &mut [R], values: &mut [R]) {
        let (context, index, player) = at;
        let own = &self.subgame.hands[player.index()];
        let current = &self.subgame.contexts[context];
        let card = self.dealt_card(context, current.children[index]);
        let lists = below
            .chunks_exact_mut(own.len())
            .zip(values.chunks_exact_mut(own.len()));
        for (below, values) in lists {
            // A hand that holds the card is not dealt on this board.
            for (below, &mask) in below.iter_mut().zip(&own.masks) {
                if mask & card != 0 {
                    *below = R::ZERO;
                }
            }
            for &(_, symmetry) in &current.members[index] {
                if symmetry == 0 {
                    for (value, below) in values.iter_mut().zip(below.iter()) {
                        *value += *below;
                    }
                } else {
                    let renamed = &self.subgame.symmetries[symmetry].hands[player.index()];
                    for (value, &image) in values.iter_mut().zip(renamed) {
                        *value += below[image];
                    }
                }
            }
        }
    }

    /// Computes the value of a showdown for every hand of a player. Before
    /// the river the remaining cards are dealt first.
    fn showdown<R: Real>(
        &self,
        at: (usize, Position),
        payoffs: [f64; 3],
        reach_other: &[R],
        values: &mut [R],
        stack: &mut [R],
    ) {
        let (context, player) = at;
        if let Some(sweeps) = &self.subgame.contexts[context].sweeps {
            showdown_values(payoffs, &sweeps[player.index()], reach_other, values, stack);
            return;
        }
        let other = &self.subgame.hands[player.opponent().index()];
        let nexts = &self.subgame.contexts[context].children;
        let visit = |(): &mut (), index: usize, below: &mut [R], stack: &mut [R]| {
            let (kept, stack) = stack.split_at_mut(other.len());
            let card = self.dealt_card(context, nexts[index]);
            without(reach_other, other, card, kept);
            self.showdown((nexts[index], player), payoffs, kept, below, stack);
        };
        self.deal(&mut (), at, values, stack, visit);
    }

    /// Gives every hand the value of the lowest hand among the hands that
    /// a symmetry of the board maps it to. `values` holds one or two lists
    /// with a value for every hand of the player.
    ///
    /// These hands are in the same situation, so their values are equal up
    /// to rounding. Making them equal bit for bit keeps regrets, strategies
    /// and reach exactly symmetric. Without this, rounding could break a tie
    /// between two actions differently for two such hands, and the values
    /// that a card takes over from an equivalent card would no longer fit.
    fn even_out<R: Real>(&self, context: usize, player: Position, values: &mut [R]) {
        if let Some(lowest) = &self.subgame.contexts[context].lowest {
            let lowest = &lowest[player.index()];
            for values in values.chunks_exact_mut(lowest.len().max(1)) {
                for (hand, &low) in lowest.iter().enumerate() {
                    if low != hand {
                        values[hand] = values[low];
                    }
                }
            }
        }
    }

    /// One CFR update of a player below a node on a board. See
    /// [`Plan::update_node`].
    fn update(
        &self,
        store: &mut Store,
        fork: Option<&mut Fork<'_, Work>>,
        at: (NodeId, usize, Position),
        reach: (&[Work], &[Work]),
        values: &mut [Work],
        stack: &mut [Work],
    ) {
        let reach = Reach {
            own: reach.0,
            other: reach.1,
            facing: None,
        };
        self.update_with(store, fork, at, reach, values, stack);
    }

    /// One CFR update of a player below a node on a board, with what the
    /// visit above knows about the reach that the hands of the player face.
    /// See [`Plan::update_node`].
    fn update_with(
        &self,
        store: &mut Store,
        fork: Option<&mut Fork<'_, Work>>,
        at: (NodeId, usize, Position),
        reach: Reach<'_>,
        values: &mut [Work],
        stack: &mut [Work],
    ) {
        self.update_node(store, fork, at, reach, &mut *values, stack);
        self.even_out(at.1, at.2, values);
    }

    /// Computes the values of every hand of a player below a node on a
    /// board. See [`Plan::walk_node`].
    fn walk(
        &self,
        store: &mut &Store,
        fork: Option<&mut Fork<'_, f64>>,
        at: (NodeId, usize, Position),
        reach_other: &[f64],
        pair: &mut [f64],
        stack: &mut [f64],
    ) {
        self.walk_node(store, fork, at, reach_other, pair, stack);
        self.even_out(at.1, at.2, pair);
    }

    /// Stores the result of an update of a decision of the player: the
    /// regret of every action and the strategy that was played.
    ///
    /// `at` is the block of the decision, the board and the player. `values`
    /// holds the value of every action, action by action, and the value of
    /// the node, per hand. `mixed` holds the strategy and the reach of the
    /// player.
    fn record(
        &self,
        store: &mut Store,
        at: (Block, usize, Position),
        values: (&[Work], &[Work]),
        mixed: (&[Work], &[Work]),
    ) {
        let (range, context, player) = at;
        let (action_values, values) = values;
        let (strategy, reach_own) = mixed;
        let hands = values.len();
        // Plain loops over the hands of one action, so that the compiler
        // can work on several hands at once. The discount of the last
        // iteration is applied to the stored values on the way. The
        // closures hold the factors themselves, not references to them.
        let (positive, negative) = self.regret_discounts();
        let (positive, negative) = (Work::of(positive), Work::of(negative));
        store.regrets.modify(
            range.numbers.clone(),
            self.rounding(context, player, false),
            move |regrets| {
                let rows = regrets
                    .chunks_exact_mut(hands)
                    .zip(action_values.chunks_exact(hands));
                for (regrets, below) in rows {
                    for ((regret, below), value) in regrets.iter_mut().zip(below).zip(values) {
                        let discount = if *regret > 0.0 { positive } else { negative };
                        *regret = *regret * discount + below - value;
                    }
                }
            },
        );
        let discount = Work::of(self.sum_discount());
        store
            .sums
            .modify(&range, self.rounding(context, player, true), move |sums| {
                let rows = sums
                    .chunks_exact_mut(hands)
                    .zip(strategy.chunks_exact(hands));
                for (sums, probabilities) in rows {
                    for ((sum, reach), probability) in
                        sums.iter_mut().zip(reach_own).zip(probabilities)
                    {
                        *sum = *sum * discount + reach * probability;
                    }
                }
            });
    }

    /// One CFR update of a player below a node on a board.
    ///
    /// `at` is the node, the board context and the player. `store` holds
    /// the values of the street of the node. `fork` holds the stores of the
    /// branches while the visit is still on the starting street.
    ///
    /// `reach` holds, per hand of the player and per hand of the other
    /// player, the range weight times the probability that the own actions
    /// of that player lead to the node. Hands that contain a dealt card have
    /// a reach of 0. `values` gets the counterfactual value of every hand
    /// of the player. `stack` is the working memory of the visit and of the
    /// visits below it.
    ///
    /// # The reach that a hand faces
    ///
    /// A fold pays every hand of the player the same number of chips against
    /// every hand of the other player. So its value is the payoff times the
    /// reach that the hand faces: the reach of the other player's hands that
    /// can be held at the same time. On a board of five cards, most folds
    /// get this reach from sums that the visits around them have already,
    /// and need no pass over the hands of their own:
    ///
    /// - At a decision of the player, the reach of the other player is the
    ///   same below every action. The sweep of a showdown below adds it up
    ///   on its way. It is the value of a fold of the player, and it is
    ///   handed to the decisions of the other player below, in `reach`.
    /// - At a decision of the other player, the shares of the actions of a
    ///   hand add up to 1. So the reach that a hand faces below the fold is
    ///   what the other actions leave of the reach that it faces at the
    ///   decision. The visits below the other actions report theirs: a
    ///   showdown from its sweep, and a decision of the player as above.
    ///
    /// The sums are the same up to rounding, and added up in another order
    /// than by a pass of a fold.
    ///
    /// A fold of the other player is left out of the visits only if the
    /// reach at its decision is known and every other action leads to a
    /// showdown or to a decision of the player. In a tree of
    /// [`reisko_tree::BetTree`] the players take turns and a board of five
    /// cards has no card left to deal, so this holds for every fold of the
    /// other player below a decision of the player on such a board. Any
    /// other fold is valued by a pass over the hands of its own.
    fn update_node(
        &self,
        store: &mut Store,
        fork: Option<&mut Fork<'_, Work>>,
        at: (NodeId, usize, Position),
        reach: Reach<'_>,
        values: &mut [Work],
        stack: &mut [Work],
    ) {
        let (node, context, player) = at;
        let own_hands = &self.subgame.hands[player.index()];
        let other_hands = &self.subgame.hands[player.opponent().index()];
        match &self.steps[node] {
            Step::Decision {
                player: acting,
                children,
                offset,
            } => {
                let visit = self.acting(store, at, (*acting, children, *offset), stack);
                if *acting == player {
                    let out = Filled {
                        values,
                        facing: None,
                    };
                    self.player_acts(store, fork, at, reach, out, visit);
                } else {
                    self.other_acts(store, fork, at, reach, values, visit);
                }
            }
            Step::Chance { child } => {
                if let Some(fork) = fork {
                    return self.gather(fork, at, values);
                }
                let reach = (reach.own, reach.other);
                let visit =
                    |store: &mut Store, index: usize, below: &mut [Work], stack: &mut [Work]| {
                        let at = (*child, context, index, player);
                        self.update_card(store, at, reach, below, stack);
                    };
                self.deal(store, (context, player), values, stack, visit);
            }
            Step::Fold(payoffs) => {
                let payoff = payoffs[player.index()];
                fold_values(payoff, own_hands, other_hands, reach.other, values);
            }
            Step::Showdown(payoffs) => {
                let payoffs = payoffs[player.index()];
                self.showdown((context, player), payoffs, reach.other, values, stack);
            }
        }
    }

    /// Reads the strategy of a decision on a board for a visit of an
    /// update. `at` is the node, the board and the player of the update.
    /// `decision` is the player who acts, the nodes below the actions and
    /// the place of the decision in the store. The strategy and what the
    /// visit works with are taken from `stack`.
    fn acting<'a>(
        &'a self,
        store: &Store,
        at: (NodeId, usize, Position),
        decision: (Position, &'a [NodeId], Offset),
        stack: &'a mut [Work],
    ) -> Acting<'a> {
        let (node, context, player) = at;
        let (acting, children, offset) = decision;
        let hands = self.subgame.hands[acting.index()].len();
        let actions = children.len();
        let range = self.range(offset, context, actions, hands);
        let (strategy, stack) = stack.split_at_mut(actions * hands);
        let (scaled, stack) = stack.split_at_mut(hands);
        let (wide, stack) = stack.split_at_mut(actions * hands);
        // A locked decision plays its fixed strategy and learns nothing.
        let locked = !self.locked.is_empty() && self.locked.contains(&(node, context));
        if locked {
            let sums = store.sums.read_into(&range, wide);
            strategy_from(sums, wide, |sum| sum, strategy, scaled);
        } else {
            let regrets = store.regrets.read_into(range.numbers.clone(), wide);
            strategy_from(regrets, wide, positive, strategy, scaled);
        }
        Acting {
            children,
            strategy,
            scaled,
            stack,
            learns: (acting == player && !locked).then_some(range),
        }
    }

    /// Visits a decision of the other player in an update: the strategy of
    /// the other player scales their reach below every action, and the
    /// values of the player below the actions add up.
    ///
    /// If the visit above knows the reach that the hands of the player
    /// face, and every other action can report its part of it, a fold of
    /// the other player is not visited. Its value comes from what the other
    /// actions leave of that reach. See [`Plan::update_node`].
    fn other_acts(
        &self,
        store: &mut Store,
        mut fork: Option<&mut Fork<'_, Work>>,
        at: (NodeId, usize, Position),
        reach: Reach<'_>,
        values: &mut [Work],
        visit: Acting<'_>,
    ) {
        let (_, context, player) = at;
        let Acting {
            children,
            strategy,
            scaled,
            stack,
            ..
        } = visit;
        let hands = scaled.len();
        values.fill(0.0);
        let (below, stack) = stack.split_at_mut(values.len());
        // The fold that is not visited: its place among the actions, its
        // payoff, the reach that the hands face at this decision, and the
        // sweep of the showdowns of the board.
        let sweeps = self.subgame.contexts[context].sweeps.as_ref();
        let fold = reach.facing.zip(sweeps).and_then(|(known, sweeps)| {
            let mut folds = children.iter().enumerate();
            let (place, payoff) = folds.find_map(|(index, &child)| match &self.steps[child] {
                Step::Fold(payoffs) => Some((index, Work::of(payoffs[player.index()]))),
                _ => None,
            })?;
            // Every other action reports the reach below it.
            let mut rest = children.iter().enumerate();
            let reported = rest.all(|(index, &child)| {
                index == place
                    || match &self.steps[child] {
                        Step::Showdown(_) => true,
                        Step::Decision { player: acting, .. } => *acting == player,
                        Step::Fold(_) | Step::Chance { .. } => false,
                    }
            });
            reported.then_some((place, payoff, known, &sweeps[player.index()]))
        });
        // What the actions that are visited leave of the reach, and the
        // part of one action.
        let width = if fold.is_some() { values.len() } else { 0 };
        let (left, stack) = stack.split_at_mut(width);
        let (part, stack) = stack.split_at_mut(width);
        if let Some((_, _, known, _)) = fold {
            left.copy_from_slice(known);
        }
        let rows = children.iter().zip(strategy.chunks_exact(hands));
        for (index, (&child, probabilities)) in rows.enumerate() {
            if fold.is_some_and(|(place, ..)| place == index) {
                continue;
            }
            scale(reach.other, probabilities, scaled);
            let at = (child, context, player);
            let reach = Reach {
                own: reach.own,
                other: &*scaled,
                facing: None,
            };
            match (fold, &self.steps[child]) {
                (Some((.., sweep)), Step::Showdown(payoffs)) => {
                    let payoffs = payoffs[player.index()];
                    let out = (&mut *below, &mut *part);
                    showdown_and_facing(payoffs, sweep, reach.other, out, stack);
                    self.even_out(context, player, below);
                }
                // With a fold that is not visited, a decision below is one
                // of the player.
                (
                    Some(_),
                    Step::Decision {
                        children, offset, ..
                    },
                ) => {
                    let visit = self.acting(store, at, (player, children, *offset), stack);
                    let out = Filled {
                        values: &mut *below,
                        facing: Some(&mut *part),
                    };
                    self.player_acts(store, fork.as_deref_mut(), at, reach, out, visit);
                    self.even_out(context, player, below);
                }
                _ => self.update_with(store, fork.as_deref_mut(), at, reach, below, stack),
            }
            for (value, below) in values.iter_mut().zip(below.iter()) {
                *value += below;
            }
            for (left, part) in left.iter_mut().zip(part.iter()) {
                *left -= part;
            }
        }
        if let Some((_, payoff, ..)) = fold {
            for (value, left) in values.iter_mut().zip(left.iter()) {
                *value += payoff * left;
            }
        }
    }

    /// Visits a decision of the player in an update: computes the values
    /// below every action and the value of the decision under the current
    /// strategy, and stores the regrets and the strategy if the decision
    /// learns.
    ///
    /// The reach that the hands of the player face is computed once here,
    /// if the visit above asks for it, or on a board of five cards if a
    /// fold below can use it. See [`Plan::update_node`].
    fn player_acts(
        &self,
        store: &mut Store,
        mut fork: Option<&mut Fork<'_, Work>>,
        at: (NodeId, usize, Position),
        reach: Reach<'_>,
        out: Filled<'_>,
        visit: Acting<'_>,
    ) {
        let (_, context, player) = at;
        let Filled {
            values,
            facing: asked,
        } = out;
        let Acting {
            children,
            strategy,
            scaled,
            stack,
            learns,
        } = visit;
        let hands = values.len();
        let (action_values, stack) = stack.split_at_mut(children.len() * hands);
        let sweeps = self.subgame.contexts[context].sweeps.as_ref();
        // A fold can use the reach if the player folds here, or if the
        // other player folds right below an action.
        let is_fold = |node: NodeId| matches!(self.steps[node], Step::Fold(_));
        let folds = children.iter().any(|&child| match &self.steps[child] {
            Step::Decision { children, .. } => children.iter().any(|&below| is_fold(below)),
            _ => is_fold(child),
        });
        let needed = asked.is_some() || (sweeps.is_some() && folds);
        let (known, stack) = stack.split_at_mut(if needed { hands } else { 0 });
        // The showdown whose sweep has given the reach, if there is one.
        let mut shown = None;
        if needed {
            let mut showdowns = children.iter().enumerate();
            let showdown = showdowns.find_map(|(index, &child)| match &self.steps[child] {
                Step::Showdown(payoffs) => Some((index, payoffs[player.index()])),
                _ => None,
            });
            if let (Some((index, payoffs)), Some(sweeps)) = (showdown, sweeps) {
                let below = &mut action_values[index * hands..(index + 1) * hands];
                let sweep = &sweeps[player.index()];
                let out = (&mut *below, &mut *known);
                showdown_and_facing(payoffs, sweep, reach.other, out, stack);
                self.even_out(context, player, below);
                shown = Some(index);
            } else {
                let own = &self.subgame.hands[player.index()];
                let other = &self.subgame.hands[player.opponent().index()];
                facing_reach(own, other, reach.other, known);
            }
            // Hands that are alike face the same reach, bit for bit, so
            // that their folds are worth the same.
            self.even_out(context, player, known);
        }
        let facing = needed.then_some(&*known);
        let rows = strategy
            .chunks_exact(hands)
            .zip(action_values.chunks_exact_mut(hands));
        for (index, (&child, (probabilities, below))) in children.iter().zip(rows).enumerate() {
            if shown == Some(index) {
                continue;
            }
            if let (Step::Fold(payoffs), Some(known)) = (&self.steps[child], facing) {
                let payoff = Work::of(payoffs[player.index()]);
                for (below, known) in below.iter_mut().zip(known) {
                    *below = payoff * known;
                }
                continue;
            }
            // A fold and a showdown value the hands of the player against
            // the reach of the other player alone. They never read the
            // reach of the player, so it is not scaled for them.
            let ends = matches!(self.steps[child], Step::Fold(_) | Step::Showdown(_));
            let own: &[Work] = if ends {
                &[]
            } else {
                scale(reach.own, probabilities, scaled);
                scaled
            };
            let reach = Reach {
                own,
                other: reach.other,
                facing,
            };
            let at = (child, context, player);
            self.update_with(store, fork.as_deref_mut(), at, reach, below, stack);
        }
        // What is asked for is needed, so it is known.
        if let Some(asked) = asked {
            asked.copy_from_slice(known);
        }
        values.fill(0.0);
        let rows = strategy
            .chunks_exact(hands)
            .zip(action_values.chunks_exact(hands));
        for (probabilities, below) in rows {
            for ((value, below), probability) in values.iter_mut().zip(below).zip(probabilities) {
                *value += below * probability;
            }
        }
        if let Some(range) = learns {
            self.record(
                store,
                (range, context, player),
                (action_values, values),
                (strategy, reach.own),
            );
        }
    }

    /// Returns the values of every hand of a player below a node on a
    /// board, from a walk with working memory of its own. See
    /// [`Plan::walk_node`].
    fn walk_from(
        &self,
        store: &Store,
        branches: Option<&[Store]>,
        at: (NodeId, usize, Position),
        reach_other: &[f64],
    ) -> Pair {
        let hands = self.subgame.hands[at.2.index()].len();
        let len = 2 * hands + self.stack_lens.get(at.0).copied().unwrap_or(0);
        let threads = if branches.is_some() { self.threads } else { 1 };
        let mut work = Workspace::<f64>::new(len, threads);
        let (pair, stack) = work.main.split_at_mut(2 * hands);
        match branches {
            Some(branches) => {
                let shared = &mut work.shared;
                self.walk_start((store, branches), shared, at, reach_other, pair, stack);
            }
            None => self.walk(&mut &*store, None, at, reach_other, pair, stack),
        }
        let (average, best) = pair.split_at(hands);
        Pair {
            average: average.to_vec(),
            best: best.to_vec(),
        }
    }

    /// Computes the values of every hand of a player below a node of the
    /// starting street, with the branches below the first dealt card.
    ///
    /// The walk has the three steps of [`Plan::update_start`], with
    /// [`Plan::collect_walk`] as the first and [`Plan::walk`] as the third.
    /// It changes no stored number.
    ///
    /// `stores` holds the store of the starting street and the stores of
    /// the branches. The other arguments are as in [`Plan::walk_node`].
    fn walk_start(
        &self,
        stores: (&Store, &[Store]),
        shared: &mut Shared<f64>,
        at: (NodeId, usize, Position),
        reach_other: &[f64],
        pair: &mut [f64],
        stack: &mut [f64],
    ) {
        let (root, branches) = stores;
        let (_, context, player) = at;
        let other = self.subgame.hands[player.opponent().index()].len();
        let width = pair.len();
        let Shared {
            stacks,
            lines,
            rows,
        } = shared;
        lines.clear();
        // A subgame that starts on the river has no branches.
        if !branches.is_empty() {
            self.collect_walk(root, at, reach_other, stack, lines);
        }
        let count = lines.nodes.len();
        let rows = fit(rows, branches.len() * count * width);
        let visit = |store: &mut &Store, index: usize, rows: &mut [f64], stack: &mut [f64]| {
            let reaches = lines.reach.chunks_exact(other.max(1));
            let lines = lines.nodes.iter().zip(reaches);
            for ((&line, reach), below) in lines.zip(rows.chunks_exact_mut(width.max(1))) {
                if let Step::Chance { child } = self.steps[line] {
                    let at = (child, context, index, player);
                    self.walk_card(store, at, reach, below, stack);
                }
            }
        };
        let mut branches: Vec<&Store> = branches.iter().collect();
        self.share(&mut branches, (rows, count * width), (stack, stacks), visit);
        let mut fork = Fork {
            lines: &lines.nodes,
            rows,
        };
        self.walk(&mut &*root, Some(&mut fork), at, reach_other, pair, stack);
    }

    /// Finds the lines below a node of the starting street that reach the
    /// first dealt card: adds the node of each to `lines`, in the order of
    /// the tree, and behind it the reach of the other player there.
    ///
    /// The reach is computed as [`Plan::walk_node`] computes it: from the
    /// same stored numbers, with the same operations. `store` is the store
    /// of the starting street. The other arguments are as in
    /// [`Plan::walk_node`].
    fn collect_walk(
        &self,
        store: &Store,
        at: (NodeId, usize, Position),
        reach_other: &[f64],
        stack: &mut [f64],
        lines: &mut Lines<f64>,
    ) {
        let (node, context, player) = at;
        match &self.steps[node] {
            Step::Decision {
                player: acting,
                children,
                offset,
            } => {
                // No line goes on below a fold or a showdown.
                let ends =
                    |child: NodeId| matches!(self.steps[child], Step::Fold(_) | Step::Showdown(_));
                if *acting == player {
                    // The actions of the player leave the reach of the
                    // other player as it is.
                    for &child in children {
                        if !ends(child) {
                            let at = (child, context, player);
                            self.collect_walk(store, at, reach_other, stack, lines);
                        }
                    }
                    return;
                }
                let decision = (*acting, children.len(), *offset);
                let (strategy, scaled, stack) = self.averaged(store, context, decision, stack);
                let rows = strategy.chunks_exact(scaled.len().max(1));
                for (&child, probabilities) in children.iter().zip(rows) {
                    if !ends(child) {
                        scale(reach_other, probabilities, scaled);
                        self.collect_walk(store, (child, context, player), scaled, stack, lines);
                    }
                }
            }
            Step::Chance { .. } => {
                lines.nodes.push(node);
                lines.reach.extend_from_slice(reach_other);
            }
            Step::Fold(_) | Step::Showdown(_) => {}
        }
    }

    /// Computes the values of every hand of a player below one next card of
    /// a board when the other player follows the average strategy.
    ///
    /// `at` is the node below the card, the board before the card, the
    /// index of the card among the next cards that are solved, and the
    /// player. `reach_other` is the reach of the other player before the
    /// card. `below` gets the two lists of values of [`Plan::walk_node`].
    fn walk_card(
        &self,
        store: &mut &Store,
        at: (NodeId, usize, usize, Position),
        reach_other: &[f64],
        below: &mut [f64],
        stack: &mut [f64],
    ) {
        let (child, context, index, player) = at;
        let other = &self.subgame.hands[player.opponent().index()];
        let next = self.subgame.contexts[context].children[index];
        let (kept, stack) = stack.split_at_mut(other.len());
        without(reach_other, other, self.dealt_card(context, next), kept);
        self.walk(store, None, (child, next, player), kept, below, stack);
    }

    /// Reads the average strategy of a decision on a board for a walk.
    ///
    /// `decision` is the player who acts, the number of actions and the
    /// place of the decision in the store. Returns the strategy, action by
    /// action, a place for the reach below an action, and the rest of the
    /// stack.
    fn averaged<'a>(
        &self,
        store: &Store,
        context: usize,
        decision: (Position, usize, Offset),
        stack: &'a mut [f64],
    ) -> (&'a [f64], &'a mut [f64], &'a mut [f64]) {
        let (acting, actions, offset) = decision;
        let hands = self.subgame.hands[acting.index()].len();
        let block = self.range(offset, context, actions, hands);
        let (strategy, stack) = stack.split_at_mut(actions * hands);
        let (scaled, stack) = stack.split_at_mut(hands);
        let (wide, stack) = stack.split_at_mut(actions * hands);
        let sums = store.sums.read_into(&block, wide);
        strategy_from(sums, wide, |sum| sum, strategy, scaled);
        (strategy, scaled, stack)
    }

    /// Computes the counterfactual values of every hand of a player below a
    /// node on a board when the other player follows the average strategy.
    ///
    /// `pair` gets two lists with a value for every hand of the player: the
    /// values when the player follows the average strategy too, and behind
    /// them the values when the player follows a best response.
    ///
    /// Both lists see the same reach of the other player, so they are equal
    /// at terminal nodes and differ only through the player's own
    /// decisions.
    ///
    /// `at`, `store`, `fork` and `stack` are as in [`Plan::update_node`].
    fn walk_node<'s>(
        &self,
        store: &mut &'s Store,
        mut fork: Option<&mut Fork<'_, f64>>,
        at: (NodeId, usize, Position),
        reach_other: &[f64],
        pair: &mut [f64],
        stack: &mut [f64],
    ) {
        let (node, context, player) = at;
        let own = &self.subgame.hands[player.index()];
        let other = &self.subgame.hands[player.opponent().index()];
        let (acting, children, offset) = match &self.steps[node] {
            Step::Decision {
                player,
                children,
                offset,
            } => (*player, children, *offset),
            Step::Chance { child } => {
                if let Some(fork) = fork {
                    return self.gather(fork, at, pair);
                }
                let visit =
                    |store: &mut &'s Store, index: usize, below: &mut [f64], stack: &mut [f64]| {
                        let at = (*child, context, index, player);
                        self.walk_card(store, at, reach_other, below, stack);
                    };
                return self.deal(store, (context, player), pair, stack, visit);
            }
            Step::Fold(payoffs) => {
                let (average, best) = pair.split_at_mut(own.len());
                fold_values(payoffs[player.index()], own, other, reach_other, average);
                return best.copy_from_slice(average);
            }
            Step::Showdown(payoffs) => {
                let (average, best) = pair.split_at_mut(own.len());
                let payoffs = payoffs[player.index()];
                self.showdown((context, player), payoffs, reach_other, average, stack);
                return best.copy_from_slice(average);
            }
        };
        let hands = self.subgame.hands[acting.index()].len();
        let decision = (acting, children.len(), offset);
        let (strategy, scaled, stack) = self.averaged(store, context, decision, stack);
        let (below, stack) = stack.split_at_mut(pair.len());

        if acting != player {
            pair.fill(0.0);
            for (&child, probabilities) in children.iter().zip(strategy.chunks_exact(hands)) {
                scale(reach_other, probabilities, scaled);
                let at = (child, context, player);
                self.walk(store, fork.as_deref_mut(), at, scaled, below, stack);
                for (value, below) in pair.iter_mut().zip(below.iter()) {
                    *value += below;
                }
            }
            return;
        }

        // The values of the player at a decision of that player, from the
        // values below each action.
        let locked = !self.locked.is_empty() && self.locked.contains(&(node, context));
        let (average, best) = pair.split_at_mut(hands);
        average.fill(0.0);
        best.fill(if locked { 0.0 } else { f64::NEG_INFINITY });
        for (&child, probabilities) in children.iter().zip(strategy.chunks_exact(hands)) {
            let at = (child, context, player);
            self.walk(store, fork.as_deref_mut(), at, reach_other, below, stack);
            let (below_average, below_best) = below.split_at(hands);
            for ((value, below), probability) in
                average.iter_mut().zip(below_average).zip(probabilities)
            {
                *value += below * probability;
            }
            if locked {
                // A locked decision is not the player's to change.
                for ((value, below), probability) in
                    best.iter_mut().zip(below_best).zip(probabilities)
                {
                    *value += below * probability;
                }
                continue;
            }
            // A hand on a board is an information set of its own, so the
            // best response picks the best action hand by hand.
            for (value, &below) in best.iter_mut().zip(below_best) {
                *value = value.max(below);
            }
        }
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

/// Copies the reach, with 0 for every hand that contains the card.
fn without<R: Real>(reach: &[R], hands: &Hands, card: u64, kept: &mut [R]) {
    for ((kept, &reach), &mask) in kept.iter_mut().zip(reach).zip(&hands.masks) {
        *kept = if mask & card == 0 { reach } else { R::ZERO };
    }
}

/// Multiplies the reach of every hand by the probability of an action.
fn scale<R: Real>(reach: &[R], probabilities: &[R], scaled: &mut [R]) {
    for ((scaled, &reach), &probability) in scaled.iter_mut().zip(reach).zip(probabilities) {
        *scaled = reach * probability;
    }
}

/// Stores a value as a 32-bit float.
#[expect(
    clippy::cast_possible_truncation,
    reason = "regrets and strategy sums are stored with 32 bits to halve the memory"
)]
pub(crate) fn narrow(value: f64) -> f32 {
    value as f32
}

/// Returns the weight of an accumulated regret in the current strategy: the
/// regret if it is positive, and 0 otherwise. A regret of minus zero gives
/// zero on every machine, as in [`positive`]: a maximum of the two zeros
/// may be either of them.
fn positive_part(regret: f64) -> f64 {
    if regret > 0.0 { regret } else { 0.0 }
}

/// Returns the weight of an accumulated regret in the current strategy of
/// an iteration: the regret if it is positive, and 0 otherwise. A regret of
/// minus zero gives zero on every machine.
fn positive(regret: Work) -> Work {
    if regret > 0.0 { regret } else { 0.0 }
}

/// Returns the current strategy from accumulated regrets, by action and then
/// by hand: each action in proportion to its positive regret, or all actions
/// equally if no regret is positive.
fn matched(regrets: &[f32], actions: usize, hands: usize) -> Vec<f64> {
    let mut strategy = vec![0.0; actions * hands];
    let totals = &mut vec![0.0; hands];
    strategy_from(Some(regrets), &[], positive_part, &mut strategy, totals);
    strategy
}

/// Returns the average strategy from strategy sums, by action and then by
/// hand.
fn normalized(sums: &[f32], actions: usize, hands: usize) -> Vec<f64> {
    let mut strategy = vec![0.0; actions * hands];
    let totals = &mut vec![0.0; hands];
    strategy_from(Some(sums), &[], |sum| sum, &mut strategy, totals);
    strategy
}

/// Computes a strategy from the numbers of a block of a store. See
/// [`proportional`]. The numbers are in `stored` as the store holds them,
/// or in `wide` if the store wrote them there. `weight` gives the weight of
/// a number.
fn strategy_from<R: Real>(
    stored: Option<&[f32]>,
    wide: &[R],
    weight: impl Fn(R) -> R,
    strategy: &mut [R],
    totals: &mut [R],
) {
    match stored {
        Some(stored) => {
            let weight = |number: f32| weight(R::of_stored(number));
            proportional(stored, weight, strategy, totals);
        }
        None => proportional(wide, weight, strategy, totals),
    }
}

/// Computes a strategy from stored numbers, by action and then by hand:
/// each action of a hand in proportion to the weight of its stored number,
/// or all actions equally if no weight of the hand is positive.
///
/// `totals` is working memory with one number for every hand.
fn proportional<T: Copy, R: Real>(
    stored: &[T],
    weight: impl Fn(T) -> R,
    strategy: &mut [R],
    totals: &mut [R],
) {
    let hands = totals.len().max(1);
    let mut actions = 0_usize;
    let mut uniform = R::ZERO;
    for _ in stored.chunks_exact(hands) {
        actions += 1;
        uniform += R::ONE;
    }
    let uniform = R::ONE / uniform;
    // The usual numbers of actions have a loop of their own, in which the
    // compiler knows the number of actions. The loop of the 32-bit numbers
    // of an iteration works on eight hands at a time.
    match (actions, R::IN_LANES) {
        (2, true) => by_lanes::<T, R, 2>(stored, weight, strategy, (hands, uniform)),
        (3, true) => by_lanes::<T, R, 3>(stored, weight, strategy, (hands, uniform)),
        (4, true) => by_lanes::<T, R, 4>(stored, weight, strategy, (hands, uniform)),
        (5, true) => by_lanes::<T, R, 5>(stored, weight, strategy, (hands, uniform)),
        (6, true) => by_lanes::<T, R, 6>(stored, weight, strategy, (hands, uniform)),
        (2, false) => by_hand::<T, R, 2>(stored, weight, strategy, (hands, uniform)),
        (3, false) => by_hand::<T, R, 3>(stored, weight, strategy, (hands, uniform)),
        (4, false) => by_hand::<T, R, 4>(stored, weight, strategy, (hands, uniform)),
        (5, false) => by_hand::<T, R, 5>(stored, weight, strategy, (hands, uniform)),
        (6, false) => by_hand::<T, R, 6>(stored, weight, strategy, (hands, uniform)),
        _ => by_action(stored, weight, strategy, (totals, uniform)),
    }
}

/// Computes a strategy action by action, for any number of actions. See
/// [`proportional`]. `rest` holds the working memory and the share of an
/// action of a hand without a positive weight.
fn by_action<T: Copy, R: Real>(
    stored: &[T],
    weight: impl Fn(T) -> R,
    strategy: &mut [R],
    rest: (&mut [R], R),
) {
    let (totals, uniform) = rest;
    let hands = totals.len().max(1);
    // Plain loops over the hands of one action, so that the compiler can
    // work on several hands at once.
    totals.fill(R::ZERO);
    for row in stored.chunks_exact(hands) {
        for (total, &value) in totals.iter_mut().zip(row) {
            *total += weight(value);
        }
    }
    // One division per hand instead of one per hand and action.
    for total in totals.iter_mut() {
        *total = if *total > R::ZERO {
            R::ONE / *total
        } else {
            R::ZERO
        };
    }
    let rows = stored
        .chunks_exact(hands)
        .zip(strategy.chunks_exact_mut(hands));
    for (row, shares) in rows {
        for ((share, &value), &inverse) in shares.iter_mut().zip(row).zip(totals.iter()) {
            // The product is computed for every hand and kept where the
            // hand has a positive weight, so that the loop does not branch.
            let scaled = weight(value) * inverse;
            *share = if inverse > R::ZERO { scaled } else { uniform };
        }
    }
}

/// Computes a strategy hand by hand, for a decision with `A` actions. See
/// [`proportional`]. `rest` holds the number of hands and the share of an
/// action of a hand without a positive weight.
///
/// A hand gets the same additions, the same division and the same
/// multiplications in the same order as in [`by_action`], so the result is
/// the same to the last bit. The division is the slow step. Here the
/// processor works on the sums and the shares of the next hands while a
/// division runs, which it cannot do when all divisions follow each other.
fn by_hand<T: Copy, R: Real, const A: usize>(
    stored: &[T],
    weight: impl Fn(T) -> R,
    strategy: &mut [R],
    rest: (usize, R),
) {
    let (hands, uniform) = rest;
    let mut rows = stored.chunks_exact(hands);
    let rows: [&[T]; A] = std::array::from_fn(|_| rows.next().unwrap_or_default());
    let mut shares = strategy.chunks_exact_mut(hands);
    let mut shares: [&mut [R]; A] = std::array::from_fn(|_| shares.next().unwrap_or_default());
    // Rows of one known length are read and written without a check.
    let lengths = rows.iter().map(|row| row.len());
    let hands = lengths
        .chain(shares.iter().map(|row| row.len()))
        .fold(hands, usize::min);
    let rows = rows.map(|row| &row[..hands]);
    let mut shares = shares.each_mut().map(|row| &mut row[..hands]);
    for hand in 0..hands {
        let mut total = R::ZERO;
        for row in rows {
            total += weight(row[hand]);
        }
        let inverse = if total > R::ZERO {
            R::ONE / total
        } else {
            R::ZERO
        };
        for (row, shares) in rows.iter().zip(shares.iter_mut()) {
            let scaled = weight(row[hand]) * inverse;
            shares[hand] = if inverse > R::ZERO { scaled } else { uniform };
        }
    }
}

/// The number of hands that [`by_lanes`] works on at a time.
const LANES: usize = 8;

/// Computes a strategy for eight hands at a time, for a decision with `A`
/// actions. See [`proportional`]. `rest` holds the number of hands and the
/// share of an action of a hand without a positive weight.
///
/// A hand gets the same additions, the same division and the same
/// multiplications in the same order as in [`by_action`], so the result is
/// the same to the last bit. The weights of eight hands are kept between
/// the sum and the shares, so every stored number is read once, and the
/// loops over the eight hands have a length that the compiler knows. It
/// turns them into operations on several numbers of 32 bits at a time,
/// divisions too.
fn by_lanes<T: Copy, R: Real, const A: usize>(
    stored: &[T],
    weight: impl Fn(T) -> R,
    strategy: &mut [R],
    rest: (usize, R),
) {
    let (hands, uniform) = rest;
    let mut rows = stored.chunks_exact(hands);
    let rows: [&[T]; A] = std::array::from_fn(|_| rows.next().unwrap_or_default());
    let mut shares = strategy.chunks_exact_mut(hands);
    let mut shares: [&mut [R]; A] = std::array::from_fn(|_| shares.next().unwrap_or_default());
    let lengths = rows.iter().map(|row| row.len());
    let hands = lengths
        .chain(shares.iter().map(|row| row.len()))
        .fold(hands, usize::min);
    let rows = rows.map(|row| &row[..hands]);
    let mut shares = shares.each_mut().map(|row| &mut row[..hands]);
    let whole = hands - hands % LANES;
    for start in (0..whole).step_by(LANES) {
        let mut weights = [[R::ZERO; LANES]; A];
        let mut totals = [R::ZERO; LANES];
        for (weights, row) in weights.iter_mut().zip(rows) {
            let Some(numbers) = row[start..].first_chunk::<LANES>() else {
                continue;
            };
            for ((kept, total), &number) in weights.iter_mut().zip(&mut totals).zip(numbers) {
                *kept = weight(number);
                *total += *kept;
            }
        }
        let mut inverses = [R::ZERO; LANES];
        for (inverse, &total) in inverses.iter_mut().zip(&totals) {
            *inverse = if total > R::ZERO {
                R::ONE / total
            } else {
                R::ZERO
            };
        }
        for (weights, shares) in weights.iter().zip(shares.iter_mut()) {
            let Some(shares) = shares[start..].first_chunk_mut::<LANES>() else {
                continue;
            };
            for ((share, &kept), &inverse) in shares.iter_mut().zip(weights).zip(&inverses) {
                let scaled = kept * inverse;
                *share = if inverse > R::ZERO { scaled } else { uniform };
            }
        }
    }
    // The hands that do not fill eight lanes, one by one as in `by_hand`.
    for hand in whole..hands {
        let mut total = R::ZERO;
        for row in rows {
            total += weight(row[hand]);
        }
        let inverse = if total > R::ZERO {
            R::ONE / total
        } else {
            R::ZERO
        };
        for (row, shares) in rows.iter().zip(shares.iter_mut()) {
            let scaled = weight(row[hand]) * inverse;
            shares[hand] = if inverse > R::ZERO { scaled } else { uniform };
        }
    }
}

/// The working memory of the iterations.
///
/// A visit of a node works on vectors with a number for every hand: a
/// strategy, a reach, the values below every action. It splits them off a
/// stack, a list of numbers that is allocated once, and the visits below it
/// get the rest of the stack. So an iteration allocates nothing per node.
/// Compact storage unpacks the numbers of a decision into the stack, and
/// changes them in memory that the store keeps.
#[derive(Debug)]
pub(crate) struct Workspace<R> {
    /// The stack of the thread that starts a walk.
    main: Vec<R>,
    /// What the work below the first dealt card needs.
    shared: Shared<R>,
}

/// The working memory of the work below the first dealt card. See
/// [`Plan::update_start`].
#[derive(Debug)]
struct Shared<R> {
    /// A stack for every thread that works on the branches beside the
    /// thread that starts the walk. Empty with one thread.
    stacks: Vec<Vec<R>>,
    /// The lines of the starting street that reach the first dealt card.
    lines: Lines<R>,
    /// The values below the first dealt card: card by card, and for a card
    /// line by line.
    rows: Vec<R>,
}

/// The lines of the starting street that reach the first dealt card, below
/// the node at which a walk starts.
#[derive(Debug)]
struct Lines<R> {
    /// The node of each line at which the card is dealt, in the order of
    /// the tree.
    nodes: Vec<NodeId>,
    /// The reach at each line, line by line: of both players for an
    /// update, the player of the update first, and of the other player for
    /// a walk.
    reach: Vec<R>,
}

impl<R> Lines<R> {
    /// Forgets the lines and keeps the memory.
    fn clear(&mut self) {
        self.nodes.clear();
        self.reach.clear();
    }
}

/// Working memory starts empty.
impl<R> Default for Workspace<R> {
    fn default() -> Workspace<R> {
        Workspace {
            main: Vec::new(),
            shared: Shared {
                stacks: Vec::new(),
                lines: Lines {
                    nodes: Vec::new(),
                    reach: Vec::new(),
                },
                rows: Vec::new(),
            },
        }
    }
}

impl<R: Real> Workspace<R> {
    /// Returns working memory with stacks of `len` numbers for the given
    /// number of threads.
    fn new(len: usize, threads: usize) -> Workspace<R> {
        let mut work = Workspace::default();
        work.prepare(len, threads);
        work
    }

    /// Makes every stack at least `len` numbers long, for the given number
    /// of threads. The thread that starts a walk works on the branches too,
    /// so it is one of them.
    fn prepare(&mut self, len: usize, threads: usize) {
        self.shared
            .stacks
            .resize_with(threads.saturating_sub(1), Vec::new);
        for stack in std::iter::once(&mut self.main).chain(&mut self.shared.stacks) {
            if stack.len() < len {
                // A new list of zeros, not a longer one: the system hands
                // out its memory only where a walk writes to it.
                *stack = vec![R::ZERO; len];
            }
        }
    }
}

/// Makes a list at least `len` numbers long and returns its first `len`
/// numbers. The numbers are what the last use left there.
fn fit<R: Real>(list: &mut Vec<R>, len: usize) -> &mut [R] {
    if list.len() < len {
        *list = vec![R::ZERO; len];
    }
    &mut list[..len]
}

/// The branches below the first dealt card that wait for a thread. See
/// [`Plan::share`].
struct Queue<T> {
    /// The branches with their indexes. The next one to take is the last.
    waiting: Mutex<Vec<(usize, T)>>,
}

impl<T> Queue<T> {
    /// Returns a queue of branches. `size` gives the size of the branch
    /// with an index. The largest branch is taken first, and of two
    /// branches of one size the one with the lower index.
    fn new(branches: impl Iterator<Item = T>, size: impl Fn(usize) -> usize) -> Queue<T> {
        let mut waiting: Vec<(usize, T)> = branches.enumerate().collect();
        waiting.sort_by_key(|&(index, _)| (size(index), Reverse(index)));
        Queue {
            waiting: Mutex::new(waiting),
        }
    }

    /// Takes the next branch with its index out of the queue. Returns
    /// `None` if no branch waits.
    ///
    /// The queue is locked only while a branch is taken, so a thread that
    /// panics in its work does not hold the lock. If the lock is poisoned
    /// all the same, the list is still whole and is used as it is.
    fn take(&self) -> Option<(usize, T)> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.pop()
    }
}

/// A copy of a solver starts without working memory. The memory is
/// allocated again when the copy runs.
impl<R> Clone for Workspace<R> {
    fn clone(&self) -> Workspace<R> {
        Workspace::default()
    }
}

/// What a walk of the starting street holds for the first dealt card: the
/// values below every card for every line that reaches it. See
/// [`Plan::gather`].
struct Fork<'a, R> {
    /// The node of each line at which the card is dealt.
    lines: &'a [NodeId],
    /// The values below the cards: card by card, and for a card line by
    /// line.
    rows: &'a mut [R],
}

/// The reach at a node of an update. Every list has a number for every hand
/// of a player.
#[derive(Clone, Copy)]
struct Reach<'a> {
    /// The reach of the hands of the player. A fold and a showdown do not
    /// read it, and get an empty list.
    own: &'a [Work],
    /// The reach of the hands of the other player.
    other: &'a [Work],
    /// For every hand of the player, the reach of the other player's hands
    /// that the hand faces, if the visit above knows it. See
    /// [`Plan::update_node`].
    facing: Option<&'a [Work]>,
}

/// What the visit of a decision of the player fills in for the visit above
/// it in an update.
struct Filled<'a> {
    /// The counterfactual value of every hand of the player.
    values: &'a mut [Work],
    /// The reach that every hand of the player faces at the decision, if
    /// the visit above asks for it. See [`Plan::update_node`].
    facing: Option<&'a mut [Work]>,
}

/// A decision in an update, for the visit of the player who acts.
struct Acting<'a> {
    /// The nodes below the actions.
    children: &'a [NodeId],
    /// The strategy at the decision, action by action, with a share for
    /// every hand of the player who acts.
    strategy: &'a [Work],
    /// A place for the reach below an action, with a number for every hand
    /// of the player who acts.
    scaled: &'a mut [Work],
    /// The working memory that is left for the visit and the visits below.
    stack: &'a mut [Work],
    /// Where the store keeps the numbers of the decision, if the decision
    /// learns: it is a decision of the player of the update, and it is not
    /// locked.
    learns: Option<Block>,
}

/// Returns, for every node, how many numbers a walk below the node takes
/// from its stack at most. `hands` is the larger number of hands of the two
/// players.
///
/// A decision takes its strategy, a reach, the values below its actions and
/// a place for stored numbers that are unpacked. On a board of five cards
/// it also takes one or two lists for the reach that the hands face, which
/// fit into the same count: a decision of the player takes one list of
/// values per action and one more list, and a decision of the other player
/// takes three lists.
/// A dealt card takes two reaches and the values below a card. The values
/// below the first card are not on a stack, see [`Plan::update_start`]. A
/// showdown takes two vectors for each card that is still dealt, and the
/// trail of a sweep. Values are counted twice: a walk for the
/// exploitability carries two lists of them.
fn stack_lens(steps: &[Step], hands: usize) -> Vec<usize> {
    fn fill(steps: &[Step], node: NodeId, hands: usize, lens: &mut [usize]) -> usize {
        let len = match &steps[node] {
            Step::Decision { children, .. } => {
                let below = children
                    .iter()
                    .map(|&child| fill(steps, child, hands, lens));
                (3 * children.len() + 3) * hands + below.max().unwrap_or(0)
            }
            Step::Chance { child } => 3 * hands + fill(steps, *child, hands, lens),
            Step::Fold(_) => 0,
            Step::Showdown(_) => 4 * hands + TRAIL,
        };
        lens[node] = len;
        len
    }
    let mut lens = vec![0; steps.len()];
    if !steps.is_empty() {
        fill(steps, 0, hands, &mut lens);
    }
    lens
}

#[cfg(test)]
mod tests {
    use std::sync::Condvar;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use reisko_tree::{BetTree, Street, TreeConfig};

    use super::*;

    /// A flop of three spades, so that diamonds, clubs and hearts are
    /// alike. The hands in canonical order: the ace and queen of spades,
    /// then queen-jack of hearts, of diamonds and of clubs, against three
    /// pairs of tens.
    fn three_spades() -> Subgame {
        let hand = |codes: &str| {
            let cards = Card::parse_list(codes).unwrap();
            ([cards[0], cards[1]], 1.0)
        };
        Subgame::new(
            &Card::parse_list("Ks 7s 4s").unwrap(),
            &[hand("As Qs"), hand("Qd Jd"), hand("Qc Jc"), hand("Qh Jh")],
            &[hand("Td Tc"), hand("Td Th"), hand("Tc Th")],
            BetTree::build(&TreeConfig::new(Street::Flop, 100, 200)).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn the_queue_gives_the_largest_branch_first() {
        // The three largest branches in the order of their cards, then the
        // others by their size.
        let sizes = [3, 7, 7, 1, 7, 0];
        let queue = Queue::new(sizes.iter(), |index| sizes[index]);
        let mut taken = Vec::new();
        while let Some((index, &size)) = queue.take() {
            // A branch comes with its own index.
            assert_eq!(size, sizes[index]);
            taken.push(index);
        }
        assert_eq!(taken, [1, 2, 4, 0, 3, 5]);
        assert!(queue.take().is_none());

        // Branches of one size are taken in the order of their cards.
        let queue = Queue::new(0..5, |_| 4);
        let taken: Vec<(usize, usize)> = std::iter::from_fn(|| queue.take()).collect();
        assert_eq!(taken, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);

        let queue = Queue::new(std::iter::empty::<u8>(), |_| 0);
        assert!(queue.take().is_none());
    }

    #[test]
    fn threads_take_every_branch_of_the_queue_once() {
        let count = 2_000;
        let size = |index: usize| index % 7;
        let queue = Queue::new(0..count, size);
        let taken: Vec<Vec<(usize, usize)>> = thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| std::iter::from_fn(|| queue.take()).collect()))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });
        // Every thread got its branches in the order of the queue.
        for part in &taken {
            assert!(part.is_sorted_by_key(|&(index, _)| (Reverse(size(index)), index)));
        }
        let mut all: Vec<(usize, usize)> = taken.into_iter().flatten().collect();
        all.sort_unstable();
        let expected: Vec<(usize, usize)> = (0..count).map(|index| (index, index)).collect();
        assert_eq!(all, expected);
    }

    #[test]
    fn the_branches_are_shared_by_the_configured_number_of_threads() {
        let subgame = three_spades();
        let cards = subgame.rivers.len();
        // The branches differ in size, so the queue is not in the order of
        // the cards.
        assert!(subgame.rivers.iter().min() < subgame.rivers.iter().max());
        let stride = 3;
        let number = |index: usize| f64::from(u16::try_from(index).unwrap());
        for threads in [1, 2, 3, 4, 8, cards, cards + 5] {
            let solver = Solver::new(subgame.clone(), Discount::dcfr()).with_threads(threads);
            let plan = solver.plan();
            let mut stores: Vec<usize> = (0..cards).collect();
            let mut rows = vec![-1.0; cards * stride];
            // More stacks than threads: the number of threads is the one
            // that was asked for, not the one that there are stacks for.
            let mut work = Workspace::<f64>::new(1, threads + 3);
            let expected = threads.min(cards);

            // The threads that have come for a branch. The first visit of
            // a thread waits for the other threads, so that no thread
            // takes every branch before the others have started. Then it
            // waits a moment for a thread too many.
            let seen = Mutex::new(Vec::new());
            let arrived = Condvar::new();
            let gave_up = AtomicBool::new(false);
            let visits = Mutex::new(vec![0; cards]);
            let visit = |store: &mut usize, index: usize, rows: &mut [f64], stack: &mut [f64]| {
                // A visit gets the store and the rows of its branch.
                assert_eq!(*store, index);
                assert_eq!(rows, [-1.0; 3]);
                *store += 100;
                rows.fill(number(index));
                stack[0] += 1.0;
                visits.lock().unwrap()[index] += 1;
                let id = thread::current().id();
                let mut seen = seen.lock().unwrap();
                if seen.contains(&id) || gave_up.load(Ordering::Relaxed) {
                    return;
                }
                seen.push(id);
                arrived.notify_all();
                let missing = |seen: &mut Vec<thread::ThreadId>| seen.len() < expected;
                let wait = Duration::from_secs(20);
                let (seen, waited) = arrived.wait_timeout_while(seen, wait, missing).unwrap();
                if waited.timed_out() {
                    gave_up.store(true, Ordering::Relaxed);
                    return;
                }
                let complete = |seen: &mut Vec<thread::ThreadId>| seen.len() <= expected;
                let wait = Duration::from_millis(100);
                let _late = arrived.wait_timeout_while(seen, wait, complete).unwrap();
            };
            let stacks = (&mut work.main[..], &mut work.shared.stacks[..]);
            plan.share(&mut stores, (&mut rows, stride), stacks, visit);

            // Every branch was visited once, by as many threads as were
            // asked for or as there are branches.
            assert_eq!(*visits.lock().unwrap(), vec![1; cards], "{threads} threads");
            assert_eq!(seen.lock().unwrap().len(), expected, "{threads} threads");
            let changed: Vec<usize> = (100..100 + cards).collect();
            assert_eq!(stores, changed);
            let written: Vec<f64> = (0..cards * stride)
                .map(|place| number(place / stride))
                .collect();
            assert_eq!(rows, written);
            // Every thread counted its visits on a stack of its own.
            let stacks = std::iter::once(&work.main).chain(&work.shared.stacks);
            let counted: f64 = stacks.map(|stack| stack[0]).sum();
            assert_eq!(counted.to_bits(), number(cards).to_bits());
        }
    }

    #[test]
    fn the_working_memory_has_a_stack_for_every_thread() {
        // The thread that starts a walk has the main stack. Every other
        // thread has one of its own.
        for (threads, others) in [(0, 0), (1, 0), (2, 1), (4, 3), (8, 7)] {
            let mut work = Workspace::<f64>::new(5, threads);
            assert_eq!(work.main.len(), 5);
            assert_eq!(work.shared.stacks.len(), others, "{threads} threads");
            assert!(work.shared.stacks.iter().all(|stack| stack.len() == 5));
            // Stacks grow and do not shrink.
            work.prepare(7, threads);
            work.prepare(6, threads);
            assert_eq!(work.main.len(), 7);
            assert!(work.shared.stacks.iter().all(|stack| stack.len() == 7));
        }
    }

    #[test]
    fn rows_without_numbers_start_no_thread() {
        // A walk that comes to no line of the first dealt card has no rows.
        let solver = Solver::new(three_spades(), Discount::dcfr()).with_threads(4);
        let mut stores = vec![0_u8; solver.subgame.rivers.len()];
        let mut work = Workspace::<f64>::new(1, 4);
        let stacks = (&mut work.main[..], &mut work.shared.stacks[..]);
        let visit = |_: &mut u8, _: usize, _: &mut [f64], _: &mut [f64]| {
            panic!("no branch has rows");
        };
        solver
            .plan()
            .share(&mut stores, (&mut [], 0), stacks, visit);
    }

    #[test]
    fn the_positive_part_of_minus_zero_is_zero() {
        // The bits of the weight of a regret in the choice of a safe
        // re-solve: zero for both zeros, for every negative regret and for
        // a regret that is no number, and the regret itself above zero.
        let zero = 0.0_f64.to_bits();
        assert_eq!(zero, 0);
        assert_eq!((-0.0_f64).to_bits(), 1 << 63);
        for regret in [-0.0, 0.0, -f64::MIN_POSITIVE, -1.5, f64::NEG_INFINITY] {
            assert_eq!(positive_part(regret).to_bits(), zero, "{regret}");
        }
        assert_eq!(positive_part(f64::NAN).to_bits(), zero);
        assert_eq!(positive_part(-f64::NAN).to_bits(), zero);
        for regret in [f64::from_bits(1), f64::MIN_POSITIVE, 1.5, f64::INFINITY] {
            assert_eq!(positive_part(regret).to_bits(), regret.to_bits());
        }
        // The 32-bit function of an iteration has the same rule, for
        // every stored number.
        let stored = [
            -0.0_f32,
            0.0,
            f32::from_bits(1),
            -f32::from_bits(1),
            0.25,
            -0.25,
            f32::MAX,
            f32::MIN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        for regret in stored {
            assert_eq!(
                positive_part(f64::from(regret)).to_bits(),
                f64::from(positive(regret)).to_bits(),
                "{regret}"
            );
            assert!(!positive(regret).is_sign_negative(), "{regret}");
        }
        // The choice of a safe re-solve, by action and then by hand. A
        // hand whose regrets are zeros of both signs takes both actions
        // alike. A hand with a regret of minus zero and a positive one
        // takes the first action with a share of plus zero.
        let strategy = matched(&[-0.0, -0.0, 0.0, 2.0], 2, 2);
        let bits: Vec<u64> = strategy.iter().map(|share| share.to_bits()).collect();
        assert_eq!(bits, [0.5_f64, 0.0, 0.5, 1.0].map(f64::to_bits));
    }

    #[test]
    fn a_strategy_is_the_same_by_hands_by_lanes_and_by_actions() {
        // Stored numbers of both signs, zeros of both signs, and hands
        // without a positive number.
        let hands = 37;
        let number = |index: usize| {
            let wave = f32::from(u16::try_from(index * 7919 % 1000).unwrap()) - 600.0;
            match index % hands % 5 {
                0 => -wave.abs(),
                1 if index.is_multiple_of(3) => -0.0,
                _ => wave / 7.0,
            }
        };
        let bits = |numbers: &[f64]| -> Vec<u64> {
            numbers.iter().map(|number| number.to_bits()).collect()
        };
        for actions in 1..=8_u8 {
            let stored: Vec<f32> = (0..usize::from(actions) * hands).map(number).collect();
            let wide: Vec<f64> = stored.iter().map(|&number| f64::from(number)).collect();
            for weight in [positive_part, |number| number] {
                let mut found = vec![f64::NAN; stored.len()];
                let totals = &mut vec![f64::NAN; hands];
                strategy_from(Some(&stored), &[], weight, &mut found, totals);
                let mut expected = vec![f64::NAN; stored.len()];
                let rest = (&mut vec![f64::NAN; hands][..], 1.0 / f64::from(actions));
                by_action(&wide, weight, &mut expected, rest);
                assert_eq!(bits(&found), bits(&expected), "{actions} actions");
                // Numbers that a store unpacked give the same strategy.
                strategy_from(None, &wide, weight, &mut found, totals);
                assert_eq!(bits(&found), bits(&expected), "{actions} actions");
                // Every share is a number from 0 to 1.
                assert!(found.iter().all(|share| (0.0..=1.0).contains(share)));
            }
            // The 32-bit numbers of an iteration, eight hands at a time and
            // the last five one by one.
            let narrow_bits = |numbers: &[f32]| -> Vec<u32> {
                numbers.iter().map(|number| number.to_bits()).collect()
            };
            for weight in [positive, |number| number] {
                let mut found = vec![f32::NAN; stored.len()];
                let totals = &mut vec![f32::NAN; hands];
                strategy_from(Some(&stored), &[], weight, &mut found, totals);
                let mut expected = vec![f32::NAN; stored.len()];
                let rest = (&mut vec![f32::NAN; hands][..], 1.0 / f32::from(actions));
                by_action(&stored, weight, &mut expected, rest);
                assert_eq!(
                    narrow_bits(&found),
                    narrow_bits(&expected),
                    "{actions} actions"
                );
                strategy_from(None, &stored, weight, &mut found, totals);
                assert_eq!(
                    narrow_bits(&found),
                    narrow_bits(&expected),
                    "{actions} actions"
                );
                assert!(found.iter().all(|share| (0.0..=1.0).contains(share)));
            }
        }
    }

    #[test]
    fn a_regret_of_minus_zero_weighs_nothing() {
        assert_eq!(positive(-0.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(positive(0.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(positive(-3.5).to_bits(), 0.0_f32.to_bits());
        assert_eq!(positive(2.25).to_bits(), 2.25_f32.to_bits());
    }

    #[test]
    fn evening_out_gives_equivalent_hands_the_same_value() {
        let subgame = three_spades();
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
