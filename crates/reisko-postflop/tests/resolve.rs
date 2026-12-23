//! Tests of what a re-solve of the game below a node starts from: the
//! ranges of both players at the node and the betting tree below it.

mod common;

use common::{Explicit, deals_of, reaches, transfer};
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits, Player};
use reisko_eval::WeightedHand;
use reisko_postflop::{PostflopError, SolveOptions, Solver, Subgame};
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

/// Sets up a re-solve of the game below a node for one player. With
/// `safe`, the other player gets every hand of the original range and may
/// take the best response value of the stored solution instead of playing.
/// Without it, the other player gets the range of the stored solution and
/// no fixed values.
fn re_solve(
    solver: &Solver,
    node: NodeId,
    dealt: &[Card],
    resolver: Position,
    safe: bool,
) -> Result<Subgame, Box<dyn std::error::Error>> {
    if !safe {
        return below(solver, node, dealt);
    }
    let subgame = solver.subgame();
    let other = resolver.opponent();
    let mut board = subgame.board().to_vec();
    board.extend_from_slice(dealt);
    let held = |hand: &[Card; 2]| !hand.iter().any(|card| dealt.contains(card));

    let reach = solver.reach_at(node, dealt, resolver).ok_or("no range")?;
    let own: Vec<WeightedHand> = subgame
        .hands(resolver)
        .iter()
        .zip(reach)
        .filter(|&(_, weight)| weight > 0.0)
        .map(|(&hand, weight)| (hand, weight))
        .collect();
    // Every hand the other player can hold, with the original weights.
    let all: Vec<WeightedHand> = subgame
        .hands(other)
        .iter()
        .zip(subgame.weights(other))
        .filter(|(hand, _)| held(hand))
        .map(|(&hand, &weight)| (hand, weight))
        .collect();
    // The best response values of the stored solution, relative to the
    // start of the smaller game.
    let before = f64::from(subgame.tree().node(node).ok_or("no node")?.invested(other));
    let values: Vec<WeightedHand> = subgame
        .hands(other)
        .iter()
        .zip(
            solver
                .best_response_hand_values_at(node, dealt, other)
                .ok_or("no values")?,
        )
        .map(|(&hand, value)| (hand, value + before))
        .collect();
    let config = subgame
        .tree()
        .config_at(node)
        .ok_or("no street starts here")?;
    let tree = BetTree::build(&config)?;
    let ranges = if resolver == OOP {
        (own, all)
    } else {
        (all, own)
    };
    Ok(Subgame::new(&board, &ranges.0, &ranges.1, tree)?.with_fixed_values(other, &values)?)
}

/// Pairs every node below a node of the full tree with its node in the tree
/// that was built at that node.
fn pair_nodes(
    full: (&BetTree, NodeId),
    own: (&BetTree, NodeId),
    pairs: &mut Vec<(NodeId, NodeId)>,
) {
    pairs.push((full.1, own.1));
    match (full.0.nodes()[full.1].kind(), own.0.nodes()[own.1].kind()) {
        (
            NodeKind::Decision { children, .. },
            NodeKind::Decision {
                children: own_children,
                ..
            },
        ) => {
            for (&child, &own_child) in children.iter().zip(own_children) {
                pair_nodes((full.0, child), (own.0, own_child), pairs);
            }
        }
        (NodeKind::Chance { child }, NodeKind::Chance { child: own_child }) => {
            pair_nodes((full.0, *child), (own.0, *own_child), pairs);
        }
        _ => {}
    }
}

/// The full game in the generic engine of `reisko-cfr`, with the stored
/// strategy.
struct Reference {
    tree: GameTree,
    stored: reisko_cfr::Strategy,
}

