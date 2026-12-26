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

/// The hands of a range with their weights, as the equity calculation of
/// `reisko-eval` takes them.
fn weighted(range: &[f64]) -> Vec<([Card; 2], f64)> {
    HandClass::all()
        .iter()
        .zip(range)
        .filter(|(_, weight)| **weight > 0.0)
        .flat_map(|(class, weight)| class.combos().into_iter().map(move |hand| (hand, *weight)))
        .collect()
}

/// The share of the pot that a hand class wins at a showdown against the
/// ranges of others, and its standard error: sampled by `reisko-eval`,
/// which deals every card of every deal anew. It shares the evaluator with
/// the model and nothing else.
fn reference(name: &str, others: &[&[f64]], samples: u32, seed: u64) -> (f64, f64) {
    let mut table = vec![weighted(&range(&[(name, 1.0)]))];
    table.extend(others.iter().map(|range| weighted(range)));
    let options = EquityOptions::new()
        .with_exhaustive_limit(0)
        .with_samples(samples)
        .with_seed(seed);
    // A calculation that fails gives no number, and the test that asked
    // for it fails.
    equity(&table, &[], &[], &options).map_or((f64::NAN, f64::NAN), |result| {
        let player = &result.players()[0];
        (player.equity(), player.standard_error())
    })
}

#[test]
fn three_players_share_the_pot_as_sampled_showdowns_say() {
    // One class each: aces, kings and queens, with 20,000 deals per
    // player.
    let ranges = [
        range(&[("AA", 1.0)]),
        range(&[("KK", 1.0)]),
        range(&[("QQ", 1.0)]),
    ];
    let slices = [&ranges[0][..], &ranges[1][..], &ranges[2][..]];
    let edge = Edge::new(90.0, 10.0, &slices).unwrap();
    let model = EquityModel::new().with_samples(20_000).unwrap();
    let values = model.values(&edge).unwrap();
    assert_eq!(values.kind(), ValueKind::Model);
    assert_eq!(values.players(), 3);
    let names = ["AA", "KK", "QQ"];
    let mut total = 0.0;
    for (player, name) in names.into_iter().enumerate() {
        let others: Vec<&[f64]> = (0..3)
            .filter(|other| *other != player)
            .map(|other| slices[other])
            .collect();
        let (expected, error) = reference(name, &others, 100_000, 5);
        let found = value(&values, player, name);
        assert!(error < 0.002, "{error}");
        assert!(
            (found - 90.0 * expected).abs() < 90.0 * 0.015,
            "{found} and {}",
            90.0 * expected
        );
        total += found;
    }
    // Aces get most of the pot. The three shares are sampled one by one,
    // so they sum to the pot only within the sampling error.
    assert!(value(&values, 0, "AA") > 55.0 && value(&values, 0, "AA") < 65.0);
    assert!((total - 90.0).abs() < 90.0 * 0.02, "{total}");
    // A class outside the range of a player has a value too: what it would
    // be worth against the ranges of the others.
    let jacks = value(&values, 0, "JJ");
    let (expected, _) = reference("JJ", &slices[1..], 100_000, 5);
    assert!((jacks - 90.0 * expected).abs() < 90.0 * 0.015, "{jacks}");

    // The share of position is a setting for two players. It changes
    // nothing here.
    let with_edge = model.clone().with_position_edge(0.2).unwrap();
    assert_eq!(with_edge.values(&edge).unwrap(), values);
    // The rake is taken before the pot is divided: 3 of 90 with this cap.
    let raked = model.with_rake(0.05, 3.0).unwrap().values(&edge).unwrap();
    for player in 0..3 {
        for (raked, plain) in raked
            .player(player)
            .unwrap()
            .iter()
            .zip(values.player(player).unwrap())
        {
            assert!((raked - plain * 87.0 / 90.0).abs() < 1e-9);
        }
    }
}

