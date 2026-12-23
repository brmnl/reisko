use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::clip;
use crate::{CfrError, Game, Player, StateKind, Strategy};

/// The tolerance for probabilities that must sum to one.
pub(crate) const PROBABILITY_TOLERANCE: f64 = 1e-9;

/// Limits on the size of a game tree.
///
/// A tree that exceeds a limit is not built, so the limits bound the memory
/// and the recursion depth of a solve.
///
/// # Examples
///
/// ```
/// use reisko_cfr::Limits;
///
/// let limits = Limits::new().with_max_nodes(10_000).with_max_depth(50);
/// assert_eq!(limits.max_nodes(), 10_000);
/// assert_eq!(limits.max_depth(), 50);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Limits {
    max_nodes: usize,
    max_depth: usize,
}

impl Limits {
    /// Returns the default limits: 1,000,000 states and a depth of 1,000
    /// moves.
    #[must_use]
    pub const fn new() -> Limits {
        Limits {
            max_nodes: 1_000_000,
            max_depth: 1_000,
        }
    }

    /// Sets the largest number of states.
    #[must_use]
    pub const fn with_max_nodes(mut self, max_nodes: usize) -> Limits {
        self.max_nodes = max_nodes;
        self
    }

    /// Sets the largest number of moves from the start to any state.
    #[must_use]
    pub const fn with_max_depth(mut self, max_depth: usize) -> Limits {
        self.max_depth = max_depth;
        self
    }

    /// Returns the largest number of states.
    #[must_use]
    pub const fn max_nodes(&self) -> usize {
        self.max_nodes
    }

    /// Returns the largest number of moves from the start to any state.
    #[must_use]
    pub const fn max_depth(&self) -> usize {
        self.max_depth
    }
}

impl Default for Limits {
    fn default() -> Limits {
        Limits::new()
    }
}

/// A state of the built tree. The children of a state are the entries
/// `first_child..first_child + count` of [`GameTree::children`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum Node {
    Terminal { utility: f64 },
    Chance { first_child: usize, count: usize },
    Decision { info_set: usize, first_child: usize },
}

/// One information set of the built tree.
#[derive(Debug, Clone)]
pub(crate) struct InfoSet {
    pub(crate) player: Player,
    pub(crate) actions: usize,
    /// The states of the information set.
    pub(crate) nodes: Vec<usize>,
    /// The identifier of the acting player's own action sequence that leads
    /// here. It is the same for every state under perfect recall.
    sequence: usize,
}

/// The names and action counts of the information sets of a game. A tree and
/// its strategies share one layout.
#[derive(Debug)]
pub(crate) struct Layout {
    pub(crate) keys: Vec<String>,
    /// The offset of each information set in a flat array with one entry per
    /// action, followed by the total number of entries.
    pub(crate) offsets: Vec<usize>,
    pub(crate) lookup: BTreeMap<String, usize>,
}

impl Layout {
    pub(crate) fn range(&self, info_set: usize) -> std::ops::Range<usize> {
        self.offsets[info_set]..self.offsets[info_set + 1]
    }

    pub(crate) fn total_actions(&self) -> usize {
        self.offsets.last().copied().unwrap_or(0)
    }
}

/// A game in extensive form, built once from a [`Game`] and stored as a tree.
///
/// States are stored so that every state comes before its children. The tree
/// evaluates strategies: [`GameTree::value`], [`GameTree::best_response_value`]
/// and [`GameTree::exploitability`]. A [`Solver`] computes an equilibrium
/// strategy for it.
///
/// [`Solver`]: crate::Solver
///
/// # Examples
///
/// ```
/// use reisko_cfr::games::KuhnPoker;
/// use reisko_cfr::{GameTree, Limits};
///
/// let tree = GameTree::build(&KuhnPoker, Limits::new())?;
/// assert_eq!(tree.node_count(), 55);
/// assert_eq!(tree.info_set_count(), 12);
///
/// // Playing every action with equal probability is far from equilibrium.
/// let uniform = tree.uniform_strategy();
/// assert!(tree.exploitability(&uniform)? > 0.4);
/// # Ok::<(), reisko_cfr::CfrError>(())
/// ```
#[derive(Debug, Clone)]
pub struct GameTree {
    pub(crate) nodes: Vec<Node>,
    pub(crate) children: Vec<usize>,
    /// The probability of each chance outcome, parallel to `children`. The
    /// entries of other children are not used.
    pub(crate) probabilities: Vec<f64>,
    pub(crate) info_sets: Vec<InfoSet>,
    pub(crate) layout: Arc<Layout>,
    depth: usize,
}

/// A state that still has to be expanded while the tree is built.
struct Pending<S> {
    index: usize,
    state: S,
    depth: usize,
    /// The identifiers of the two players' own action sequences so far.
    sequences: [usize; 2],
}

