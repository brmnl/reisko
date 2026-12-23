//! Tests that recompute entries of the preflop equity and tie tables from
//! scratch with the exact equity calculation of `reisko-eval`.
//!
//! One matchup runs with the normal tests. The others take minutes in a
//! debug build and are ignored by default. Run them with
//! `cargo test --release -p reisko-pushfold --test equity_table_exact -- --ignored`.

use std::error::Error;

use reisko_cards::Card;
use reisko_eval::{EquityOptions, WeightedHand, equity};
use reisko_pushfold::{preflop_equity, preflop_tie};
use reisko_ranges::HandClass;

/// The allowed difference between a table entry and its recomputation.
const TOLERANCE: f64 = 1e-9;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// Returns the exact equity of the first range against the second over all
/// boards, and the probability of a split pot.
fn exact(first: Vec<WeightedHand>, second: Vec<WeightedHand>) -> TestResult<[f64; 2]> {
    let options = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    let result = equity(&[first, second], &[], &[], &options)?;
    assert!(result.is_exact());
    let player = &result.players()[0];
    Ok([player.equity(), player.tie_rate()])
}

/// Asserts that the two table entries of a pair of classes match a
/// recomputed equity and tie probability.
fn assert_stored(hand: HandClass, opponent: HandClass, recomputed: [f64; 2]) {
    let stored = [preflop_equity(hand, opponent), preflop_tie(hand, opponent)];
    for (stored, recomputed) in stored.into_iter().zip(recomputed) {
        assert!(
            (stored - recomputed).abs() <= TOLERANCE,
            "{hand} against {opponent}: table {stored}, recomputed {recomputed}"
        );
    }
}

/// Returns the exact equity of one hand against another and the probability
/// of a split pot.
fn hand_against_hand(hand: &str, opponent: &str) -> TestResult<[f64; 2]> {
    let hand = Card::parse_list(hand)?;
    let opponent = Card::parse_list(opponent)?;
    exact(
        vec![([hand[0], hand[1]], 1.0)],
        vec![([opponent[0], opponent[1]], 1.0)],
    )
}

/// Recomputes a table entry: every hand of one class against every hand of
/// the other. The equity calculation leaves out the hand pairs that share a
/// card and weights the others equally.
fn assert_matches_recomputation(hand: &str, opponent: &str) -> TestResult {
    let hand: HandClass = hand.parse()?;
    let opponent: HandClass = opponent.parse()?;
    let range = |class: HandClass| -> Vec<WeightedHand> {
        class
            .combos()
            .into_iter()
            .map(|combo| (combo, 1.0))
            .collect()
    };
    assert_stored(hand, opponent, exact(range(hand), range(opponent))?);
    Ok(())
}

#[test]
fn suited_against_suited_matches_its_representative_hands() -> TestResult {
    // Ace-king suited against queen-jack suited has 4 * 4 = 16 hand pairs,
    // and none shares a card. A suit permutation maps a hand pair to another
    // one with the same equity, so two hand pairs represent all 16:
    //
    // - both hands in the same suit: 4 hand pairs, one per suit.
    // - the hands in different suits: 4 * 3 = 12 hand pairs.
    //
    // Each table entry is the mean over the 16 hand pairs. The two
    // enumerations run side by side to keep the test short.
    let (same_suit, different_suits) = std::thread::scope(|scope| {
        let worker =
            scope.spawn(|| hand_against_hand("As Ks", "Qh Jh").map_err(|error| error.to_string()));
        (hand_against_hand("As Ks", "Qs Js"), worker.join())
    });
    let same_suit = same_suit?;
    let different_suits = different_suits.map_err(|_| "the worker thread panicked")??;
    let mean = |entry: usize| (4.0 * same_suit[entry] + 12.0 * different_suits[entry]) / 16.0;
    assert_stored("AKs".parse()?, "QJs".parse()?, [mean(0), mean(1)]);

    // Sharing the suit takes flushes away from the queen-jack.
    assert!(same_suit[0] > different_suits[0]);
    Ok(())
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn pair_against_pair_matches_recomputation() -> TestResult {
    assert_matches_recomputation("AA", "KK")
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn suited_against_offsuit_with_a_shared_rank_matches_recomputation() -> TestResult {
    assert_matches_recomputation("AKs", "AQo")
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn pair_against_suited_matches_recomputation() -> TestResult {
    assert_matches_recomputation("QQ", "AKs")
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn suited_against_a_lower_pair_matches_recomputation() -> TestResult {
    assert_matches_recomputation("JTs", "22")
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn offsuit_against_offsuit_matches_recomputation() -> TestResult {
    assert_matches_recomputation("KQo", "JTo")
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn offsuit_against_the_same_ranks_suited_matches_recomputation() -> TestResult {
    assert_matches_recomputation("AKo", "AKs")
}

#[test]
#[ignore = "slow in a debug build, run in release mode"]
fn a_class_against_itself_matches_recomputation() -> TestResult {
    assert_matches_recomputation("72o", "72o")
}