#[test]
fn no_hand_gets_more_than_the_pot_with_many_players() {
    // Every player holds every hand.
    let full = vec![1.0; HandClass::COUNT];
    let model = EquityModel::new().with_samples(8_000).unwrap();
    let mut before = f64::INFINITY;
    for players in 3..=9 {
        let ranges: Vec<&[f64]> = vec![&full; players];
        let edge = Edge::new(1_000.0, 0.0, &ranges).unwrap();
        let values = model.values(&edge).unwrap();
        assert_eq!(values.players(), players);
        for player in 0..players {
            let own = values.player(player).unwrap();
            assert_eq!(own.len(), CLASSES);
            assert!(own.iter().all(|value| (0.0..=1_000.0).contains(value)));
            // All players are in the same place, and their deals are drawn
            // with the same numbers.
            assert_eq!(own, values.player(0).unwrap());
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
        // Three-two offsuit wins less than an equal share of the pot.
        let low = value(&values, 0, "32o");
        let equal = 1_000.0 / f64::from(u8::try_from(players).unwrap());
        assert!(low > 20.0 && low < equal, "{players} players: {low}");
    }
}

#[test]
fn the_settings_of_the_sample_are_checked() {
    let model = EquityModel::new();
    assert_eq!(model.samples(), EquityModel::DEFAULT_SAMPLES);
    assert_eq!(model.seed(), 0);
    let other = model.clone().with_samples(250).unwrap().with_seed(9);
    assert_eq!((other.samples(), other.seed()), (250, 9));
    assert_ne!(other, model);
    let most = model.clone().with_samples(EquityModel::MAX_SAMPLES);
    assert!(most.is_ok());
    for samples in [0, EquityModel::MAX_SAMPLES + 1, u32::MAX] {
        assert_eq!(
            model.clone().with_samples(samples),
            Err(ValueError::InvalidSetting)
        );
    }

    // Two players are not sampled: the settings change nothing there.
    let first = range(&[("AA", 1.0), ("76s", 0.5)]);
    let second = range(&[("KK", 1.0), ("AQo", 1.0)]);
    let two = Edge::new(100.0, 50.0, &[&first, &second]).unwrap();
    assert_eq!(other.values(&two).unwrap(), model.values(&two).unwrap());
    // Three players: another seed and another number of deals give other
    // values, and the same settings the same ones.
    let three = Edge::new(100.0, 50.0, &[&first, &second, &second]).unwrap();
    let values = model.values(&three).unwrap();
    assert_eq!(model.clone().values(&three).unwrap(), values);
    assert_ne!(model.clone().with_seed(1).values(&three).unwrap(), values);
    let fewer = model
        .clone()
        .with_samples(EquityModel::DEFAULT_SAMPLES - 1)
        .unwrap();
    assert_ne!(fewer.values(&three).unwrap(), values);

    // One deal per player: every class wins the pot, an equal part of it
    // or nothing in that deal, and the class with the best hand wins it.
    let twos = range(&[("22", 1.0)]);
    let threes = range(&[("33", 1.0)]);
    let edge = Edge::new(60.0, 0.0, &[&first, &twos, &threes]).unwrap();
    let one = model.with_samples(1).unwrap().values(&edge).unwrap();
    let own = one.player(0).unwrap();
    let parts = [0.0, 20.0, 30.0, 60.0];
    assert!(own.iter().all(|value| parts.contains(value)), "{own:?}");
    assert!(own.contains(&60.0));
}

#[test]
fn hands_that_cannot_be_dealt_together_have_no_value() {
    // Two players with aces hold all four of them. A third player is
    // dealt no ace, and its other classes have a value.
    let aces = range(&[("AA", 1.0)]);
    let wide = range(&[("AA", 1.0), ("72o", 1.0)]);
    let edge = Edge::new(60.0, 0.0, &[&wide, &aces, &aces]).unwrap();
    let values = EquityModel::new().values(&edge).unwrap();
    assert_eq!(value(&values, 0, "AA").to_bits(), 0.0_f64.to_bits());
    assert_eq!(value(&values, 0, "A5s").to_bits(), 0.0_f64.to_bits());
    assert!(value(&values, 0, "72o") > 0.0);
    // Four players with aces cannot be dealt at all: nobody is paid, and
    // the model still answers.
    let edge = Edge::new(60.0, 0.0, &[&aces, &aces, &aces, &aces]).unwrap();
    let values = EquityModel::new().values(&edge).unwrap();
    for player in 0..4 {
        let own = values.player(player).unwrap();
        assert!(own.iter().all(|value| value.to_bits() == 0));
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
    fn several_players_get_shares_that_fit_together(
        ranges in proptest::collection::vec(any_range(), 3..=6),
        pot in 1.0..500.0_f64,
        rake in 0.0..0.1_f64,
        seed in 0..1_000_u64,
        changed in any_range(),
    ) {
        let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
        let model = EquityModel::new()
            .with_samples(600)
            .and_then(|model| model.with_rake(rake, 20.0))
            .unwrap()
            .with_seed(seed);
        let edge = Edge::new(pot, 0.0, &slices).unwrap();
        let values = model.values(&edge).unwrap();
        let left = pot - (rake * pot).min(20.0);
        let classes = HandClass::all();
        // No class gets less than nothing or more than the pot less the
        // rake.
        for player in 0..ranges.len() {
            for value in values.player(player).unwrap() {
                prop_assert!((0.0..=left).contains(value), "{}", value);
            }
        }
        // The mean value of each player over the hands of the range. The
        // players get the pot less the rake on average, within the
        // sampling error of 600 deals per player.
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
        prop_assert!((total - left).abs() < 0.12 * left, "{} of {}", total, left);

        // The same edge gives the same bits again.
        prop_assert_eq!(&model.values(&edge).unwrap(), &values);
        // The values scale with the pot.
        let double = model.values(&Edge::new(2.0 * pot, 0.0, &slices).unwrap()).unwrap();
        let twice = 2.0 * pot - (rake * 2.0 * pot).min(20.0);
        for (found, single) in double.player(0).unwrap().iter().zip(values.player(0).unwrap()) {
            prop_assert!((found * left - single * twice).abs() < 1e-9 * pot * pot);
        }
        // The scale of a range does not matter.
        let scaled: Vec<f64> = ranges[1].iter().map(|weight| weight * 0.25).collect();
        let mut other = slices.clone();
        other[1] = &scaled;
        prop_assert_eq!(&model.values(&Edge::new(pot, 0.0, &other).unwrap()).unwrap(), &values);
        // The values of a player depend on the ranges of the others only:
        // another range of the last player leaves its values as they are
        // and changes those of the first player.
        let last = ranges.len() - 1;
        let mut other = slices.clone();
        other[last] = &changed;
        let moved = model.values(&Edge::new(pot, 0.0, &other).unwrap()).unwrap();
        prop_assert_eq!(moved.player(last).unwrap(), values.player(last).unwrap());
        if changed != ranges[last] {
            prop_assert_ne!(moved.player(0).unwrap(), values.player(0).unwrap());
        }
        // The first and the last player in each other's place: every
        // player meets the same ranges as before, in another order, which
        // draws other deals. The values agree within the sampling error.
        let mut swapped = slices.clone();
        swapped.swap(0, last);
        let mirrored = model.values(&Edge::new(pot, 0.0, &swapped).unwrap()).unwrap();
        let (found, expected) = (mirrored.player(last).unwrap(), values.player(0).unwrap());
        let apart: f64 = found.iter().zip(expected).map(|(a, b)| (a - b).abs()).sum();
        prop_assert!(apart / 169.0 < 0.06 * left, "{}", apart / 169.0 / left);
    }
}

#[test]
fn the_values_of_a_multiway_flop_are_the_same_bits_on_every_platform() {
    // Three players with a few classes each. The model samples deals with
    // a generator of its own and counts in whole numbers, and it divides
    // and multiplies floating-point numbers, which every platform rounds
    // the same way. So the bits below hold on every platform, for the
    // default number of deals and the default seed.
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
    // Several threads that ask at once get the same bits.
    let model = EquityModel::new();
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| model.values(&edge).unwrap()))
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), values);
        }
    });
}

