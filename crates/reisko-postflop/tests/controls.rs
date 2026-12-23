//! Tests of the stopping rules of a solve.

mod common;

use common::range;
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::{NodeStrategy, SolveOptions, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetSizes, BetTree, Street, TreeConfig};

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
    let options = SolveOptions::new().with_target(0.002);
    let mut single = Solver::new(river().unwrap(), Discount::dcfr());
    let expected = single.solve(&options);
    assert!(expected.converged());
    assert!(expected.iterations() > 20);

    // The caller raises the limit by 20 iterations per step and could stop
    // between the steps.
    let mut stepped = Solver::new(river().unwrap(), Discount::dcfr());
    let mut limit = 0;
    let report = loop {
        limit += 20;
        let report = stepped.solve(&options.with_max_iterations(limit));
        assert!(report.iterations() <= limit);
        if report.converged() {
            break report;
        }
        assert_eq!(report.iterations(), limit);
    };
    assert_eq!(report, expected);
    assert_eq!(strategies(&stepped), strategies(&single));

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
fn options_have_documented_defaults() {
    let options = SolveOptions::default();
    assert_eq!(options, SolveOptions::new());
    assert!((options.target() - 0.003).abs() < 1e-15);
    assert_eq!(options.max_iterations(), 1_000);
    assert_eq!(options.check_interval(), 10);
    let changed = options
        .with_target(0.005)
        .with_max_iterations(50)
        .with_check_interval(5);
    assert!((changed.target() - 0.005).abs() < 1e-15);
    assert_eq!(changed.max_iterations(), 50);
    assert_eq!(changed.check_interval(), 5);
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
        interval in 0u64..25,
        before in 0u64..15,
    ) {
        let board = Card::parse_list("Ks 7d 4c 3h 2s").unwrap();
        let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 150).with_max_raises(1));
        let Ok(subgame) = Subgame::new(&board, &first, &second, tree.unwrap()) else {
            // The ranges share all their cards.
            return Ok(());
        };
        let options = SolveOptions::new()
            .with_target(target)
            .with_max_iterations(limit)
            .with_check_interval(interval);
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
