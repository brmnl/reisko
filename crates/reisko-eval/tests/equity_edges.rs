//! Equity for inputs at the edges: ranges of many players that rarely fit
//! together, and weights that are tiny or huge.

use reisko_cards::Card;
use reisko_eval::{EquityError, EquityOptions, PlayerEquity, WeightedHand, equity};
use reisko_ranges::HandRange;

/// Returns the hands of a range, or none if the notation is not valid.
fn range(notation: &str) -> Vec<WeightedHand> {
    notation
        .parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

#[test]
fn six_players_with_the_same_narrow_range_are_sampled() {
    // Six players with queens or better each on a board without these
    // ranks. Of the 18 to the power of 6 ways to give each a hand, 19,440
    // share no card, which is one in 1,750. Every player has a sixth of the
    // pot.
    let board = Card::parse_list("2c 3d 4h 7s 8s").unwrap();
    let players: Vec<Vec<WeightedHand>> = (0..6).map(|_| range("QQ+")).collect();
    let exact = equity(
        &players,
        &board,
        &[],
        &EquityOptions::new().with_exhaustive_limit(u64::MAX),
    )
    .unwrap();
    assert_eq!(exact.samples(), 19_440);
    for player in exact.players() {
        assert!((player.equity() - 1.0 / 6.0).abs() < 1e-12);
    }
    // Sampling with any seed finds its deals. With a limit of 10,000
    // attempts per sample, about one sample in 300 found none, and the
    // whole call failed for most seeds.
    for seed in 0..4 {
        let options = EquityOptions::new()
            .with_exhaustive_limit(0)
            .with_seed(seed)
            .with_samples(600);
        let sampled = equity(&players, &board, &[], &options).unwrap();
        assert_eq!(sampled.samples(), 600);
        let total: f64 = sampled.players().iter().map(PlayerEquity::equity).sum();
        assert!((total - 1.0).abs() < 1e-9, "{seed}");
    }
}

#[test]
fn ranges_that_cannot_be_dealt_together_are_still_an_error() {
    // Three players with aces only: there are two pairs of aces that share
    // no card, not three.
    let players: Vec<Vec<WeightedHand>> = (0..3).map(|_| range("AA")).collect();
    for limit in [0, u64::MAX] {
        let options = EquityOptions::new()
            .with_exhaustive_limit(limit)
            .with_samples(10);
        assert_eq!(
            equity(&players, &[], &[], &options),
            Err(EquityError::Incompatible),
            "{limit}"
        );
    }
}

#[test]
fn tiny_and_huge_weights_give_the_equity_of_weights_of_one() {
    let board = Card::parse_list("2c 3c 4c 9d").unwrap();
    let hand = |codes: &str, weight: f64| -> Vec<WeightedHand> {
        let cards = Card::parse_list(codes).unwrap();
        vec![([cards[0], cards[1]], weight)]
    };
    let options = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    let plain = equity(
        &[hand("AsAh", 1.0), hand("KsKh", 1.0)],
        &board,
        &[],
        &options,
    )
    .unwrap();
    // The product of the two weights is below the smallest number, or
    // above the largest one.
    for weight in [1e-300, 1e300, 3e-200, 0.3] {
        let scaled = equity(
            &[hand("AsAh", weight), hand("KsKh", weight)],
            &board,
            &[],
            &options,
        )
        .unwrap();
        for (found, expected) in scaled.players().iter().zip(plain.players()) {
            assert!(
                (found.equity() - expected.equity()).abs() < 1e-12,
                "{weight}: {}",
                found.equity()
            );
            // The reported weight is the one that was given.
            assert!((found.total_weight() / weight - 1.0).abs() < 1e-12);
        }
    }

    // Weights in one range that differ by more than the numbers can hold
    // leave the equity of the heavy hands.
    let cards = Card::parse_list("AsAh QsQh KsKh").unwrap();
    let mixed = vec![([cards[0], cards[1]], 1.0), ([cards[2], cards[3]], 1e-320)];
    let result = equity(&[mixed, hand("KsKh", 1.0)], &board, &[], &options).unwrap();
    assert!((result.players()[0].equity() - plain.players()[0].equity()).abs() < 1e-9);
}

#[test]
fn deals_that_are_rare_because_of_a_tiny_weight_are_sampled() {
    // The two heavy hands share the ace of spades. A deal needs one of the
    // light hands, so about two draws in a million fit, and a sample would
    // not find one in a million attempts for most seeds.
    let hands = |first: &str, second: &str, weight: f64| -> Vec<WeightedHand> {
        let first = Card::parse_list(first).unwrap();
        let second = Card::parse_list(second).unwrap();
        vec![
            ([first[0], first[1]], 1.0),
            ([second[0], second[1]], weight),
        ]
    };
    for weight in [1e-6, 1e-9] {
        let players = [hands("AsAh", "KsKh", weight), hands("AsAd", "QsQh", weight)];
        let exact = equity(
            &players,
            &[],
            &[],
            &EquityOptions::new().with_exhaustive_limit(u64::MAX),
        )
        .unwrap();
        for seed in 0..3 {
            let options = EquityOptions::new()
                .with_exhaustive_limit(0)
                .with_seed(seed)
                .with_samples(4_000);
            let sampled = equity(&players, &[], &[], &options).unwrap();
            assert_eq!(sampled.samples(), 4_000);
            for (found, expected) in sampled.players().iter().zip(exact.players()) {
                let allowed = 5.0 * found.standard_error() + 1e-9;
                assert!(
                    (found.equity() - expected.equity()).abs() < allowed,
                    "{weight} {seed}: {} {}",
                    found.equity(),
                    expected.equity()
                );
            }
        }
    }
}

#[test]
fn the_smallest_and_the_largest_weights_are_scaled_in_steps() {
    let board = Card::parse_list("2c 3c 4c 9d").unwrap();
    let hand = |codes: &str, weight: f64| -> Vec<WeightedHand> {
        let cards = Card::parse_list(codes).unwrap();
        vec![([cards[0], cards[1]], weight)]
    };
    let exact = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    let sampled = EquityOptions::new()
        .with_exhaustive_limit(0)
        .with_samples(2_000);
    let plain = equity(&[hand("AsAh", 1.0), hand("KsKh", 1.0)], &board, &[], &exact).unwrap();
    // Below 5.6e-309 a single scale would have to be larger than the
    // largest number.
    for weight in [1e-309, 5e-324, f64::MAX] {
        let players = [hand("AsAh", weight), hand("KsKh", weight)];
        for options in [&exact, &sampled] {
            let found = equity(&players, &board, &[], options).unwrap();
            assert!(
                (found.players()[0].equity() - plain.players()[0].equity()).abs() < 0.03,
                "{weight}: {}",
                found.players()[0].equity()
            );
        }
        let found = equity(&players, &board, &[], &exact).unwrap();
        assert!((found.players()[0].equity() - plain.players()[0].equity()).abs() < 1e-12);
    }
    // Two hands whose weights add up to more than the largest number are
    // drawn half of the time each.
    let cards = Card::parse_list("AsAh 7h2d").unwrap();
    let heavy = vec![
        ([cards[0], cards[1]], 1.7e308),
        ([cards[2], cards[3]], 1.7e308),
    ];
    let even = vec![([cards[0], cards[1]], 1.0), ([cards[2], cards[3]], 1.0)];
    let expected = equity(&[even, hand("KsKh", 1.0)], &board, &[], &exact).unwrap();
    let found = equity(&[heavy, hand("KsKh", 1.0)], &board, &[], &sampled).unwrap();
    let allowed = 5.0 * found.players()[0].standard_error();
    assert!((found.players()[0].equity() - expected.players()[0].equity()).abs() < allowed);
}