/// What follows a chance or decision state.
struct Expansion {
    /// The number of outcomes or actions.
    count: usize,
    /// The probabilities of the outcomes of a chance state.
    outcomes: Option<Vec<f64>>,
    /// The player and the information set of a decision state.
    decision: Option<(Player, usize)>,
}

/// The parts of a tree while it is built.
#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
    children: Vec<usize>,
    probabilities: Vec<f64>,
    info_sets: Vec<InfoSet>,
    keys: Vec<String>,
    lookup: BTreeMap<String, usize>,
    /// Interns (previous sequence, information set, action) triples.
    sequence_ids: BTreeMap<(usize, usize, usize), usize>,
}

impl Builder {
    /// Validates a state and stores it. Returns what to expand below it, or
    /// `None` for a terminal state.
    fn classify(
        &mut self,
        kind: StateKind,
        node: usize,
        sequences: [usize; 2],
    ) -> Result<Option<Expansion>, CfrError> {
        let first_child = self.children.len();
        match kind {
            StateKind::Terminal { utility } => {
                if !utility.is_finite() {
                    return Err(CfrError::InvalidUtility);
                }
                self.nodes[node] = Node::Terminal { utility };
                Ok(None)
            }
            StateKind::Chance { probabilities } => {
                let sum: f64 = probabilities.iter().sum();
                let valid = !probabilities.is_empty()
                    && probabilities
                        .iter()
                        .all(|probability| probability.is_finite() && *probability >= 0.0)
                    && (sum - 1.0).abs() <= PROBABILITY_TOLERANCE;
                if !valid {
                    return Err(CfrError::InvalidChance);
                }
                let count = probabilities.len();
                self.nodes[node] = Node::Chance { first_child, count };
                Ok(Some(Expansion {
                    count,
                    outcomes: Some(probabilities),
                    decision: None,
                }))
            }
            StateKind::Decision {
                player,
                actions,
                info_set,
            } => {
                let index =
                    self.info_set(info_set, player, actions, sequences[player.index()], node)?;
                self.nodes[node] = Node::Decision {
                    info_set: index,
                    first_child,
                };
                Ok(Some(Expansion {
                    count: actions,
                    outcomes: None,
                    decision: Some((player, index)),
                }))
            }
        }
    }

    /// Adds a state to its information set, creating the set if it is new.
    fn info_set(
        &mut self,
        key: String,
        player: Player,
        actions: usize,
        own_sequence: usize,
        node: usize,
    ) -> Result<usize, CfrError> {
        if actions == 0 {
            return Err(CfrError::NoActions(clip(&key)));
        }
        if let Some(&index) = self.lookup.get(&key) {
            let known = &mut self.info_sets[index];
            if known.player != player || known.actions != actions {
                return Err(CfrError::InconsistentInfoSet(clip(&key)));
            }
            if known.sequence != own_sequence {
                return Err(CfrError::ImperfectRecall(clip(&key)));
            }
            known.nodes.push(node);
            return Ok(index);
        }
        let index = self.info_sets.len();
        self.info_sets.push(InfoSet {
            player,
            actions,
            nodes: vec![node],
            sequence: own_sequence,
        });
        self.lookup.insert(key.clone(), index);
        self.keys.push(key);
        Ok(index)
    }

    /// Adds the child for one outcome or action. Returns its index and the
    /// players' own action sequences at the child.
    fn add_child(
        &mut self,
        expansion: &Expansion,
        action: usize,
        mut sequences: [usize; 2],
    ) -> (usize, [usize; 2]) {
        let index = self.nodes.len();
        self.nodes.push(Node::Terminal { utility: 0.0 });
        self.children.push(index);
        self.probabilities.push(
            expansion
                .outcomes
                .as_ref()
                .and_then(|outcomes| outcomes.get(action).copied())
                .unwrap_or(0.0),
        );
        if let Some((player, info_set)) = expansion.decision {
            let next_id = self.sequence_ids.len() + 1;
            sequences[player.index()] = *self
                .sequence_ids
                .entry((sequences[player.index()], info_set, action))
                .or_insert(next_id);
        }
        (index, sequences)
    }

    fn finish(self, depth: usize) -> GameTree {
        let mut offsets = Vec::with_capacity(self.info_sets.len() + 1);
        let mut total = 0;
        for info_set in &self.info_sets {
            offsets.push(total);
            total += info_set.actions;
        }
        offsets.push(total);
        GameTree {
            nodes: self.nodes,
            children: self.children,
            probabilities: self.probabilities,
            info_sets: self.info_sets,
            layout: Arc::new(Layout {
                keys: self.keys,
                offsets,
                lookup: self.lookup,
            }),
            depth,
        }
    }
}

