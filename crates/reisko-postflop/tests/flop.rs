//! Tests of subgames that start on the flop, and of the thread setting.

mod common;

use common::{Explicit, range, transfer};
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits};
use reisko_eval::{EquityOptions, WeightedHand, equity};
use reisko_postflop::{NodeStrategy, PostflopError, Solver, Subgame};
use reisko_tree::{BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};

fn board() -> Vec<Card> {
    Card::parse_list("Ks 7d 4c").unwrap_or_default()
}

/// A tree without bets: both players check to the showdown.
fn check_down(street: Street) -> TreeConfig {
    TreeConfig::new(street, 100, 200)
        .with_sizes(&BetSizes::none())
        .with_all_in(false)
}

fn subgame(
    out_of_position: &[(&str, f64)],
    in_position: &[(&str, f64)],
    config: &TreeConfig,
) -> Result<Subgame, Box<dyn std::error::Error>> {
    Ok(Subgame::new(
        &board(),
        &range(out_of_position),
        &range(in_position),
        BetTree::build(config)?,
    )?)
}

/// Checks that the generic engine gives the vector solver's strategy the
/// same value and the same exploitability as the vector solver itself.
fn assert_agreement(solver: &Solver) -> Result<(), reisko_cfr::CfrError> {
    let pot = solver.subgame().starting_pot();
    let explicit = Explicit::new(solver.subgame());
    let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(20_000_000))?;
    let strategy = transfer(solver, &tree);

    let values = solver.values();
    assert!((values[0] + values[1] - pot).abs() < 1e-7);
    let generic_value = tree.value(&strategy)? + pot / 2.0;
    assert!(
        (generic_value - values[0]).abs() < 1e-7,
        "value {} from the vector solver, {generic_value} from the generic engine",
        values[0]
    );
    let exploitability = solver.exploitability();
    let generic_exploitability = tree.exploitability(&strategy)?;
    assert!(exploitability >= -1e-9);
    assert!(
        (generic_exploitability - exploitability).abs() < 1e-7,
        "exploitability {exploitability} from the vector solver, {generic_exploitability} from \
         the generic engine"
    );
    Ok(())
}

/// Returns the strategy of every decision node on the starting street and on
/// a few boards after it.
fn sample(solver: &Solver) -> Vec<Option<NodeStrategy>> {
    let card = |code: &str| Card::parse_list(code).unwrap_or_default();
    let deals = [
        Vec::new(),
        card("2s"),
        card("Ah"),
        [card("2s"), card("Ah")].concat(),
        [card("Ah"), card("2s")].concat(),
        [card("7s"), card("7c")].concat(),
    ];
    let mut strategies = Vec::new();
    for node in 0..solver.subgame().tree().len() {
        for dealt in &deals {
            strategies.push(solver.strategy_at(node, dealt));
        }
    }
    strategies
}

