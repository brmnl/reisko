use crate::config::{on_or_above, to_chips};
use crate::{Action, Position, Street, TreeConfig, TreeError};

/// The number of two-card hands, used by the memory estimate.
const HANDS: u64 = 1_326;

/// The bytes a solve stores per action, hand and board: a regret and a
/// strategy sum as 32-bit floats.
const BYTES_PER_ENTRY: u64 = 8;

/// Identifies a node of a [`BetTree`]. It is the index of the node in
/// [`BetTree::nodes`].
pub type NodeId = usize;

/// What happens at a node of a betting tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    /// A player chooses an action.
    Decision {
        /// The player to act.
        player: Position,
        /// The legal actions, in the order described at [`BetTree`].
        actions: Vec<Action>,
        /// The node that each action leads to, parallel to `actions`.
        children: Vec<NodeId>,
    },
    /// The betting of a street is over and the next board card is dealt.
    Chance {
        /// The first decision node of the next street.
        child: NodeId,
    },
    /// A player folded. The other player wins the pot.
    Fold {
        /// The player who folded.
        folder: Position,
    },
    /// The hands are compared. If the street of the node is not the river,
    /// the players are all-in and the remaining board cards are dealt without
    /// further betting.
    Showdown,
}

/// A node of a betting tree with the chips in play when it is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    street: Street,
    pot: u32,
    invested: [u32; 2],
    kind: NodeKind,
}

impl Node {
    /// Returns the street of the node. For a chance node it is the street
    /// that just ended.
    #[must_use]
    pub const fn street(&self) -> Street {
        self.street
    }

    /// Returns the pot in chips: the starting pot plus everything both
    /// players have put in since.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns the chips a player has put in since the start of the subgame.
    #[must_use]
    pub const fn invested(&self, position: Position) -> u32 {
        self.invested[position.index()]
    }

    /// Returns what happens at the node.
    #[must_use]
    pub const fn kind(&self) -> &NodeKind {
        &self.kind
    }

    /// Returns `true` for a fold or a showdown.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        matches!(self.kind, NodeKind::Fold { .. } | NodeKind::Showdown)
    }
}

/// The size of a betting tree.
///
/// It is computed by [`TreeConfig::stats`] without building the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeStats {
    start_street: Street,
    nodes: usize,
    decisions: [usize; 3],
    actions: [usize; 3],
    chances: usize,
    folds: usize,
    showdowns: usize,
}

impl TreeStats {
    const fn new(start_street: Street) -> TreeStats {
        TreeStats {
            start_street,
            nodes: 0,
            decisions: [0; 3],
            actions: [0; 3],
            chances: 0,
            folds: 0,
            showdowns: 0,
        }
    }

    /// Returns the total number of nodes.
    #[must_use]
    pub const fn nodes(&self) -> usize {
        self.nodes
    }

    /// Returns the number of decision nodes on a street.
    #[must_use]
    pub const fn decisions(&self, street: Street) -> usize {
        self.decisions[street.index()]
    }

    /// Returns the number of actions over all decision nodes of a street.
    #[must_use]
    pub const fn actions(&self, street: Street) -> usize {
        self.actions[street.index()]
    }

    /// Returns the number of chance nodes.
    #[must_use]
    pub const fn chances(&self) -> usize {
        self.chances
    }

    /// Returns the number of fold nodes.
    #[must_use]
    pub const fn folds(&self) -> usize {
        self.folds
    }

    /// Returns the number of showdown nodes.
    #[must_use]
    pub const fn showdowns(&self) -> usize {
        self.showdowns
    }

    /// Returns an upper estimate of the bytes a solve of the tree stores.
    ///
    /// A solve keeps a regret and a strategy sum, 8 bytes together, for every
    /// action of every decision node, for each of the 1,326 hands and for
    /// every board the node can be reached with. A node on the starting
    /// street has one board. From the flop there are 49 turn cards and 49
    /// times 48 turn and river cards. From the turn there are 48 river cards.
    ///
    /// The estimate ignores suit isomorphism, card removal and compression,
    /// so a solver may need less.
    #[must_use]
    pub fn memory_estimate(&self) -> u64 {
        let unseen: u64 = match self.start_street {
            Street::Flop => 49,
            Street::Turn => 48,
            Street::River => 0,
        };
        let mut boards = 1u64;
        let mut next_cards = unseen;
        let mut total = 0u64;
        for street in Street::ALL {
            if street < self.start_street {
                continue;
            }
            let actions = u64::try_from(self.actions[street.index()]).unwrap_or(u64::MAX);
            total = total.saturating_add(
                actions
                    .saturating_mul(boards)
                    .saturating_mul(HANDS)
                    .saturating_mul(BYTES_PER_ENTRY),
            );
            boards = boards.saturating_mul(next_cards);
            next_cards = next_cards.saturating_sub(1);
        }
        total
    }
}

/// The betting of one street while the tree is expanded.
#[derive(Debug, Clone, Copy)]
struct State {
    street: Street,
    /// The chips each player has put in on earlier streets of the subgame.
    invested_before: u32,
    /// The chips each player has put in on this street.
    level: [u32; 2],
    to_act: Position,
    /// The number of raises on this street.
    raises: u8,
    /// The size of the last bet or raise increment on this street.
    last_raise: u32,
    /// The last player to bet or raise on this street.
    aggressor: Option<Position>,
    /// The last player to bet or raise on the street before.
    previous_aggressor: Option<Position>,
}