impl Reference {
    fn new(solver: &Solver) -> Result<Reference, reisko_cfr::CfrError> {
        let explicit = Explicit::new(solver.subgame());
        let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(30_000_000))?;
        let stored = transfer(solver, &tree);
        Ok(Reference { tree, stored })
    }

    /// Returns what a player wins with a best response against a strategy
    /// of the full game.
    fn best_response(
        &self,
        strategy: &reisko_cfr::Strategy,
        player: Position,
    ) -> Result<f64, reisko_cfr::CfrError> {
        let player = if player == OOP {
            Player::First
        } else {
            Player::Second
        };
        self.tree.best_response_value(strategy, player)
    }

    /// Returns the stored strategy with the strategy of one player below a
    /// node replaced by the strategy of a re-solve.
    fn with_re_solve(
        &self,
        solver: &Solver,
        at: (NodeId, &[Card]),
        re_solved: &Solver,
        resolver: Position,
    ) -> reisko_cfr::Strategy {
        let (node, dealt) = at;
        let full = solver.subgame();
        let smaller = re_solved.subgame();
        let mut pairs = Vec::new();
        pair_nodes((full.tree(), node), (smaller.tree(), 0), &mut pairs);
        let start = smaller.tree().config().start_street();
        let mut strategy = self.stored.clone();
        for (full_node, own_node) in pairs {
            let own = &smaller.tree().nodes()[own_node];
            if !matches!(own.kind(), NodeKind::Decision { player, .. } if *player == resolver) {
                continue;
            }
            let depth = own.street().index() - start.index();
            for later in deals_of(smaller.board(), depth) {
                let Some(found) = re_solved.strategy_at(own_node, &later) else {
                    continue;
                };
                let mut all_dealt = dealt.to_vec();
                all_dealt.extend_from_slice(&later);
                for (index, hand) in smaller.hands(resolver).iter().enumerate() {
                    let (Some(probabilities), Some(full_index)) = (
                        found.hand(index),
                        full.hands(resolver).iter().position(|held| held == hand),
                    ) else {
                        continue;
                    };
                    // A hand that is never dealt on this board has no
                    // information set in the generic game.
                    let key = Explicit::key(resolver, full_index, full_node, &all_dealt);
                    let _ = strategy.set(&key, &probabilities);
                }
            }
        }
        strategy
    }
}

/// Re-solves the game below every first node of the second street of a
/// game for both players, on each of the given cards, puts each re-solved
/// strategy in place of the stored one, and returns for each case how much
/// more the other player wins with a best response than against the stored
/// strategy.
fn gains_from_re_solving(
    solver: &Solver,
    safe: bool,
) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
    gains_on(solver, &["9h", "Qc", "As", "3d"], safe)
}

fn gains_on(
    solver: &Solver,
    next_cards: &[&str],
    safe: bool,
) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
    let reference = Reference::new(solver)?;
    let options = SolveOptions::new()
        .with_target(0.000_01)
        .with_max_iterations(4_000);
    let mut changes = Vec::new();
    let tree = solver.subgame().tree();
    let second = tree.config().start_street().index() + 1;
    for node in street_starts(solver.subgame()) {
        if tree.nodes()[node].street().index() != second {
            continue;
        }
        for card in next_cards {
            let dealt = cards(card);
            for resolver in Position::ALL {
                let other = resolver.opponent();
                let Ok(game) = re_solve(solver, node, &dealt, resolver, safe) else {
                    // A player never takes this line, so there is no range.
                    continue;
                };
                let mut re_solved = Solver::new(game, Discount::dcfr());
                re_solved.solve(&options);
                let replaced =
                    reference.with_re_solve(solver, (node, &dealt), &re_solved, resolver);
                let before = reference.best_response(&reference.stored, other)?;
                let after = reference.best_response(&replaced, other)?;
                changes.push(after - before);
            }
        }
    }
    Ok(changes)
}

#[test]
fn a_safe_re_solve_is_not_more_exploitable_than_the_stored_solution() {
    // The stored solution is rough on purpose: after 40 iterations it is far
    // from an equilibrium, and its values are what the guarantee is about.
    for iterations in [40, 400] {
        let mut solver = Solver::new(turn_game(Rake::NONE).unwrap(), Discount::dcfr());
        solver.run(iterations);
        let changes = gains_from_re_solving(&solver, true).unwrap();
        assert!(changes.len() >= 16);
        for change in &changes {
            // The other player gains nothing against the re-solved
            // strategy, up to the accuracy of the re-solve.
            assert!(*change <= 1e-4, "the best response gains {change}");
        }
        // The re-solve improves the rough solution in some cases.
        if iterations == 40 {
            assert!(changes.iter().any(|change| *change < -1e-3));
        }
    }
}

