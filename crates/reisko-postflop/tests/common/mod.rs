//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use reisko_cards::Card;
use reisko_cfr::{Game, Player, StateKind};
use reisko_eval::{WeightedHand, evaluate_unchecked};
use reisko_postflop::Subgame;
use reisko_tree::{NodeId, NodeKind, Position};

/// A river subgame written out as a game of the generic CFR engine.
///
/// Chance deals one hand to each player, in proportion to the product of the
/// range weights, among the pairs of hands without a shared card. The betting
/// follows the tree of the subgame. A player's information set is their hand
/// and the node of the tree.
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

    /// Returns the key of the information set of a hand at a node.
    pub(crate) fn key(position: Position, hand: usize, node: NodeId) -> String {
        format!("{position}:{hand}:{node}")
    }

    /// Returns the winner of a showdown between two hands, or `None` for a
    /// split pot.
    fn winner(&self, deal: [usize; 2]) -> Option<Position> {
        let strength = |position: Position| {
            let mut cards = self.subgame.board().to_vec();
            cards.extend_from_slice(&self.subgame.hands(position)[deal[position.index()]]);
            evaluate_unchecked(&cards)
        };
        match strength(Position::OutOfPosition).cmp(&strength(Position::InPosition)) {
            std::cmp::Ordering::Greater => Some(Position::OutOfPosition),
            std::cmp::Ordering::Less => Some(Position::InPosition),
            std::cmp::Ordering::Equal => None,
        }
    }
}

impl Game for Explicit<'_> {
    /// The index of the deal, if the hands are dealt, and the tree node.
    type State = (Option<usize>, NodeId);

    fn initial_state(&self) -> Self::State {
        (None, 0)
    }

    fn kind(&self, state: &Self::State) -> StateKind {
        let &(Some(deal), node) = state else {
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
        match tree.nodes()[node].kind() {
            NodeKind::Decision {
                player, actions, ..
            } => StateKind::Decision {
                player: match player {
                    Position::OutOfPosition => Player::First,
                    Position::InPosition => Player::Second,
                },
                actions: actions.len(),
                info_set: Explicit::key(*player, hands[player.index()], node),
            },
            NodeKind::Fold { .. } | NodeKind::Showdown => {
                let payoffs = tree
                    .payoffs(node, self.winner(hands))
                    .unwrap_or([f64::NAN; 2]);
                StateKind::Terminal {
                    utility: payoffs[0] - self.subgame.starting_pot() / 2.0,
                }
            }
            // A river tree has no chance nodes.
            NodeKind::Chance { .. } => StateKind::Terminal { utility: f64::NAN },
        }
    }

    fn next_state(&self, state: &Self::State, index: usize) -> Self::State {
        let &(Some(deal), node) = state else {
            return (Some(index), 0);
        };
        match self.subgame.tree().nodes()[node].kind() {
            NodeKind::Decision { children, .. } => (Some(deal), children[index]),
            _ => *state,
        }
    }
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
