//! Tests of the value of every action per hand.

mod common;

use common::{Explicit, Utility, range, transfer};
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits};
use reisko_eval::WeightedHand;
use reisko_postflop::{Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetSizes, BetTree, NodeId, NodeKind, Position, Rake, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

/// Returns the way from the root to a node of the betting tree: every node
/// before it with the index of the action or card taken there.
fn path(subgame: &Subgame, target: NodeId) -> Vec<(NodeId, usize)> {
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
type Reach = ([Vec<f64>; 2], f64);

/// Returns the reach of both players at a node on a board, rebuilt from the
/// strategies on the way, and the probability of the dealt cards.
fn reach_at(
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

/// Checks the action values of one decision node on one board against the
/// generic engine of `reisko-cfr`.
///
/// When the acting player takes one action with every hand at the node, the
/// value of the game for that player changes by the sum over the hands of:
/// the probability that the hand comes to the node, times the value of the
/// action less the value of the hand under the average strategy. The
/// probabilities are rebuilt here from the strategies on the way. The change
/// of the value comes from the generic engine, which plays the forced
/// strategy in the full game.
fn assert_action_values(
    solver: &Solver,
    node: NodeId,
    dealt: &[Card],
) -> Result<(), Box<dyn std::error::Error>> {
    let subgame = solver.subgame();
    let values = solver
        .action_values_at(node, dealt)
        .ok_or("no action values")?;
    let strategy = solver.strategy_at(node, dealt).ok_or("no strategy")?;
    let player = values.player();
    let other = player.opponent();
    assert_eq!(values.actions(), strategy.actions());

    let (reach, deal) = reach_at(solver, node, dealt)?;
    let own_hands = subgame.hands(player);
    let other_hands = subgame.hands(other);
    let mut normalizer = 0.0;
    for (a, weight) in own_hands.iter().zip(subgame.weights(player)) {
        for (b, other_weight) in other_hands.iter().zip(subgame.weights(other)) {
            if !shares(*a, *b) {
                normalizer += weight * other_weight;
            }
        }
    }
    // For each hand: its reach times the reach of the other player's hands
    // that can be held with it.
    let weights: Vec<f64> = own_hands
        .iter()
        .zip(&reach[player.index()])
        .map(|(hand, own_reach)| {
            let mass: f64 = other_hands
                .iter()
                .zip(&reach[other.index()])
                .filter(|(other_hand, _)| !shares(*hand, **other_hand))
                .map(|(_, reach)| reach)
                .sum();
            own_reach * mass
        })
        .collect();

    let explicit = Explicit::with_utility(subgame, Utility::Of(player));
    let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(30_000_000))?;
    let average = transfer(solver, &tree);
    // The utility of the generic game is the payoff of the player, with a
    // minus sign for the player in position.
    let sign = if player == OOP { 1.0 } else { -1.0 };
    let base = sign * tree.value(&average)?;

    for action in 0..values.actions().len() {
        let mut forced = average.clone();
        let mut pure = vec![0.0; values.actions().len()];
        pure[action] = 1.0;
        for hand in 0..own_hands.len() {
            // A hand that is never dealt on this board has no information
            // set in the generic game.
            let _ = forced.set(&Explicit::key(player, hand, node, dealt), &pure);
        }
        let change = sign * tree.value(&forced)? - base;

        let mut expected = 0.0;
        for (hand, weight) in weights.iter().enumerate() {
            let per_action = values.hand(hand).ok_or("no such hand")?;
            let probabilities = strategy.hand(hand).ok_or("no such hand")?;
            let at_node: f64 = per_action
                .iter()
                .zip(&probabilities)
                .map(|(v, p)| v * p)
                .sum();
            expected += weight * (per_action[action] - at_node);
        }
        let expected = deal * expected / normalizer;
        assert!(
            (change - expected).abs() < 1e-7,
            "node {node}, action {action}: the value changes by {change}, the action values say \
             {expected}"
        );
    }
    Ok(())
}

/// Returns the decision nodes of a street.
fn decisions(subgame: &Subgame, street: Street) -> Vec<NodeId> {
    subgame
        .tree()
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            node.street() == street && matches!(node.kind(), NodeKind::Decision { .. })
        })
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn action_values_of_a_half_street_game_are_calculated_by_hand() {
    // The player out of position holds three kings a quarter of the time
    // and queen high otherwise. The player in position holds top pair. The
    // pot is 100 and the only bet is 50.
    let config = TreeConfig::new(Street::River, 100, 100_000)
        .with_sizes_for(Street::River, OOP, BetSizes::new(&[0.5], &[]))
        .with_sizes_for(Street::River, IP, BetSizes::none())
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &range(&[("Kc Kd", 0.25), ("Qh Jh", 0.75)]),
        &range(&[("Ah Kh", 1.0)]),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    // The numbers hold for any strategy, not only at the equilibrium.
    for iterations in [0, 3, 200] {
        solver.run(iterations);
        let root = solver.strategy(0).unwrap();
        let (kings_bet, queen_bets) = (root.hand(0).unwrap()[1], root.hand(1).unwrap()[1]);
        let NodeKind::Decision { children, .. } = solver.subgame().tree().nodes()[0].kind() else {
            panic!("the root is a decision");
        };
        let facing_bet = children[1];
        let call = solver.strategy(facing_bet).unwrap().hand(0).unwrap()[1];

        // Three kings win the pot of 100 with a check. With a bet they win
        // 100 after a fold and 150 after a call.
        // Queen high wins nothing with a check. With a bet it wins 100 after
        // a fold and loses 50 after a call.
        let values = solver.action_values(0).unwrap();
        assert_eq!(values.player(), OOP);
        assert_eq!(values.actions(), root.actions());
        let kings = values.hand(0).unwrap();
        let queen = values.hand(1).unwrap();
        assert!((kings[0] - 100.0).abs() < 1e-9);
        assert!((kings[1] - (100.0 + 50.0 * call)).abs() < 1e-9);
        assert!(queen[0].abs() < 1e-9);
        assert!((queen[1] - (100.0 * (1.0 - call) - 50.0 * call)).abs() < 1e-9);
        assert_eq!(values.action(1).unwrap(), [kings[1], queen[1]]);
        assert!(values.action(2).is_none());
        assert!(values.hand(2).is_none());

        // Top pair facing the bet: a fold is worth nothing. A call wins 150
        // against queen high and loses 50 against three kings, in
        // proportion to how often each of them bets.
        let facing = solver.action_values(facing_bet).unwrap();
        assert_eq!(facing.player(), IP);
        let bluffs = 0.75 * queen_bets;
        let value_bets = 0.25 * kings_bet;
        let top_pair = facing.hand(0).unwrap();
        assert!(top_pair[0].abs() < 1e-9);
        assert!(
            (top_pair[1] - (150.0 * bluffs - 50.0 * value_bets) / (bluffs + value_bets)).abs()
                < 1e-9
        );

        // The value of a hand is the sum of its action values weighted with
        // its strategy.
        for (hand, hand_value) in solver.hand_values(OOP).iter().enumerate() {
            let weighted: f64 = values
                .hand(hand)
                .unwrap()
                .iter()
                .zip(root.hand(hand).unwrap())
                .map(|(value, probability)| value * probability)
                .sum();
            assert!((weighted - hand_value).abs() < 1e-9);
        }
    }
    // A node that is no decision, and a board that does not fit.
    let fold = solver
        .subgame()
        .tree()
        .nodes()
        .iter()
        .position(|node| matches!(node.kind(), NodeKind::Fold { .. }))
        .unwrap();
    assert!(solver.action_values(fold).is_none());
    assert!(solver.action_values_at(0, &cards("9d")).is_none());
    assert!(solver.action_values(10_000).is_none());
}

#[test]
fn river_action_values_agree_with_the_generic_engine() {
    for rake in [Rake::NONE, Rake::new(0.05, 12, false).unwrap()] {
        let config = TreeConfig::new(Street::River, 100, 200)
            .with_max_raises(1)
            .with_rake(rake);
        let subgame = Subgame::new(
            &cards("Ks 7d 4c 3h 2s"),
            &range(&[
                ("Kc Kd", 1.0),
                ("Ah Qh", 0.5),
                ("Qh Jh", 1.0),
                ("9h 8h", 1.0),
            ]),
            &range(&[
                ("Ad Kh", 1.0),
                ("7h 7c", 1.0),
                ("9c 8c", 0.5),
                ("Kc Qc", 1.0),
            ]),
            BetTree::build(&config).unwrap(),
        )
        .unwrap();
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(25);
        for node in decisions(solver.subgame(), Street::River) {
            assert_action_values(&solver, node, &[]).unwrap();
        }
    }
}

#[test]
fn turn_action_values_agree_with_the_generic_engine() {
    // Four spades on the board: the solver solves the nine of diamonds for
    // the nines of clubs and hearts too.
    let config = TreeConfig::new(Street::Turn, 100, 150)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0);
    let subgame = Subgame::new(
        &cards("Ks 7s 4s 2s"),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs"),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    assert_eq!(subgame.symmetry_count(), 6);
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
    solver.run(20);
    for node in decisions(solver.subgame(), Street::Turn) {
        assert_action_values(&solver, node, &[]).unwrap();
    }
    let river_nodes = decisions(solver.subgame(), Street::River);
    for river in ["9d", "9h", "As", "Qc"] {
        for &node in river_nodes.iter().take(4) {
            assert_action_values(&solver, node, &cards(river)).unwrap();
        }
    }
    // Equivalent river cards give the same values with the suits renamed,
    // and a hand that holds the river card has the value 0.
    let node = river_nodes[0];
    let player = solver
        .action_values_at(node, &cards("9d"))
        .unwrap()
        .player();
    let index = |codes: &str| {
        let mut hand = cards(codes);
        hand.sort_unstable_by(|a, b| b.cmp(a));
        solver
            .subgame()
            .hands(player)
            .iter()
            .position(|held| held.as_slice() == hand.as_slice())
    };
    let on = |river: &str, hand: &str| {
        solver
            .action_values_at(node, &cards(river))
            .unwrap()
            .hand(index(hand).unwrap())
            .unwrap()
    };
    if player == OOP {
        assert_eq!(on("9d", "Qd Qc"), on("9h", "Qh Qc"));
        assert_eq!(on("9d", "9c 8c"), on("9c", "9h 8h"));
        assert!(on("9d", "9d 8d").iter().all(|&value| value == 0.0));
    } else {
        assert_eq!(on("9d", "Td Tc"), on("9h", "Th Tc"));
        assert!(on("Td", "Td Tc").iter().all(|&value| value == 0.0));
    }
    assert!(solver.action_values_at(node, &cards("2s")).is_none());
    assert!(solver.action_values_at(node, &[]).is_none());
}

#[test]
fn flop_action_values_agree_with_the_generic_engine() {
    let config = TreeConfig::new(Street::Flop, 100, 60).with_sizes(&BetSizes::none());
    let subgame = Subgame::new(
        &cards("Ks 7d 4c"),
        &range(&[("Kc Kd", 1.0), ("6h 5h", 1.0), ("Ah Qh", 0.5)]),
        &range(&[("Ad Kh", 1.0), ("7h 7c", 0.5), ("Qh Jh", 1.0)]),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(3);
    solver.run(6);
    for node in decisions(solver.subgame(), Street::Flop) {
        assert_action_values(&solver, node, &[]).unwrap();
    }
    let turn_nodes = decisions(solver.subgame(), Street::Turn);
    assert_action_values(&solver, turn_nodes[0], &cards("2s")).unwrap();
    let river_nodes = decisions(solver.subgame(), Street::River);
    assert_action_values(&solver, river_nodes[0], &cards("2s 9d")).unwrap();
    assert_action_values(&solver, river_nodes[1], &cards("9d 2s")).unwrap();
}

/// Returns true if two hands share a card.
fn shares(a: [Card; 2], b: [Card; 2]) -> bool {
    a.iter().any(|card| b.contains(card))
}

/// A turn subgame on four spades after 20 iterations.
fn turn_solver() -> Result<Solver, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::Turn, 100, 150)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0);
    let subgame = Subgame::new(
        &cards("Ks 7s 4s 2s"),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs"),
        BetTree::build(&config)?,
    )?;
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
    solver.run(20);
    Ok(solver)
}