impl GameTree {
    /// Builds the tree of a game.
    ///
    /// # Errors
    ///
    /// Returns a [`CfrError`] if the game exceeds the limits, if a utility or
    /// the probabilities of a chance state are invalid, if a decision state
    /// has no actions, if an information set key is used inconsistently, or
    /// if the game does not have perfect recall.
    pub fn build<G: Game>(game: &G, limits: Limits) -> Result<GameTree, CfrError> {
        if limits.max_nodes == 0 {
            return Err(CfrError::TooManyNodes(0));
        }
        let mut builder = Builder::default();
        builder.nodes.push(Node::Terminal { utility: 0.0 });
        let mut max_depth = 0;
        let mut pending = vec![Pending {
            index: 0,
            state: game.initial_state(),
            depth: 0,
            sequences: [0, 0],
        }];

        while let Some(current) = pending.pop() {
            max_depth = max_depth.max(current.depth);
            let kind = game.kind(&current.state);
            let Some(expansion) = builder.classify(kind, current.index, current.sequences)? else {
                continue;
            };
            if current.depth >= limits.max_depth {
                return Err(CfrError::TooDeep(limits.max_depth));
            }
            if builder.nodes.len().saturating_add(expansion.count) > limits.max_nodes {
                return Err(CfrError::TooManyNodes(limits.max_nodes));
            }
            for action in 0..expansion.count {
                let (index, sequences) = builder.add_child(&expansion, action, current.sequences);
                pending.push(Pending {
                    index,
                    state: game.next_state(&current.state, action),
                    depth: current.depth + 1,
                    sequences,
                });
            }
        }
        Ok(builder.finish(max_depth))
    }

    /// Returns the number of states of the game.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the number of information sets of both players.
    #[must_use]
    pub fn info_set_count(&self) -> usize {
        self.info_sets.len()
    }

    /// Returns the largest number of moves from the start to any state.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// Returns the keys of the information sets, in the order in which the
    /// tree was built.
    pub fn info_sets(&self) -> impl Iterator<Item = &str> {
        self.layout.keys.iter().map(String::as_str)
    }

    /// Returns the player who moves at an information set, or `None` if the
    /// game has no information set with this key.
    #[must_use]
    pub fn player(&self, info_set: &str) -> Option<Player> {
        let index = *self.layout.lookup.get(info_set)?;
        self.info_sets.get(index).map(|info_set| info_set.player)
    }

    /// Returns the strategy that plays every action of every information set
    /// with equal probability.
    #[must_use]
    pub fn uniform_strategy(&self) -> Strategy {
        Strategy::uniform(Arc::clone(&self.layout))
    }

    /// Returns `Ok` if the strategy belongs to this tree.
    pub(crate) fn check(&self, strategy: &Strategy) -> Result<(), CfrError> {
        if Arc::ptr_eq(&self.layout, strategy.layout()) {
            Ok(())
        } else {
            Err(CfrError::StrategyMismatch)
        }
    }

