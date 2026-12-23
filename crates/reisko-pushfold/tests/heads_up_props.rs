//! Property tests for the heads-up push/fold solver.

use proptest::collection::vec;
use proptest::prelude::*;
use reisko_pushfold::{HeadsUpGame, HeadsUpStrategy, SolveOptions, StackValue};
use reisko_ranges::HandClass;

/// A value function: chips, or a tournament with up to three other players
/// and up to five prizes.
fn stack_value() -> impl Strategy<Value = StackValue> {
    prop_oneof![
        Just(StackValue::Chips),
        (vec(0.0..60.0, 0..=3), vec(0.0..100.0, 0..=5)).prop_map(|(other_stacks, payouts)| {
            StackValue::Icm {
                other_stacks,
                payouts,
            }
        }),
    ]
}

/// A valid game: a big blind, a small blind of at most the big blind, an
/// ante, and two stacks that cover the big blind and the ante.
fn game() -> impl Strategy<Value = HeadsUpGame> {
    (
        0.1..200.0,
        0.0..=1.0,
        0.0..=1.0,
        [0.0..150.0, 0.0..150.0],
        stack_value(),
    )
        .prop_filter_map(
            "the game is invalid",
            |(big_blind, small_share, ante_share, extra, stack_value)| {
                let ante = ante_share * big_blind;
                let stacks = extra.map(|extra: f64| (1.0 + extra) * (big_blind + ante));
                let small_blind = small_share * big_blind;
                HeadsUpGame::new(stacks, small_blind, big_blind, ante, stack_value).ok()
            },
        )
}

/// A strategy with any frequencies.
fn strategy() -> impl Strategy<Value = HeadsUpStrategy> {
    (vec(0.0..=1.0, 169), vec(0.0..=1.0, 169))
        .prop_filter_map("the strategy is invalid", |(all_in, call)| {
            HeadsUpStrategy::new(&all_in, &call).ok()
        })
}

/// The allowed rounding error for sums of values of the size of the stacks.
fn tolerance(game: &HeadsUpGame) -> f64 {
    1e-9 * (game.stacks()[0] + game.stacks()[1])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn solutions_are_valid_and_reproducible(game in game(), iterations in 0u64..40) {
        let options = SolveOptions::new().with_max_iterations(iterations);
        let solution = game.solve(&options);
        prop_assert!(solution.iterations() <= iterations);

        let strategy = solution.strategy();
        prop_assert_eq!(strategy.all_in_frequencies().len(), 169);
        prop_assert_eq!(strategy.call_frequencies().len(), 169);
        for frequency in strategy.all_in_frequencies().iter().chain(strategy.call_frequencies()) {
            prop_assert!((0.0..=1.0).contains(frequency), "{frequency}");
        }

        let evaluation = solution.evaluation();
        for player in 0..2 {
            let gain = evaluation.best_response_gains()[player];
            prop_assert!(gain >= 0.0, "{gain}");
            prop_assert!(evaluation.values()[player].is_finite());
            prop_assert!(evaluation.best_response_values()[player] >= evaluation.values()[player]);
        }
        prop_assert!(evaluation.exploitability() >= 0.0);
        prop_assert_eq!(
            solution.converged(),
            evaluation.exploitability() <= options.target() * game.pot_value()
        );

        // The same game and options give the same result, bit for bit.
        prop_assert_eq!(&game.solve(&options), &solution);
    }

    #[test]
    fn any_strategy_has_consistent_values(game in game(), strategy in strategy()) {
        let evaluation = game.evaluate(&strategy);
        for player in 0..2 {
            prop_assert!(evaluation.values()[player].is_finite());
            prop_assert!(evaluation.best_response_gains()[player] >= 0.0);
        }
        prop_assert!(evaluation.exploitability() >= 0.0);
        prop_assert_eq!(game.evaluate(&strategy), evaluation);

        // In chips the final stacks sum to the chips in play.
        if *game.stack_value() == StackValue::Chips {
            let values = evaluation.values();
            let total = game.stacks()[0] + game.stacks()[1];
            prop_assert!((values[0] + values[1] - total).abs() <= tolerance(&game));
        }
    }

    #[test]
    fn a_strategy_keeps_its_frequencies(strategy in strategy()) {
        let rebuilt =
            HeadsUpStrategy::new(strategy.all_in_frequencies(), strategy.call_frequencies());
        prop_assert_eq!(rebuilt.as_ref(), Ok(&strategy));

        // Every hand of a class has the frequency of the class as its weight
        // in the ranges.
        let ranges = [strategy.all_in_range(), strategy.call_range()];
        for (index, class) in HandClass::all().into_iter().enumerate() {
            let frequencies = [strategy.all_in(class), strategy.call(class)];
            prop_assert_eq!(
                frequencies[0].to_bits(),
                strategy.all_in_frequencies()[index].to_bits()
            );
            prop_assert_eq!(
                frequencies[1].to_bits(),
                strategy.call_frequencies()[index].to_bits()
            );
            for (range, frequency) in ranges.iter().zip(frequencies) {
                let weight = range.class_weight(class);
                prop_assert!((weight - frequency).abs() <= 1e-12, "{class}: {weight}");
            }
        }
    }
}

proptest! {
    // A full solve per case, so there are only a few cases.
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn chip_games_reach_the_default_target(
        big_blind in 0.5..100.0,
        depth in 1.0..80.0,
        small_share in 0.0..=1.0,
        ante_share in 0.0..=0.5,
    ) {
        let ante = ante_share * big_blind;
        let stack = depth * (big_blind + ante);
        let small_blind = small_share * big_blind;
        let game = HeadsUpGame::new([stack, stack], small_blind, big_blind, ante, StackValue::Chips)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let solution = game.solve(&SolveOptions::new());
        prop_assert!(solution.converged(), "{} iterations", solution.iterations());
        prop_assert!(solution.evaluation().exploitability() <= 1e-6 * game.pot_value());
    }
}