const PINNED_VALUES: [u64; 4] = [
    0x4084_3431_488e_5fd4,
    0x406e_78c1_3521_cfb3,
    0x4067_c613_716a_efcc,
    0x4067_7f30_9b8b_577e,
];

/// A share of the pot from the model and from the reference.
type Shares = (f64, f64);

/// The shares of aces and of three-two offsuit with all hands in every
/// range, as the documentation of the model states them: the number of
/// players, and for each of the two classes the share of the model with its
/// default settings and the share of the reference.
const DOCUMENTED: [(usize, Shares, Shares); 4] = [
    (3, (0.761, 0.735), (0.195, 0.198)),
    (4, (0.636, 0.635), (0.152, 0.140)),
    (6, (0.468, 0.491), (0.096, 0.089)),
    (9, (0.332, 0.347), (0.050, 0.062)),
];

/// The mean distance of a share of the model with its default settings
/// from a reference, over the 169 classes, that the documentation of the
/// model states as a bound.
const DOCUMENTED_MEAN: f64 = 0.02;

/// The largest distance of a share of the model with its default settings
/// from a reference that the documentation of the model states as a bound.
const DOCUMENTED_BOUND: f64 = 0.08;

#[test]
fn the_model_is_as_close_to_sampled_equities_as_its_documentation_says() {
    // Every player with all hands. The share of the pot of aces and of
    // three-two offsuit from the model with its default settings, and
    // from 200,000 deals of the equity calculation of `reisko-eval`, whose
    // standard error is below 0.0012. The numbers are those in the
    // documentation of the model, which rounds them to three decimals.
    let all = vec![1.0; CLASSES];
    for (players, aces, low) in DOCUMENTED {
        let ranges: Vec<&[f64]> = (0..players).map(|_| all.as_slice()).collect();
        let edge = Edge::new(1.0, 0.0, &ranges).unwrap();
        let values = EquityModel::new().values(&edge).unwrap();
        for (class, (model, sampled)) in [("AA", aces), ("32o", low)] {
            let found = value(&values, 0, class);
            assert!((found - model).abs() < 0.001, "{players} {class}: {found}");
            let (drawn, error) = reference(class, &ranges[1..], 200_000, 7);
            assert!(error < 0.0012, "{players} {class}: {error}");
            assert!(
                (drawn - sampled).abs() < 0.001,
                "{players} {class}: {drawn}"
            );
            assert!(
                (found - drawn).abs() < DOCUMENTED_BOUND,
                "{players} {class}: {found} and {drawn}"
            );
        }
    }
}

