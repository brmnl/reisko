//! Tests of the stopping rules of a solve.

mod common;

use common::range;
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::{LiveKey, NodeStrategy, SolveOptions, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{Action, BetSizes, BetTree, Position, Street, TreeConfig};

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

/// A river subgame with a few hand classes on each side.
fn river() -> Result<Subgame, Box<dyn std::error::Error>> {
    Ok(Subgame::new(
        &Card::parse_list("Ks 7d 4c 3h 2s")?,
        &notation("KK, AQs, QJs, 98s, 65s"),
        &notation("AKo, 77, KQs, T9s"),
        BetTree::build(&TreeConfig::new(Street::River, 100, 200).with_max_raises(1))?,
    )?)
}

/// A turn subgame, which the solver splits into branches.
fn turn() -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::Turn, 100, 300)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0);
    Ok(Subgame::new(
        &Card::parse_list("Ks 7d 4c 3h")?,
        &range(&[
            ("Kc Kd", 1.0),
            ("6h 5h", 1.0),
            ("Ah Qh", 0.5),
            ("Td 9d", 1.0),
        ]),
        &range(&[
            ("Ad Kh", 1.0),
            ("7h 7c", 0.5),
            ("Qh Jh", 1.0),
            ("9c 8c", 1.0),
        ]),
        BetTree::build(&config)?,
    )?)
}

/// Returns the strategy of every decision node on the starting street.
fn strategies(solver: &Solver) -> Vec<Option<NodeStrategy>> {
    (0..solver.subgame().tree().len())
        .map(|node| solver.strategy(node))
        .collect()
}

#[test]
fn a_solve_stops_at_the_target() {
    let options = SolveOptions::new();
    let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
    let report = solver.solve(&options);

    assert!(report.converged());
    assert!(report.exploitability_share() <= 0.003);
    assert_eq!(report.iterations(), solver.iterations());
    assert!(report.iterations() < options.max_iterations());
    // The solve stopped at a check, and the check before it was above the
    // target.
    assert!(report.iterations() >= 10);
    assert_eq!(report.iterations() % 10, 0);
    let mut earlier = Solver::new(river().unwrap(), Discount::dcfr());
    earlier.run(report.iterations() - 10);
    assert!(earlier.exploitability_share() > 0.003);

    // The report states what the solver holds.
    assert_eq!(report.values(), solver.values());
    assert_eq!(report.gains(), solver.gains());
    assert!((report.exploitability() - solver.exploitability()).abs() < 1e-12);
    assert!((report.exploitability_share() - solver.exploitability_share()).abs() < 1e-12);

    // A second call finds the target reached and runs nothing.
    let again = solver.solve(&options);
    assert_eq!(again, report);
}

#[test]
fn a_solve_stops_at_the_iteration_limit() {
    // A target of zero is not reached in this game.
    let options = SolveOptions::new().with_target(0.0);
    for (limit, interval) in [(30, 10), (25, 10), (7, 0), (0, 10), (12, 1_000)] {
        let options = options
            .with_max_iterations(limit)
            .with_check_interval(interval);
        let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
        let report = solver.solve(&options);
        assert!(!report.converged());
        assert_eq!(report.iterations(), limit);
        assert_eq!(solver.iterations(), limit);
        assert!(report.exploitability() > 0.0);
        assert!((report.exploitability() - solver.exploitability()).abs() < 1e-12);

        // The checks do not change the solve.
        let mut plain = Solver::new(river().unwrap(), Discount::dcfr());
        plain.run(limit);
        assert_eq!(strategies(&solver), strategies(&plain));
    }
}

