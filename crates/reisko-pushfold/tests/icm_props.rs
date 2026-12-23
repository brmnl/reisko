//! Property tests for the Independent Chip Model.

mod common;

use common::naive;
use proptest::collection::{SizeRange, vec};
use proptest::num::f64::{NORMAL, POSITIVE, SUBNORMAL, ZERO};
use proptest::prelude::*;
use proptest::sample::Index;
use reisko_pushfold::{IcmError, MAX_PLAYERS, icm};

/// Stacks for the given numbers of players. A stack is sometimes 0, and at
/// least one player has chips.
fn stacks(players: impl Into<SizeRange>) -> impl Strategy<Value = Vec<f64>> {
    let stack = prop_oneof![4 => 0.01..1000.0, 1 => Just(0.0)];
    vec(stack, players).prop_filter("no chips in play", |stacks| has_chips(stacks))
}

/// Stacks of a few whole chips, so that equal stacks are common.
fn small_stacks() -> impl Strategy<Value = Vec<f64>> {
    vec((0u8..=3).prop_map(f64::from), 2..=MAX_PLAYERS)
        .prop_filter("no chips in play", |stacks| has_chips(stacks))
}

/// Payouts in any order of size: none, fewer than the players, or more.
fn payouts() -> impl Strategy<Value = Vec<f64>> {
    vec(0.0..1000.0, 0..=MAX_PLAYERS + 2)
}

/// Payouts where a better place never pays less.
fn decreasing_payouts() -> impl Strategy<Value = Vec<f64>> {
    payouts().prop_map(|mut payouts| {
        payouts.sort_by(|a, b| b.total_cmp(a));
        payouts
    })
}

/// Any finite amount that is not negative, including 0, subnormal numbers
/// and the largest `f64`.
fn amount() -> impl Strategy<Value = f64> {
    POSITIVE | NORMAL | SUBNORMAL | ZERO
}

/// A value that is not valid as a stack or a payout.
fn invalid_amount() -> impl Strategy<Value = f64> {
    prop_oneof![
        -1000.0..-0.001,
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::NEG_INFINITY),
    ]
}

fn has_chips(stacks: &[f64]) -> bool {
    stacks.iter().any(|&stack| stack > 0.0)
}

/// The payouts for the places that exist with the given number of players.
fn paid(payouts: &[f64], players: usize) -> &[f64] {
    &payouts[..payouts.len().min(players)]
}

