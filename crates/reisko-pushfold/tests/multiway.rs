//! Fixture tests for the push/fold solver for several players: the match
//! with the heads-up solver, limit cases, side pots, sampling and tournament
//! values.

use std::error::Error;

use reisko_pushfold::{
    HeadsUpGame, HeadsUpStrategy, MultiwayGame, MultiwayOptions, MultiwaySolution,
    MultiwayStrategy, SolveOptions, StackValue, preflop_equity,
};
use reisko_ranges::HandClass;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// The number of two-card hands.
const HANDS: f64 = 1_326.0;

/// Returns a chip game with blinds of 0.5 and 1 and no ante.
fn chips(stacks: &[f64]) -> TestResult<MultiwayGame> {
    Ok(MultiwayGame::new(stacks, 0.5, 1.0, 0.0, StackValue::Chips)?)
}

/// Returns the share of all hands with which a seat takes the aggressive
/// action at one decision.
fn share(strategy: &MultiwayStrategy, seat: usize, all_in: &[usize]) -> TestResult<f64> {
    let range = strategy.range(seat, all_in).ok_or("no such decision")?;
    Ok(range.total_weight() / HANDS)
}

/// Returns the strategies of two decisions as a strategy of the heads-up
/// game: the all-in of `first` and the call of `second`.
fn as_heads_up(
    strategy: &MultiwayStrategy,
    first: (usize, &[usize]),
    second: (usize, &[usize]),
) -> TestResult<HeadsUpStrategy> {
    let all_in = strategy
        .frequencies(first.0, first.1)
        .ok_or("no such decision")?;
    let call = strategy
        .frequencies(second.0, second.1)
        .ok_or("no such decision")?;
    Ok(HeadsUpStrategy::new(all_in, call)?)
}

fn assert_close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

/// Asserts what holds for every solution: frequencies are frequencies, the
/// gains are not negative, and in chips the values sum to the chips in play.
fn assert_consistent(game: &MultiwayGame, solution: &MultiwaySolution) {
    let evaluation = solution.evaluation();
    let seats = game.seats();
    assert_eq!(evaluation.values().len(), seats);
    assert_eq!(evaluation.best_response_gains().len(), seats);
    assert_eq!(evaluation.standard_errors().len(), seats);
    for seat in 0..seats {
        let gain = evaluation.best_response_gains()[seat];
        assert!(gain >= 0.0 && gain <= evaluation.largest_gain(), "{gain}");
        assert!(evaluation.values()[seat].is_finite());
        assert!(evaluation.best_response_values()[seat] >= evaluation.values()[seat]);
        let error = evaluation.standard_errors()[seat];
        assert!(error.is_finite() && error > 0.0, "{error}");
    }
    if *game.stack_value() == StackValue::Chips {
        let total: f64 = game.stacks().iter().sum();
        assert_close(evaluation.values().iter().sum(), total, 1e-9 * total);
    }
}

#[test]
fn a_game_of_two_seats_matches_the_heads_up_solver() -> TestResult {
    // The same game for both solvers: 10 big blinds each. The general
    // solver sees 100,000 sampled deals in place of the exact probabilities
    // of the class pairs, and it uses the same equity table.
    let game = chips(&[10.0, 10.0])?;
    let options = MultiwayOptions::new().with_deals(100_000).with_target(1e-3);
    let solution = game.solve(&options);
    assert!(solution.converged());
    assert_consistent(&game, &solution);

    let heads_up = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, StackValue::Chips)?;
    let exact = heads_up.solve(&SolveOptions::new());

    // The values of the sampled game are within four standard errors of the
    // values of the exact game.
    let evaluation = solution.evaluation();
    for seat in 0..2 {
        let error = evaluation.standard_errors()[seat];
        assert!(error < 0.01, "{error}");
        let difference = evaluation.values()[seat] - exact.evaluation().values()[seat];
        assert!(
            difference.abs() < 4.0 * error,
            "{difference} with error {error}"
        );
    }

    // In the exact game, neither player can gain more than one percent of
    // the blinds against the strategy from the sample.
    let strategy = as_heads_up(solution.strategy(), (0, &[]), (1, &[0]))?;
    let in_exact_game = heads_up.evaluate(&strategy);
    for gain in in_exact_game.best_response_gains() {
        assert!(gain < 0.01 * heads_up.pot_value(), "{gain}");
    }
    Ok(())
}

