//! Fixture tests for the heads-up push/fold solver: limit cases that can be
//! argued by hand, the payoff arithmetic, unequal stacks, antes and
//! tournament values.

use std::error::Error;

use reisko_pushfold::{
    HeadsUpGame, HeadsUpSolution, HeadsUpStrategy, SolveOptions, StackValue, hand_pairs, icm,
    preflop_equity, preflop_tie,
};
use reisko_ranges::HandClass;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// The number of two-card hands.
const HANDS: f64 = 1_326.0;

/// Returns a chip game with blinds of 0.5 and 1 and no ante.
fn chips(stacks: [f64; 2]) -> TestResult<HeadsUpGame> {
    Ok(HeadsUpGame::new(stacks, 0.5, 1.0, 0.0, StackValue::Chips)?)
}

/// Returns a strategy in which each player takes the aggressive action with
/// exactly the listed classes.
fn pure(all_in: &[&str], call: &[&str]) -> TestResult<HeadsUpStrategy> {
    let frequencies = |labels: &[&str]| -> TestResult<Vec<f64>> {
        let mut chosen = Vec::new();
        for label in labels {
            chosen.push(label.parse::<HandClass>()?);
        }
        Ok(HandClass::all()
            .into_iter()
            .map(|class| if chosen.contains(&class) { 1.0 } else { 0.0 })
            .collect())
    };
    Ok(HeadsUpStrategy::new(
        &frequencies(all_in)?,
        &frequencies(call)?,
    )?)
}

/// Returns the share of all hands that the first player moves all-in with
/// and the share that the second player calls with.
fn shares(solution: &HeadsUpSolution) -> [f64; 2] {
    let strategy = solution.strategy();
    [
        strategy.all_in_range().total_weight() / HANDS,
        strategy.call_range().total_weight() / HANDS,
    ]
}

/// Returns the equity of a class against all hands that it leaves in the
/// deck, each equally likely.
fn equity_against_any_hand(hand: HandClass) -> f64 {
    let mut equity = 0.0;
    let mut pairs = 0.0;
    for opponent in HandClass::all() {
        let weight = f64::from(hand_pairs(hand, opponent));
        equity += weight * preflop_equity(hand, opponent);
        pairs += weight;
    }
    equity / pairs
}

fn assert_close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

#[test]
fn with_one_big_blind_every_class_moves_all_in_and_every_class_calls() -> TestResult {
    // Both stacks are one big blind, so the second player is all-in by
    // posting.
    //
    // The second player ends with nothing after a fold. After a call the
    // final stack is 2 for a win and 1 for a split pot, so its mean is twice
    // the equity, which is positive against every class. Calling is better
    // with every class, whatever the first player does.
    //
    // The first player ends with 0.5 after a fold. An all-in that is called
    // by every hand ends with twice the equity against a random hand on
    // average. That is more than 0.5 when the equity is above 0.25, which
    // holds for every class.
    for class in HandClass::all() {
        assert!(equity_against_any_hand(class) > 0.25, "{class}");
    }

    let solution = chips([1.0, 1.0])?.solve(&SolveOptions::new());
    assert!(solution.converged());
    for class in HandClass::all() {
        assert!(solution.strategy().all_in(class) > 0.999, "{class}");
        assert!(solution.strategy().call(class) > 0.999, "{class}");
    }

    // Every pot is contested, and by symmetry both players have half of the
    // chips on average.
    let values = solution.evaluation().values();
    assert_close(values[0], 1.0, 1e-4);
    assert_close(values[1], 1.0, 1e-4);
    Ok(())
}

