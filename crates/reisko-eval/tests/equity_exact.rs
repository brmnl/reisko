//! Exact preflop equity over every board.

use reisko_cards::Card;
use reisko_eval::{EquityOptions, WeightedHand, equity};

fn single(cards: &[Card]) -> Vec<WeightedHand> {
    vec![([cards[0], cards[1]], 1.0)]
}

/// The exact preflop equity of a pair of aces against a pair of kings over
/// all 1,712,304 boards. This is the reference value of the Monte Carlo test.
#[test]
fn exact_preflop_equity_of_aces_against_kings() {
    let aces = Card::parse_list("AsAh").unwrap();
    let kings = Card::parse_list("KdKc").unwrap();
    let players = [single(&aces), single(&kings)];
    let options = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    let result = equity(&players, &[], &[], &options).unwrap();
    assert!(result.is_exact());
    assert_eq!(result.samples(), 1_712_304);
    let aces = result.players()[0].equity();
    let kings = result.players()[1].equity();
    assert!((aces - 0.812_55).abs() < 5e-6, "{aces}");
    assert!((aces + kings - 1.0).abs() < 1e-9);
}