#[test]
fn a_looser_target_stops_earlier() {
    let solve = |target: f64| {
        let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
        solver.solve(&SolveOptions::new().with_target(target))
    };
    let loose = solve(0.05);
    let tight = solve(0.001);
    assert!(loose.converged() && tight.converged());
    assert!(loose.iterations() < tight.iterations());
    assert!(loose.exploitability_share() <= 0.05);
    assert!(tight.exploitability_share() <= 0.001);
    // A target that cannot be reached runs to the limit.
    let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
    let report = solver.solve(
        &SolveOptions::new()
            .with_target(-1.0)
            .with_max_iterations(20),
    );
    assert!(!report.converged());
    assert_eq!(report.iterations(), 20);
}

#[test]
fn a_solve_in_steps_equals_a_single_solve() {
    // A fixed interval: the steps check where the single call checks.
    let options = SolveOptions::new()
        .with_target(0.002)
        .with_check_interval(10);
    let mut single = Solver::new(river().unwrap(), Discount::dcfr());
    let expected = single.solve(&options);
    assert!(expected.converged());
    assert!(expected.iterations() > 20);

    // The caller raises the limit by 20 iterations per step and could stop
    // between the steps.
    let in_steps = |options: SolveOptions, step: u64| {
        let mut stepped = Solver::new(river().unwrap(), Discount::dcfr());
        let mut limit = 0;
        loop {
            limit += step;
            let report = stepped.solve(&options.with_max_iterations(limit));
            assert!(report.iterations() <= limit);
            if report.converged() {
                break (report, stepped);
            }
            assert_eq!(report.iterations(), limit);
        }
    };
    let (report, stepped) = in_steps(options, 20);
    assert_eq!(report, expected);
    assert_eq!(strategies(&stepped), strategies(&single));

    // Predicted checks: the steps check where the single call checks and
    // at every limit. They end where the single call ends, or at an
    // earlier limit at which the target is reached already.
    let predicted = options.with_predicted_checks();
    let mut alone = Solver::new(river().unwrap(), Discount::dcfr());
    let whole = alone.solve(&predicted);
    assert!(whole.converged());
    for step in [20, 30, 70] {
        let (report, stepped) = in_steps(predicted, step);
        assert!(report.iterations() <= whole.iterations(), "{step}");
        if report.iterations() == whole.iterations() {
            assert_eq!(report, whole);
            assert_eq!(strategies(&stepped), strategies(&alone));
        } else {
            // An earlier end is a limit.
            assert_eq!(report.iterations() % step, 0);
        }
    }
    // A limit behind the end of the single call changes nothing.
    let mut limited = Solver::new(river().unwrap(), Discount::dcfr());
    let limit = whole.iterations() + 5;
    assert_eq!(limited.solve(&predicted.with_max_iterations(limit)), whole);

    // Iterations that were run before count toward the limit.
    let mut resumed = Solver::new(river().unwrap(), Discount::dcfr());
    resumed.run(20);
    assert_eq!(resumed.solve(&options), expected);
    let mut limited = Solver::new(river().unwrap(), Discount::dcfr());
    limited.run(20);
    let report = limited.solve(&options.with_target(0.0).with_max_iterations(15));
    assert_eq!(report.iterations(), 20);
    assert!(!report.converged());
}

#[test]
fn a_prediction_ends_where_a_check_every_ten_iterations_ends() {
    // Both schedules run the same iterations, so a solve that ends at the
    // same iteration gives the same report. Targets from 1 percent of the
    // pot to 0.002 percent.
    let solve = |options: SolveOptions| {
        let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
        solver.solve(&options.with_max_iterations(3_000))
    };
    for target in [0.01, 0.005, 0.003, 0.001, 0.000_2, 0.000_02] {
        let options = SolveOptions::new().with_target(target);
        let predicted = solve(options);
        assert!(predicted.converged(), "{target}");
        assert_eq!(
            predicted,
            solve(options.with_check_interval(10)),
            "{target}"
        );
    }
    // The one solve of this game that ends later, to 0.001 percent of the
    // pot. For hundreds of iterations its exploitability wobbles between
    // one and two and a half times this target. A check every ten
    // iterations catches the first dip below the target, at 1,060
    // iterations. Ten iterations later the exploitability is above the
    // target again. The predicted check at 870 iterations finds 2.2 times
    // the target and puts the next check at 1,090, past the dip. From there
    // the checks follow each other at ten iterations and catch the next
    // dip, at 1,160.
    let options = SolveOptions::new().with_target(0.000_01);
    let late = solve(options);
    let early = solve(options.with_check_interval(10));
    assert!(late.converged() && early.converged());
    assert_eq!((early.iterations(), late.iterations()), (1_060, 1_160));
    // It is within the bound of the schedule: less than as many iterations
    // late as the solve had run at the check before.
    assert!(late.iterations() - early.iterations() < early.iterations());
}