#[test]
fn aces_always_move_all_in_and_always_call() -> TestResult {
    // Aces have at least half of the equity against every class, so a
    // showdown for the effective stack does not lose chips on average.
    // Folding loses the blind and the ante. So with aces the aggressive
    // action is better against every strategy, at every stack depth.
    let aces: HandClass = "AA".parse()?;
    for opponent in HandClass::all() {
        assert!(preflop_equity(aces, opponent) >= 0.5, "{opponent}");
    }

    for (stacks, ante) in [
        ([2.0, 2.0], 0.0),
        ([10.0, 10.0], 0.0),
        ([50.0, 50.0], 0.125),
        ([200.0, 35.0], 0.0),
        ([8.0, 300.0], 0.5),
    ] {
        let game = HeadsUpGame::new(stacks, 0.5, 1.0, ante, StackValue::Chips)?;
        let solution = game.solve(&SolveOptions::new());
        assert!(solution.converged(), "{stacks:?}");
        assert!(solution.strategy().all_in(aces) > 0.999, "{stacks:?}");
        assert!(solution.strategy().call(aces) > 0.999, "{stacks:?}");
    }
    Ok(())
}

#[test]
fn ranges_tighten_as_stacks_grow() -> TestResult {
    // A deeper stack risks more to win the same blinds. The share of hands
    // that move all-in and the share that call both fall.
    let mut previous = [1.0, 1.0];
    for depth in [3.0, 5.0, 10.0, 20.0, 40.0, 100.0] {
        let solution = chips([depth, depth])?.solve(&SolveOptions::new());
        assert!(solution.converged(), "{depth}");
        let current = shares(&solution);
        assert!(current[0] < previous[0] - 0.01, "{depth}: {current:?}");
        assert!(current[1] < previous[1] - 0.01, "{depth}: {current:?}");
        previous = current;
    }
    Ok(())
}

#[test]
fn the_solver_reaches_its_target_and_reports_the_iterations() -> TestResult {
    for depth in [1.5, 4.0, 10.0, 25.0, 60.0] {
        let game = chips([depth, depth])?;
        let options = SolveOptions::new();
        let solution = game.solve(&options);
        let evaluation = solution.evaluation();

        // The default target is a millionth of the blinds: 1.5e-6 chips.
        assert!(solution.converged(), "{depth}");
        assert!(evaluation.exploitability() <= 1e-6 * game.pot_value());
        assert_close(game.pot_value(), 1.5, 1e-12);
        assert!(solution.iterations() <= options.max_iterations());
        assert_eq!(solution.iterations() % 10, 0);

        // The reported numbers are those of the reported strategy.
        assert_eq!(game.evaluate(solution.strategy()), *evaluation);

        // The chips in play are conserved.
        let values = evaluation.values();
        assert_close(values[0] + values[1], 2.0 * depth, 1e-9);
    }
    Ok(())
}

#[test]
fn the_iteration_limit_stops_the_solver() -> TestResult {
    let game = chips([10.0, 10.0])?;

    // Without iterations every class takes each action half of the time.
    let start = game.solve(&SolveOptions::new().with_max_iterations(0));
    assert_eq!(start.iterations(), 0);
    assert!(!start.converged());
    assert_eq!(start.strategy().all_in_frequencies(), [0.5; 169]);
    assert_eq!(start.strategy().call_frequencies(), [0.5; 169]);

    // A target of zero is not reached, and the limit need not be a multiple
    // of the check interval.
    let options = SolveOptions::new().with_target(0.0).with_max_iterations(25);
    let limited = game.solve(&options);
    assert_eq!(limited.iterations(), 25);
    assert!(!limited.converged());
    let rough = limited.evaluation().exploitability();
    assert!(rough > 0.0 && rough < start.evaluation().exploitability());
    Ok(())
}