/// Where an action leads.
enum Outcome {
    /// Another decision on the same street.
    Decide(State),
    /// The given player folded.
    Fold(Position, State),
    /// The hands are compared.
    Showdown(State),
    /// The street ended, and the second state starts the next street.
    Deal(State, State),
}

/// Receives the nodes of a tree in the order they are created.
trait Sink {
    /// Adds a node and returns its identifier.
    fn add(&mut self, node: Node) -> Result<NodeId, TreeError>;
    /// Replaces the kind of a node that was added before.
    fn set_kind(&mut self, id: NodeId, kind: NodeKind);
}

/// Counts nodes without storing them and stops at a limit.
struct Counter {
    count: usize,
    max_nodes: usize,
}

impl Sink for Counter {
    fn add(&mut self, _node: Node) -> Result<NodeId, TreeError> {
        if self.count >= self.max_nodes {
            return Err(TreeError::TooManyNodes(self.max_nodes));
        }
        self.count += 1;
        Ok(self.count - 1)
    }

    fn set_kind(&mut self, _id: NodeId, _kind: NodeKind) {}
}

/// Stores the nodes.
struct Collector {
    nodes: Vec<Node>,
}

impl Sink for Collector {
    fn add(&mut self, node: Node) -> Result<NodeId, TreeError> {
        self.nodes.push(node);
        Ok(self.nodes.len() - 1)
    }

    fn set_kind(&mut self, id: NodeId, kind: NodeKind) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.kind = kind;
        }
    }
}

/// Expands a configuration into nodes.
struct Expander<'a> {
    config: &'a TreeConfig,
}

