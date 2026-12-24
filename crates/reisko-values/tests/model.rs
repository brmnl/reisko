//! Tests of the position value interface and the showdown equity model.

use proptest::prelude::*;
use reisko_cards::Card;
use reisko_eval::{EquityOptions, equity};
use reisko_pushfold::{hand_pairs, preflop_equity};
use reisko_ranges::HandClass;
use reisko_values::{Edge, EquityModel, PositionValues, ValueError, ValueKind, class_index};

const CLASSES: usize = HandClass::COUNT;

fn class(text: &str) -> HandClass {
    text.parse().unwrap_or_else(|_| HandClass::all()[0])
}

/// A range with the given weights and 0 for every other class.
fn range(weights: &[(&str, f64)]) -> Vec<f64> {
    let mut range = vec![0.0; CLASSES];
    for &(text, weight) in weights {
        range[class_index(class(text))] = weight;
    }
    range
}

fn value(values: &reisko_values::EdgeValues, player: usize, text: &str) -> f64 {
    values
        .player(player)
        .map_or(f64::NAN, |values| values[class_index(class(text))])
}

/// Returns the pairs of hands of two classes and the equity of the first.
fn table(hand: &str, other: &str) -> (f64, f64) {
    (
        f64::from(hand_pairs(class(hand), class(other))),
        preflop_equity(class(hand), class(other)),
    )
}

#[test]
fn class_indices_follow_the_list_of_classes() {
    for (index, class) in HandClass::all().into_iter().enumerate() {
        assert_eq!(class_index(class), index);
    }
}

#[test]
fn two_players_share_the_pot_by_their_equity() {
    // Aces against kings: the equity of the table, times the pot.
    let first = range(&[("AA", 1.0)]);
    let second = range(&[("KK", 1.0)]);
    let edge = Edge::new(100.0, 50.0, &[&first, &second]).unwrap();
    assert_eq!((edge.pot(), edge.stack(), edge.players()), (100.0, 50.0, 2));
    let values = EquityModel::new().values(&edge).unwrap();
    assert_eq!(values.kind(), ValueKind::Model);
    assert_eq!(values.players(), 2);
    assert!(values.player(2).is_none());
    let (_, equity) = table("AA", "KK");
    assert!((equity - 0.8195).abs() < 1e-4);
    assert!((value(&values, 0, "AA") - 100.0 * equity).abs() < 1e-9);
    assert!((value(&values, 1, "KK") - 100.0 * (1.0 - equity)).abs() < 1e-9);
    // A class outside a player's range has a value too: what it would be
    // worth against the range of the other.
    let (_, queens) = table("QQ", "KK");
    assert!((value(&values, 0, "QQ") - 100.0 * queens).abs() < 1e-9);
}

#[test]
fn a_range_counts_with_the_hands_that_fit() {
    // Queens against aces or kings at equal weights: 36 hand pairs each, so
    // the plain mean of the two equities.
    let first = range(&[("QQ", 1.0), ("AKs", 0.5)]);
    let second = range(&[("AA", 1.0), ("KK", 1.0)]);
    let edge = Edge::new(10.0, 0.0, &[&first, &second]).unwrap();
    let values = EquityModel::new().values(&edge).unwrap();
    let ((pairs_aces, against_aces), (pairs_kings, against_kings)) =
        (table("QQ", "AA"), table("QQ", "KK"));
    assert!((pairs_aces - 36.0).abs() < 1e-12 && (pairs_kings - 36.0).abs() < 1e-12);
    let expected = 10.0 * f64::midpoint(against_aces, against_kings);
    assert!((value(&values, 0, "QQ") - expected).abs() < 1e-9);

    // Ace-king suited holds an ace and a king, so only 3 of the 6 hands of
    // each pair fit each of its 4 hands: 12 pairs each.
    let ((pairs_aces, against_aces), (pairs_kings, against_kings)) =
        (table("AKs", "AA"), table("AKs", "KK"));
    assert!((pairs_aces - 12.0).abs() < 1e-12 && (pairs_kings - 12.0).abs() < 1e-12);
    let expected = 10.0 * f64::midpoint(against_aces, against_kings);
    assert!((value(&values, 0, "AKs") - expected).abs() < 1e-9);

    // Aces of the second player against queens at weight 1 and ace-king
    // suited at weight 0.5: 36 pairs against queens, and 12 against
    // ace-king suited that count half.
    let ((pairs_queens, against_queens), (pairs_suited, against_suited)) =
        (table("AA", "QQ"), table("AA", "AKs"));
    let weights = (pairs_queens, 0.5 * pairs_suited);
    let expected =
        10.0 * (weights.0 * against_queens + weights.1 * against_suited) / (weights.0 + weights.1);
    assert!((value(&values, 1, "AA") - expected).abs() < 1e-9);
}