#[test]
fn payoffs_follow_the_rules_for_fixed_strategies() -> TestResult {
    // Stacks 20 and 8, blinds 0.5 and 1, ante 0.25. The effective stack is
    // 8. The first player moves all-in with aces only, and the second
    // player calls with kings only.
    let game = HeadsUpGame::new([20.0, 8.0], 0.5, 1.0, 0.25, StackValue::Chips)?;
    let strategy = pure(&["AA"], &["KK"])?;
    let (aces, kings): (HandClass, HandClass) = ("AA".parse()?, "KK".parse()?);

    // The first player holds aces with 6 of the 1,326 hands: 1 / 221.
    let has_aces = 6.0 / HANDS;
    // Each of the 6 pairs of aces leaves C(50, 2) = 1,225 hands, 6 of them
    // kings.
    let is_called = 6.0 / 1_225.0;
    assert_eq!(hand_pairs(aces, kings), 36);

    // The three outcomes of aces against kings.
    let tie = preflop_tie(aces, kings);
    let win = preflop_equity(aces, kings) - tie / 2.0;
    let lose = 1.0 - win - tie;

    // Final stacks of the first player:
    //   fold:             20 - 0.5 - 0.25 = 19.25
    //   all-in and fold:  20 + 1 + 0.25   = 21.25
    //   showdown:         28 for a win, 20 for a split pot, 12 for a loss
    let showdown = win * 28.0 + tie * 20.0 + lose * 12.0;
    let first =
        (1.0 - has_aces) * 19.25 + has_aces * (is_called * showdown + (1.0 - is_called) * 21.25);

    // Final stacks of the second player:
    //   the first player folds: 8 + 0.5 + 0.25 = 8.75
    //   fold to an all-in:      8 - 1 - 0.25   = 6.75
    //   showdown:               0 for a loss, 8 for a split pot, 16 for a win
    let showdown = win * 0.0 + tie * 8.0 + lose * 16.0;
    let second =
        (1.0 - has_aces) * 8.75 + has_aces * (is_called * showdown + (1.0 - is_called) * 6.75);

    let values = game.evaluate(&strategy).values();
    assert_close(values[0], first, 1e-12);
    assert_close(values[1], second, 1e-12);
    assert_close(values[0] + values[1], 28.0, 1e-12);
    Ok(())
}

#[test]
fn best_response_gains_follow_the_rules_for_fixed_strategies() -> TestResult {
    // The same game as above. The first player moves all-in with aces only,
    // and the second player never calls.
    let game = HeadsUpGame::new([20.0, 8.0], 0.5, 1.0, 0.25, StackValue::Chips)?;
    let strategy = pure(&["AA"], &[])?;
    let evaluation = game.evaluate(&strategy);
    let has_aces = 6.0 / HANDS;

    // The first player's best response moves all-in with every hand and
    // always wins the blinds: 21.25 instead of 19.25 with every hand but
    // aces.
    let gains = evaluation.best_response_gains();
    assert_close(gains[0], (1.0 - has_aces) * 2.0, 1e-12);
    assert_close(evaluation.best_response_values()[0], 21.25, 1e-12);
    assert_close(game.pot_value(), 2.0, 1e-12);

    // The second player only ever faces aces. A call changes the stack by
    // 8 * (2 * equity - 1) on average, and a fold by -1.25. Only aces have
    // enough equity against aces to call: they need more than 0.42.
    let aces: HandClass = "AA".parse()?;
    for class in HandClass::all() {
        let needed = (1.0 - 1.25 / 8.0) / 2.0;
        assert_eq!(preflop_equity(class, aces) > needed, class == aces);
    }
    // Aces against aces have an equity of one half, so the call saves the
    // 1.25. Both players hold aces in 6 of the 1,624,350 hand pairs.
    assert_close(gains[1], 6.0 / 1_624_350.0 * 1.25, 1e-12);
    let mean = f64::midpoint(gains[0], gains[1]);
    assert_close(evaluation.exploitability(), mean, 1e-15);
    Ok(())
}

