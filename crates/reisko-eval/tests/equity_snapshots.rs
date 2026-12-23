//! Snapshot tests for sampled equity.
//!
//! The same input, options and seed must give the same result in every
//! version. If one of these tests fails, the sampling algorithm or one of its
//! dependencies changed. Do not update the snapshots to make the tests pass
//! without recording the change, because stored results depend on them.

use reisko_cards::Card;
use reisko_eval::{EquityMethod, EquityOptions, WeightedHand, equity};

/// Aces against kings before the flop with 10,000 samples.
fn sampled(seed: u64) -> (f64, f64, f64) {
    let aces = Card::parse_list("AsAh").unwrap_or_default();
    let kings = Card::parse_list("KdKc").unwrap_or_default();
    let players: [Vec<WeightedHand>; 2] = [
        vec![([aces[0], aces[1]], 1.0)],
        vec![([kings[0], kings[1]], 1.0)],
    ];
    let options = EquityOptions::new().with_seed(seed);
    let Ok(result) = equity(&players, &[], &[], &options) else {
        return (f64::NAN, f64::NAN, f64::NAN);
    };
    assert_eq!(result.method(), EquityMethod::MonteCarlo);
    assert_eq!(result.samples(), 10_000);
    let player = &result.players()[0];
    (player.equity(), player.win_rate(), player.tie_rate())
}

fn assert_close(actual: (f64, f64, f64), expected: (f64, f64, f64)) {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    assert!(
        close(actual.0, expected.0) && close(actual.1, expected.1) && close(actual.2, expected.2),
        "{actual:?} is not {expected:?}"
    );
}

#[test]
fn seed_0() {
    assert_close(sampled(0), (0.808_85, 0.807_1, 0.003_5));
}

#[test]
fn seed_42() {
    assert_close(sampled(42), (0.815_9, 0.813_8, 0.004_2));
}