impl Expander<'_> {
    fn root(&self) -> State {
        State {
            street: self.config.start_street,
            invested_before: 0,
            level: [0, 0],
            to_act: Position::OutOfPosition,
            raises: 0,
            last_raise: 0,
            aggressor: None,
            previous_aggressor: self.config.previous_aggressor,
        }
    }

    /// Returns the chips each player had left at the start of the street.
    fn street_stack(&self, state: &State) -> u32 {
        self.config
            .effective_stack
            .saturating_sub(state.invested_before)
    }

    fn pot(&self, state: &State) -> u32 {
        self.config
            .starting_pot
            .saturating_add(state.invested_before.saturating_mul(2))
            .saturating_add(state.level[0])
            .saturating_add(state.level[1])
    }

    fn node(&self, state: &State, kind: NodeKind) -> Node {
        Node {
            street: state.street,
            pot: self.pot(state),
            invested: [
                state.invested_before.saturating_add(state.level[0]),
                state.invested_before.saturating_add(state.level[1]),
            ],
            kind,
        }
    }

    /// Returns `true` if putting in `added` chips out of `remaining` is an
    /// all-in under the threshold.
    fn is_all_in(&self, added: u32, remaining: u32) -> bool {
        added >= remaining
            || on_or_above(f64::from(added)) >= self.config.all_in_threshold * f64::from(remaining)
    }

    /// Returns the amounts a player can bet when there is no bet to face,
    /// from small to large. The last one can be the whole stack.
    fn bet_amounts(&self, state: &State, player: Position) -> Vec<u32> {
        let stack = self.street_stack(state);
        if stack == 0 {
            return Vec::new();
        }
        let pot = f64::from(self.pot(state));
        let sizes = &self.config.sizes[state.street.index()][player.index()];
        let mut amounts: Vec<u32> = sizes
            .bets()
            .iter()
            .map(|size| {
                let amount = to_chips(on_or_above(size * pot).round()).max(self.config.min_bet);
                if self.is_all_in(amount, stack) {
                    stack
                } else {
                    amount
                }
            })
            .collect();
        if self.config.add_all_in {
            amounts.push(stack);
        }
        amounts.sort_unstable();
        amounts.dedup();
        amounts
    }

    /// Returns the street totals a player can raise to when facing a bet,
    /// from small to large. The last one can be the whole stack.
    fn raise_levels(&self, state: &State, player: Position) -> Vec<u32> {
        let stack = self.street_stack(state);
        let own = state.level[player.index()];
        let other = state.level[player.opponent().index()];
        if state.raises >= self.config.max_raises || other >= stack {
            return Vec::new();
        }
        let pot_after_call = f64::from(self.pot(state).saturating_add(other - own));
        let min_raise = state.last_raise.max(self.config.min_bet);
        let sizes = &self.config.sizes[state.street.index()][player.index()];
        let mut levels: Vec<u32> = sizes
            .raises()
            .iter()
            .map(|size| {
                let raise_by = to_chips(on_or_above(size * pot_after_call).round()).max(min_raise);
                let level = other.saturating_add(raise_by);
                if level >= stack || self.is_all_in(level - own, stack - own) {
                    stack
                } else {
                    level
                }
            })
            .collect();
        if self.config.add_all_in {
            levels.push(stack);
        }
        levels.sort_unstable();
        levels.dedup();
        levels
    }

    /// Returns the state at the start of the street after the given one.
    fn next_street(state: &State, street: Street) -> State {
        State {
            street,
            invested_before: state.invested_before.saturating_add(state.level[0]),
            level: [0, 0],
            to_act: Position::OutOfPosition,
            raises: 0,
            last_raise: 0,
            aggressor: None,
            previous_aggressor: state.aggressor,
        }
    }

    /// Returns where the end of the betting of a street leads.
    fn close_street(&self, state: State) -> Outcome {
        let all_in = state.level[0] >= self.street_stack(&state) && state.level[0] > 0;
        match state.street.next() {
            Some(street) if !all_in => Outcome::Deal(state, Self::next_street(&state, street)),
            _ => Outcome::Showdown(state),
        }
    }

    /// Returns the legal actions of a state and where each one leads.
    fn options(&self, state: &State) -> Vec<(Action, Outcome)> {
        let player = state.to_act;
        let other_player = player.opponent();
        let own = state.level[player.index()];
        let other = state.level[other_player.index()];
        let stack = self.street_stack(state);
        let mut options = Vec::new();

        if other > own {
            options.push((Action::Fold, Outcome::Fold(player, *state)));
            let mut called = *state;
            called.level[player.index()] = other;
            options.push((Action::Call, self.close_street(called)));
            for level in self.raise_levels(state, player) {
                let mut next = *state;
                next.level[player.index()] = level;
                next.last_raise = level - other;
                next.raises = state.raises.saturating_add(1);
                next.aggressor = Some(player);
                next.to_act = other_player;
                let action = if level >= stack {
                    Action::AllIn(level)
                } else {
                    Action::Raise(level)
                };
                options.push((action, Outcome::Decide(next)));
            }
            return options;
        }

        // No bet to face.
        let check = if player == Position::OutOfPosition {
            let mut next = *state;
            next.to_act = other_player;
            Outcome::Decide(next)
        } else {
            self.close_street(*state)
        };
        options.push((Action::Check, check));

        let donk = player == Position::OutOfPosition
            && state.previous_aggressor == Some(Position::InPosition);
        if donk && !self.config.allow_donk {
            return options;
        }
        for amount in self.bet_amounts(state, player) {
            let mut next = *state;
            next.level[player.index()] = amount;
            next.last_raise = amount;
            next.aggressor = Some(player);
            next.to_act = other_player;
            let action = if amount >= stack {
                Action::AllIn(amount)
            } else {
                Action::Bet(amount)
            };
            options.push((action, Outcome::Decide(next)));
        }
        options
    }

    /// Adds a node to the sink and counts it.
    fn add<S: Sink>(
        &self,
        sink: &mut S,
        counts: &mut TreeStats,
        state: &State,
        kind: NodeKind,
    ) -> Result<NodeId, TreeError> {
        counts.nodes += 1;
        match kind {
            NodeKind::Decision { .. } => counts.decisions[state.street.index()] += 1,
            NodeKind::Chance { .. } => counts.chances += 1,
            NodeKind::Fold { .. } => counts.folds += 1,
            NodeKind::Showdown => counts.showdowns += 1,
        }
        sink.add(self.node(state, kind))
    }

    /// Adds the decision node of a state and everything below it.
    fn expand<S: Sink>(
        &self,
        sink: &mut S,
        counts: &mut TreeStats,
        state: &State,
    ) -> Result<NodeId, TreeError> {
        let placeholder = NodeKind::Decision {
            player: state.to_act,
            actions: Vec::new(),
            children: Vec::new(),
        };
        let id = self.add(sink, counts, state, placeholder)?;
        let options = self.options(state);
        counts.actions[state.street.index()] += options.len();

        let mut actions = Vec::with_capacity(options.len());
        let mut children = Vec::with_capacity(options.len());
        for (action, outcome) in options {
            let child = match outcome {
                Outcome::Decide(next) => self.expand(sink, counts, &next)?,
                Outcome::Fold(folder, end) => {
                    self.add(sink, counts, &end, NodeKind::Fold { folder })?
                }
                Outcome::Showdown(end) => self.add(sink, counts, &end, NodeKind::Showdown)?,
                Outcome::Deal(end, next) => {
                    let chance = self.add(sink, counts, &end, NodeKind::Chance { child: 0 })?;
                    let child = self.expand(sink, counts, &next)?;
                    sink.set_kind(chance, NodeKind::Chance { child });
                    chance
                }
            };
            actions.push(action);
            children.push(child);
        }
        sink.set_kind(
            id,
            NodeKind::Decision {
                player: state.to_act,
                actions,
                children,
            },
        );
        Ok(id)
    }
}

impl TreeConfig {
    /// Returns the size of the tree without building it.
    ///
    /// # Errors
    ///
    /// Returns a [`TreeError`] if the configuration is invalid or the tree
    /// has more nodes than the configured limit.
    pub fn stats(&self) -> Result<TreeStats, TreeError> {
        self.validate()?;
        let expander = Expander { config: self };
        let mut counter = Counter {
            count: 0,
            max_nodes: self.max_nodes,
        };
        let mut stats = TreeStats::new(self.start_street);
        expander.expand(&mut counter, &mut stats, &expander.root())?;
        Ok(stats)
    }
}

/// The betting tree of a heads-up subgame after the flop.
///
/// The tree describes who can act, with which bet sizes, and how many chips
/// are in the pot at every point. It knows nothing about cards. A chance node
/// stands for the next board card, whatever it is.
///
/// # Order
///
/// Nodes are stored depth first: a node is followed by the subtree of its
/// first action, then the subtree of its second action, and so on. The root
/// is node 0. The actions of a decision node are in this order: fold, then
/// check or call, then bets or raises from small to large, with the all-in
/// last. The order is fixed, so the same configuration always gives the same
/// tree.
///
/// # Bet sizes
///
/// See [`BetSizes`](crate::BetSizes) for the meaning of the sizes. A raise is
/// at least as large as the bet or raise before it. A bet or raise that would
/// put in at least the all-in threshold of the player's remaining chips
/// becomes an all-in. Sizes that lead to the same amount are merged.
///
/// # Examples
///
/// ```
/// use reisko_tree::{Action, BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};
///
/// // A river with a pot of 100 and 100 behind: check or bet the pot.
/// let config = TreeConfig::new(Street::River, 100, 100)
///     .with_sizes(&BetSizes::new(&[1.0], &[]));
/// let tree = BetTree::build(&config)?;
/// assert_eq!(tree.len(), 9);
///
/// let NodeKind::Decision { player, actions, .. } = tree.nodes()[0].kind() else {
///     unreachable!("the root is a decision");
/// };
/// assert_eq!(*player, Position::OutOfPosition);
/// assert_eq!(actions, &[Action::Check, Action::AllIn(100)]);
/// # Ok::<(), reisko_tree::TreeError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct BetTree {
    config: TreeConfig,
    nodes: Vec<Node>,
    stats: TreeStats,
}