#[test]
fn ranges_that_share_cards_are_valued_as_the_reference_says() {
    // Three players with few classes, which block each other. The model
    // with 100,000 deals per player against 200,000 deals of the
    // reference, for classes inside and outside the ranges. With that
    // many deals the distance comes from the fixed list of boards of the
    // model: a class that needs the board to win, such as ten-nine suited
    // against pairs, is 0.015 from the reference here.
    let ranges = [
        range(&[("AA", 1.0), ("KK", 1.0), ("AKs", 1.0)]),
        range(&[("AA", 0.5), ("QQ", 1.0), ("AKo", 1.0)]),
        range(&[("KK", 1.0), ("QQ", 0.25), ("JJ", 1.0), ("AQs", 1.0)]),
    ];
    let slices = [&ranges[0][..], &ranges[1][..], &ranges[2][..]];
    let edge = Edge::new(1.0, 0.0, &slices).unwrap();
    let model = EquityModel::new().with_samples(100_000).unwrap();
    let values = model.values(&edge).unwrap();
    for (player, names) in [
        (0, ["AA", "KK", "AKs", "QQ", "72o"]),
        (1, ["AA", "QQ", "AKo", "KK", "T9s"]),
        (2, ["KK", "JJ", "AQs", "AA", "A5s"]),
    ] {
        let others: Vec<&[f64]> = (0..3)
            .filter(|other| *other != player)
            .map(|other| slices[other])
            .collect();
        for name in names {
            let (expected, error) = reference(name, &others, 200_000, 11);
            let found = value(&values, player, name);
            assert!(error < 0.0012, "{error}");
            assert!(
                (found - expected).abs() < 0.025,
                "player {player} {name}: {found} and {expected}"
            );
        }
    }
}

/// Returns the mean and the largest distance between two lists of the
/// shares of the 169 classes.
fn distance(found: &[f64], expected: &[f64]) -> (f64, f64) {
    let distances = found.iter().zip(expected).map(|(a, b)| (a - b).abs());
    let largest = distances.clone().fold(0.0, f64::max);
    (distances.sum::<f64>() / 169.0, largest)
}