#[test]
fn the_blinds_play_close_to_heads_up_after_the_first_seat_folds() -> TestResult {
    // Three seats with 10 big blinds each and no ante. After the first seat
    // folds, the two blinds play the heads-up game for the same pot.
    //
    // The match is not exact. The hands of the blinds are a little stronger
    // than in a deal for two, because the first seat folds its weak hands
    // and those cards are gone. And the sample is finite. The strategies of
    // the blinds are therefore checked inside the exact heads-up game:
    // neither player can gain more than two percent of the blinds against
    // them, and the shares of hands are within 0.05 of the heads-up
    // solution.
    let game = chips(&[10.0; 3])?;
    let solution = game.solve(&MultiwayOptions::new());
    assert!(solution.converged());
    assert_consistent(&game, &solution);

    let heads_up = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, StackValue::Chips)?;
    let strategy = as_heads_up(solution.strategy(), (1, &[]), (2, &[1]))?;
    for gain in heads_up.evaluate(&strategy).best_response_gains() {
        assert!(gain < 0.02 * heads_up.pot_value(), "{gain}");
    }

    let exact = heads_up.solve(&SolveOptions::new());
    let all_in = exact.strategy().all_in_range().total_weight() / HANDS;
    let call = exact.strategy().call_range().total_weight() / HANDS;
    assert_close(share(solution.strategy(), 1, &[])?, all_in, 0.05);
    assert_close(share(solution.strategy(), 2, &[1])?, call, 0.05);
    Ok(())
}

#[test]
fn the_same_seed_gives_the_same_solution() -> TestResult {
    let game = MultiwayGame::new(&[12.0, 7.0, 20.0, 9.0], 0.5, 1.0, 0.125, StackValue::Chips)?;
    let options = MultiwayOptions::new()
        .with_deals(3_000)
        .with_seed(5)
        .with_max_iterations(30);
    let solution = game.solve(&options);
    assert_eq!(game.solve(&options), solution);
    assert_eq!(
        game.evaluate(solution.strategy(), &options)?,
        *solution.evaluation()
    );

    // Another seed is another sample and another solution.
    let other = game.solve(&options.with_seed(6));
    assert_ne!(other.strategy(), solution.strategy());
    assert_ne!(other.evaluation().values(), solution.evaluation().values());
    Ok(())
}

#[test]
fn the_solver_stops_at_its_target_or_at_the_limit() -> TestResult {
    let game = chips(&[10.0; 3])?;
    let options = MultiwayOptions::new().with_deals(20_000);

    // The default target is one percent of the blinds.
    let solution = game.solve(&options);
    assert!(solution.converged());
    assert!(solution.evaluation().largest_gain() <= 0.01 * game.pot_value());
    assert_close(game.pot_value(), 1.5, 1e-12);
    assert_eq!(solution.iterations() % 10, 0);
    assert!(solution.iterations() <= options.max_iterations());

    // Without iterations every class takes each action half of the time.
    let start = game.solve(&options.with_max_iterations(0));
    assert_eq!(start.iterations(), 0);
    assert!(!start.converged());
    assert_eq!(start.strategy(), &MultiwayStrategy::constant(3, 0.5)?);

    // A target of zero is not reached, and the limit need not be a multiple
    // of the check interval.
    let limited = game.solve(&options.with_target(0.0).with_max_iterations(15));
    assert_eq!(limited.iterations(), 15);
    assert!(!limited.converged());
    let rough = limited.evaluation().largest_gain();
    assert!(rough > 0.0 && rough < start.evaluation().largest_gain());
    Ok(())
}

#[test]
fn aces_move_all_in_and_call_one_all_in() -> TestResult {
    // Aces have at least half of the equity against every class, so
    // against one opponent they do not lose chips on average, and a fold
    // gives up the blinds or wins nothing.
    let aces: HandClass = "AA".parse()?;
    for opponent in HandClass::all() {
        assert!(preflop_equity(aces, opponent) >= 0.5, "{opponent}");
    }

    let solution = chips(&[10.0; 3])?.solve(&MultiwayOptions::new());
    let strategy = solution.strategy();
    // The first seat and the small blind open, and the big blind calls
    // either of them.
    for (seat, all_in) in [(0, vec![]), (1, vec![]), (2, vec![0]), (2, vec![1])] {
        let frequency = strategy.frequency(seat, &all_in, aces);
        assert!(
            frequency > Some(0.99),
            "seat {seat} after {all_in:?}: {frequency:?}"
        );
    }
    Ok(())
}