#[test]
fn a_flop_game_with_bets_agrees_with_the_generic_engine() {
    // One bet size and no raises, with betting on all three streets.
    let config = TreeConfig::new(Street::Flop, 100, 1_000)
        .with_sizes(&BetSizes::new(&[1.0], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = subgame(
        &[("Kc Kd", 1.0), ("6h 5h", 0.5)],
        &[("Ad Kh", 1.0), ("7h 7c", 0.75)],
        &config,
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(8);
    assert_agreement(&solver).unwrap();
}

#[test]
fn a_flop_game_with_all_ins_agrees_with_the_generic_engine() {
    // A short stack: the only bet is the all-in, on every street. A called
    // all-in on the flop is followed by two cards without betting.
    let config = TreeConfig::new(Street::Flop, 100, 60).with_sizes(&BetSizes::none());
    let subgame = subgame(
        &[("Kc Kd", 1.0), ("6h 5h", 1.0), ("Ah Qh", 0.5)],
        &[("Ad Kh", 1.0), ("7h 7c", 0.5), ("Qh Jh", 1.0)],
        &config,
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(6);
    assert_agreement(&solver).unwrap();
}

#[test]
fn checking_down_gives_the_all_in_equity() {
    let out_of_position = range(&[
        ("Kc Kd", 1.0),
        ("Ah Qh", 0.5),
        ("6h 5h", 1.0),
        ("Td 9d", 0.25),
    ]);
    let in_position = range(&[
        ("Ad Kh", 1.0),
        ("7h 7c", 1.0),
        ("Qh Jh", 0.75),
        ("6s 5s", 0.5),
    ]);
    let tree = BetTree::build(&check_down(Street::Flop)).unwrap();
    let subgame = Subgame::new(&board(), &out_of_position, &in_position, tree).unwrap();
    let solver = Solver::new(subgame, Discount::dcfr());

    let players: [&[WeightedHand]; 2] = [&out_of_position, &in_position];
    let exact = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    let result = equity(&players, &board(), &[], &exact).unwrap();
    assert!(result.is_exact());
    let values = solver.values();
    for position in Position::ALL {
        let expected = 100.0 * result.players()[position.index()].equity();
        assert!(
            (values[position.index()] - expected).abs() < 1e-9,
            "{} but expected {expected}",
            values[position.index()]
        );
    }
    assert!(solver.exploitability().abs() < 1e-9);
}

#[test]
fn the_result_does_not_depend_on_the_number_of_threads() {
    let flop = TreeConfig::new(Street::Flop, 100, 300)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0);
    let turn = TreeConfig::new(Street::Turn, 100, 300).with_max_raises(1);
    let hands_first = [
        ("Kc Kd", 1.0),
        ("6h 5h", 1.0),
        ("Ah Qh", 0.5),
        ("Td 9d", 1.0),
    ];
    let hands_second = [
        ("Ad Kh", 1.0),
        ("7h 7c", 0.5),
        ("Qh Jh", 1.0),
        ("9c 8c", 1.0),
    ];

    let flop_game = subgame(&hands_first, &hands_second, &flop).unwrap();
    let turn_game = Subgame::new(
        &Card::parse_list("Ks 7d 4c 3h").unwrap(),
        &range(&hands_first),
        &range(&hands_second),
        BetTree::build(&turn).unwrap(),
    )
    .unwrap();

    for game in [flop_game, turn_game] {
        let mut single = Solver::new(game.clone(), Discount::dcfr());
        assert_eq!(single.threads(), 1);
        single.run(5);
        let expected = sample(&single);
        assert!(expected.iter().any(Option::is_some));
        for threads in [2, 3, 4, 7, 8, 64] {
            let mut solver = Solver::new(game.clone(), Discount::dcfr()).with_threads(threads);
            assert_eq!(solver.threads(), threads);
            solver.run(5);
            assert_eq!(sample(&solver), expected, "{threads} threads");
            assert_eq!(solver.values(), single.values(), "{threads} threads");
            assert_eq!(
                solver.best_response_values(),
                single.best_response_values(),
                "{threads} threads"
            );
        }
        // No threads means one thread.
        assert_eq!(
            Solver::new(game, Discount::dcfr())
                .with_threads(0)
                .threads(),
            1
        );
    }
}

#[test]
fn memory_is_reported_and_limited() {
    // Checking down: one action at each of the two nodes of every street.
    // The flop nodes are reached on 1 board, the turn nodes on 49 and the
    // river nodes on 49 * 48. With 2 and 1 hands:
    // (2 + 1) * (1 + 49 + 2,352) = 7,206 values of 8 bytes.
    let subgame = subgame(
        &[("Kc Kd", 1.0), ("Ah Qh", 1.0)],
        &[("Ad Kh", 1.0)],
        &check_down(Street::Flop),
    )
    .unwrap();
    assert_eq!(subgame.memory_bytes(), 7_206 * 8);
    let refused = Solver::with_memory_limit(subgame.clone(), Discount::dcfr(), 7_206 * 8 - 1);
    assert_eq!(
        refused.map(|_| ()).unwrap_err(),
        PostflopError::MemoryLimit {
            needed: 7_206 * 8,
            limit: 7_206 * 8 - 1
        }
    );
    assert!(Solver::with_memory_limit(subgame, Discount::dcfr(), 7_206 * 8).is_ok());
}

#[test]
fn strategies_are_read_per_turn_and_river_card() {
    let config = TreeConfig::new(Street::Flop, 100, 1_000)
        .with_sizes(&BetSizes::new(&[0.5], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = subgame(
        &[("Kc Kd", 1.0), ("6h 5h", 1.0), ("Qh Jh", 1.0)],
        &[("Ad Kh", 1.0), ("7h 7c", 1.0), ("9c 8c", 1.0)],
        &config,
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
    solver.run(20);

    let card = |code: &str| Card::parse_list(code).unwrap()[0];
    let first_on = |street: Street| {
        solver
            .subgame()
            .tree()
            .nodes()
            .iter()
            .position(|node| {
                node.street() == street && matches!(node.kind(), NodeKind::Decision { .. })
            })
            .unwrap()
    };
    let (turn_node, river_node) = (first_on(Street::Turn), first_on(Street::River));

    assert!(solver.strategy(0).is_some());
    assert!(solver.strategy(turn_node).is_none());
    assert!(solver.strategy_at(turn_node, &[card("3h")]).is_some());
    assert!(solver.strategy_at(turn_node, &[card("Ks")]).is_none());
    assert!(
        solver
            .strategy_at(turn_node, &[card("3h"), card("2s")])
            .is_none()
    );
    assert!(solver.strategy_at(river_node, &[card("3h")]).is_none());
    assert!(
        solver
            .strategy_at(river_node, &[card("3h"), card("3h")])
            .is_none()
    );

    // The same two cards in a different order are different situations: the
    // turn was played on a different card.
    let one = solver
        .strategy_at(river_node, &[card("3h"), card("7s")])
        .unwrap();
    let other = solver
        .strategy_at(river_node, &[card("7s"), card("3h")])
        .unwrap();
    for strategy in [&one, &other] {
        for hand in 0..3 {
            let sum: f64 = strategy.hand(hand).unwrap().iter().sum();
            assert!((sum - 1.0).abs() < 1e-9);
        }
    }
    assert_ne!(one, other);
}

#[test]
fn a_flop_subgame_converges() {
    let config = TreeConfig::new(Street::Flop, 100, 300)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0);
    let subgame = subgame(
        &[
            ("Kc Kd", 1.0),
            ("6h 5h", 1.0),
            ("Ah Qh", 1.0),
            ("Td 9d", 1.0),
        ],
        &[
            ("Ad Kh", 1.0),
            ("7h 7c", 1.0),
            ("Qh Jh", 1.0),
            ("9c 8c", 1.0),
        ],
        &config,
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(3);
    let start = solver.exploitability_share();
    solver.run(150);
    let share = solver.exploitability_share();
    assert!(share < start / 20.0, "{share} after {start}");
    assert!(share < 0.01, "{share}");
}