#[test]
fn hand_values_fit_the_action_values() {
    let solver = turn_solver().unwrap();
    let subgame = solver.subgame();

    // At the root the values are those of `hand_values`.
    for position in Position::ALL {
        let at_root = solver.hand_values_at(0, &[], position).unwrap();
        for (a, b) in at_root.iter().zip(solver.hand_values(position)) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    let nodes = subgame.tree().nodes();
    let mut crossed = 0;
    for (node, tree_node) in nodes.iter().enumerate() {
        let NodeKind::Decision {
            player, children, ..
        } = tree_node.kind()
        else {
            continue;
        };
        let dealt = if tree_node.street() == Street::Turn {
            Vec::new()
        } else {
            cards("9h")
        };
        let values = solver.action_values_at(node, &dealt).unwrap();
        let strategy = solver.strategy_at(node, &dealt).unwrap();
        let at_node = solver.hand_values_at(node, &dealt, *player).unwrap();
        for (hand, value) in at_node.iter().enumerate() {
            // The value of a hand is the sum of its action values weighted
            // with its strategy.
            let weighted: f64 = values
                .hand(hand)
                .unwrap()
                .iter()
                .zip(strategy.hand(hand).unwrap())
                .map(|(value, probability)| value * probability)
                .sum();
            assert!((weighted - value).abs() < 1e-9, "node {node}, hand {hand}");
        }
        for (action, &child) in children.iter().enumerate() {
            // The value of an action is the value of the hand at the node
            // that the action leads to.
            let below = solver.hand_values_at(child, &dealt, *player).unwrap();
            assert_eq!(below, values.action(action).unwrap(), "node {node}");

            // Across a card: the value before the card is the mean of the
            // values after each card, weighted with how often the other
            // player's hands fit the card.
            let NodeKind::Chance { child: after } = nodes[child].kind() else {
                continue;
            };
            crossed += 1;
            let other = player.opponent();
            let (reach, _) = reach_at(&solver, child, &dealt).unwrap();
            let mut expected = vec![0.0; below.len()];
            let mut masses = vec![0.0; below.len()];
            for (mass, hand) in masses.iter_mut().zip(subgame.hands(*player)) {
                for (other_hand, reach) in subgame.hands(other).iter().zip(&reach[other.index()]) {
                    if !shares(*hand, *other_hand) {
                        *mass += reach;
                    }
                }
            }
            for river in Card::all().filter(|card| !subgame.board().contains(card)) {
                let after_card = solver.hand_values_at(*after, &[river], *player).unwrap();
                for (hand, cards) in subgame.hands(*player).iter().enumerate() {
                    if cards.contains(&river) {
                        assert!(after_card[hand].abs() < 1e-12);
                        continue;
                    }
                    let mut mass = 0.0;
                    for (other_hand, reach) in
                        subgame.hands(other).iter().zip(&reach[other.index()])
                    {
                        if !shares(*cards, *other_hand) && !other_hand.contains(&river) {
                            mass += reach;
                        }
                    }
                    // 44 cards can come: 52 less the board and both hands.
                    expected[hand] += mass * after_card[hand] / 44.0;
                }
            }
            for ((expected, mass), value) in expected.iter().zip(&masses).zip(&below) {
                let expected = if *mass > 0.0 { expected / mass } else { 0.0 };
                assert!(
                    (expected - value).abs() < 1e-9,
                    "node {node}: {expected} and {value}"
                );
            }
        }
    }
    assert!(crossed >= 2);
    // A board that does not fit the node, and a node that does not exist.
    assert!(solver.hand_values_at(0, &cards("9h"), OOP).is_none());
    assert!(solver.hand_values_at(10_000, &[], OOP).is_none());
}

#[test]
fn best_response_hand_values_fit_the_best_response_value() {
    let solver = turn_solver().unwrap();
    let subgame = solver.subgame();

    // The best response values of the hands at the root average to the best
    // response value of the game. Each hand counts with its weight times
    // the weight of the other player's hands that fit it.
    let best = solver.best_response_values();
    for position in Position::ALL {
        let other = position.opponent();
        let at_root = solver
            .best_response_hand_values_at(0, &[], position)
            .unwrap();
        let plain = solver.hand_values_at(0, &[], position).unwrap();
        let (mut total, mut weights) = (0.0, 0.0);
        for (hand, cards) in subgame.hands(position).iter().enumerate() {
            let fitting: f64 = subgame
                .hands(other)
                .iter()
                .zip(subgame.weights(other))
                .filter(|(other_hand, _)| !shares(*cards, **other_hand))
                .map(|(_, weight)| weight)
                .sum();
            let weight = subgame.weights(position)[hand] * fitting;
            total += weight * at_root[hand];
            weights += weight;
            assert!(at_root[hand] >= plain[hand] - 1e-9);
        }
        assert!((total / weights - best[position.index()]).abs() < 1e-9);
    }
    // Deeper in the tree a best response value is never below the value.
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        let dealt = if tree_node.street() == Street::Turn {
            Vec::new()
        } else {
            cards("Qc")
        };
        for position in Position::ALL {
            let plain = solver.hand_values_at(node, &dealt, position).unwrap();
            let best = solver
                .best_response_hand_values_at(node, &dealt, position)
                .unwrap();
            assert!(
                plain
                    .iter()
                    .zip(&best)
                    .all(|(plain, best)| best >= &(plain - 1e-9))
            );
        }
    }
    assert!(
        solver
            .best_response_hand_values_at(0, &cards("9h"), OOP)
            .is_none()
    );
}