#[test]
fn ranges_tighten_with_deeper_stacks_and_with_more_seats_to_act() -> TestResult {
    // A deeper stack risks more for the same blinds, so the first seat
    // moves all-in with fewer hands.
    let mut solutions = Vec::new();
    for depth in [5.0, 10.0, 20.0] {
        let solution = chips(&[depth; 3])?.solve(&MultiwayOptions::new());
        assert!(solution.converged(), "{depth}");
        solutions.push(solution);
    }
    let mut previous = 1.0;
    for solution in &solutions {
        let open = share(solution.strategy(), 0, &[])?;
        assert!(open < previous - 0.03, "{open} after {previous}");
        previous = open;
    }

    // At 10 big blinds: the first seat has two players behind it and the
    // small blind only one, so the small blind opens with more hands after
    // a fold. A call needs a better hand than an all-in that can win
    // without a showdown.
    let strategy = solutions[1].strategy();
    assert!(share(strategy, 1, &[])? > share(strategy, 0, &[])? + 0.1);
    assert!(share(strategy, 1, &[0])? < share(strategy, 0, &[])? - 0.05);
    assert!(share(strategy, 2, &[1])? < share(strategy, 1, &[])? - 0.05);
    Ok(())
}

#[test]
fn an_ante_widens_the_opening_range() -> TestResult {
    // An ante adds chips to the pot that a fold gives up.
    let options = MultiwayOptions::new();
    let without = chips(&[10.0; 3])?.solve(&options);
    let game = MultiwayGame::new(&[10.0; 3], 0.5, 1.0, 0.25, StackValue::Chips)?;
    let with = game.solve(&options);
    assert_consistent(&game, &with);
    assert_close(game.pot_value(), 2.25, 1e-12);
    assert!(share(with.strategy(), 0, &[])? > share(without.strategy(), 0, &[])? + 0.03);
    Ok(())
}

#[test]
fn unequal_stacks_are_settled_with_side_pots() -> TestResult {
    // Stacks of 5, 10 and 20, and every seat is all-in in every deal.
    //
    // Main pot: 3 * 5 = 15. All three seats have the same chance to win it,
    // because the cards do not know the seats: 5 each on average.
    // Side pot: 2 * 5 = 10 between the two larger stacks: 5 each on average.
    // The last 10 of the largest stack are not called and go back.
    // So every seat keeps its stack on average: 5, 10 and 20.
    let game = chips(&[5.0, 10.0, 20.0])?;
    let everyone = MultiwayStrategy::constant(3, 1.0)?;
    let options = MultiwayOptions::new().with_deals(60_000).with_seed(3);
    let evaluation = game.evaluate(&everyone, &options)?;
    for (seat, stack) in [5.0, 10.0, 20.0].into_iter().enumerate() {
        let error = evaluation.standard_errors()[seat];
        assert!(error > 0.0 && error < 0.06, "{error}");
        assert_close(evaluation.values()[seat], stack, 4.0 * error);
    }
    // No seat can ever have more than the chips that the others could call.
    assert_close(evaluation.values().iter().sum(), 35.0, 1e-9);

    // The smallest stack can at most triple up, so its value with a best
    // response stays below 15.
    assert!(evaluation.best_response_values()[0] < 15.0);
    Ok(())
}

#[test]
fn a_game_with_unequal_stacks_and_an_ante_is_solved() -> TestResult {
    let game = MultiwayGame::new(&[25.0, 6.0, 12.0], 0.5, 1.0, 0.1, StackValue::Chips)?;
    let solution = game.solve(&MultiwayOptions::new());
    assert!(solution.converged());
    assert_consistent(&game, &solution);
    assert_close(game.pot_value(), 1.8, 1e-12);

    // No seat can lose more than its stack or win more than the others
    // have.
    let values = solution.evaluation().values();
    assert!(values[0] > 24.0 && values[0] < 27.0, "{values:?}");
    assert!(values[1] > 5.0 && values[1] < 7.0, "{values:?}");
    assert!(values[2] > 11.0 && values[2] < 13.0, "{values:?}");
    Ok(())
}

