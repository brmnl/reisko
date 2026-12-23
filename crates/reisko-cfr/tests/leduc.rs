//! Validates the solver on Leduc hold'em.
//!
//! The game is from Southey et al., "Bayes' Bluff: Opponent Modelling in
//! Poker", UAI 2005. Its value for the first player is reported in the
//! literature as about -0.0856 chips per hand.
//!
//! The tests do not rely on that number alone. For any strategy, the two best
//! response values bracket the value of the game: the first player can get at
//! most their best response value against the second player's strategy, and
//! at least the negative of the second player's best response value. The
//! tests check that this bracket is narrow and contains the reported value.

use reisko_cfr::games::LeducHoldem;
use reisko_cfr::{CfrError, Discount, GameTree, Limits, Player, Solver};

/// The value of the game for the first player as reported in the literature,
/// rounded to four decimals.
const REPORTED_VALUE: f64 = -0.0856;

/// Half a unit of the last reported decimal.
const ROUNDING: f64 = 0.000_05;

fn tree() -> Result<GameTree, CfrError> {
    GameTree::build(&LeducHoldem, Limits::new())
}

#[test]
fn the_tree_has_the_known_size() {
    let tree = tree().unwrap();
    // One betting round has 6 decision states, 4 folds and 5 ways to end
    // without a fold: 15 states. The first round ends without a fold in 5
    // ways, each followed by one of 4 public cards and a second round. With
    // the 30 deals and the root: 1 + 30 * (15 + 5 * 4 * 15) = 9,451.
    assert_eq!(tree.node_count(), 9_451);
    // 6 cards times 6 betting situations in the first round, and 30 pairs of
    // private and public card times 5 first rounds times 6 situations in the
    // second: 36 + 900 = 936.
    assert_eq!(tree.info_set_count(), 936);
    // The deal, up to four actions, the public card and up to four actions.
    assert_eq!(tree.depth(), 10);
    assert_eq!(tree.player("Ka:"), Some(Player::First));
    assert_eq!(tree.player("Ka:b"), Some(Player::Second));
    assert_eq!(tree.player("KaQb:cbc/"), Some(Player::First));
    assert_eq!(tree.player("KaQb:cbc/b"), Some(Player::Second));
    assert_eq!(tree.player("KaKa:cc/"), None);
}

#[test]
fn uniform_play_is_exploitable() {
    let tree = tree().unwrap();
    let uniform = tree.uniform_strategy();
    assert!(tree.exploitability(&uniform).unwrap() > 1.0);
}

#[test]
fn the_solver_converges_to_the_reported_value() {
    let tree = tree().unwrap();
    let mut solver = Solver::new(tree, Discount::dcfr());
    solver.run(1_500);
    let strategy = solver.average_strategy();
    let tree = solver.tree();

    let exploitability = tree.exploitability(&strategy).unwrap();
    assert!(exploitability < 2e-3, "{exploitability}");

    let upper = tree.best_response_value(&strategy, Player::First).unwrap();
    let lower = -tree.best_response_value(&strategy, Player::Second).unwrap();
    assert!(lower <= upper);
    assert!(
        lower <= REPORTED_VALUE + ROUNDING && REPORTED_VALUE - ROUNDING <= upper,
        "the reported value is outside {lower} to {upper}"
    );

    let value = tree.value(&strategy).unwrap();
    assert!((lower..=upper).contains(&value));
    assert!((value - REPORTED_VALUE).abs() < 2.0 * exploitability + ROUNDING);
}

#[test]
fn exploitability_falls_with_more_iterations() {
    let mut solver = Solver::new(tree().unwrap(), Discount::dcfr());
    let mut previous = solver.exploitability();
    for _ in 0..3 {
        solver.run(200);
        let current = solver.exploitability();
        assert!(current < previous, "{current} is not below {previous}");
        previous = current;
    }
}
