//! Validates the solver on Kuhn poker, whose solution is known in closed
//! form.
//!
//! The reference values are from H. W. Kuhn, "A Simplified Two-Person Poker",
//! Contributions to the Theory of Games I, 1950. The value of the game for
//! the first player is -1/18. The equilibria form a family with one
//! parameter `a` between 0 and 1/3:
//!
//! - The first player bets a jack with probability `a` and a king with
//!   probability `3a`, and always checks a queen. After a check and a bet,
//!   the first player folds a jack, calls with a king and calls with a queen
//!   with probability `a + 1/3`.
//! - The second player's strategy is unique. Facing a bet: fold a jack, call
//!   with a queen with probability 1/3, call with a king. After a check: bet
//!   a jack with probability 1/3, check a queen, bet a king.

use reisko_cfr::games::KuhnPoker;
use reisko_cfr::{CfrError, Discount, GameTree, Limits, Player, Solver, Strategy};

const GAME_VALUE: f64 = -1.0 / 18.0;

fn solved(discount: Discount, iterations: u64) -> Result<Solver, CfrError> {
    let tree = GameTree::build(&KuhnPoker, Limits::new())?;
    let mut solver = Solver::new(tree, discount);
    solver.run(iterations);
    Ok(solver)
}

/// The probability of the aggressive action (bet or call) at an information
/// set. An unknown information set gives a value that fails every assertion.
fn aggressive(strategy: &Strategy, info_set: &str) -> f64 {
    strategy
        .get(info_set)
        .and_then(|probabilities| probabilities.get(1).copied())
        .unwrap_or(f64::NAN)
}

#[test]
fn dcfr_converges_to_the_value_of_the_game() {
    let solver = solved(Discount::dcfr(), 10_000).unwrap();
    assert!(
        (solver.value() - GAME_VALUE).abs() < 1e-4,
        "{}",
        solver.value()
    );
    assert!(
        solver.exploitability() < 1e-4,
        "{}",
        solver.exploitability()
    );
}

#[test]
fn every_variant_converges() {
    for (name, discount, iterations, tolerance) in [
        ("dcfr", Discount::dcfr(), 2_000, 1e-3),
        ("cfr plus", Discount::cfr_plus(), 2_000, 1e-3),
        ("plain cfr", Discount::cfr(), 20_000, 5e-3),
        (
            "linear cfr",
            Discount::new(1.0, 1.0, 1.0).unwrap(),
            5_000,
            2e-3,
        ),
    ] {
        let solver = solved(discount, iterations).unwrap();
        let exploitability = solver.exploitability();
        assert!(exploitability < tolerance, "{name}: {exploitability}");
        assert!(
            (solver.value() - GAME_VALUE).abs() < tolerance,
            "{name}: {}",
            solver.value()
        );
    }
}

#[test]
fn exploitability_falls_with_more_iterations() {
    let tree = GameTree::build(&KuhnPoker, Limits::new()).unwrap();
    let mut solver = Solver::new(tree, Discount::dcfr());
    let mut previous = solver.exploitability();
    for _ in 0..4 {
        solver.run(500);
        let current = solver.exploitability();
        assert!(current < previous, "{current} is not below {previous}");
        previous = current;
    }
    assert!(previous >= 0.0);
}

#[test]
fn the_second_player_plays_the_unique_equilibrium() {
    let strategy = solved(Discount::dcfr(), 20_000).unwrap().average_strategy();
    let tolerance = 5e-3;
    // Facing a bet.
    assert!(aggressive(&strategy, "J:b") < tolerance);
    assert!((aggressive(&strategy, "Q:b") - 1.0 / 3.0).abs() < tolerance);
    assert!(aggressive(&strategy, "K:b") > 1.0 - tolerance);
    // After a check.
    assert!((aggressive(&strategy, "J:c") - 1.0 / 3.0).abs() < tolerance);
    assert!(aggressive(&strategy, "Q:c") < tolerance);
    assert!(aggressive(&strategy, "K:c") > 1.0 - tolerance);
}

#[test]
fn the_first_player_plays_a_member_of_the_equilibrium_family() {
    let strategy = solved(Discount::dcfr(), 20_000).unwrap().average_strategy();
    let tolerance = 5e-3;
    let a = aggressive(&strategy, "J:");
    assert!((-tolerance..=1.0 / 3.0 + tolerance).contains(&a), "{a}");
    assert!((aggressive(&strategy, "K:") - 3.0 * a).abs() < 3.0 * tolerance);
    assert!(aggressive(&strategy, "Q:") < tolerance);
    assert!(aggressive(&strategy, "J:cb") < tolerance);
    assert!(aggressive(&strategy, "K:cb") > 1.0 - tolerance);
    assert!((aggressive(&strategy, "Q:cb") - (a + 1.0 / 3.0)).abs() < 2.0 * tolerance);
}

#[test]
fn a_known_equilibrium_has_zero_exploitability() {
    let tree = GameTree::build(&KuhnPoker, Limits::new()).unwrap();
    // The member of the family with a = 1/3 would bet every king. Use a
    // value inside the family instead.
    for a in [0.0, 0.1, 0.25, 1.0 / 3.0] {
        let mut strategy = tree.uniform_strategy();
        let mut set = |info_set: &str, aggressive: f64| {
            strategy
                .set(info_set, &[1.0 - aggressive, aggressive])
                .unwrap();
        };
        set("J:", a);
        set("Q:", 0.0);
        set("K:", 3.0 * a);
        set("J:cb", 0.0);
        set("Q:cb", a + 1.0 / 3.0);
        set("K:cb", 1.0);
        set("J:b", 0.0);
        set("Q:b", 1.0 / 3.0);
        set("K:b", 1.0);
        set("J:c", 1.0 / 3.0);
        set("Q:c", 0.0);
        set("K:c", 1.0);

        assert!((tree.value(&strategy).unwrap() - GAME_VALUE).abs() < 1e-12);
        assert!(tree.exploitability(&strategy).unwrap().abs() < 1e-12);
        for (player, value) in [(Player::First, GAME_VALUE), (Player::Second, -GAME_VALUE)] {
            let best = tree.best_response_value(&strategy, player).unwrap();
            assert!((best - value).abs() < 1e-12, "a = {a}: {best}");
        }
    }
}

#[test]
fn a_strategy_off_the_equilibrium_is_exploitable() {
    let tree = GameTree::build(&KuhnPoker, Limits::new()).unwrap();
    let uniform = tree.uniform_strategy();
    // The best response values to uniform play are derived by hand in the
    // unit tests of the crate: 1/2 for the first player and 5/12 for the
    // second.
    let first = tree.best_response_value(&uniform, Player::First).unwrap();
    let second = tree.best_response_value(&uniform, Player::Second).unwrap();
    assert!((first - 0.5).abs() < 1e-12);
    assert!((second - 5.0 / 12.0).abs() < 1e-12);
    assert!((tree.exploitability(&uniform).unwrap() - 11.0 / 24.0).abs() < 1e-12);
}