#[test]
fn more_deals_come_closer_to_many_deals() {
    // All hands in every range. The model with 64 times its default
    // number of deals and another seed stands for the truth here: the
    // error falls with the square root of the number of deals.
    let all = vec![1.0; CLASSES];
    for players in [3, 6, 9] {
        let ranges: Vec<&[f64]> = (0..players).map(|_| all.as_slice()).collect();
        let edge = Edge::new(1.0, 0.0, &ranges).unwrap();
        let many = EquityModel::new()
            .with_samples(64 * EquityModel::DEFAULT_SAMPLES)
            .unwrap()
            .with_seed(77)
            .values(&edge)
            .unwrap();
        let many = many.player(0).unwrap();
        let at = |samples: u32| {
            let model = EquityModel::new().with_samples(samples).unwrap();
            distance(model.values(&edge).unwrap().player(0).unwrap(), many)
        };
        let (few, default, more) = (
            at(EquityModel::DEFAULT_SAMPLES / 16),
            at(EquityModel::DEFAULT_SAMPLES),
            at(EquityModel::DEFAULT_SAMPLES * 4),
        );
        // A quarter of the error is expected for 16 times the deals, and
        // half of it for 4 times. The bounds leave room for the error of
        // the many deals.
        assert!(default.0 < 0.45 * few.0, "{players}: {few:?} {default:?}");
        assert!(more.0 < 0.75 * default.0, "{players}: {default:?} {more:?}");
        assert!(default.0 < DOCUMENTED_MEAN, "{players}: {default:?}");
        assert!(default.1 < DOCUMENTED_BOUND, "{players}: {default:?}");
    }
}

#[test]
#[ignore = "samples 100,000 deals for every class of 3, 6 and 9 players: minutes"]
fn the_error_of_every_class_is_as_the_documentation_says() {
    // All hands in every range. Every class of the first player from the
    // model, against 100,000 deals of the equity calculation of
    // `reisko-eval`, whose standard error is below 0.0016. The numbers
    // are the table in the documentation of the model. For each number of
    // players: the mean and the largest distance over the 169 classes and
    // the seeds 0 to 7 with the default number of deals, and the same two
    // numbers for 256,000 deals with the seed 0.
    let all = vec![1.0; CLASSES];
    let documented = [
        (3, [0.0141, 0.0618, 0.0041, 0.0149]),
        (6, [0.0133, 0.0592, 0.0032, 0.0123]),
        (9, [0.0135, 0.0692, 0.0027, 0.0100]),
    ];
    let found = documented.map(|(players, _)| {
        let ranges: Vec<&[f64]> = (0..players).map(|_| all.as_slice()).collect();
        let edge = Edge::new(1.0, 0.0, &ranges).unwrap();
        let expected: Vec<f64> = HandClass::all()
            .iter()
            .enumerate()
            .map(|(index, class)| {
                let seed = 1_000 + u64::try_from(index).unwrap();
                reference(&class.to_string(), &ranges[1..], 100_000, seed).0
            })
            .collect();
        let (mut mean, mut largest) = (0.0, 0.0_f64);
        for seed in 0..8 {
            let values = EquityModel::new().with_seed(seed).values(&edge).unwrap();
            let apart = distance(values.player(0).unwrap(), &expected);
            mean += apart.0 / 8.0;
            largest = largest.max(apart.1);
        }
        let many = EquityModel::new().with_samples(256_000).unwrap();
        let many = many.values(&edge).unwrap();
        let many = distance(many.player(0).unwrap(), &expected);
        [mean, largest, many.0, many.1]
    });
    for ((players, stated), measured) in documented.into_iter().zip(found) {
        for (stated, measured) in stated.into_iter().zip(measured) {
            let close = (stated - measured).abs() < 0.0005;
            assert!(close, "{players} players: {measured} of {found:?}");
        }
        assert!(measured[0] < DOCUMENTED_MEAN && measured[1] < DOCUMENTED_BOUND);
        // Many deals come closer, down to what the list of boards allows.
        assert!(measured[2] < 0.5 * measured[0] && measured[3] < 0.5 * measured[1]);
    }
}