#[test]
fn a_solve_is_reproducible_for_every_number_of_threads() {
    let options = SolveOptions::new()
        .with_target(0.01)
        .with_max_iterations(60);
    let solve = |threads: usize| {
        let mut solver = Solver::new(turn().unwrap(), Discount::dcfr()).with_threads(threads);
        let report = solver.solve(&options);
        (report, strategies(&solver))
    };
    let expected = solve(1);
    assert!(expected.0.iterations() > 0);
    assert_eq!(solve(1), expected);
    assert_eq!(solve(2), expected);
    assert_eq!(solve(5), expected);
}

#[test]
fn the_caller_can_stop_a_solve() {
    let options = SolveOptions::new().with_target(0.0);
    let fresh = || Solver::new(river().unwrap(), Discount::dcfr());

    // A budget of 25 iterations.
    let mut solver = fresh();
    let mut asked = Vec::new();
    let report = solver.solve_until(&options, |iterations| {
        asked.push(iterations);
        iterations >= 25
    });
    assert!(report.stopped());
    assert!(!report.converged());
    assert_eq!(report.iterations(), 25);
    assert_eq!(solver.iterations(), 25);
    // The check is asked once before every iteration.
    assert_eq!(asked, (0..=25).collect::<Vec<u64>>());
    // The report states what was reached, and the solve is the same as
    // without the check.
    assert_eq!(report.values(), solver.values());
    assert!((report.exploitability() - solver.exploitability()).abs() < 1e-12);
    let mut plain = fresh();
    plain.run(25);
    assert_eq!(strategies(&solver), strategies(&plain));

    // Stopped before the first iteration, and at a check of the
    // exploitability.
    for budget in [0, 20] {
        let mut solver = fresh();
        let report = solver.solve_until(&options, |iterations| iterations >= budget);
        assert!(report.stopped());
        assert_eq!(report.iterations(), budget);
        assert!((report.exploitability() - solver.exploitability()).abs() < 1e-12);
    }

    // A time limit is a check against the caller's clock. This clock ticks
    // three times per question, and the deadline is at 40.
    let mut clock = 0;
    let mut solver = fresh();
    let report = solver.solve_until(&options, |_| {
        clock += 3;
        clock > 40
    });
    assert!(report.stopped());
    assert_eq!(report.iterations(), 13);
}

#[test]
fn a_stopping_rule_comes_before_the_caller() {
    let fresh = || Solver::new(river().unwrap(), Discount::dcfr());
    // The target is reached before the caller would stop.
    let mut solver = fresh();
    let expected = fresh().solve(&SolveOptions::new());
    let report = solver.solve_until(&SolveOptions::new(), |iterations| iterations >= 10_000);
    assert!(report.converged());
    assert!(!report.stopped());
    assert_eq!(report, expected);
    // The iteration limit is reached before the caller would stop.
    let options = SolveOptions::new().with_target(0.0).with_max_iterations(30);
    let mut solver = fresh();
    let report = solver.solve_until(&options, |iterations| iterations >= 31);
    assert!(!report.stopped());
    assert_eq!(report.iterations(), 30);
    // A check that never stops gives the plain solve.
    assert_eq!(
        fresh().solve_until(&options, |_| false),
        fresh().solve(&options)
    );
}