#[test]
fn a_solution_holds_up_on_other_deals() -> TestResult {
    // The strategy is fitted to 50,000 deals. On 200,000 other deals each
    // value is within five standard errors, counted for both samples, and
    // no seat can gain more than four percent of the blinds. The gains on
    // the solver's own deals are smaller, because the strategy has seen
    // those deals.
    let game = chips(&[10.0; 3])?;
    let options = MultiwayOptions::new();
    let solution = game.solve(&options);
    let fitted = solution.evaluation();
    let fresh = game.evaluate(
        solution.strategy(),
        &options.with_seed(1).with_deals(200_000),
    )?;
    for seat in 0..3 {
        let error = fitted.standard_errors()[seat].hypot(fresh.standard_errors()[seat]);
        assert_close(fresh.values()[seat], fitted.values()[seat], 5.0 * error);
        assert!(fresh.standard_errors()[seat] < fitted.standard_errors()[seat]);
        assert!(fresh.best_response_gains()[seat] < 0.04 * game.pot_value());
    }
    assert!(fresh.largest_gain() > fitted.largest_gain());
    Ok(())
}

#[test]
fn the_default_sample_grows_with_the_seats() -> TestResult {
    // A game of four seats is solved on 100,000 deals when the options set
    // no number: the result is that of 100,000 deals and not that of the
    // 50,000 deals of three seats. An evaluation uses the same default.
    let game = chips(&[10.0; 4])?;
    let options = MultiwayOptions::new();
    let default = game.solve(&options);
    let stated = game.solve(&options.with_deals(100_000));
    let fewer = game.solve(&options.with_deals(50_000));
    assert_eq!(default.evaluation().values(), stated.evaluation().values());
    assert_eq!(default.iterations(), stated.iterations());
    assert_ne!(default.evaluation().values(), fewer.evaluation().values());
    let again = game.evaluate(default.strategy(), &options)?;
    assert_eq!(again.values(), default.evaluation().values());
    Ok(())
}

#[test]
#[ignore = "two solves of six seats take about a minute"]
fn six_seats_need_the_larger_sample_to_reach_the_target() -> TestResult {
    // With the 400,000 deals of the default, six seats reach the default
    // target within the default limit of iterations. With the 50,000 deals
    // of three seats they do not.
    let game = chips(&[10.0; 6])?;
    let options = MultiwayOptions::new();
    assert_eq!(options.deals_for(game.seats()), 400_000);
    let default = game.solve(&options);
    assert!(default.converged(), "{} iterations", default.iterations());
    let fewer = game.solve(&options.with_deals(50_000));
    assert!(!fewer.converged());
    assert_eq!(fewer.iterations(), options.max_iterations());
    Ok(())
}

#[test]
fn the_board_and_the_equity_table_agree_for_showdowns_of_two() -> TestResult {
    // The same strategy on the same deals, with showdowns of two seats
    // settled by the equity table or by the board of each deal. The values
    // agree within five standard errors of the noisier way, and the table
    // has the smaller standard error.
    let game = chips(&[10.0; 3])?;
    let options = MultiwayOptions::new();
    let solution = game.solve(&options);
    let table = solution.evaluation();
    let board = game.evaluate(solution.strategy(), &options.with_pair_table(false))?;
    for seat in 0..3 {
        let error = board.standard_errors()[seat];
        assert!(error > table.standard_errors()[seat], "seat {seat}");
        assert_close(board.values()[seat], table.values()[seat], 5.0 * error);
    }
    assert_close(board.values().iter().sum(), 30.0, 1e-9);

    // The solver also runs on boards alone.
    let boards_only = game.solve(&options.with_pair_table(false).with_deals(20_000));
    assert_consistent(&game, &boards_only);
    Ok(())
}

