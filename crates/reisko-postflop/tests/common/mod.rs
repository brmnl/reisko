//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use reisko_cards::Card;
use reisko_cfr::{Game, Player, StateKind};
use reisko_eval::{WeightedHand, evaluate_unchecked};
use reisko_postflop::{Solver, Subgame};
use reisko_tree::{NodeId, NodeKind, Position};

/// A subgame written out as a game of the generic CFR engine.
///
/// Chance deals one hand to each player, in proportion to the product of the
/// range weights, among the pairs of hands without a shared card. The betting
/// follows the tree of the subgame. In a turn subgame chance deals the river
/// card from the cards that are neither on the board nor in a hand. A
/// player's information set is their hand, the node of the tree and the
/// river card, if one was dealt.
///
/// The generic engine needs a zero-sum game. The payoffs of the subgame sum
/// to the starting pot, so the utility is the payoff of the player out of
/// position less half the pot.
pub(crate) struct Explicit<'a> {
    subgame: &'a Subgame,
    /// The pairs of hand indices that can be dealt, with their
    /// probabilities.
    deals: Vec<([usize; 2], f64)>,
}

/// A state of the explicit game.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExplicitState {
    /// The index of the deal, once the hands are dealt.
    deal: Option<usize>,
    /// The node of the betting tree.
    node: NodeId,
    /// The river card of a turn subgame, once it is dealt.
    river: Option<Card>,
}

impl<'a> Explicit<'a> {
    pub(crate) fn new(subgame: &'a Subgame) -> Explicit<'a> {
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
        Explicit { subgame, deals }
    }

    /// Returns the key of the information set of a hand at a node, after the
    /// given river card if one was dealt.
    pub(crate) fn key(
        position: Position,
        hand: usize,
        node: NodeId,
        river: Option<Card>,
    ) -> String {
        match river {
            Some(card) => format!("{position}:{hand}:{node}:{card}"),
            None => format!("{position}:{hand}:{node}"),
        }
    }

    /// Returns the cards of both hands of a deal.
    fn held(&self, deal: [usize; 2]) -> Vec<Card> {
        Position::ALL
            .iter()
            .flat_map(|&position| self.subgame.hands(position)[deal[position.index()]])
            .collect()
    }

    /// Returns the cards that can come on the river for a deal.
    fn rivers(&self, deal: [usize; 2]) -> Vec<Card> {
        let held = self.held(deal);
        Card::all()
            .filter(|card| !self.subgame.board().contains(card) && !held.contains(card))
            .collect()
    }

    /// Returns `true` if all five board cards are known.
    fn board_complete(&self, river: Option<Card>) -> bool {
        self.subgame.board().len() == 5 || river.is_some()
    }

    /// Returns the winner of a showdown between two hands, or `None` for a
    /// split pot.
    fn winner(&self, deal: [usize; 2], river: Option<Card>) -> Option<Position> {
        let strength = |position: Position| {
            let mut cards = self.subgame.board().to_vec();
            cards.extend(river);
            cards.extend_from_slice(&self.subgame.hands(position)[deal[position.index()]]);
            evaluate_unchecked(&cards)
        };
        match strength(Position::OutOfPosition).cmp(&strength(Position::InPosition)) {
            std::cmp::Ordering::Greater => Some(Position::OutOfPosition),
            std::cmp::Ordering::Less => Some(Position::InPosition),
            std::cmp::Ordering::Equal => None,
        }
    }

    fn river_chance(&self, deal: [usize; 2]) -> StateKind {
        let count = self.rivers(deal).len();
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
            river: None,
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
        let tree = self.subgame.tree();
        let terminal = |winner| {
            let payoffs = tree.payoffs(state.node, winner).unwrap_or([f64::NAN; 2]);
            StateKind::Terminal {
                utility: payoffs[0] - self.subgame.starting_pot() / 2.0,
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
                info_set: Explicit::key(*player, hands[player.index()], state.node, state.river),
            },
            NodeKind::Fold { .. } => terminal(None),
            NodeKind::Showdown if self.board_complete(state.river) => {
                terminal(self.winner(hands, state.river))
            }
            // The players are all-in on the turn, or the turn betting is
            // over: the river card is dealt.
            NodeKind::Showdown | NodeKind::Chance { .. } => self.river_chance(hands),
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
        match self.subgame.tree().nodes()[state.node].kind() {
            NodeKind::Decision { children, .. } => ExplicitState {
                node: children[index],
                ..*state
            },
            NodeKind::Chance { child } => ExplicitState {
                node: *child,
                river: self.rivers(hands).get(index).copied(),
                ..*state
            },
            NodeKind::Showdown => ExplicitState {
                river: self.rivers(hands).get(index).copied(),
                ..*state
            },
            NodeKind::Fold { .. } => *state,
        }
    }
}

/// Loads the average strategy of the vector solver into a strategy of the
/// generic tree of the same subgame.
pub(crate) fn transfer(solver: &Solver, tree: &reisko_cfr::GameTree) -> reisko_cfr::Strategy {
    let mut strategy = tree.uniform_strategy();
    let subgame = solver.subgame();
    let start = subgame.tree().config().start_street();
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { player, .. } = tree_node.kind() else {
            continue;
        };
        // A node on the starting street is reached on one board. A node on
        // the next street is reached once per card.
        let boards: Vec<Option<Card>> = if tree_node.street() == start {
            vec![None]
        } else {
            Card::all()
                .filter(|card| !subgame.board().contains(card))
                .map(Some)
                .collect()
        };
        for river in boards {
            let dealt: Vec<Card> = river.into_iter().collect();
            let Some(node_strategy) = solver.strategy_at(node, &dealt) else {
                continue;
            };
            for hand in 0..subgame.hands(*player).len() {
                let Some(probabilities) = node_strategy.hand(hand) else {
                    continue;
                };
                // A hand that is never dealt on this board has no information
                // set in the generic game: it is blocked by the river card or
                // by every hand of the other player.
                let _ = strategy.set(&Explicit::key(*player, hand, node, river), &probabilities);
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