#[test]
fn only_the_effective_stack_matters_in_chips() -> TestResult {
    // The chips above the effective stack are never at risk. They add a
    // constant to one player's final stack and change no decision.
    let equal = chips([10.0, 10.0])?.solve(&SolveOptions::new());
    for (stacks, extra) in [([10.0, 25.0], [0.0, 15.0]), ([64.0, 10.0], [54.0, 0.0])] {
        let unequal = chips(stacks)?.solve(&SolveOptions::new());
        assert!(unequal.converged());
        for class in HandClass::all() {
            let all_in = unequal.strategy().all_in(class);
            let call = unequal.strategy().call(class);
            assert_close(all_in, equal.strategy().all_in(class), 1e-9);
            assert_close(call, equal.strategy().call(class), 1e-9);
        }
        for (player, extra) in extra.into_iter().enumerate() {
            let value = unequal.evaluation().values()[player];
            let expected = equal.evaluation().values()[player] + extra;
            assert_close(value, expected, 1e-9);
        }
    }
    Ok(())
}

#[test]
fn the_unit_of_the_chips_does_not_matter() -> TestResult {
    // Stacks, blinds and ante in units of 128 chips. The factor is a power
    // of two, so the arithmetic is the same and only the values scale.
    let small = HeadsUpGame::new([12.0, 9.0], 0.5, 1.0, 0.25, StackValue::Chips)?;
    let large = HeadsUpGame::new([1_536.0, 1_152.0], 64.0, 128.0, 32.0, StackValue::Chips)?;
    let (small, large) = (
        small.solve(&SolveOptions::new()),
        large.solve(&SolveOptions::new()),
    );
    assert_eq!(small.strategy(), large.strategy());
    assert_eq!(small.iterations(), large.iterations());
    for player in 0..2 {
        let scaled = small.evaluation().values()[player] * 128.0;
        assert_close(large.evaluation().values()[player], scaled, 1e-9);
    }
    Ok(())
}

#[test]
fn an_ante_widens_both_ranges() -> TestResult {
    // An ante adds chips to the pot that a fold gives up, while the
    // showdown for the effective stack stays the same.
    let mut previous = [0.0, 0.0];
    for ante in [0.0, 0.125, 0.25, 0.5] {
        let game = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, ante, StackValue::Chips)?;
        let solution = game.solve(&SolveOptions::new());
        assert!(solution.converged(), "{ante}");
        assert_close(game.pot_value(), 1.5 + 2.0 * ante, 1e-12);

        let values = solution.evaluation().values();
        assert_close(values[0] + values[1], 20.0, 1e-9);
        let current = shares(&solution);
        assert!(current[0] > previous[0] + 0.01, "{ante}: {current:?}");
        assert!(current[1] > previous[1] + 0.01, "{ante}: {current:?}");
        previous = current;
    }
    Ok(())
}

#[test]
fn a_winner_take_all_tournament_plays_like_chips() -> TestResult {
    // Three players with 10, 14 and 6 big blinds, and the third is not in
    // the hand. With one prize of 90, a stack is worth 90 / 30 = 3 per
    // chip. The values are the chip values times 3, and regret matching
    // does not depend on the unit of the values.
    let tournament = StackValue::Icm {
        other_stacks: vec![6.0],
        payouts: vec![90.0],
    };
    assert_plays_like_chips(&tournament, |chips| 3.0 * chips)
}

#[test]
fn the_last_two_players_of_a_tournament_play_like_chips() -> TestResult {
    // Two players with 24 chips in total and prizes of 65 and 35. The
    // chance to finish first is the share of the chips, so a stack is worth
    // 35 + 30 * stack / 24. That is linear in the chips, and adding a
    // constant or scaling changes no decision.
    let tournament = StackValue::Icm {
        other_stacks: vec![],
        payouts: vec![65.0, 35.0],
    };
    assert_plays_like_chips(&tournament, |chips| 35.0 + 30.0 * chips / 24.0)
}

