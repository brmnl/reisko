//! Property tests that compare exact equity with an independent brute-force
//! enumeration.

mod common;

use common::naive;
use proptest::prelude::*;
use proptest::sample::subsequence;
use reisko_cards::Card;
use reisko_eval::{EquityOptions, PlayerEquity, WeightedHand, equity};

fn deck() -> Vec<Card> {
    Card::all().collect()
}

fn distinct_cards(count: usize) -> impl Strategy<Value = Vec<Card>> {
    subsequence(deck(), count).prop_shuffle()
}

fn single(hand: &[Card]) -> Vec<WeightedHand> {
    vec![([hand[0], hand[1]], 1.0)]
}

/// Equity of fixed hands by brute force: every completion of the board is
/// scored with the naive oracle, and split pots are shared equally.
fn brute_force(hands: &[&[Card]], board: &[Card]) -> Vec<f64> {
    let used: Vec<Card> = hands
        .iter()
        .flat_map(|hand| hand.iter())
        .chain(board)
        .copied()
        .collect();
    let stub: Vec<Card> = deck()
        .into_iter()
        .filter(|card| !used.contains(card))
        .collect();
    let missing = 5 - board.len();

    let mut shares = vec![0.0; hands.len()];
    let mut outcomes = 0.0;
    let mut score = |runout: &[Card]| {
        let keys: Vec<Vec<u8>> = hands
            .iter()
            .map(|hand| {
                let cards: Vec<Card> = hand.iter().chain(board).chain(runout).copied().collect();
                naive::best_key(&cards)
            })
            .collect();
        let best = keys.iter().max().cloned().unwrap_or_default();
        let winners = keys.iter().filter(|key| **key == best).count();
        for (share, key) in shares.iter_mut().zip(&keys) {
            if *key == best {
                *share += 1.0 / f64::from(u8::try_from(winners).unwrap_or(u8::MAX));
            }
        }
        outcomes += 1.0;
    };
    match missing {
        0 => score(&[]),
        1 => {
            for &a in &stub {
                score(&[a]);
            }
        }
        _ => {
            for (i, &a) in stub.iter().enumerate() {
                for &b in &stub[i + 1..] {
                    score(&[a, b]);
                }
            }
        }
    }
    shares.into_iter().map(|share| share / outcomes).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn heads_up_flop_equities_are_exact_and_sum_to_one(cards in distinct_cards(7)) {
        let players = [single(&cards[0..2]), single(&cards[2..4])];
        let result = equity(&players, &cards[4..7], &[], &EquityOptions::new()).unwrap();
        prop_assert!(result.is_exact());
        prop_assert_eq!(result.samples(), 990);
        let total: f64 = result.players().iter().map(PlayerEquity::equity).sum();
        prop_assert!((total - 1.0).abs() < 1e-9);
        for player in result.players() {
            prop_assert!(player.win_rate() + player.tie_rate() <= 1.0 + 1e-12);
            prop_assert!(player.equity() >= player.win_rate() - 1e-12);
            prop_assert!(player.equity() <= player.win_rate() + player.tie_rate() + 1e-12);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn heads_up_flop_equity_matches_brute_force(cards in distinct_cards(7)) {
        let players = [single(&cards[0..2]), single(&cards[2..4])];
        let result = equity(&players, &cards[4..7], &[], &EquityOptions::new()).unwrap();
        let expected = brute_force(&[&cards[0..2], &cards[2..4]], &cards[4..7]);
        for (player, expected) in result.players().iter().zip(expected) {
            prop_assert!((player.equity() - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn three_way_turn_equity_matches_brute_force(cards in distinct_cards(10)) {
        let players = [single(&cards[0..2]), single(&cards[2..4]), single(&cards[4..6])];
        let result = equity(&players, &cards[6..10], &[], &EquityOptions::new()).unwrap();
        prop_assert!(result.is_exact());
        prop_assert_eq!(result.samples(), 42);
        let expected = brute_force(&[&cards[0..2], &cards[2..4], &cards[4..6]], &cards[6..10]);
        for (player, expected) in result.players().iter().zip(expected) {
            prop_assert!((player.equity() - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn river_equity_matches_brute_force(cards in distinct_cards(13)) {
        let hands: Vec<&[Card]> = cards[..8].chunks(2).collect();
        let players: Vec<Vec<WeightedHand>> = hands.iter().map(|hand| single(hand)).collect();
        let result = equity(&players, &cards[8..13], &[], &EquityOptions::new()).unwrap();
        prop_assert_eq!(result.samples(), 1);
        let expected = brute_force(&hands, &cards[8..13]);
        for (player, expected) in result.players().iter().zip(expected) {
            prop_assert!((player.equity() - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn monte_carlo_is_reproducible_and_close_to_the_exact_value(
        cards in distinct_cards(7),
        seed: u64,
    ) {
        let players = [single(&cards[0..2]), single(&cards[2..4])];
        let exact = equity(&players, &cards[4..7], &[], &EquityOptions::new()).unwrap();
        let options = EquityOptions::new()
            .with_seed(seed)
            .with_samples(4_000)
            .with_exhaustive_limit(0);
        let sampled = equity(&players, &cards[4..7], &[], &options).unwrap();
        prop_assert!(!sampled.is_exact());
        prop_assert_eq!(sampled.seed(), Some(seed));
        prop_assert_eq!(&sampled, &equity(&players, &cards[4..7], &[], &options).unwrap());
        for (exact, sampled) in exact.players().iter().zip(sampled.players()) {
            // Six standard errors, plus a floor for equities near 0 or 1,
            // where the estimated error is itself close to 0.
            let tolerance = 6.0 * sampled.standard_error() + 0.01;
            prop_assert!((exact.equity() - sampled.equity()).abs() < tolerance);
        }
    }
}