#[test]
fn the_adjustments_move_the_pot_as_documented() {
    let first = range(&[("AA", 1.0)]);
    let second = range(&[("KK", 1.0)]);
    let edge = Edge::new(100.0, 0.0, &[&first, &second]).unwrap();
    let (_, equity) = table("AA", "KK");

    // The player out of position gives up a tenth of their equity.
    let model = EquityModel::new().with_position_edge(0.1).unwrap();
    assert!((model.position_edge() - 0.1).abs() < 1e-12);
    let values = model.values(&edge).unwrap();
    assert!((value(&values, 0, "AA") - 100.0 * 0.9 * equity).abs() < 1e-9);
    assert!((value(&values, 1, "KK") - 100.0 * (1.0 - 0.9 * equity)).abs() < 1e-9);

    // Five percent rake leaves 95 of 100. With a cap of 3 it leaves 97.
    let model = EquityModel::new().with_rake(0.05, f64::INFINITY).unwrap();
    assert_eq!(model.rake(), (0.05, f64::INFINITY));
    let values = model.values(&edge).unwrap();
    assert!((value(&values, 0, "AA") - 95.0 * equity).abs() < 1e-9);
    let values = EquityModel::new()
        .with_rake(0.05, 3.0)
        .unwrap()
        .values(&edge)
        .unwrap();
    assert!((value(&values, 0, "AA") + value(&values, 1, "KK") - 97.0).abs() < 1e-9);

    // The default has no adjustment.
    assert_eq!(EquityModel::default(), EquityModel::new());
    assert!(EquityModel::new().position_edge().abs() < 1e-12);

    for model in [
        EquityModel::new().with_position_edge(-0.1),
        EquityModel::new().with_position_edge(1.5),
        EquityModel::new().with_position_edge(f64::NAN),
        EquityModel::new().with_rake(-0.1, 1.0),
        EquityModel::new().with_rake(1.1, 1.0),
        EquityModel::new().with_rake(0.05, -1.0),
        EquityModel::new().with_rake(0.05, f64::NAN),
    ] {
        assert_eq!(model, Err(ValueError::InvalidSetting));
    }
}