#[test]
fn a_stopped_solve_goes_on_to_the_same_result() {
    let options = SolveOptions::new().with_target(0.002);
    let mut single = Solver::new(river().unwrap(), Discount::dcfr());
    let expected = single.solve(&options);
    assert!(expected.converged() && !expected.stopped());
    assert!(expected.iterations() > 40);

    // Stopped between two checks of the exploitability, twice, then left to
    // finish.
    let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
    let first = solver.solve_until(&options, |iterations| iterations >= 17);
    assert!(first.stopped());
    assert_eq!(first.iterations(), 17);
    let second = solver.solve_until(&options, |iterations| iterations >= 34);
    assert!(second.stopped());
    assert_eq!(second.iterations(), 34);
    let report = solver.solve(&options);
    assert_eq!(report, expected);
    assert_eq!(strategies(&solver), strategies(&single));
}

#[test]
fn a_live_solve_has_a_stable_key() {
    let board = Card::parse_list("Ks 7d 4c 2s").unwrap();
    let line = [
        Action::Check,
        Action::Bet(75),
        Action::Raise(250),
        Action::Call,
    ];
    let options = SolveOptions::new()
        .with_target(0.005)
        .with_max_iterations(200);
    let key = LiveKey::new(
        "pack-a@1f2e",
        &board,
        &line,
        Position::OutOfPosition,
        &options,
    );
    // The text form is part of what applications store.
    assert_eq!(
        key.as_str(),
        "v1;pack-a@1f2e;Ks7d4c2s;check/bet 75/raise to 250/call;OOP;0.005;200;predicted"
    );
    assert_eq!(key.to_string(), key.as_str());
    // The same input gives the same key.
    assert_eq!(
        key,
        LiveKey::new(
            "pack-a@1f2e",
            &board,
            &line,
            Position::OutOfPosition,
            &options
        )
    );

    // Every part of the input changes the key.
    let other_board = Card::parse_list("Ks 7d 4c 2h").unwrap();
    let reordered = Card::parse_list("7d Ks 4c 2s").unwrap();
    let others = [
        LiveKey::new(
            "pack-a@9999",
            &board,
            &line,
            Position::OutOfPosition,
            &options,
        ),
        LiveKey::new(
            "pack-a@1f2e",
            &other_board,
            &line,
            Position::OutOfPosition,
            &options,
        ),
        LiveKey::new(
            "pack-a@1f2e",
            &reordered,
            &line,
            Position::OutOfPosition,
            &options,
        ),
        LiveKey::new(
            "pack-a@1f2e",
            &board,
            &line[..3],
            Position::OutOfPosition,
            &options,
        ),
        LiveKey::new("pack-a@1f2e", &board, &line, Position::InPosition, &options),
        LiveKey::new(
            "pack-a@1f2e",
            &board,
            &line,
            Position::OutOfPosition,
            &options.with_target(0.003),
        ),
        LiveKey::new(
            "pack-a@1f2e",
            &board,
            &line,
            Position::OutOfPosition,
            &options.with_max_iterations(100),
        ),
        LiveKey::new(
            "pack-a@1f2e",
            &board,
            &line,
            Position::OutOfPosition,
            &options.with_check_interval(5),
        ),
    ];
    let mut keys: std::collections::BTreeSet<&LiveKey> = others.iter().collect();
    keys.insert(&key);
    assert_eq!(keys.len(), others.len() + 1);
    // A name cannot break the form of the key.
    let odd = LiveKey::new("a;b", &[], &[], Position::InPosition, &SolveOptions::new());
    assert_eq!(odd.as_str(), "v1;a,b;;;IP;0.003;1000;predicted");
}