#[test]
fn a_re_solve_from_the_ranges_alone_can_be_more_exploitable() {
    // The same games re-solved without fixed values: the other player keeps
    // the range of the stored solution and cannot take the stored value
    // instead. Nothing then holds the re-solved strategy to what the stored
    // solution gave each hand, and in some cases the best response in the
    // full game gains from it.
    let mut solver = Solver::new(turn_game(Rake::NONE).unwrap(), Discount::dcfr());
    solver.run(40);
    let unsafe_changes = gains_from_re_solving(&solver, false).unwrap();
    let worse = unsafe_changes
        .iter()
        .filter(|change| **change > 2e-3)
        .count();
    assert!(worse >= 1, "{unsafe_changes:?}");
    // With fixed values no case is worse, as the test above shows.
    let safe_changes = gains_from_re_solving(&solver, true).unwrap();
    assert_eq!(safe_changes.len(), unsafe_changes.len());
    assert!(safe_changes.iter().all(|change| *change <= 1e-4));
}

#[test]
fn fixed_values_are_validated() {
    let game = || turn_game(Rake::NONE).unwrap();
    let hands = game().hands(OOP).to_vec();
    let values: Vec<WeightedHand> = hands.iter().map(|&hand| (hand, 10.0)).collect();
    assert_eq!(game().fixed_player(), None);

    let with = game().with_fixed_values(OOP, &values).unwrap();
    assert_eq!(with.fixed_player(), Some(OOP));
    // One more decision with two actions per hand, at 8 bytes each.
    let extra = u64::try_from(2 * hands.len() * 8).unwrap();
    assert_eq!(with.memory_bytes(), game().memory_bytes() + extra);
    // Equal values keep the symmetries of the subgame. Different values for
    // equivalent hands do not.
    assert_eq!(with.symmetry_count(), game().symmetry_count());
    let mut uneven = values.clone();
    let diamonds = cards("Ad Jd");
    let suited = hands
        .iter()
        .position(|hand| hand.as_slice() == diamonds.as_slice())
        .unwrap();
    uneven[suited].1 = 11.0;
    let with = game().with_fixed_values(OOP, &uneven).unwrap();
    assert!(with.symmetry_count() < game().symmetry_count());

    // The cards of a hand can come in either order, and other hands are
    // ignored.
    let mut swapped: Vec<WeightedHand> = values
        .iter()
        .map(|&(hand, value)| ([hand[1], hand[0]], value))
        .collect();
    swapped.push(([cards("2c")[0], cards("3c")[0]], f64::NAN));
    assert!(game().with_fixed_values(OOP, &swapped).is_ok());

    let error = |values: &[WeightedHand]| {
        game()
            .with_fixed_values(OOP, values)
            .map(|_| ())
            .unwrap_err()
    };
    assert_eq!(error(&values[1..]), PostflopError::MissingValue(OOP));
    let mut invalid = values.clone();
    invalid[3].1 = f64::INFINITY;
    assert_eq!(error(&invalid), PostflopError::InvalidValue(OOP));
    assert!(
        PostflopError::MissingValue(OOP)
            .to_string()
            .contains("no fixed value")
    );
    assert!(
        PostflopError::InvalidValue(OOP)
            .to_string()
            .contains("not finite")
    );
}

#[test]
fn a_safe_re_solve_of_the_turn_holds_in_a_flop_game() {
    // A flop game with a short stack: the only bet is the all-in. The game
    // below a turn card has the river card still to come.
    let config = TreeConfig::new(Street::Flop, 100, 60).with_sizes(&BetSizes::none());
    let hand = |codes: &str, weight: f64| -> WeightedHand {
        let cards = cards(codes);
        ([cards[0], cards[1]], weight)
    };
    let subgame = Subgame::new(
        &cards("Ks 7d 4c"),
        &[hand("Kc Kd", 1.0), hand("6h 5h", 1.0), hand("Ah Qh", 0.5)],
        &[hand("Ad Kh", 1.0), hand("7h 7c", 0.5), hand("Qh Jh", 1.0)],
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(3);
    solver.run(12);
    let changes = gains_on(&solver, &["2s", "9d"], true).unwrap();
    assert!(changes.len() >= 4);
    for change in &changes {
        assert!(*change <= 1e-4, "the best response gains {change}");
    }
}