/// The allowed rounding error for equities from the given payouts.
fn tolerance(payouts: &[f64]) -> f64 {
    1e-9 * (1.0 + payouts.iter().sum::<f64>())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn equities_sum_to_the_paid_places(
        stacks in stacks(2..=MAX_PLAYERS),
        payouts in payouts(),
    ) {
        let equities = icm(&stacks, &payouts).unwrap();
        prop_assert_eq!(equities.len(), stacks.len());
        let pool: f64 = paid(&payouts, stacks.len()).iter().sum();
        let sum: f64 = equities.iter().sum();
        prop_assert!((sum - pool).abs() <= tolerance(&payouts), "{sum} vs {pool}");
    }

    #[test]
    fn equities_match_the_listing_of_all_finishing_orders(
        stacks in stacks(2..=6),
        payouts in payouts(),
    ) {
        let equities = icm(&stacks, &payouts).unwrap();
        let expected = naive::icm(&stacks, &payouts);
        for (equity, reference) in equities.iter().zip(&expected) {
            prop_assert!(
                (equity - reference).abs() <= tolerance(&payouts),
                "{equities:?} vs {expected:?}"
            );
        }
    }

    #[test]
    fn equal_stacks_get_equal_equity(stacks in small_stacks(), payouts in payouts()) {
        let equities = icm(&stacks, &payouts).unwrap();
        for a in 0..stacks.len() {
            for b in a + 1..stacks.len() {
                if stacks[a].total_cmp(&stacks[b]).is_eq() {
                    prop_assert!(
                        (equities[a] - equities[b]).abs() <= tolerance(&payouts),
                        "{stacks:?} give {equities:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn players_with_the_same_stack_split_the_paid_places(
        players in 2..=MAX_PLAYERS,
        stack in 0.01..1000.0,
        payouts in payouts(),
    ) {
        let equities = icm(&vec![stack; players], &payouts).unwrap();
        let places = paid(&payouts, players);
        let count = f64::from(u8::try_from(players).unwrap());
        let share = places.iter().sum::<f64>() / count;
        for equity in &equities {
            prop_assert!((equity - share).abs() <= tolerance(&payouts), "{equities:?}");
        }
    }

    #[test]
    fn a_permutation_of_the_players_permutes_the_equities(
        (stacks, order) in stacks(2..=MAX_PLAYERS).prop_flat_map(|stacks| {
            let seats: Vec<usize> = (0..stacks.len()).collect();
            (Just(stacks), Just(seats).prop_shuffle())
        }),
        payouts in payouts(),
    ) {
        let equities = icm(&stacks, &payouts).unwrap();
        let permuted: Vec<f64> = order.iter().map(|&seat| stacks[seat]).collect();
        let permuted_equities = icm(&permuted, &payouts).unwrap();
        for (equity, &seat) in permuted_equities.iter().zip(&order) {
            prop_assert!(
                (equity - equities[seat]).abs() <= tolerance(&payouts),
                "{equities:?} vs {permuted_equities:?} in order {order:?}"
            );
        }
    }

    #[test]
    fn scaling_all_stacks_changes_nothing(
        stacks in stacks(2..=MAX_PLAYERS),
        payouts in payouts(),
        factor in 1e-6..1e6,
    ) {
        let equities = icm(&stacks, &payouts).unwrap();
        let scaled: Vec<f64> = stacks.iter().map(|stack| stack * factor).collect();
        let scaled_equities = icm(&scaled, &payouts).unwrap();
        for (equity, scaled_equity) in equities.iter().zip(&scaled_equities) {
            prop_assert!(
                (equity - scaled_equity).abs() <= tolerance(&payouts),
                "{equities:?} vs {scaled_equities:?}"
            );
        }
    }

    #[test]
    fn a_larger_stack_never_has_less_equity(
        stacks in stacks(2..=MAX_PLAYERS),
        payouts in decreasing_payouts(),
    ) {
        let equities = icm(&stacks, &payouts).unwrap();
        for a in 0..stacks.len() {
            for b in 0..stacks.len() {
                if stacks[a] >= stacks[b] {
                    prop_assert!(
                        equities[a] >= equities[b] - tolerance(&payouts),
                        "{stacks:?} give {equities:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn adding_chips_never_lowers_the_equity(
        stacks in stacks(2..=MAX_PLAYERS),
        payouts in decreasing_payouts(),
        player in any::<Index>(),
        added in 0.0..2000.0,
    ) {
        let player = player.index(stacks.len());
        let before = icm(&stacks, &payouts).unwrap()[player];
        let mut larger = stacks.clone();
        larger[player] += added;
        let after = icm(&larger, &payouts).unwrap()[player];
        prop_assert!(after >= before - tolerance(&payouts), "{before} then {after}");
    }

    #[test]
    fn one_payout_gives_the_share_of_chips(
        stacks in stacks(2..=MAX_PLAYERS),
        payout in 0.0..1000.0,
    ) {
        let equities = icm(&stacks, &[payout]).unwrap();
        let total: f64 = stacks.iter().sum();
        for (equity, stack) in equities.iter().zip(&stacks) {
            let expected = payout * stack / total;
            prop_assert!((equity - expected).abs() <= tolerance(&[payout]), "{equities:?}");
        }
    }

    #[test]
    fn any_valid_input_gives_bounded_and_reproducible_equities(
        stacks in vec(amount(), 2..=MAX_PLAYERS)
            .prop_filter("no chips in play", |stacks| has_chips(stacks)),
        payouts in vec(amount(), 0..=MAX_PLAYERS + 2),
    ) {
        let equities = icm(&stacks, &payouts).unwrap();
        let largest = paid(&payouts, stacks.len()).iter().copied().fold(0.0, f64::max);
        for &equity in &equities {
            prop_assert!(equity.is_finite(), "{equities:?}");
            prop_assert!((0.0..=largest).contains(&equity), "{equities:?}");
        }
        prop_assert_eq!(icm(&stacks, &payouts).unwrap(), equities);
    }

    #[test]
    fn an_invalid_stack_is_reported_with_its_index(
        stacks in stacks(2..=MAX_PLAYERS),
        payouts in payouts(),
        player in any::<Index>(),
        bad in invalid_amount(),
    ) {
        let player = player.index(stacks.len());
        let mut stacks = stacks;
        stacks[player] = bad;
        prop_assert_eq!(icm(&stacks, &payouts), Err(IcmError::InvalidStack(player)));
    }

    #[test]
    fn an_invalid_payout_is_reported_with_its_index(
        stacks in stacks(2..=MAX_PLAYERS),
        payouts in vec(0.0..1000.0, 1..=MAX_PLAYERS + 2),
        place in any::<Index>(),
        bad in invalid_amount(),
    ) {
        let place = place.index(payouts.len());
        let mut payouts = payouts;
        payouts[place] = bad;
        prop_assert_eq!(icm(&stacks, &payouts), Err(IcmError::InvalidPayout(place)));
    }

    #[test]
    fn a_wrong_number_of_players_is_reported(
        players in prop_oneof![0..2usize, MAX_PLAYERS + 1..40],
        payouts in payouts(),
    ) {
        let stacks = vec![1.0; players];
        prop_assert_eq!(icm(&stacks, &payouts), Err(IcmError::PlayerCount(players)));
    }
}
