//! Compares the vector solver with the generic CFR engine of `reisko-cfr`.
//!
//! The generic engine walks every pair of hands separately and is validated
//! on games with known solutions. The vector solver works on whole ranges
//! with card removal. Both must agree on the same river game.

mod common;

use common::{Explicit, range};
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits};
use reisko_eval::WeightedHand;
use reisko_postflop::{Solver, Subgame};
use reisko_tree::{BetSizes, BetTree, Node, NodeKind, Position, Street, TreeConfig};

/// Loads the average strategy of the vector solver into a strategy of the
/// generic tree.
fn transfer(solver: &Solver, tree: &GameTree) -> reisko_cfr::Strategy {
    let mut strategy = tree.uniform_strategy();
    let subgame = solver.subgame();
    for (node, kind) in subgame.tree().nodes().iter().map(Node::kind).enumerate() {
        let NodeKind::Decision { player, .. } = kind else {
            continue;
        };
        let Some(node_strategy) = solver.strategy(node) else {
            continue;
        };
        for hand in 0..subgame.hands(*player).len() {
            let Some(probabilities) = node_strategy.hand(hand) else {
                continue;
            };
            // A hand that is blocked by every hand of the other player is
            // never dealt and has no information set in the generic game.
            let _ = strategy.set(&Explicit::key(*player, hand, node), &probabilities);
        }
    }
    strategy
}

/// Turns an error of the generic engine into a failed test case.
fn fail(error: &reisko_cfr::CfrError) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

/// Checks that the generic engine gives the vector solver's strategy the
/// same value and the same exploitability as the vector solver itself.
fn assert_agreement(subgame: Subgame, iterations: u64) -> Result<(), TestCaseError> {
    let pot = subgame.starting_pot();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(iterations);

    let explicit = Explicit::new(solver.subgame());
    let tree = GameTree::build(&explicit, Limits::new()).map_err(|error| fail(&error))?;
    let strategy = transfer(&solver, &tree);

    let values = solver.values();
    prop_assert!((values[0] + values[1] - pot).abs() < 1e-7);
    let generic_value = tree.value(&strategy).map_err(|error| fail(&error))? + pot / 2.0;
    prop_assert!(
        (generic_value - values[0]).abs() < 1e-7,
        "value {} from the vector solver, {} from the generic engine",
        values[0],
        generic_value
    );

    let exploitability = solver.exploitability();
    let generic_exploitability = tree
        .exploitability(&strategy)
        .map_err(|error| fail(&error))?;
    prop_assert!(exploitability >= -1e-9);
    prop_assert!(
        (generic_exploitability - exploitability).abs() < 1e-7,
        "exploitability {} from the vector solver, {} from the generic engine",
        exploitability,
        generic_exploitability
    );
    Ok(())
}

fn board() -> Vec<Card> {
    Card::parse_list("Ks 7d 4c 3h 2s").unwrap_or_default()
}

/// Hands that cover every strength on the board, share cards with each other
/// and partly occur in both ranges.
const POOL: [&str; 14] = [
    "Kc Kd", "Ah Kh", "Ad Kh", "Ah Qh", "Qh Jh", "7h 7c", "7s 7c", "9h 8h", "9c 8c", "Kc Qc",
    "5h 4h", "Ac 5c", "6s 5s", "Ad Qd",
];

fn pool_range() -> impl Strategy<Value = Vec<WeightedHand>> {
    proptest::sample::subsequence(POOL.to_vec(), 1..=6).prop_flat_map(|hands| {
        let count = hands.len();
        (
            Just(hands),
            proptest::collection::vec(proptest::sample::select(vec![1.0, 0.5, 0.25, 0.1]), count),
        )
            .prop_map(|(hands, weights)| {
                let pairs: Vec<(&str, f64)> = hands.into_iter().zip(weights).collect();
                range(&pairs)
            })
    })
}

fn tree_config() -> impl Strategy<Value = TreeConfig> {
    (
        proptest::sample::select(vec![50u32, 100, 333]),
        proptest::sample::select(vec![0u32, 40, 150, 1_000]),
        proptest::sample::subsequence(vec![0.33, 0.75, 1.5], 0..=2),
        proptest::sample::subsequence(vec![0.5, 1.0], 0..=1),
        0u8..=2,
        any::<bool>(),
    )
        .prop_map(|(pot, stack, bets, raises, max_raises, all_in)| {
            TreeConfig::new(Street::River, pot, stack)
                .with_sizes(&BetSizes::new(&bets, &raises))
                .with_max_raises(max_raises)
                .with_all_in(all_in)
        })
}

#[test]
fn a_fixed_game_agrees_with_the_generic_engine() {
    let out_of_position = range(&[
        ("Kc Kd", 1.0),
        ("Ah Qh", 0.5),
        ("Qh Jh", 1.0),
        ("7h 7c", 0.25),
        ("9h 8h", 1.0),
    ]);
    let in_position = range(&[
        ("Ad Kh", 1.0),
        ("7h 7c", 1.0),
        ("9c 8c", 0.5),
        ("Qh Jh", 0.75),
        ("Kc Qc", 1.0),
    ]);
    let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 200).with_max_raises(2));
    let subgame = Subgame::new(&board(), &out_of_position, &in_position, tree.unwrap()).unwrap();
    assert_agreement(subgame, 300).unwrap();
}

#[test]
fn both_engines_find_the_same_value_of_the_game() {
    let out_of_position = range(&[
        ("Kc Kd", 1.0),
        ("Ah Qh", 1.0),
        ("Qh Jh", 1.0),
        ("9h 8h", 1.0),
    ]);
    let in_position = range(&[
        ("Ad Kh", 1.0),
        ("7h 7c", 1.0),
        ("9c 8c", 1.0),
        ("Kc Qc", 1.0),
    ]);
    let config = TreeConfig::new(Street::River, 100, 200).with_max_raises(1);
    let subgame = Subgame::new(
        &board(),
        &out_of_position,
        &in_position,
        BetTree::build(&config).unwrap(),
    )
    .unwrap();

    let mut vector = Solver::new(subgame.clone(), Discount::dcfr());
    vector.run(3_000);
    let explicit = Explicit::new(&subgame);
    let mut generic = reisko_cfr::Solver::new(
        GameTree::build(&explicit, Limits::new()).unwrap(),
        Discount::dcfr(),
    );
    generic.run(3_000);

    // Each value is within its exploitability of the value of the game.
    let tolerance = 2.0 * (vector.exploitability() + generic.exploitability()) + 1e-6;
    assert!(
        vector.exploitability() < 0.05,
        "{}",
        vector.exploitability()
    );
    assert!(
        generic.exploitability() < 0.05,
        "{}",
        generic.exploitability()
    );
    let difference = (vector.values()[0] - (generic.value() + 50.0)).abs();
    assert!(difference < tolerance, "{difference} is above {tolerance}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    #[test]
    fn random_games_agree_with_the_generic_engine(
        out_of_position in pool_range(),
        in_position in pool_range(),
        config in tree_config(),
        iterations in 0u64..40,
    ) {
        let tree = BetTree::build(&config).unwrap();
        // Ranges whose hands all block each other are rejected.
        let Ok(subgame) = Subgame::new(&board(), &out_of_position, &in_position, tree) else {
            return Ok(());
        };
        prop_assert!(!subgame.hands(Position::OutOfPosition).is_empty());
        assert_agreement(subgame, iterations)?;
    }
}