#[test]
fn the_key_of_a_live_solve_states_the_schedule_of_the_checks() {
    let board = Card::parse_list("Ks 7d 4c 2s").unwrap();
    let options = SolveOptions::new()
        .with_target(0.005)
        .with_max_iterations(200);
    let key = |options: &SolveOptions| {
        LiveKey::new(
            "pack-a@1f2e",
            &board,
            &[Action::Check],
            Position::InPosition,
            options,
        )
    };
    // The two schedules can end a solve at different iterations, so their
    // keys differ. A fixed interval keeps the form that it always had.
    assert_eq!(
        key(&options).as_str(),
        "v1;pack-a@1f2e;Ks7d4c2s;check;IP;0.005;200;predicted"
    );
    assert_eq!(
        key(&options.with_check_interval(10)).as_str(),
        "v1;pack-a@1f2e;Ks7d4c2s;check;IP;0.005;200;10"
    );
    assert_eq!(
        key(&options.with_check_interval(10).with_predicted_checks()),
        key(&options)
    );
}

#[test]
fn options_have_documented_defaults() {
    let options = SolveOptions::default();
    assert_eq!(options, SolveOptions::new());
    assert!((options.target() - 0.003).abs() < 1e-15);
    assert_eq!(options.max_iterations(), 1_000);
    assert!(options.predicts_checks());
    assert_eq!(options.check_interval(), 10);
    let changed = options
        .with_target(0.005)
        .with_max_iterations(50)
        .with_check_interval(5);
    assert!((changed.target() - 0.005).abs() < 1e-15);
    assert_eq!(changed.max_iterations(), 50);
    assert!(!changed.predicts_checks());
    assert_eq!(changed.check_interval(), 5);
    // Back to the predicted checks, which keep the other settings.
    let back = changed.with_predicted_checks();
    assert!(back.predicts_checks());
    assert_eq!(back.check_interval(), 10);
    assert_eq!(back, options.with_target(0.005).with_max_iterations(50));
}

fn small_range() -> impl Strategy<Value = Vec<WeightedHand>> {
    proptest::sample::subsequence(
        vec![
            "AA", "KK", "QQ", "77", "AKs", "AQo", "QJs", "98s", "65s", "A5s", "KQo", "T9o",
        ],
        1..=5,
    )
    .prop_map(|classes| notation(&classes.join(", ")))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn a_report_is_consistent_with_its_options(
        first in small_range(),
        second in small_range(),
        target in proptest::sample::select(vec![0.0, 0.001, 0.01, 0.1, 10.0]),
        limit in 0u64..60,
        interval in proptest::option::of(0u64..25),
        before in 0u64..15,
    ) {
        let board = Card::parse_list("Ks 7d 4c 3h 2s").unwrap();
        let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 150).with_max_raises(1));
        let Ok(subgame) = Subgame::new(&board, &first, &second, tree.unwrap()) else {
            // The ranges share all their cards.
            return Ok(());
        };
        // Without an interval the checks are predicted, at multiples of 10.
        let options = SolveOptions::new()
            .with_target(target)
            .with_max_iterations(limit);
        let options = interval.map_or(options, |interval| options.with_check_interval(interval));
        let interval = interval.unwrap_or(10);
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(before);
        let report = solver.solve(&options);

        prop_assert_eq!(report.iterations(), solver.iterations());
        prop_assert!(report.iterations() >= before);
        prop_assert!(report.iterations() <= limit.max(before));
        prop_assert_eq!(report.converged(), report.exploitability() <= target * 100.0);
        // A solve that did not reach its target used every iteration.
        prop_assert!(report.converged() || report.iterations() >= limit);
        // A solve that ran stopped at a check: a multiple of the interval
        // or the limit.
        if report.iterations() > before {
            let interval = interval.max(1);
            prop_assert!(
                report.iterations().is_multiple_of(interval) || report.iterations() == limit
            );
        }
        prop_assert!(report.gains()[0] >= -1e-9 && report.gains()[1] >= -1e-9);
        let values = solver.values();
        prop_assert!((0..2).all(|player| report.values()[player].to_bits() == values[player].to_bits()));
        prop_assert!((report.values()[0] + report.values()[1] - 100.0).abs() < 1e-6);
    }
}