#[test]
fn three_players_share_the_pot_by_a_power_of_the_product_of_their_equities() {
    // One class each: aces, kings and queens. The product of the equities
    // against the two others is 0.66 for the aces, 0.15 for the kings and
    // 0.03 for the queens: 0.85 in all, less than the whole pot. All three
    // are raised to the power that makes them sum to one.
    let ranges = [
        range(&[("AA", 1.0)]),
        range(&[("KK", 1.0)]),
        range(&[("QQ", 1.0)]),
    ];
    let edge = Edge::new(90.0, 10.0, &[&ranges[0], &ranges[1], &ranges[2]]).unwrap();
    let values = EquityModel::new()
        .with_position_edge(0.2)
        .unwrap()
        .values(&edge)
        .unwrap();
    assert_eq!(values.kind(), ValueKind::Model);
    let names = ["AA", "KK", "QQ"];
    let raw: Vec<f64> = (0..3)
        .map(|player| {
            (0..3)
                .filter(|&other| other != player)
                .map(|other| table(names[player], names[other]).1)
                .product()
        })
        .collect();
    assert!(raw.iter().sum::<f64>() < 1.0);
    // The power, found here by halving an interval.
    let sum = |power: f64| raw.iter().map(|share| share.powf(power)).sum::<f64>();
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..80 {
        let middle = f64::midpoint(low, high);
        if sum(middle) > 1.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    assert!(high > 0.5 && high < 1.0, "{high}");
    let mut total = 0.0;
    for player in 0..3 {
        let expected = 90.0 * raw[player].powf(high);
        let found = value(&values, player, names[player]);
        assert!((found - expected).abs() < 1e-8, "{found} and {expected}");
        total += found;
    }
    assert!((total - 90.0).abs() < 1e-9);
    // Aces get most of the pot, and less than with the plain product
    // scaled to the pot, which would be 0.66 / 0.85 of it.
    let aces = value(&values, 0, "AA");
    assert!(aces > 55.0 && aces < 90.0 * raw[0] / raw.iter().sum::<f64>());
}

#[test]
fn no_hand_gets_more_than_the_pot_with_many_players() {
    // Every player holds every hand. With the plain product scaled to the
    // pot, aces would get 1.1 pots with four players and 2.8 with nine.
    let full = vec![1.0; HandClass::COUNT];
    let mut before = f64::INFINITY;
    for players in 3..=9 {
        let ranges: Vec<&[f64]> = vec![&full; players];
        let edge = Edge::new(1_000.0, 0.0, &ranges).unwrap();
        let values = EquityModel::new().values(&edge).unwrap();
        for player in 0..players {
            let own = values.player(player).unwrap();
            assert!(own.iter().all(|value| (0.0..=1_000.0).contains(value)));
        }
        // Aces are worth the most, and less with every player more.
        let aces = value(&values, 0, "AA");
        let best = values
            .player(0)
            .unwrap()
            .iter()
            .copied()
            .fold(0.0, f64::max);
        assert!((aces - best).abs() < 1e-12);
        assert!(aces < before && aces > 300.0, "{players} players: {aces}");
        before = aces;
        // All players are in the same place.
        assert!((value(&values, players - 1, "AA") - aces).abs() < 1e-9);
    }
}

#[test]
fn invalid_edges_are_rejected() {
    let good = range(&[("AA", 1.0)]);
    let ranges = |count: usize| vec![good.as_slice(); count];
    for pot in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(Edge::new(pot, 1.0, &ranges(2)), Err(ValueError::InvalidPot));
    }
    for stack in [-1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            Edge::new(1.0, stack, &ranges(2)),
            Err(ValueError::InvalidStack)
        );
    }
    for count in [0, 1, 10] {
        assert_eq!(
            Edge::new(1.0, 1.0, &ranges(count)),
            Err(ValueError::PlayerCount(count))
        );
    }
    assert!(Edge::new(1.0, 0.0, &ranges(9)).is_ok());

    let short = vec![1.0; CLASSES - 1];
    let empty = vec![0.0; CLASSES];
    let mut negative = good.clone();
    negative[5] = -0.5;
    let mut infinite = good.clone();
    infinite[7] = f64::INFINITY;
    for bad in [&short, &empty, &negative, &infinite] {
        assert_eq!(
            Edge::new(1.0, 1.0, &[&good, bad]),
            Err(ValueError::InvalidRange(1))
        );
        assert_eq!(
            Edge::new(1.0, 1.0, &[bad, &good]),
            Err(ValueError::InvalidRange(0))
        );
    }
    for error in [
        ValueError::InvalidPot,
        ValueError::InvalidStack,
        ValueError::PlayerCount(1),
        ValueError::InvalidRange(0),
        ValueError::InvalidSetting,
        ValueError::NotCovered,
    ] {
        assert!(error.to_string().len() > 10);
    }
}

