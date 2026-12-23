//! Property tests for the push/fold solver for several players.

use proptest::collection::vec;
use proptest::prelude::*;
use reisko_pushfold::{MultiwayGame, MultiwayOptions, MultiwayStrategy, StackValue};

/// The parts of a game: the big blind, the small blind and the ante as
/// shares of it, and for each seat the stack as a multiple of the smallest
/// stack that is allowed.
#[derive(Debug, Clone)]
struct Setup {
    big_blind: f64,
    small_share: f64,
    ante_share: f64,
    depths: Vec<f64>,
}

impl Setup {
    fn stacks(&self) -> Vec<f64> {
        let least = self.big_blind * (1.0 + self.ante_share);
        self.depths.iter().map(|depth| depth * least).collect()
    }

    fn game(&self, stack_value: StackValue) -> Option<MultiwayGame> {
        MultiwayGame::new(
            &self.stacks(),
            self.small_share * self.big_blind,
            self.big_blind,
            self.ante_share * self.big_blind,
            stack_value,
        )
        .ok()
    }
}

/// A setup for two to five seats.
fn setup() -> impl Strategy<Value = Setup> {
    (0.1..100.0, 0.0..=1.0, 0.0..=0.5, vec(1.0..40.0, 2..=5)).prop_map(
        |(big_blind, small_share, ante_share, depths)| Setup {
            big_blind,
            small_share,
            ante_share,
            depths,
        },
    )
}

/// A value function: chips, or a tournament with up to two other players
/// and up to five prizes.
fn stack_value() -> impl Strategy<Value = StackValue> {
    prop_oneof![
        Just(StackValue::Chips),
        (vec(0.0..60.0, 0..=2), vec(0.0..100.0, 0..=5)).prop_map(|(other_stacks, payouts)| {
            StackValue::Icm {
                other_stacks,
                payouts,
            }
        }),
    ]
}

/// Options with a small sample and few iterations.
fn options() -> impl Strategy<Value = MultiwayOptions> {
    (2usize..300, any::<u64>(), any::<bool>(), 0u64..15).prop_map(
        |(deals, seed, pair_table, iterations)| {
            MultiwayOptions::new()
                .with_deals(deals)
                .with_seed(seed)
                .with_pair_table(pair_table)
                .with_max_iterations(iterations)
        },
    )
}

/// Every decision of a game: a seat and the seats that are all-in before it.
fn decisions(seats: usize) -> Vec<(usize, Vec<usize>)> {
    let mut decisions = Vec::new();
    for seat in 0..seats {
        for set in 0..1usize << seat {
            let all_in: Vec<usize> = (0..seat).filter(|other| (set >> other) & 1 == 1).collect();
            if !all_in.is_empty() || seat + 1 != seats {
                decisions.push((seat, all_in));
            }
        }
    }
    decisions
}

/// Turns an error into a failed test case.
fn fail(error: &reisko_pushfold::MultiwayError) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn solutions_are_valid_and_reproducible(
        setup in setup(),
        stack_value in stack_value(),
        options in options(),
    ) {
        let Some(game) = setup.game(stack_value) else {
            return Ok(());
        };
        let seats = game.seats();
        let solution = game.solve(&options);
        prop_assert!(solution.iterations() <= options.max_iterations());

        // Every decision has 169 frequencies, and nothing else does.
        let strategy = solution.strategy();
        prop_assert_eq!(strategy.seats(), seats);
        prop_assert_eq!(decisions(seats).len(), (1 << seats) - 2);
        for (seat, all_in) in decisions(seats) {
            let frequencies = strategy.frequencies(seat, &all_in);
            prop_assert_eq!(frequencies.map(<[f64]>::len), Some(169));
            for frequency in frequencies.unwrap_or_default() {
                prop_assert!((0.0..=1.0).contains(frequency), "{frequency}");
            }
        }
        prop_assert!(strategy.frequencies(seats - 1, &[]).is_none());
        prop_assert!(strategy.frequencies(seats, &[0]).is_none());

        let evaluation = solution.evaluation();
        for seat in 0..seats {
            let gain = evaluation.best_response_gains()[seat];
            prop_assert!(gain >= 0.0 && gain <= evaluation.largest_gain(), "{gain}");
            prop_assert!(evaluation.values()[seat].is_finite());
            prop_assert!(evaluation.best_response_values()[seat] >= evaluation.values()[seat]);
            let error = evaluation.standard_errors()[seat];
            prop_assert!(error.is_finite() && error >= 0.0, "{error}");
        }
        prop_assert_eq!(
            solution.converged(),
            evaluation.largest_gain() <= options.target() * game.pot_value()
        );

        // The same game and options give the same result, bit for bit, and
        // the reported numbers are those of the reported strategy.
        prop_assert_eq!(&game.solve(&options), &solution);
        let again = game.evaluate(strategy, &options).map_err(|error| fail(&error))?;
        prop_assert_eq!(&again, evaluation);
    }

    #[test]
    fn chips_are_conserved_for_any_strategy(
        setup in setup(),
        frequencies in vec(vec(prop_oneof![Just(0.0), Just(1.0), 0.0..=1.0], 169), 30),
        options in options(),
    ) {
        let Some(game) = setup.game(StackValue::Chips) else {
            return Ok(());
        };
        let seats = game.seats();
        let mut strategy = MultiwayStrategy::constant(seats, 0.5).map_err(|error| fail(&error))?;
        for ((seat, all_in), frequencies) in decisions(seats).into_iter().zip(&frequencies) {
            strategy.set(seat, &all_in, frequencies).map_err(|error| fail(&error))?;
        }

        let evaluation = game.evaluate(&strategy, &options).map_err(|error| fail(&error))?;
        let total: f64 = game.stacks().iter().sum();
        let after: f64 = evaluation.values().iter().sum();
        prop_assert!((after - total).abs() <= 1e-9 * total, "{after} vs {total}");
        for seat in 0..seats {
            // A seat keeps at least nothing and at most everything.
            let value = evaluation.values()[seat];
            prop_assert!(value >= -1e-9 && value <= total + 1e-9, "{value}");
            prop_assert!(evaluation.best_response_gains()[seat] >= 0.0);
        }
    }

    #[test]
    fn a_tournament_pays_out_its_prizes(
        setup in setup(),
        payouts in vec(0.0..100.0, 0..=5),
        options in options(),
    ) {
        // The seats are the whole tournament, so in every outcome the prize
        // equities sum to the prizes for as many places as there are seats.
        let tournament = StackValue::Icm { other_stacks: vec![], payouts: payouts.clone() };
        let Some(game) = setup.game(tournament) else {
            return Ok(());
        };
        let solution = game.solve(&options);
        let paid: f64 = payouts.iter().take(game.seats()).sum();
        let values: f64 = solution.evaluation().values().iter().sum();
        prop_assert!((values - paid).abs() <= 1e-9 * (1.0 + paid), "{values} vs {paid}");
    }
}