#[test]
fn a_winner_take_all_tournament_plays_like_chips() -> TestResult {
    // Three seats with 10, 14 and 6 big blinds, one more player with 10 who
    // is not at the table, and one prize of 80. A stack is worth 80 / 40 = 2
    // per chip. The values are the chip values times 2, and regret matching
    // does not depend on the unit of the values.
    let stacks = [10.0, 14.0, 6.0];
    let tournament = StackValue::Icm {
        other_stacks: vec![10.0],
        payouts: vec![80.0],
    };
    // A fixed number of iterations, so that both solves stop at the same
    // point.
    let options = MultiwayOptions::new()
        .with_deals(10_000)
        .with_target(-1.0)
        .with_max_iterations(40);
    let in_chips = chips(&stacks)?.solve(&options);
    let game = MultiwayGame::new(&stacks, 0.5, 1.0, 0.0, tournament)?;
    let in_prizes = game.solve(&options);
    assert_close(game.pot_value(), 3.0, 1e-12);

    for (seat, all_in) in [(0, vec![]), (1, vec![0]), (2, vec![1]), (2, vec![0, 1])] {
        let chips = in_chips
            .strategy()
            .frequencies(seat, &all_in)
            .ok_or("missing")?;
        let prizes = in_prizes
            .strategy()
            .frequencies(seat, &all_in)
            .ok_or("missing")?;
        for (chips, prizes) in chips.iter().zip(prizes) {
            assert_close(*prizes, *chips, 1e-9);
        }
    }
    for seat in 0..3 {
        let value = in_prizes.evaluation().values()[seat];
        assert_close(value, 2.0 * in_chips.evaluation().values()[seat], 1e-9);
        let error = in_prizes.evaluation().standard_errors()[seat];
        assert_close(
            error,
            2.0 * in_chips.evaluation().standard_errors()[seat],
            1e-9,
        );
    }
    Ok(())
}

#[test]
fn a_tournament_with_several_prizes_tightens_the_calls() -> TestResult {
    // Three seats with 10 big blinds each are the whole tournament. The
    // prizes are 50, 30 and 20.
    let tournament = StackValue::Icm {
        other_stacks: vec![],
        payouts: vec![50.0, 30.0, 20.0],
    };
    let game = MultiwayGame::new(&[10.0; 3], 0.5, 1.0, 0.0, tournament)?;
    let solution = game.solve(&MultiwayOptions::new());
    assert!(solution.converged());
    assert_consistent(&game, &solution);

    // Every prize is paid, so the values sum to the prize pool, and each
    // lies between the smallest and the largest prize.
    let values = solution.evaluation().values();
    assert_close(values.iter().sum(), 100.0, 1e-9);
    for value in values {
        assert!((20.0..=50.0).contains(value), "{value}");
    }

    // The loser of a showdown is out with the smallest prize, and the
    // winner does not gain as much prize equity as the loser gives up. So
    // every call needs a better hand than for chips.
    let in_chips = chips(&[10.0; 3])?.solve(&MultiwayOptions::new());
    for (seat, all_in) in [(1, [0]), (2, [0]), (2, [1])] {
        let prizes = share(solution.strategy(), seat, &all_in)?;
        let chips = share(in_chips.strategy(), seat, &all_in)?;
        assert!(prizes < chips - 0.05, "seat {seat} after {all_in:?}");
    }
    Ok(())
}

#[test]
fn six_and_nine_seats_are_solved() -> TestResult {
    // Small samples and few iterations: this checks the mechanics of the
    // larger games, not the quality of the strategies.
    let options = MultiwayOptions::new()
        .with_deals(2_000)
        .with_max_iterations(20);
    let game = MultiwayGame::new(&[10.0; 6], 0.5, 1.0, 0.1, StackValue::Chips)?;
    let solution = game.solve(&options);
    assert_consistent(&game, &solution);
    assert!(solution.iterations() <= 20);
    // The last seat has a decision after each of the 31 sets of all-ins.
    assert!(solution.strategy().frequencies(5, &[]).is_none());
    assert!(
        solution
            .strategy()
            .frequencies(5, &[0, 1, 2, 3, 4])
            .is_some()
    );
    // The first of six seats opens with fewer hands than the small blind.
    assert!(share(solution.strategy(), 0, &[])? < share(solution.strategy(), 4, &[])?);

    let stacks = [10.0, 8.0, 15.0, 12.0, 6.0, 20.0, 9.0, 11.0, 14.0];
    let game = MultiwayGame::new(&stacks, 0.5, 1.0, 0.1, StackValue::Chips)?;
    let options = options.with_deals(400).with_max_iterations(10);
    let solution = game.solve(&options);
    assert_consistent(&game, &solution);
    assert_eq!(solution.iterations(), 10);
    assert_eq!(game.solve(&options), solution);
    Ok(())
}
