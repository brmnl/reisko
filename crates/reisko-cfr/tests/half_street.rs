//! Validates the solver on the half-street game against its closed form.
//!
//! With pot `P`, bet `B` and probability `q` of the best hand, the bettor
//! always bets the best hand and bluffs the worst hand with probability
//! `q / (1 - q) * B / (P + B)`. The caller calls with probability
//! `P / (P + B)`. The value for the bettor is
//! `(2 q - 1) * P / 2 + q * P * B / (P + B)`.
//!
//! Derivation. Facing a bet, the caller compares calling with folding.
//! Calling wins `P + B` against a bluff and loses `B` against the best hand,
//! so the caller is indifferent when bluffs and value bets are in the ratio
//! `B : (P + B)`. With the worst hand, the bettor compares bluffing with
//! checking. Checking loses the half pot. Bluffing wins the half pot when
//! the caller folds and loses the half pot plus the bet when the caller
//! calls, so the bettor is indifferent when the caller calls with probability
//! `P / (P + B)`. The value follows from always betting the best hand, which
//! wins `P / 2 + B * P / (P + B)` on average, and from the worst hand, which
//! loses `P / 2` whatever it does.

use reisko_cfr::games::HalfStreet;
use reisko_cfr::{CfrError, Discount, GameTree, Limits, Solver, Strategy};

/// The closed form: the bluffing frequency, the calling frequency and the
/// value for the bettor.
fn closed_form(game: &HalfStreet) -> (f64, f64, f64) {
    let (pot, bet, nuts) = (game.pot(), game.bet(), game.nuts_probability());
    let bluff = nuts / (1.0 - nuts) * bet / (pot + bet);
    let call = pot / (pot + bet);
    let value = (2.0 * nuts - 1.0) * pot / 2.0 + nuts * pot * bet / (pot + bet);
    (bluff, call, value)
}

/// The probability of the second action at an information set.
fn second_action(strategy: &Strategy, info_set: &str) -> f64 {
    strategy
        .get(info_set)
        .and_then(|probabilities| probabilities.get(1).copied())
        .unwrap_or(f64::NAN)
}

fn games() -> Vec<HalfStreet> {
    let mut games = Vec::new();
    for pot in [1.0, 6.5] {
        for bet_in_pots in [0.25, 0.5, 1.0, 2.0] {
            for nuts in [0.5, 1.0 / 3.0, 0.2] {
                games.push(HalfStreet::new(pot, bet_in_pots * pot, nuts));
            }
        }
    }
    games
}

#[test]
fn the_closed_form_by_hand_for_a_pot_sized_bet() {
    // P = 1, B = 1, q = 1/2: bluff 1 * 1 / 2 = 1/2, call 1 / 2, and value
    // 0 + 1/2 * 1 * 1 / 2 = 1/4.
    let (bluff, call, value) = closed_form(&HalfStreet::new(1.0, 1.0, 0.5));
    assert!((bluff - 0.5).abs() < 1e-12);
    assert!((call - 0.5).abs() < 1e-12);
    assert!((value - 0.25).abs() < 1e-12);
}

#[test]
fn the_solver_matches_the_closed_form() {
    for game in games() {
        let (bluff, call, value) = closed_form(&game);
        let tree = GameTree::build(&game, Limits::new()).unwrap();
        let mut solver = Solver::new(tree, Discount::dcfr());
        solver.run(5_000);
        let strategy = solver.average_strategy();
        let tolerance = 5e-3;
        assert!(solver.exploitability() < 1e-3 * game.pot(), "{game:?}");
        assert!(
            second_action(&strategy, "nuts") > 1.0 - tolerance,
            "{game:?}"
        );
        assert!(
            (second_action(&strategy, "air") - bluff).abs() < tolerance,
            "{game:?}: bluff {} but expected {bluff}",
            second_action(&strategy, "air")
        );
        assert!(
            (second_action(&strategy, "bet") - call).abs() < tolerance,
            "{game:?}: call {} but expected {call}",
            second_action(&strategy, "bet")
        );
        assert!(
            (solver.value() - value).abs() < tolerance * game.pot(),
            "{game:?}: value {} but expected {value}",
            solver.value()
        );
    }
}

#[test]
fn the_closed_form_is_an_equilibrium() {
    for game in games() {
        let (bluff, call, value) = closed_form(&game);
        let tree = GameTree::build(&game, Limits::new()).unwrap();
        let mut strategy = tree.uniform_strategy();
        strategy.set("nuts", &[0.0, 1.0]).unwrap();
        strategy.set("air", &[1.0 - bluff, bluff]).unwrap();
        strategy.set("bet", &[1.0 - call, call]).unwrap();
        assert!(
            tree.exploitability(&strategy).unwrap().abs() < 1e-12,
            "{game:?}"
        );
        assert!(
            (tree.value(&strategy).unwrap() - value).abs() < 1e-12,
            "{game:?}"
        );
    }
}

#[test]
fn invalid_parameters_are_rejected_when_the_tree_is_built() {
    let build = |game: HalfStreet| GameTree::build(&game, Limits::new()).map(|_| ());
    assert_eq!(build(HalfStreet::new(1.0, 1.0, 0.5)), Ok(()));
    assert_eq!(
        build(HalfStreet::new(1.0, 1.0, 1.5)),
        Err(CfrError::InvalidChance)
    );
    assert_eq!(
        build(HalfStreet::new(1.0, 1.0, f64::NAN)),
        Err(CfrError::InvalidChance)
    );
    assert_eq!(
        build(HalfStreet::new(f64::INFINITY, 1.0, 0.5)),
        Err(CfrError::InvalidUtility)
    );
    assert_eq!(
        build(HalfStreet::new(1.0, f64::NAN, 0.5)),
        Err(CfrError::InvalidUtility)
    );
}