impl BetTree {
    /// Builds the tree of a configuration.
    ///
    /// The size of the tree is computed first. Nothing is built if the tree
    /// exceeds the node limit or the memory limit of the configuration.
    ///
    /// # Errors
    ///
    /// Returns a [`TreeError`] if the configuration is invalid, if the tree
    /// has more nodes than the limit, or if the memory estimate of a solve
    /// exceeds the limit.
    pub fn build(config: &TreeConfig) -> Result<BetTree, TreeError> {
        let stats = config.stats()?;
        if let Some(limit) = config.max_memory {
            let needed = stats.memory_estimate();
            if needed > limit {
                return Err(TreeError::MemoryLimit { needed, limit });
            }
        }
        let expander = Expander { config };
        let mut collector = Collector {
            nodes: Vec::with_capacity(stats.nodes()),
        };
        let mut recount = TreeStats::new(config.start_street);
        expander.expand(&mut collector, &mut recount, &expander.root())?;
        Ok(BetTree {
            config: config.clone(),
            nodes: collector.nodes,
            stats,
        })
    }

    /// Returns the configuration the tree was built from.
    #[must_use]
    pub const fn config(&self) -> &TreeConfig {
        &self.config
    }

    /// Returns the size of the tree.
    #[must_use]
    pub const fn stats(&self) -> TreeStats {
        self.stats
    }

