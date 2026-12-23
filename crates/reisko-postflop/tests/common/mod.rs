//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use reisko_cards::Card;
use reisko_cfr::{Game, Player, StateKind};
use reisko_eval::{WeightedHand, evaluate_unchecked};
use reisko_postflop::{NodeStrategy, Solver, Subgame};
use reisko_tree::{NodeId, NodeKind, Position};

/// A subgame written out as a game of the generic CFR engine.
///
/// Chance deals one hand to each player, in proportion to the product of the
/// range weights, among the pairs of hands without a shared card. The betting
/// follows the tree of the subgame. Between the streets chance deals the next
/// board card from the cards that are neither on the board nor in a hand. A
/// player's information set is their hand, the node of the tree and the
/// cards dealt so far.
///
/// The generic engine needs a zero-sum game. See [`Utility`] for how the
/// payoffs of the subgame become one.
pub(crate) struct Explicit<'a> {
    subgame: &'a Subgame,
    utility: Utility,
    /// The pairs of hand indices that can be dealt, with their
    /// probabilities.
    deals: Vec<([usize; 2], f64)>,
}

/// How the payoffs of a subgame become the utility of the first player of the
/// generic engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Utility {
    /// The payoff of the player out of position less half the starting pot.
    /// Without rake the payoffs sum to the pot, so this game is the subgame.
    Centered,
    /// The payoff of one player, with the sign that makes it the first
    /// player's utility. The other player is the adversary of this player.
    /// The value and the best response value of this player are those of the
    /// subgame, also with rake. Those of the other player are not.
    Of(Position),
}

/// A state of the explicit game.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExplicitState {
    /// The index of the deal, once the hands are dealt.
    deal: Option<usize>,
    /// The node of the betting tree.
    node: NodeId,
    /// The board cards dealt after the start of the subgame, in order.
    dealt: [Option<Card>; 2],
}