/// Checks that a tournament whose values are a linear function of the chips
/// gives the same strategy as chips and the converted values.
fn assert_plays_like_chips(tournament: &StackValue, convert: impl Fn(f64) -> f64) -> TestResult {
    let stacks = [10.0, 14.0];
    // A fixed number of iterations, so that both solves stop at the same
    // point.
    let options = SolveOptions::new()
        .with_target(-1.0)
        .with_max_iterations(300);
    let in_chips = HeadsUpGame::new(stacks, 0.5, 1.0, 0.0, StackValue::Chips)?.solve(&options);
    let game = HeadsUpGame::new(stacks, 0.5, 1.0, 0.0, tournament.clone())?;
    let in_prizes = game.solve(&options);
    assert_close(game.pot_value(), convert(1.5) - convert(0.0), 1e-12);

    for class in HandClass::all() {
        let all_in = in_prizes.strategy().all_in(class);
        let call = in_prizes.strategy().call(class);
        assert_close(all_in, in_chips.strategy().all_in(class), 1e-9);
        assert_close(call, in_chips.strategy().call(class), 1e-9);
    }
    for player in 0..2 {
        let value = in_prizes.evaluation().values()[player];
        assert_close(value, convert(in_chips.evaluation().values()[player]), 1e-9);
    }
    Ok(())
}

#[test]
fn tournament_values_come_from_the_final_stacks() -> TestResult {
    // Three players with 10, 14 and 6 big blinds and prizes of 50, 30 and
    // 20. Without a showdown the final stacks are known.
    let payouts = [50.0, 30.0, 20.0];
    let tournament = StackValue::Icm {
        other_stacks: vec![6.0],
        payouts: payouts.to_vec(),
    };
    let game = HeadsUpGame::new([10.0, 14.0], 0.5, 1.0, 0.25, tournament)?;

    // The first player always folds and loses the small blind and the ante.
    let folds = game.evaluate(&HeadsUpStrategy::new(&[0.0; 169], &[0.0; 169])?);
    let expected = icm(&[9.25, 14.75, 6.0], &payouts)?;
    assert_close(folds.values()[0], expected[0], 1e-12);
    assert_close(folds.values()[1], expected[1], 1e-12);

    // The first player always moves all-in and the second player always
    // folds and loses the big blind and the ante.
    let steals = game.evaluate(&HeadsUpStrategy::new(&[1.0; 169], &[0.0; 169])?);
    let expected = icm(&[11.25, 12.75, 6.0], &payouts)?;
    assert_close(steals.values()[0], expected[0], 1e-12);
    assert_close(steals.values()[1], expected[1], 1e-12);

    // The value of the blinds and antes is the mean of what the two players
    // gain between these two endings.
    let pot = f64::midpoint(
        steals.values()[0] - folds.values()[0],
        folds.values()[1] - steals.values()[1],
    );
    assert_close(game.pot_value(), pot, 1e-12);
    Ok(())
}

#[test]
fn a_tournament_with_several_prizes_is_solved_and_tightens_the_calls() -> TestResult {
    // Three players with 10 big blinds each and prizes of 50, 30 and 20.
    // The third player is not in the hand.
    let tournament = StackValue::Icm {
        other_stacks: vec![10.0],
        payouts: vec![50.0, 30.0, 20.0],
    };
    let game = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, tournament)?;
    let solution = game.solve(&SolveOptions::new());
    let evaluation = solution.evaluation();
    assert!(solution.converged());

    // Each player's gain from a best response is at most the target, and a
    // best response is never worse than the strategy.
    let target = 1e-6 * game.pot_value();
    for player in 0..2 {
        let gain = evaluation.best_response_gains()[player];
        assert!((0.0..=2.0 * target).contains(&gain), "{gain}");
        let value = evaluation.values()[player];
        assert!(value.is_finite());
        assert!(evaluation.best_response_values()[player] >= value);
        // A prize equity lies between the smallest and the largest prize.
        assert!((20.0..=50.0).contains(&value), "{value}");
    }

    // The loser of a showdown is out with the smallest prize, and the
    // winner does not gain as much prize equity as the loser gives up. So
    // the second player calls with fewer hands than for chips.
    let in_chips = chips([10.0, 10.0])?.solve(&SolveOptions::new());
    assert!(shares(&solution)[1] < shares(&in_chips)[1] - 0.05);
    Ok(())
}