    /// Returns all nodes. The index of a node is its [`NodeId`], and the root
    /// is the first node.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Returns the node with the given identifier, or `None` if there is no
    /// such node.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    /// Returns the number of nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the configuration of the tree that starts at a node, so that
    /// the game below the node can be built and solved on its own.
    ///
    /// The node must be the root or the first node of a street: the node
    /// that follows a dealt card. Returns `None` for every other node and
    /// for an unknown identifier.
    ///
    /// The new tree starts on the street of the node with the pot of the
    /// node and the chips that both players have left. The player who bet
    /// or raised last on the street before counts as the previous
    /// aggressor. All other settings are kept. Building the configuration
    /// gives the same lines, actions and rake as below the node.
    ///
    /// Payoffs of the new tree are relative to its own start. A payoff
    /// below the node in this tree is the payoff in the new tree less the
    /// chips that the player had put in before the node.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_tree::{BetTree, NodeKind, Street, TreeConfig};
    ///
    /// let tree = BetTree::build(&TreeConfig::new(Street::Turn, 100, 500))?;
    /// // The first river node: the child of the first chance node.
    /// let river = tree
    ///     .nodes()
    ///     .iter()
    ///     .find_map(|node| match node.kind() {
    ///         NodeKind::Chance { child } => Some(*child),
    ///         _ => None,
    ///     })
    ///     .ok_or("the tree has a river")?;
    /// let config = tree.config_at(river).ok_or("a street starts here")?;
    /// assert_eq!(config.start_street(), Street::River);
    /// assert_eq!(config.starting_pot(), tree.nodes()[river].pot());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn config_at(&self, id: NodeId) -> Option<TreeConfig> {
        let node = self.nodes.get(id)?;
        if id == 0 {
            return Some(self.config.clone());
        }
        // Walk the tree and remember who bet or raised last on the street
        // of each node, to find the chance node that leads to the node.
        let mut open: Vec<(NodeId, Option<Position>)> = vec![(0, None)];
        while let Some((at, aggressor)) = open.pop() {
            match &self.nodes.get(at)?.kind {
                NodeKind::Decision {
                    player,
                    actions,
                    children,
                } => {
                    for (action, &child) in actions.iter().zip(children) {
                        let aggressor = if action.is_aggressive() {
                            Some(*player)
                        } else {
                            aggressor
                        };
                        open.push((child, aggressor));
                    }
                }
                NodeKind::Chance { child } if *child == id => {
                    let invested = node.invested[0].max(node.invested[1]);
                    let mut config = self.config.clone();
                    config.start_street = node.street;
                    config.starting_pot = node.pot;
                    config.effective_stack = self.config.effective_stack.saturating_sub(invested);
                    config.previous_aggressor = aggressor;
                    return Some(config);
                }
                NodeKind::Chance { child } => open.push((*child, None)),
                NodeKind::Fold { .. } | NodeKind::Showdown => {}
            }
        }
        None
    }

    /// Returns `true` if the tree has no nodes. A built tree always has a
    /// root.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Returns the rake taken from the pot at a node, in chips.
    ///
    /// The rake is taken from the chips that both players have matched. The
    /// part of a bet that was not called goes back to the bettor and pays no
    /// rake. So after a fold the rake is computed from the starting pot plus
    /// twice the chips of the player who folded.
    ///
    /// Returns `None` if there is no node with this identifier.
    #[must_use]
    pub fn rake(&self, id: NodeId) -> Option<u32> {
        let node = self.nodes.get(id)?;
        let matched = node.invested[0].min(node.invested[1]);
        let raked_pot = self
            .config
            .starting_pot
            .saturating_add(matched.saturating_mul(2));
        // Every subgame of this tree starts on the flop or later.
        Some(self.config.rake.amount(raked_pot, true))
    }

    /// Returns what each player wins or loses at a terminal node, in chips
    /// relative to the start of the subgame. The first value belongs to the
    /// player out of position.
    ///
    /// The winner receives the pot less the rake and has paid their own
    /// chips. The loser has paid their own chips. At a fold node the winner
    /// is the player who did not fold, and `showdown_winner` is ignored. At a
    /// showdown node `showdown_winner` names the winner, and `None` splits
    /// the pot.
    ///
    /// Returns `None` if the node is not a fold or a showdown.
    #[must_use]
    pub fn payoffs(&self, id: NodeId, showdown_winner: Option<Position>) -> Option<[f64; 2]> {
        let node = self.nodes.get(id)?;
        let winner = match node.kind {
            NodeKind::Fold { folder } => Some(folder.opponent()),
            NodeKind::Showdown => showdown_winner,
            NodeKind::Decision { .. } | NodeKind::Chance { .. } => return None,
        };
        let prize = f64::from(node.pot.saturating_sub(self.rake(id)?));
        let invested = node.invested.map(f64::from);
        Some(match winner {
            Some(Position::OutOfPosition) => [prize - invested[0], -invested[1]],
            Some(Position::InPosition) => [-invested[0], prize - invested[1]],
            None => [prize / 2.0 - invested[0], prize / 2.0 - invested[1]],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BetSizes, Rake};

    const OOP: Position = Position::OutOfPosition;
    const IP: Position = Position::InPosition;

    /// Follows a line of actions from the root and returns the node reached.
    fn walk<'a>(tree: &'a BetTree, line: &[Action]) -> (NodeId, &'a Node) {
        let mut id = 0;
        for action in line {
            let NodeKind::Decision {
                actions, children, ..
            } = tree.nodes()[id].kind()
            else {
                panic!("{action} is taken at a node that is not a decision");
            };
            let index = actions
                .iter()
                .position(|candidate| candidate == action)
                .unwrap_or_else(|| panic!("{action} is not among {actions:?}"));
            id = children[index];
            // A chance node has one child.
            if let NodeKind::Chance { child } = tree.nodes()[id].kind() {
                id = *child;
            }
        }
        (id, &tree.nodes()[id])
    }

    fn actions(tree: &BetTree, line: &[Action]) -> Vec<Action> {
        match walk(tree, line).1.kind() {
            NodeKind::Decision { actions, .. } => actions.clone(),
            other => panic!("expected a decision, found {other:?}"),
        }
    }

    fn player(tree: &BetTree, line: &[Action]) -> Position {
        match walk(tree, line).1.kind() {
            NodeKind::Decision { player, .. } => *player,
            other => panic!("expected a decision, found {other:?}"),
        }
    }

    /// A configuration without the default sizes, the extra all-in and the
    /// all-in threshold, so that a test states everything it uses.
    fn plain(street: Street, pot: u32, stack: u32) -> TreeConfig {
        TreeConfig::new(street, pot, stack)
            .with_sizes(&BetSizes::none())
            .with_all_in(false)
            .with_all_in_threshold(1.0)
    }

    #[test]
    fn a_pot_sized_all_in_on_the_river() {
        // Pot 100, 100 behind, bet the pot. Written out by hand:
        //   0 OOP: check, all-in 100
        //   1   IP after the check: check, all-in 100
        //   2     showdown, pot 100
        //   3     OOP facing the all-in: fold, call
        //   4       OOP folds, pot 200
        //   5       showdown, pot 300
        //   6   IP facing the all-in: fold, call
        //   7     IP folds, pot 200
        //   8     showdown, pot 300
        let config = plain(Street::River, 100, 100).with_sizes(&BetSizes::new(&[1.0], &[]));
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(tree.len(), 9);
        assert!(!tree.is_empty());

        let all_in = Action::AllIn(100);
        assert_eq!(actions(&tree, &[]), [Action::Check, all_in]);
        assert_eq!(player(&tree, &[]), OOP);
        assert_eq!(actions(&tree, &[Action::Check]), [Action::Check, all_in]);
        assert_eq!(player(&tree, &[Action::Check]), IP);
        assert_eq!(
            actions(&tree, &[Action::Check, all_in]),
            [Action::Fold, Action::Call]
        );
        assert_eq!(player(&tree, &[Action::Check, all_in]), OOP);
        assert_eq!(actions(&tree, &[all_in]), [Action::Fold, Action::Call]);

        let (id, node) = walk(&tree, &[Action::Check, Action::Check]);
        assert_eq!((id, node.kind(), node.pot()), (2, &NodeKind::Showdown, 100));
        let (id, node) = walk(&tree, &[Action::Check, all_in, Action::Fold]);
        assert_eq!(id, 4);
        assert_eq!(node.kind(), &NodeKind::Fold { folder: OOP });
        assert_eq!(
            (node.pot(), node.invested(OOP), node.invested(IP)),
            (200, 0, 100)
        );
        let (id, node) = walk(&tree, &[all_in, Action::Call]);
        assert_eq!((id, node.kind()), (8, &NodeKind::Showdown));
        assert_eq!(
            (node.pot(), node.invested(OOP), node.invested(IP)),
            (300, 100, 100)
        );
        assert!(node.is_terminal());
        assert_eq!(node.street(), Street::River);

        let stats = tree.stats();
        assert_eq!(stats, config.stats().unwrap());
        assert_eq!(stats.nodes(), 9);
        assert_eq!(stats.decisions(Street::River), 4);
        assert_eq!(stats.actions(Street::River), 8);
        assert_eq!(
            (stats.chances(), stats.folds(), stats.showdowns()),
            (0, 2, 3)
        );
        // 8 actions, one board, 1,326 hands, 8 bytes each.
        assert_eq!(stats.memory_estimate(), 8 * 1_326 * 8);
    }

    #[test]
    fn a_tree_without_bets_is_checked_down() {
        use Street::{Flop, River, Turn};

        // Two checks per street and a card between the streets:
        // 2 + 1 + 2 + 1 + 2 + 1 showdown = 9 nodes.
        let config = plain(Street::Flop, 100, 1_000);
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(tree.len(), 9);
        let stats = tree.stats();
        for street in Street::ALL {
            assert_eq!(stats.decisions(street), 2);
            assert_eq!(stats.actions(street), 2);
        }
        assert_eq!(
            (stats.chances(), stats.folds(), stats.showdowns()),
            (2, 0, 1)
        );
        // Flop 2 actions on 1 board, turn 2 on 49, river 2 on 49 * 48.
        assert_eq!(
            stats.memory_estimate(),
            (2 + 2 * 49 + 2 * 49 * 48) * 1_326 * 8
        );

        let streets: Vec<Street> = tree.nodes().iter().map(Node::street).collect();
        assert_eq!(
            streets,
            [Flop, Flop, Flop, Turn, Turn, Turn, River, River, River]
        );
        assert_eq!(tree.nodes()[2].kind(), &NodeKind::Chance { child: 3 });
        assert_eq!(tree.nodes()[8].kind(), &NodeKind::Showdown);

        // From the turn there are 48 river cards.
        let turn = plain(Street::Turn, 100, 1_000).stats().unwrap();
        assert_eq!(turn.memory_estimate(), (2 + 2 * 48) * 1_326 * 8);
    }

    #[test]
    fn bets_and_raises_are_fractions_of_the_pot() {
        let config = plain(Street::River, 100, 1_000)
            .with_sizes(&BetSizes::new(&[0.5], &[1.0]))
            .with_max_raises(1);
        let tree = BetTree::build(&config).unwrap();

        // Half of the pot of 100.
        let bet = Action::Bet(50);
        assert_eq!(actions(&tree, &[]), [Action::Check, bet]);
        // The call makes the pot 200. A raise of one pot adds 200 on top of
        // the 50 to call, for 250 in total.
        let raise = Action::Raise(250);
        assert_eq!(actions(&tree, &[bet]), [Action::Fold, Action::Call, raise]);
        // One raise per street: no further raise.
        assert_eq!(actions(&tree, &[bet, raise]), [Action::Fold, Action::Call]);

        let (_, node) = walk(&tree, &[bet, raise, Action::Call]);
        assert_eq!(node.kind(), &NodeKind::Showdown);
        assert_eq!(
            (node.pot(), node.invested(OOP), node.invested(IP)),
            (600, 250, 250)
        );
        let (_, node) = walk(&tree, &[bet, raise, Action::Fold]);
        assert_eq!(node.kind(), &NodeKind::Fold { folder: OOP });
        assert_eq!(
            (node.pot(), node.invested(OOP), node.invested(IP)),
            (400, 50, 250)
        );

        // The same sizes after a check.
        assert_eq!(actions(&tree, &[Action::Check]), [Action::Check, bet]);
        assert_eq!(
            actions(&tree, &[Action::Check, bet]),
            [Action::Fold, Action::Call, raise]
        );
    }

    #[test]
    fn amounts_are_rounded_to_whole_chips() {
        // A third of 100 is 33, two thirds of 101 is 67.33.
        let tree = BetTree::build(
            &plain(Street::River, 100, 1_000).with_sizes(&BetSizes::new(&[0.33, 0.335], &[])),
        )
        .unwrap();
        assert_eq!(
            actions(&tree, &[]),
            [Action::Check, Action::Bet(33), Action::Bet(34)]
        );
        let tree = BetTree::build(
            &plain(Street::River, 101, 1_000).with_sizes(&BetSizes::new(&[2.0 / 3.0], &[])),
        )
        .unwrap();
        assert_eq!(actions(&tree, &[]), [Action::Check, Action::Bet(67)]);
    }

    #[test]
    fn a_raise_is_at_least_the_bet_before_it() {
        // A bet of two pots is 200. A raise of a tenth of the pot after the
        // call (500) would add 50, which is below the 200 of the bet, so it
        // adds 200.
        let config = plain(Street::River, 100, 10_000)
            .with_sizes(&BetSizes::new(&[2.0], &[0.1]))
            .with_max_raises(2);
        let tree = BetTree::build(&config).unwrap();
        let bet = Action::Bet(200);
        let raise = Action::Raise(400);
        assert_eq!(actions(&tree, &[bet]), [Action::Fold, Action::Call, raise]);
        // The next raise: the call makes the pot 100 + 400 + 400 = 900, a
        // tenth is 90, below the last raise of 200, so 400 + 200 = 600.
        assert_eq!(
            actions(&tree, &[bet, raise]),
            [Action::Fold, Action::Call, Action::Raise(600)]
        );
        // The cap of two raises is reached.
        assert_eq!(
            actions(&tree, &[bet, raise, Action::Raise(600)]),
            [Action::Fold, Action::Call]
        );
    }

    #[test]
    fn the_minimum_bet_applies_to_bets_and_raises() {
        let config = plain(Street::River, 10, 1_000)
            .with_sizes(&BetSizes::new(&[0.5], &[0.5]))
            .with_min_bet(20)
            .with_max_raises(1);
        let tree = BetTree::build(&config).unwrap();
        // Half of the pot is 5, below the minimum of 20.
        let bet = Action::Bet(20);
        assert_eq!(actions(&tree, &[]), [Action::Check, bet]);
        // Half of the pot after the call (50) is 25, above the minimum.
        assert_eq!(
            actions(&tree, &[bet]),
            [Action::Fold, Action::Call, Action::Raise(45)]
        );
    }

    #[test]
    fn the_all_in_threshold_turns_large_bets_into_all_ins() {
        let sizes = BetSizes::new(&[0.5, 0.9], &[]);
        // 90 of 120 remaining chips is 75 percent, above the threshold.
        let config = plain(Street::River, 100, 120)
            .with_sizes(&sizes)
            .with_all_in_threshold(0.67);
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(
            actions(&tree, &[]),
            [Action::Check, Action::Bet(50), Action::AllIn(120)]
        );
        // With a threshold of 1 the bet of 90 stays.
        let config = plain(Street::River, 100, 120).with_sizes(&sizes);
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(
            actions(&tree, &[]),
            [Action::Check, Action::Bet(50), Action::Bet(90)]
        );
        // A bet larger than the stack is an all-in.
        let config = plain(Street::River, 100, 80).with_sizes(&sizes);
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(
            actions(&tree, &[]),
            [Action::Check, Action::Bet(50), Action::AllIn(80)]
        );
    }

    #[test]
    fn the_extra_all_in_is_offered_for_bets_and_raises() {
        let config = plain(Street::River, 100, 1_000)
            .with_sizes(&BetSizes::new(&[0.5], &[]))
            .with_all_in(true)
            .with_max_raises(1);
        let tree = BetTree::build(&config).unwrap();
        let (bet, all_in) = (Action::Bet(50), Action::AllIn(1_000));
        assert_eq!(actions(&tree, &[]), [Action::Check, bet, all_in]);
        assert_eq!(actions(&tree, &[bet]), [Action::Fold, Action::Call, all_in]);
        // Facing an all-in there is nothing left to raise.
        assert_eq!(actions(&tree, &[all_in]), [Action::Fold, Action::Call]);
        assert_eq!(actions(&tree, &[bet, all_in]), [Action::Fold, Action::Call]);
    }

    #[test]
    fn no_raises_with_a_cap_of_zero() {
        let config = plain(Street::River, 100, 1_000)
            .with_sizes(&BetSizes::new(&[0.5], &[1.0]))
            .with_all_in(true)
            .with_max_raises(0);
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(
            actions(&tree, &[Action::Bet(50)]),
            [Action::Fold, Action::Call]
        );
    }

    #[test]
    fn a_called_all_in_before_the_river_goes_to_showdown() {
        let config = plain(Street::Flop, 100, 300).with_all_in(true);
        let tree = BetTree::build(&config).unwrap();
        let all_in = Action::AllIn(300);
        let (_, node) = walk(&tree, &[all_in, Action::Call]);
        assert_eq!(node.kind(), &NodeKind::Showdown);
        assert_eq!(node.street(), Street::Flop);
        assert_eq!(node.pot(), 700);
        // A call that is not all-in leads to the turn instead.
        let config = plain(Street::Flop, 100, 300).with_sizes(&BetSizes::new(&[0.5], &[]));
        let tree = BetTree::build(&config).unwrap();
        let (_, node) = walk(&tree, &[Action::Bet(50), Action::Call]);
        assert_eq!(node.street(), Street::Turn);
        assert_eq!(
            (node.pot(), node.invested(OOP), node.invested(IP)),
            (200, 50, 50)
        );
        assert_eq!(
            actions(&tree, &[Action::Bet(50), Action::Call]),
            [Action::Check, Action::Bet(100)]
        );
    }

    #[test]
    fn donk_bets_follow_the_previous_aggressor() {
        let sizes = BetSizes::new(&[0.5], &[]);
        let config = |aggressor, allow| {
            plain(Street::Turn, 100, 1_000)
                .with_sizes(&sizes)
                .with_previous_aggressor(aggressor)
                .with_donk_bets(allow)
        };
        let root =
            |aggressor, allow| actions(&BetTree::build(&config(aggressor, allow)).unwrap(), &[]);
        let bet = Action::Bet(50);
        assert_eq!(root(Some(IP), false), [Action::Check]);
        assert_eq!(root(Some(IP), true), [Action::Check, bet]);
        assert_eq!(root(Some(OOP), false), [Action::Check, bet]);
        assert_eq!(root(None, false), [Action::Check, bet]);

        // The player in position can always bet after a check.
        let tree = BetTree::build(&config(Some(IP), false)).unwrap();
        assert_eq!(actions(&tree, &[Action::Check]), [Action::Check, bet]);

        // On the river the aggressor of the turn counts.
        let after_ip_bet = [Action::Check, bet, Action::Call];
        assert_eq!(actions(&tree, &after_ip_bet), [Action::Check]);
        let tree = BetTree::build(&config(Some(OOP), false)).unwrap();
        assert_eq!(actions(&tree, &after_ip_bet), [Action::Check]);
        // A street that is checked through has no aggressor.
        let after_checks = [Action::Check, Action::Check];
        assert_eq!(
            actions(&tree, &after_checks),
            [Action::Check, Action::Bet(50)]
        );
        // The player out of position bet the turn and may bet the river.
        assert_eq!(
            actions(&tree, &[bet, Action::Call]),
            [Action::Check, Action::Bet(100)]
        );
    }

    #[test]
    fn sizes_can_differ_by_street_and_position() {
        let config = plain(Street::Turn, 100, 1_000)
            .with_sizes_for(Street::Turn, OOP, BetSizes::new(&[0.25], &[]))
            .with_sizes_for(Street::Turn, IP, BetSizes::new(&[0.75], &[]))
            .with_sizes_for(Street::River, OOP, BetSizes::new(&[1.0], &[]));
        let tree = BetTree::build(&config).unwrap();
        assert_eq!(actions(&tree, &[]), [Action::Check, Action::Bet(25)]);
        assert_eq!(
            actions(&tree, &[Action::Check]),
            [Action::Check, Action::Bet(75)]
        );
        let river = [Action::Check, Action::Check];
        assert_eq!(actions(&tree, &river), [Action::Check, Action::Bet(100)]);
        assert_eq!(
            actions(&tree, &[Action::Check, Action::Check, Action::Check]),
            [Action::Check]
        );
    }

    #[test]
    fn no_chips_behind_means_no_bets() {
        let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 0)).unwrap();
        assert_eq!(tree.len(), 3);
        assert_eq!(actions(&tree, &[]), [Action::Check]);
        assert_eq!(actions(&tree, &[Action::Check]), [Action::Check]);
    }

    #[test]
    fn payoffs_account_for_the_pot_and_the_rake() {
        let rake = Rake::new(0.05, 10, false).unwrap();
        let config = plain(Street::River, 100, 100)
            .with_sizes(&BetSizes::new(&[1.0], &[]))
            .with_rake(rake);
        let tree = BetTree::build(&config).unwrap();
        let all_in = Action::AllIn(100);

        // The check-through pot of 100 pays 5 rake.
        let (id, _) = walk(&tree, &[Action::Check, Action::Check]);
        assert_eq!(tree.rake(id), Some(5));
        assert_eq!(tree.payoffs(id, Some(OOP)), Some([95.0, 0.0]));
        assert_eq!(tree.payoffs(id, Some(IP)), Some([0.0, 95.0]));
        assert_eq!(tree.payoffs(id, None), Some([47.5, 47.5]));

        // The called all-in makes a pot of 300 with the rake capped at 10.
        let (id, _) = walk(&tree, &[all_in, Action::Call]);
        assert_eq!(tree.rake(id), Some(10));
        assert_eq!(tree.payoffs(id, Some(OOP)), Some([190.0, -100.0]));
        assert_eq!(tree.payoffs(id, None), Some([45.0, 45.0]));

        // After a fold the other player wins, whatever is passed in. The
        // all-in was not called, so only the starting pot of 100 is raked.
        let (id, _) = walk(&tree, &[all_in, Action::Fold]);
        assert_eq!(tree.rake(id), Some(5));
        assert_eq!(tree.payoffs(id, None), Some([95.0, 0.0]));
        assert_eq!(tree.payoffs(id, Some(IP)), Some([95.0, 0.0]));

        // Decisions have no payoffs, and unknown nodes have nothing.
        assert_eq!(tree.payoffs(0, None), None);
        assert_eq!(tree.payoffs(999, None), None);
        assert_eq!(tree.rake(999), None);
        assert!(tree.node(999).is_none());
        assert_eq!(tree.node(0), Some(&tree.nodes()[0]));
        assert_eq!(tree.config(), &config);
    }

    #[test]
    fn limits_are_checked_before_the_tree_is_built() {
        let config = TreeConfig::new(Street::Flop, 100, 10_000);
        let stats = config.stats().unwrap();
        assert!(stats.nodes() > 1_000);

        let limited = config.clone().with_max_nodes(stats.nodes() - 1);
        assert_eq!(
            limited.stats().unwrap_err(),
            TreeError::TooManyNodes(stats.nodes() - 1)
        );
        assert_eq!(
            BetTree::build(&limited).unwrap_err(),
            TreeError::TooManyNodes(stats.nodes() - 1)
        );
        assert!(config.clone().with_max_nodes(stats.nodes()).stats().is_ok());

        let needed = stats.memory_estimate();
        let limited = config.clone().with_max_memory(Some(needed - 1));
        assert_eq!(
            BetTree::build(&limited).unwrap_err(),
            TreeError::MemoryLimit {
                needed,
                limit: needed - 1
            }
        );
        assert!(BetTree::build(&config.with_max_memory(Some(needed))).is_ok());
    }

    #[test]
    fn an_invalid_configuration_is_rejected() {
        assert_eq!(
            BetTree::build(&TreeConfig::new(Street::Flop, 0, 100)).unwrap_err(),
            TreeError::EmptyPot
        );
        assert_eq!(
            TreeConfig::new(Street::Flop, 100, 100)
                .with_min_bet(0)
                .stats()
                .unwrap_err(),
            TreeError::InvalidMinimumBet
        );
    }

    #[test]
    fn building_twice_gives_the_same_tree() {
        let config = TreeConfig::new(Street::Turn, 550, 9_725);
        assert_eq!(BetTree::build(&config), BetTree::build(&config));
    }
}
