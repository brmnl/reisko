//! Tests of what a re-solve of the game below a node starts from: the
//! ranges of both players at the node and the betting tree below it.

mod common;

use common::reaches;
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::{SolveOptions, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetSizes, BetTree, NodeId, NodeKind, Position, Rake, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

/// A turn subgame on four spades with one bet size and no raises.
fn turn_game(rake: Rake) -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::Turn, 100, 150)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0)
        .with_rake(rake);
    Ok(Subgame::new(
        &cards("Ks 7s 4s 2s"),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs"),
        BetTree::build(&config)?,
    )?)
}

/// Returns the first nodes of the streets after the start: the nodes that
/// follow a dealt card.
fn street_starts(subgame: &Subgame) -> Vec<NodeId> {
    subgame
        .tree()
        .nodes()
        .iter()
        .filter_map(|node| match node.kind() {
            NodeKind::Chance { child } => Some(*child),
            _ => None,
        })
        .collect()
}

/// Sets up the game below a node on its own: the board with the dealt
/// cards, the ranges of both players at the node and the tree that starts
/// there.
fn below(
    solver: &Solver,
    node: NodeId,
    dealt: &[Card],
) -> Result<Subgame, Box<dyn std::error::Error>> {
    let subgame = solver.subgame();
    let mut board = subgame.board().to_vec();
    board.extend_from_slice(dealt);
    let range = |position: Position| -> Option<Vec<WeightedHand>> {
        let reach = solver.reach_at(node, dealt, position)?;
        Some(
            subgame
                .hands(position)
                .iter()
                .zip(reach)
                .filter(|&(_, weight)| weight > 0.0)
                .map(|(&hand, weight)| (hand, weight))
                .collect(),
        )
    };
    let config = subgame
        .tree()
        .config_at(node)
        .ok_or("no street starts here")?;
    Ok(Subgame::new(
        &board,
        &range(OOP).ok_or("no range")?,
        &range(Position::InPosition).ok_or("no range")?,
        BetTree::build(&config)?,
    )?)
}

/// Returns the value of every hand of a player in the game below a node,
/// from the full solution, for the hands of the smaller game: the values in
/// chips relative to the start of the smaller game.
fn full_values(
    solver: &Solver,
    smaller: &Subgame,
    node: NodeId,
    dealt: &[Card],
    position: Position,
) -> Option<Vec<f64>> {
    let subgame = solver.subgame();
    let values = solver.hand_values_at(node, dealt, position)?;
    // A value of the full game also counts the chips from before the node.
    let before = f64::from(subgame.tree().node(node)?.invested(position));
    smaller
        .hands(position)
        .iter()
        .map(|hand| {
            let index = subgame
                .hands(position)
                .iter()
                .position(|held| held == hand)?;
            Some(values[index] + before)
        })
        .collect()
}

#[test]
fn ranges_follow_the_strategies_on_the_way() {
    let mut solver = Solver::new(turn_game(Rake::NONE).unwrap(), Discount::dcfr()).with_threads(2);
    solver.run(20);
    let subgame = solver.subgame();
    // At the root the ranges are the weights.
    for position in Position::ALL {
        assert_eq!(
            solver.reach_at(0, &[], position).unwrap(),
            subgame.weights(position)
        );
    }
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        // The nine of hearts stands for a card that was not solved itself.
        for river in ["9h", "Qc", "As"] {
            let dealt = if tree_node.street() == Street::Turn {
                Vec::new()
            } else {
                cards(river)
            };
            let (expected, _) = reaches(&solver, node, &dealt).unwrap();
            for position in Position::ALL {
                let reach = solver.reach_at(node, &dealt, position).unwrap();
                for (a, b) in reach.iter().zip(&expected[position.index()]) {
                    assert!((a - b).abs() < 1e-12, "node {node}: {a} and {b}");
                }
            }
        }
    }
    assert!(solver.reach_at(0, &cards("9h"), OOP).is_none());
    assert!(solver.reach_at(10_000, &[], OOP).is_none());
}

#[test]
fn the_game_below_a_node_has_the_values_of_the_full_game() {
    // Before the first iteration both players play every action with equal
    // probability, in the full game and in the game below a node. So the
    // values of the two must agree hand by hand, which checks the ranges,
    // the tree, the payoffs and the rake of the smaller game.
    for rake in [Rake::NONE, Rake::new(0.05, 12, false).unwrap()] {
        let solver = Solver::new(turn_game(rake).unwrap(), Discount::dcfr());
        let starts = street_starts(solver.subgame());
        assert!(starts.len() >= 2);
        for &node in &starts {
            for river in ["9h", "Qc", "As"] {
                let dealt = cards(river);
                let smaller = below(&solver, node, &dealt).unwrap();
                assert_eq!(smaller.board().len(), 5);
                let alone = Solver::new(smaller, Discount::dcfr());
                for position in Position::ALL {
                    let expected =
                        full_values(&solver, alone.subgame(), node, &dealt, position).unwrap();
                    let values = alone.hand_values(position);
                    assert_eq!(values.len(), expected.len());
                    for (value, expected) in values.iter().zip(&expected) {
                        assert!(
                            (value - expected).abs() < 1e-9,
                            "node {node} on {river}: {value} alone, {expected} in the full game"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn an_equilibrium_of_the_full_game_is_one_below_a_node() {
    // The part of an equilibrium below a node is an equilibrium of the game
    // below the node with the ranges at the node. That game is zero-sum, so
    // all its equilibria have the same value. Solving it on its own must
    // give the value that the full solution has there.
    let mut solver = Solver::new(turn_game(Rake::NONE).unwrap(), Discount::dcfr()).with_threads(2);
    let report = solver.solve(
        &SolveOptions::new()
            .with_target(0.0002)
            .with_max_iterations(3_000),
    );
    assert!(report.converged());
    // The line without a bet on the turn is the one both players take most.
    let node = street_starts(solver.subgame())[0];
    for river in ["9h", "Qc"] {
        let dealt = cards(river);
        let mut alone = Solver::new(below(&solver, node, &dealt).unwrap(), Discount::dcfr());
        let own = alone.solve(
            &SolveOptions::new()
                .with_target(0.0002)
                .with_max_iterations(3_000),
        );
        assert!(own.converged());

        // The value of the smaller game for the player out of position, from
        // the full solution: the mean of the hand values, each weighted
        // with the weight of the hand times the weight of the other
        // player's hands that fit it.
        let smaller = alone.subgame();
        let expected = full_values(&solver, smaller, node, &dealt, OOP).unwrap();
        let (mut total, mut weights) = (0.0, 0.0);
        for ((hand, weight), value) in smaller
            .hands(OOP)
            .iter()
            .zip(smaller.weights(OOP))
            .zip(&expected)
        {
            let fitting: f64 = smaller
                .hands(Position::InPosition)
                .iter()
                .zip(smaller.weights(Position::InPosition))
                .filter(|(other, _)| !hand.iter().any(|card| other.contains(card)))
                .map(|(_, weight)| weight)
                .sum();
            total += weight * fitting * value;
            weights += weight * fitting;
        }
        let expected = total / weights;
        let value = own.values()[0];
        assert!(
            (value - expected).abs() < 0.1,
            "{river}: {value} alone, {expected} in the full game"
        );
    }
}