impl<'a> Explicit<'a> {
    pub(crate) fn new(subgame: &'a Subgame) -> Explicit<'a> {
        Explicit::with_utility(subgame, Utility::Centered)
    }

    pub(crate) fn with_utility(subgame: &'a Subgame, utility: Utility) -> Explicit<'a> {
        let first = subgame.hands(Position::OutOfPosition);
        let second = subgame.hands(Position::InPosition);
        let mut deals = Vec::new();
        let mut total = 0.0;
        for (i, a) in first.iter().enumerate() {
            for (j, b) in second.iter().enumerate() {
                if a.iter().any(|card| b.contains(card)) {
                    continue;
                }
                let weight = subgame.weights(Position::OutOfPosition)[i]
                    * subgame.weights(Position::InPosition)[j];
                total += weight;
                deals.push(([i, j], weight));
            }
        }
        for deal in &mut deals {
            deal.1 /= total;
        }
        Explicit {
            subgame,
            utility,
            deals,
        }
    }

    /// Returns the key of the information set of a hand at a node, after the
    /// given dealt cards.
    pub(crate) fn key(position: Position, hand: usize, node: NodeId, dealt: &[Card]) -> String {
        let cards: String = dealt.iter().map(ToString::to_string).collect();
        format!("{position}:{hand}:{node}:{cards}")
    }

    /// Returns the cards of both hands of a deal.
    fn held(&self, deal: [usize; 2]) -> Vec<Card> {
        Position::ALL
            .iter()
            .flat_map(|&position| self.subgame.hands(position)[deal[position.index()]])
            .collect()
    }

    /// Returns the cards that can come next for a deal after the given
    /// cards.
    fn next_cards(&self, deal: [usize; 2], dealt: &[Card]) -> Vec<Card> {
        let held = self.held(deal);
        Card::all()
            .filter(|card| {
                !self.subgame.board().contains(card)
                    && !held.contains(card)
                    && !dealt.contains(card)
            })
            .collect()
    }

    /// Returns `true` if all five board cards are known.
    fn board_complete(&self, dealt: &[Card]) -> bool {
        self.subgame.board().len() + dealt.len() == 5
    }

    /// Returns the winner of a showdown between two hands, or `None` for a
    /// split pot.
    fn winner(&self, deal: [usize; 2], dealt: &[Card]) -> Option<Position> {
        let strength = |position: Position| {
            let mut cards = self.subgame.board().to_vec();
            cards.extend_from_slice(dealt);
            cards.extend_from_slice(&self.subgame.hands(position)[deal[position.index()]]);
            evaluate_unchecked(&cards)
        };
        match strength(Position::OutOfPosition).cmp(&strength(Position::InPosition)) {
            std::cmp::Ordering::Greater => Some(Position::OutOfPosition),
            std::cmp::Ordering::Less => Some(Position::InPosition),
            std::cmp::Ordering::Equal => None,
        }
    }

    fn card_chance(&self, deal: [usize; 2], dealt: &[Card]) -> StateKind {
        let count = self.next_cards(deal, dealt).len();
        let mut share = 0.0;
        for _ in 0..count {
            share += 1.0;
        }
        StateKind::Chance {
            probabilities: vec![1.0 / share; count],
        }
    }
}

impl Game for Explicit<'_> {
    type State = ExplicitState;

    fn initial_state(&self) -> ExplicitState {
        ExplicitState {
            deal: None,
            node: 0,
            dealt: [None, None],
        }
    }

    fn kind(&self, state: &ExplicitState) -> StateKind {
        let Some(deal) = state.deal else {
            return StateKind::Chance {
                probabilities: self
                    .deals
                    .iter()
                    .map(|&(_, probability)| probability)
                    .collect(),
            };
        };
        let hands = self.deals[deal].0;
        let dealt: Vec<Card> = state.dealt.iter().flatten().copied().collect();
        let tree = self.subgame.tree();
        let terminal = |winner| {
            let payoffs = tree.payoffs(state.node, winner).unwrap_or([f64::NAN; 2]);
            StateKind::Terminal {
                utility: match self.utility {
                    Utility::Centered => payoffs[0] - self.subgame.starting_pot() / 2.0,
                    Utility::Of(Position::OutOfPosition) => payoffs[0],
                    Utility::Of(Position::InPosition) => -payoffs[1],
                },
            }
        };
        match tree.nodes()[state.node].kind() {
            NodeKind::Decision {
                player, actions, ..
            } => StateKind::Decision {
                player: match player {
                    Position::OutOfPosition => Player::First,
                    Position::InPosition => Player::Second,
                },
                actions: actions.len(),
                info_set: Explicit::key(*player, hands[player.index()], state.node, &dealt),
            },
            NodeKind::Fold { .. } => terminal(None),
            NodeKind::Showdown if self.board_complete(&dealt) => {
                terminal(self.winner(hands, &dealt))
            }
            // The players are all-in before the river, or the betting of a
            // street is over: the next card is dealt.
            NodeKind::Showdown | NodeKind::Chance { .. } => self.card_chance(hands, &dealt),
        }
    }

    fn next_state(&self, state: &ExplicitState, index: usize) -> ExplicitState {
        let Some(deal) = state.deal else {
            return ExplicitState {
                deal: Some(index),
                ..*state
            };
        };
        let hands = self.deals[deal].0;
        let dealt: Vec<Card> = state.dealt.iter().flatten().copied().collect();
        // The state after the next card is dealt.
        let with_card = || {
            let mut next = state.dealt;
            if let Some(slot) = next.iter_mut().find(|slot| slot.is_none()) {
                *slot = self.next_cards(hands, &dealt).get(index).copied();
            }
            next
        };
        match self.subgame.tree().nodes()[state.node].kind() {
            NodeKind::Decision { children, .. } => ExplicitState {
                node: children[index],
                ..*state
            },
            NodeKind::Chance { child } => ExplicitState {
                node: *child,
                dealt: with_card(),
                ..*state
            },
            NodeKind::Showdown => ExplicitState {
                dealt: with_card(),
                ..*state
            },
            NodeKind::Fold { .. } => *state,
        }
    }
}

/// Returns every ordered list of `count` different cards that are not on the
/// board.
pub(crate) fn deals_of(board: &[Card], count: usize) -> Vec<Vec<Card>> {
    let mut lists: Vec<Vec<Card>> = vec![Vec::new()];
    for _ in 0..count {
        lists = lists
            .into_iter()
            .flat_map(|list| {
                Card::all()
                    .filter(|card| !board.contains(card) && !list.contains(card))
                    .map(|card| {
                        let mut longer = list.clone();
                        longer.push(card);
                        longer
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    lists
}

/// Loads the average strategy of the vector solver into a strategy of the
/// generic tree of the same subgame.
pub(crate) fn transfer(solver: &Solver, tree: &reisko_cfr::GameTree) -> reisko_cfr::Strategy {
    transfer_from(
        solver.subgame(),
        |node, dealt| solver.strategy_at(node, dealt),
        tree,
    )
}

/// Loads a strategy of a subgame into a strategy of its generic tree.
/// `strategy_at` returns the strategy of a decision node on a board.
pub(crate) fn transfer_from(
    subgame: &Subgame,
    strategy_at: impl Fn(NodeId, &[Card]) -> Option<NodeStrategy>,
    tree: &reisko_cfr::GameTree,
) -> reisko_cfr::Strategy {
    let mut strategy = tree.uniform_strategy();
    let start = subgame.tree().config().start_street();
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { player, .. } = tree_node.kind() else {
            continue;
        };
        // A node is reached once for every list of cards dealt since the
        // start of the subgame.
        let depth = tree_node.street().index() - start.index();
        for dealt in deals_of(subgame.board(), depth) {
            let Some(node_strategy) = strategy_at(node, &dealt) else {
                continue;
            };
            for hand in 0..subgame.hands(*player).len() {
                let Some(probabilities) = node_strategy.hand(hand) else {
                    continue;
                };
                // A hand that is never dealt on this board has no information
                // set in the generic game: it is blocked by a dealt card or
                // by every hand of the other player.
                let _ = strategy.set(&Explicit::key(*player, hand, node, &dealt), &probabilities);
            }
        }
    }
    strategy
}

/// Parses a list of hands with weights, such as `[("Kc Kd", 1.0)]`. A hand
/// that does not parse is left out.
pub(crate) fn range(hands: &[(&str, f64)]) -> Vec<WeightedHand> {
    hands
        .iter()
        .filter_map(|&(codes, weight)| {
            let cards = Card::parse_list(codes).ok()?;
            Some(([*cards.first()?, *cards.get(1)?], weight))
        })
        .collect()
}

/// Returns the way from the root to a node of the betting tree: every node
/// before it with the index of the action or card taken there.
pub(crate) fn path(subgame: &Subgame, target: NodeId) -> Vec<(NodeId, usize)> {
    fn search(
        subgame: &Subgame,
        at: NodeId,
        target: NodeId,
        path: &mut Vec<(NodeId, usize)>,
    ) -> bool {
        if at == target {
            return true;
        }
        let children: Vec<NodeId> = match subgame.tree().nodes()[at].kind() {
            NodeKind::Decision { children, .. } => children.clone(),
            NodeKind::Chance { child } => vec![*child],
            NodeKind::Fold { .. } | NodeKind::Showdown => Vec::new(),
        };
        for (index, child) in children.into_iter().enumerate() {
            path.push((at, index));
            if search(subgame, child, target, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut found = Vec::new();
    search(subgame, 0, target, &mut found);
    found
}

/// The reach of both players and the probability of the dealt cards.
pub(crate) type Reach = ([Vec<f64>; 2], f64);

/// Returns the reach of both players at a node on a board, rebuilt from the
/// strategies on the way, and the probability of the dealt cards.
pub(crate) fn reaches(
    solver: &Solver,
    node: NodeId,
    dealt: &[Card],
) -> Result<Reach, Box<dyn std::error::Error>> {
    let subgame = solver.subgame();
    let mut reach = Position::ALL.map(|position| subgame.weights(position).to_vec());
    let mut depth = 0;
    let mut deal = 1.0;
    let mut board_len = subgame.board().len();
    for (ancestor, taken) in path(subgame, node) {
        match subgame.tree().nodes()[ancestor].kind() {
            NodeKind::Decision { player: acting, .. } => {
                let ancestor = solver
                    .strategy_at(ancestor, &dealt[..depth])
                    .ok_or("no strategy on the way")?;
                let probabilities = ancestor.action(taken).ok_or("no such action")?;
                for (reach, probability) in reach[acting.index()].iter_mut().zip(probabilities) {
                    *reach *= probability;
                }
            }
            NodeKind::Chance { .. } => {
                for position in Position::ALL {
                    for (reach, hand) in reach[position.index()]
                        .iter_mut()
                        .zip(subgame.hands(position))
                    {
                        if hand.contains(&dealt[depth]) {
                            *reach = 0.0;
                        }
                    }
                }
                // Both players hold two cards, so the card comes from the
                // deck without the board and four more cards.
                deal /= f64::from(u32::try_from(48 - board_len)?);
                board_len += 1;
                depth += 1;
            }
            NodeKind::Fold { .. } | NodeKind::Showdown => {}
        }
    }
    Ok((reach, deal))
}