#[test]
fn the_same_class_on_both_sides_splits_the_pot() {
    // Both players hold aces. Each pair of aces fits exactly one other pair
    // of aces, and the two always tie.
    let first = range(&[("AA", 1.0)]);
    let second = range(&[("AA", 1.0)]);
    let (pairs, equity) = table("AA", "AA");
    assert!((pairs - 6.0).abs() < 1e-12 && (equity - 0.5).abs() < 1e-12);
    let edge = Edge::new(8.0, 0.0, &[&first, &second]).unwrap();
    let values = EquityModel::new().values(&edge).unwrap();
    assert!((value(&values, 0, "AA") - 4.0).abs() < 1e-9);
    assert!((value(&values, 1, "AA") - 4.0).abs() < 1e-9);
}

fn any_range() -> impl Strategy<Value = Vec<f64>> {
    proptest::collection::vec(
        prop_oneof![3 => Just(0.0), 2 => 0.01..1.0_f64, 1 => Just(1.0)],
        CLASSES,
    )
    .prop_filter("a range needs a hand", |range| {
        range.iter().any(|weight| *weight > 0.0)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn two_players_get_the_whole_pot(
        first in any_range(),
        second in any_range(),
        pot in 1.0..500.0_f64,
        edge_share in 0.0..0.5_f64,
        rake in 0.0..0.1_f64,
    ) {
        let edge = Edge::new(pot, 0.0, &[&first, &second]).unwrap();
        let model = EquityModel::new()
            .with_position_edge(edge_share)
            .and_then(|model| model.with_rake(rake, 20.0))
            .unwrap();
        let values = model.values(&edge).unwrap();
        // Over all pairs of hands that fit, weighted with both ranges, the
        // two values sum to the pot less the rake.
        let classes = HandClass::all();
        let (mut paid, mut weights) = (0.0, 0.0);
        for (a, &hand) in classes.iter().enumerate() {
            for (b, &other) in classes.iter().enumerate() {
                let weight = f64::from(hand_pairs(hand, other)) * first[a] * second[b];
                weights += weight;
                paid += weight * (values.player(0).unwrap()[a] + values.player(1).unwrap()[b]);
            }
        }
        prop_assume!(weights > 0.0);
        let left = pot - (rake * pot).min(20.0);
        prop_assert!((paid / weights - left).abs() < 1e-9 * pot, "{} of {}", paid / weights, left);
        for player in 0..2 {
            for value in values.player(player).unwrap() {
                prop_assert!((-1e-12..=left + 1e-9).contains(value));
            }
        }
    }

    #[test]
    fn the_model_is_symmetric_without_adjustments(first in any_range(), second in any_range()) {
        let model = EquityModel::new();
        let one = model.values(&Edge::new(10.0, 0.0, &[&first, &second]).unwrap()).unwrap();
        let other = model.values(&Edge::new(10.0, 0.0, &[&second, &first]).unwrap()).unwrap();
        for class in 0..CLASSES {
            prop_assert!((one.player(0).unwrap()[class] - other.player(1).unwrap()[class]).abs() < 1e-9);
            prop_assert!((one.player(1).unwrap()[class] - other.player(0).unwrap()[class]).abs() < 1e-9);
        }
    }

    #[test]
    fn several_players_get_the_whole_pot_on_average(
        ranges in proptest::collection::vec(any_range(), 3..=6),
        pot in 1.0..500.0_f64,
    ) {
        let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
        let values = EquityModel::new().values(&Edge::new(pot, 0.0, &slices).unwrap()).unwrap();
        let classes = HandClass::all();
        // The mean value of each player over the hands of the range.
        let mut total = 0.0;
        for (player, range) in ranges.iter().enumerate() {
            let (mut hands, mut sum) = (0.0, 0.0);
            for ((weight, class), value) in range.iter().zip(&classes).zip(values.player(player).unwrap()) {
                let count = f64::from(u8::try_from(class.combos().len()).unwrap());
                hands += weight * count;
                sum += weight * count * value;
            }
            total += sum / hands;
        }
        // If no hand of a player fits the others, nobody is paid.
        prop_assert!((total - pot).abs() < 1e-9 * pot || total.abs() < 1e-12);
    }
}

#[test]
fn the_values_of_a_multiway_flop_are_the_same_bits_on_every_platform() {
    // Three players with a few classes each. The model raises products of
    // equities to a power that it finds by iteration. It does this with
    // additions, multiplications and divisions only, so the bits below
    // hold on every platform. With the power function of the platform they
    // could differ in the last place.
    let ranges = [
        range(&[("AA", 1.0), ("AKs", 0.5), ("76s", 1.0)]),
        range(&[("KK", 1.0), ("AQo", 1.0), ("T9s", 0.25)]),
        range(&[("QQ", 0.75), ("22", 1.0), ("KJs", 1.0)]),
    ];
    let edge = Edge::new(900.0, 2_000.0, &[&ranges[0], &ranges[1], &ranges[2]]).unwrap();
    let values = EquityModel::new().values(&edge).unwrap();
    let found = [
        value(&values, 0, "AA").to_bits(),
        value(&values, 0, "76s").to_bits(),
        value(&values, 1, "AQo").to_bits(),
        value(&values, 2, "22").to_bits(),
    ];
    assert_eq!(found, PINNED_VALUES, "{found:#x?}");
}

const PINNED_VALUES: [u64; 4] = [
    0x4085_1c18_f08b_0f45,
    0x4065_3b1d_ebd3_27c3,
    0x4068_f2c9_71f7_e897,
    0x4064_e684_c562_2297,
];

#[test]
fn the_model_is_as_far_from_sampled_equities_as_its_documentation_says() {
    // Every player with all hands. The share of the pot of aces and of
    // three-two offsuit from the model, and by sampling 20,000 deals. The
    // numbers are those in the documentation of the model.
    let all = vec![1.0; CLASSES];
    let random: Vec<([Card; 2], f64)> = {
        let cards: Vec<Card> = Card::all().collect();
        let mut hands = Vec::new();
        for (place, &first) in cards.iter().enumerate() {
            for &second in &cards[place + 1..] {
                hands.push(([first, second], 1.0));
            }
        }
        hands
    };
    let hand = |codes: &str| -> Vec<([Card; 2], f64)> {
        let cards = Card::parse_list(codes).unwrap();
        vec![([cards[0], cards[1]], 1.0)]
    };
    let documented = [
        (4, (0.719, 0.636), (0.097, 0.142)),
        (6, (0.648, 0.495), (0.047, 0.092)),
        (9, (0.581, 0.350), (0.022, 0.059)),
    ];
    for (players, aces, low) in documented {
        let ranges: Vec<&[f64]> = (0..players).map(|_| all.as_slice()).collect();
        let edge = Edge::new(1.0, 0.0, &ranges).unwrap();
        let values = EquityModel::new().values(&edge).unwrap();
        for (class, codes, (model, sampled)) in [("AA", "AsAh", aces), ("32o", "3s2h", low)] {
            let found = value(&values, 0, class);
            assert!((found - model).abs() < 0.001, "{players} {class}: {found}");
            let mut table = vec![hand(codes)];
            table.resize(players, random.clone());
            let options = EquityOptions::new()
                .with_exhaustive_limit(0)
                .with_samples(20_000)
                .with_seed(7);
            let result = equity(&table, &[], &[], &options).unwrap();
            let drawn = result.players()[0].equity();
            assert!(
                (drawn - sampled).abs() < 0.012,
                "{players} {class}: {drawn}"
            );
        }
    }
}