    /// Returns the child states of a chance or decision state.
    pub(crate) fn children_of(&self, first_child: usize, count: usize) -> &[usize] {
        &self.children[first_child..first_child + count]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::KuhnPoker;

    /// A game given as an explicit list of states, for error cases.
    struct Listed(Vec<(StateKind, Vec<usize>)>);

    impl Game for Listed {
        type State = usize;

        fn initial_state(&self) -> usize {
            0
        }

        fn kind(&self, state: &usize) -> StateKind {
            self.0[*state].0.clone()
        }

        fn next_state(&self, state: &usize, index: usize) -> usize {
            self.0[*state].1[index]
        }
    }

    fn terminal(utility: f64) -> (StateKind, Vec<usize>) {
        (StateKind::Terminal { utility }, vec![])
    }

    fn decision(player: Player, info_set: &str, next: Vec<usize>) -> (StateKind, Vec<usize>) {
        (
            StateKind::Decision {
                player,
                actions: next.len(),
                info_set: info_set.to_string(),
            },
            next,
        )
    }

    fn chance(probabilities: Vec<f64>, next: Vec<usize>) -> (StateKind, Vec<usize>) {
        (StateKind::Chance { probabilities }, next)
    }

    fn build(states: Vec<(StateKind, Vec<usize>)>) -> Result<GameTree, CfrError> {
        GameTree::build(&Listed(states), Limits::new())
    }

    #[test]
    fn kuhn_poker_has_the_known_size() {
        let tree = GameTree::build(&KuhnPoker, Limits::new()).unwrap();
        // 1 chance state, 6 deals with 9 states each.
        assert_eq!(tree.node_count(), 55);
        assert_eq!(tree.info_set_count(), 12);
        assert_eq!(tree.depth(), 4);
        assert_eq!(tree.info_sets().count(), 12);
        assert_eq!(tree.player("K:"), Some(Player::First));
        assert_eq!(tree.player("K:b"), Some(Player::Second));
        assert_eq!(tree.player("K:cb"), Some(Player::First));
        assert_eq!(tree.player("A:"), None);
    }

    #[test]
    fn every_state_comes_before_its_children() {
        let tree = GameTree::build(&KuhnPoker, Limits::new()).unwrap();
        for (index, node) in tree.nodes.iter().enumerate() {
            let (first_child, count) = match *node {
                Node::Terminal { .. } => continue,
                Node::Chance { first_child, count } => (first_child, count),
                Node::Decision {
                    info_set,
                    first_child,
                } => (first_child, tree.info_sets[info_set].actions),
            };
            assert!(
                tree.children_of(first_child, count)
                    .iter()
                    .all(|&child| child > index)
            );
        }
    }

    #[test]
    fn limits_are_enforced() {
        let nodes = |max| GameTree::build(&KuhnPoker, Limits::new().with_max_nodes(max));
        assert!(nodes(55).is_ok());
        assert_eq!(nodes(54).unwrap_err(), CfrError::TooManyNodes(54));
        assert_eq!(nodes(0).unwrap_err(), CfrError::TooManyNodes(0));

        let depth = |max| GameTree::build(&KuhnPoker, Limits::new().with_max_depth(max));
        assert!(depth(4).is_ok());
        assert_eq!(depth(3).unwrap_err(), CfrError::TooDeep(3));
    }

    #[test]
    fn a_single_terminal_state_is_a_game() {
        let tree = build(vec![terminal(2.5)]).unwrap();
        assert_eq!(tree.node_count(), 1);
        assert_eq!(tree.info_set_count(), 0);
        assert_eq!(tree.depth(), 0);
    }

    #[test]
    fn invalid_utilities_are_rejected() {
        for utility in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                build(vec![terminal(utility)]).unwrap_err(),
                CfrError::InvalidUtility
            );
        }
    }

    #[test]
    fn invalid_chance_states_are_rejected() {
        let with = |probabilities: Vec<f64>| {
            let next = vec![1; probabilities.len()];
            build(vec![chance(probabilities, next), terminal(0.0)])
        };
        assert!(with(vec![0.25, 0.75]).is_ok());
        assert!(with(vec![0.0, 1.0]).is_ok());
        for probabilities in [
            vec![],
            vec![0.5, 0.6],
            vec![0.5, 0.4],
            vec![1.5, -0.5],
            vec![f64::NAN, 1.0],
        ] {
            assert_eq!(with(probabilities).unwrap_err(), CfrError::InvalidChance);
        }
    }

    #[test]
    fn a_decision_needs_an_action() {
        let error = build(vec![decision(Player::First, "root", vec![])]).unwrap_err();
        assert_eq!(error, CfrError::NoActions("root".into()));
    }

    #[test]
    fn an_information_set_has_one_player_and_one_action_count() {
        // The same key with two and with one action.
        let error = build(vec![
            chance(vec![0.5, 0.5], vec![1, 2]),
            decision(Player::First, "same", vec![3, 3]),
            decision(Player::First, "same", vec![3]),
            terminal(0.0),
        ])
        .unwrap_err();
        assert_eq!(error, CfrError::InconsistentInfoSet("same".into()));

        // The same key for both players.
        let error = build(vec![
            chance(vec![0.5, 0.5], vec![1, 2]),
            decision(Player::First, "same", vec![3, 3]),
            decision(Player::Second, "same", vec![3, 3]),
            terminal(0.0),
        ])
        .unwrap_err();
        assert_eq!(error, CfrError::InconsistentInfoSet("same".into()));
    }

    #[test]
    fn forgetting_an_own_action_is_imperfect_recall() {
        // The first player moves twice and cannot tell afterwards which
        // action they took first.
        let error = build(vec![
            decision(Player::First, "first", vec![1, 2]),
            decision(Player::First, "second", vec![3, 3]),
            decision(Player::First, "second", vec![3, 3]),
            terminal(0.0),
        ])
        .unwrap_err();
        assert_eq!(error, CfrError::ImperfectRecall("second".into()));
    }

    #[test]
    fn not_seeing_the_opponent_is_perfect_recall() {
        // The second player does not see the first player's action.
        let tree = build(vec![
            decision(Player::First, "first", vec![1, 2]),
            decision(Player::Second, "second", vec![3, 4]),
            decision(Player::Second, "second", vec![4, 3]),
            terminal(1.0),
            terminal(-1.0),
        ])
        .unwrap();
        assert_eq!(tree.info_set_count(), 2);
        assert_eq!(tree.node_count(), 7);
    }

    #[test]
    fn long_keys_are_clipped_in_errors() {
        let key = "k".repeat(500);
        let error = build(vec![decision(Player::First, &key, vec![])]).unwrap_err();
        assert_eq!(error, CfrError::NoActions("k".repeat(48)));
    }
}
