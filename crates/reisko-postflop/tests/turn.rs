//! Tests of subgames that start on the turn.

mod common;

use common::{Explicit, range, transfer};
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits};
use reisko_eval::{EquityOptions, WeightedHand, equity};
use reisko_postflop::{PostflopError, Solver, Subgame};
use reisko_tree::{BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn board() -> Vec<Card> {
    Card::parse_list("Ks 7d 4c 3h").unwrap_or_default()
}

fn limits() -> Limits {
    Limits::new().with_max_nodes(5_000_000)
}

/// A tree without bets: both players check to the showdown.
fn check_down(street: Street) -> TreeConfig {
    TreeConfig::new(street, 100, 200)
        .with_sizes(&BetSizes::none())
        .with_all_in(false)
}

/// Checks that the generic engine gives the vector solver's strategy the
/// same value and the same exploitability as the vector solver itself.
fn assert_agreement(subgame: Subgame, iterations: u64) -> Result<(), TestCaseError> {
    let pot = subgame.starting_pot();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(iterations);

    let explicit = Explicit::new(solver.subgame());
    let tree = GameTree::build(&explicit, limits())
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
    let strategy = transfer(&solver, &tree);

    let values = solver.values();
    prop_assert!((values[0] + values[1] - pot).abs() < 1e-7);
    let generic_value = tree
        .value(&strategy)
        .map_err(|error| TestCaseError::fail(error.to_string()))?
        + pot / 2.0;
    prop_assert!(
        (generic_value - values[0]).abs() < 1e-7,
        "value {} from the vector solver, {} from the generic engine",
        values[0],
        generic_value
    );
    let exploitability = solver.exploitability();
    let generic_exploitability = tree
        .exploitability(&strategy)
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
    prop_assert!(exploitability >= -1e-9);
    prop_assert!(
        (generic_exploitability - exploitability).abs() < 1e-7,
        "exploitability {} from the vector solver, {} from the generic engine",
        exploitability,
        generic_exploitability
    );
    Ok(())
}

#[test]
fn a_turn_game_agrees_with_the_generic_engine() {
    // The hands share cards with each other and with possible river cards.
    // The tree has a bet, a raise and the all-in, so that it contains river
    // betting, a called all-in on the turn and folds on both streets.
    let out_of_position = range(&[
        ("Kc Kd", 1.0),
        ("Ah Qh", 0.5),
        ("6h 5h", 1.0),
        ("7h 7c", 0.25),
    ]);
    let in_position = range(&[
        ("Ad Kh", 1.0),
        ("7h 7c", 1.0),
        ("Qh Jh", 0.75),
        ("9c 8c", 0.5),
    ]);
    let config = TreeConfig::new(Street::Turn, 100, 250)
        .with_sizes(&BetSizes::new(&[0.75], &[1.0]))
        .with_max_raises(1);
    let subgame = Subgame::new(
        &board(),
        &out_of_position,
        &in_position,
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    assert_agreement(subgame, 60).unwrap();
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
    let exact = EquityOptions::new().with_exhaustive_limit(u64::MAX);

    for (street, cards) in [
        (Street::Turn, "Ks 7d 4c 3h"),
        (Street::River, "Ks 7d 4c 3h 2s"),
    ] {
        let board = Card::parse_list(cards).unwrap();
        let tree = BetTree::build(&check_down(street)).unwrap();
        let subgame = Subgame::new(&board, &out_of_position, &in_position, tree).unwrap();
        let solver = Solver::new(subgame, Discount::dcfr());

        let players: [&[WeightedHand]; 2] = [&out_of_position, &in_position];
        let result = equity(&players, &board, &[], &exact).unwrap();
        assert!(result.is_exact());
        // Nobody can bet, so each player wins their equity share of the pot.
        let values = solver.values();
        for position in Position::ALL {
            let expected = 100.0 * result.players()[position.index()].equity();
            assert!(
                (values[position.index()] - expected).abs() < 1e-9,
                "{street}: {} but expected {expected}",
                values[position.index()]
            );
        }
        // The only strategy is to check, so nothing can be gained.
        assert!(solver.exploitability().abs() < 1e-9);
    }
}

#[test]
fn memory_is_reported_and_limited() {
    // Checking down: one action at each of the two turn nodes and the two
    // river nodes. The turn nodes are reached on 1 board, the river nodes on
    // 48. With 2 and 1 hands: (2 + 1) * 1 + (2 + 1) * 48 = 147 values of 8
    // bytes.
    let tree = BetTree::build(&check_down(Street::Turn)).unwrap();
    let subgame = Subgame::new(
        &board(),
        &range(&[("Kc Kd", 1.0), ("Ah Qh", 1.0)]),
        &range(&[("Ad Kh", 1.0)]),
        tree,
    )
    .unwrap();
    assert_eq!(subgame.memory_bytes(), 147 * 8);

    let error = Solver::with_memory_limit(subgame.clone(), Discount::dcfr(), 147 * 8 - 1);
    assert_eq!(
        error.map(|_| ()).unwrap_err(),
        PostflopError::MemoryLimit {
            needed: 147 * 8,
            limit: 147 * 8 - 1
        }
    );
    assert!(Solver::with_memory_limit(subgame, Discount::dcfr(), 147 * 8).is_ok());

    // On the river every node is reached on one board.
    let tree = BetTree::build(&check_down(Street::River)).unwrap();
    let river = Subgame::new(
        &Card::parse_list("Ks 7d 4c 3h 2s").unwrap(),
        &range(&[("Kc Kd", 1.0), ("Ah Qh", 1.0)]),
        &range(&[("Ad Kh", 1.0)]),
        tree,
    )
    .unwrap();
    assert_eq!(river.memory_bytes(), 3 * 8);
}

#[test]
fn strategies_are_read_per_river_card() {
    let config = TreeConfig::new(Street::Turn, 100, 200)
        .with_sizes(&BetSizes::new(&[0.5], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = Subgame::new(
        &board(),
        &range(&[("Kc Kd", 1.0), ("6h 5h", 1.0), ("Qh Jh", 1.0)]),
        &range(&[("Ad Kh", 1.0), ("7h 7c", 1.0), ("9c 8c", 1.0)]),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(100);

    // The root is on the turn and needs no card.
    assert!(solver.strategy(0).is_some());
    let card = |code: &str| Card::parse_list(code).unwrap()[0];
    assert!(solver.strategy_at(0, &[card("2s")]).is_none());

    // The first river node follows the two checks on the turn.
    let tree = solver.subgame().tree();
    let river_node = tree
        .nodes()
        .iter()
        .position(|node| {
            node.street() == Street::River && matches!(node.kind(), NodeKind::Decision { .. })
        })
        .unwrap();
    assert!(solver.strategy(river_node).is_none());
    assert!(solver.strategy_at(river_node, &[card("Ks")]).is_none());
    assert!(
        solver
            .strategy_at(river_node, &[card("2s"), card("2d")])
            .is_none()
    );

    let on_deuce = solver.strategy_at(river_node, &[card("2s")]).unwrap();
    let on_ace = solver.strategy_at(river_node, &[card("As")]).unwrap();
    let on_seven = solver.strategy_at(river_node, &[card("7s")]).unwrap();
    assert_eq!(on_deuce.player(), OOP);
    for strategy in [&on_deuce, &on_ace, &on_seven] {
        for hand in 0..solver.subgame().hands(OOP).len() {
            let sum: f64 = strategy.hand(hand).unwrap().iter().sum();
            assert!((sum - 1.0).abs() < 1e-9);
        }
    }
    // The deuce and the ace change no result between any two hands: three
    // kings and the straight still beat everything, and ace-king still beats
    // only queen high. So the two boards are played alike.
    assert_eq!(on_deuce, on_ace);
    // The fourth seven gives the pair of sevens four of a kind, which now
    // beats every hand of the other player. The strategy changes.
    assert_ne!(on_deuce, on_seven);
    assert_eq!(solver.subgame().hands(IP).len(), 3);
}

#[test]
fn a_turn_subgame_converges() {
    let out_of_position = range(&[
        ("Kc Kd", 1.0),
        ("Ah Qh", 1.0),
        ("6h 5h", 1.0),
        ("Td 9d", 1.0),
        ("Ac 5c", 1.0),
        ("Js Ts", 1.0),
    ]);
    let in_position = range(&[
        ("Ad Kh", 1.0),
        ("7h 7c", 1.0),
        ("Qh Jh", 1.0),
        ("9c 8c", 1.0),
        ("4d 4s", 1.0),
        ("As Qs", 1.0),
    ]);
    let config = TreeConfig::new(Street::Turn, 100, 200)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(1);
    let subgame = Subgame::new(
        &board(),
        &out_of_position,
        &in_position,
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    let start = solver.exploitability_share();
    solver.run(300);
    let share = solver.exploitability_share();
    assert!(share < start / 20.0, "{share} after {start}");
    assert!(share < 0.005, "{share}");
}

fn pool_range() -> impl Strategy<Value = Vec<WeightedHand>> {
    let pool = vec![
        "Kc Kd", "Ah Kh", "Ad Kh", "Ah Qh", "Qh Jh", "7h 7c", "7s 7c", "9h 8h", "6h 5h", "5s 2s",
        "Ac 5c", "Td 9d",
    ];
    proptest::sample::subsequence(pool, 1..=4).prop_flat_map(|hands| {
        let count = hands.len();
        (
            Just(hands),
            proptest::collection::vec(proptest::sample::select(vec![1.0, 0.5, 0.25]), count),
        )
            .prop_map(|(hands, weights)| {
                let pairs: Vec<(&str, f64)> = hands.into_iter().zip(weights).collect();
                range(&pairs)
            })
    })
}

fn tree_config() -> impl Strategy<Value = TreeConfig> {
    (
        proptest::sample::select(vec![60u32, 100]),
        proptest::sample::select(vec![0u32, 50, 400]),
        proptest::sample::subsequence(vec![0.5, 1.0], 0..=1),
        0u8..=1,
        any::<bool>(),
    )
        .prop_map(|(pot, stack, bets, max_raises, all_in)| {
            TreeConfig::new(Street::Turn, pot, stack)
                .with_sizes(&BetSizes::new(&bets, &[1.0]))
                .with_max_raises(max_raises)
                .with_all_in(all_in)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn random_turn_games_agree_with_the_generic_engine(
        out_of_position in pool_range(),
        in_position in pool_range(),
        config in tree_config(),
        iterations in 0u64..12,
    ) {
        let tree = BetTree::build(&config).unwrap();
        let Ok(subgame) = Subgame::new(&board(), &out_of_position, &in_position, tree) else {
            return Ok(());
        };
        assert_agreement(subgame, iterations)?;
    }
}
