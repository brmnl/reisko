//! Tests of the line of a game of three or more players: fixtures of the
//! line itself, and properties of the values that the model gives with it.

use proptest::prelude::*;
use reisko_ranges::HandClass;
use reisko_values::{Edge, EdgeValues, EquityModel, PositionValues, ValueError, class_index};

const CLASSES: usize = HandClass::COUNT;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A range with the given weights and 0 for every other class.
fn range(weights: &[(&str, f64)]) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
    let mut range = vec![0.0; CLASSES];
    for &(text, weight) in weights {
        range[class_index(text.parse::<HandClass>()?)] = weight;
    }
    Ok(range)
}

/// The number of hands of every class.
fn hands() -> Vec<f64> {
    HandClass::all()
        .iter()
        .map(|class| f64::from(u8::try_from(class.combo_count()).unwrap_or(0)))
        .collect()
}

/// Returns `true` if two numbers differ by rounding at most.
fn close(found: f64, expected: f64) -> bool {
    (found - expected).abs() < 1e-12
}

/// Returns the bits of every value of every player.
fn bits(values: &EdgeValues) -> Vec<Vec<u64>> {
    (0..values.players())
        .filter_map(|player| values.player(player))
        .map(|own| own.iter().map(|value| value.to_bits()).collect())
        .collect()
}

/// The slope and the shift of the last seat after they faded with a stack
/// behind in pots, by the documented rule.
fn faded(model: &EquityModel, stack_to_pot: f64) -> (f64, f64) {
    (
        model.slope() * stack_to_pot / (stack_to_pot + EquityModel::SLOPE_HALF_STACK),
        model.position_shift() * stack_to_pot / (stack_to_pot + EquityModel::SHIFT_HALF_STACK),
    )
}

#[test]
fn the_line_is_as_documented() -> TestResult {
    let model = EquityModel::new();
    assert_eq!(model.slope().to_bits(), 0.5_f64.to_bits());
    assert_eq!(model.position_shift().to_bits(), 0.05_f64.to_bits());
    assert_eq!(EquityModel::SLOPE_HALF_STACK.to_bits(), 0.15_f64.to_bits());
    assert_eq!(EquityModel::SHIFT_HALF_STACK.to_bits(), 1.0_f64.to_bits());
    let line = |share: f64, players: usize, place: usize, stack: f64| {
        model
            .realized_share(share, players, place, stack)
            .ok_or("a share on the line")
    };

    // Three players with 13 pots behind. The slope is 0.5 * 13 / 13.15 and
    // the shift 0.05 * 13 / 14. A share of 0.2 is 0.1333 below the equal
    // share: the first seat loses the shift, the middle seat nothing, and
    // the last seat gains it.
    assert!(close(line(0.2, 3, 0, 13.0)?, 0.087_665_218_178_526_18));
    assert!(close(line(0.2, 3, 1, 13.0)?, 0.134_093_789_607_097_6));
    assert!(close(line(0.2, 3, 2, 13.0)?, 0.180_522_361_035_669_04));

    // Two players with one pot behind. The slope is 0.5 / 1.15 and the
    // shift 0.025, half of its size. The equal share is one half.
    assert!(close(line(0.4, 2, 0, 1.0)?, 0.331_521_739_130_434_8));
    assert!(close(line(0.4, 2, 1, 1.0)?, 0.381_521_739_130_434_86));
    assert!(close(line(0.5, 2, 0, 1.0)?, 0.475));
    assert!(close(line(0.5, 2, 1, 1.0)?, 0.525));

    // The equal share moves by the shift alone, in equal steps from the
    // first seat to the last.
    let third = 1.0 / 3.0;
    assert_eq!(line(third, 3, 1, 13.0)?.to_bits(), third.to_bits());
    let steps = [-0.025, -0.025 / 3.0, 0.025 / 3.0, 0.025];
    for (place, step) in steps.iter().enumerate() {
        assert!(close(line(0.25, 4, place, 1.0)?, 0.25 + step), "{place}");
    }
    assert!(close(line(1.0 / 9.0, 9, 4, 5.0)?, 1.0 / 9.0));
    assert!(close(line(1.0 / 9.0, 9, 8, 1.0)?, 1.0 / 9.0 + 0.025));
    assert!(close(line(1.0 / 9.0, 9, 0, 1.0)?, 1.0 / 9.0 - 0.025));

    // The slope has half of its size with 0.15 pots behind, and the shift
    // has less than a seventh there.
    let flat = EquityModel::new().with_position_shift(0.0)?;
    let found = flat.realized_share(0.6, 3, 1, 0.15).ok_or("a share")?;
    assert!(close(found, 0.6 + 0.25 * (0.6 - third)));
    let level = EquityModel::new().with_slope(0.0)?;
    let found = level.realized_share(0.6, 3, 2, 0.15).ok_or("a share")?;
    assert!(close(found, 0.6 + 0.05 * 0.15 / 1.15));
    // With many pots behind both come close to their full size.
    let found = line(0.2, 3, 0, 1e9)?;
    assert!((found - (0.2 + 0.5 * (0.2 - third) - 0.05)).abs() < 1e-8);

    // A share stays between nothing and the pot.
    assert_eq!(line(0.0, 3, 0, 13.0)?.to_bits(), 0.0_f64.to_bits());
    assert_eq!(line(0.05, 3, 0, 13.0)?.to_bits(), 0.0_f64.to_bits());
    assert_eq!(line(1.0, 3, 2, 13.0)?.to_bits(), 1.0_f64.to_bits());
    assert_eq!(line(0.95, 3, 2, 13.0)?.to_bits(), 1.0_f64.to_bits());
    assert_eq!(line(0.0, 2, 0, 13.0)?.to_bits(), 0.0_f64.to_bits());
    assert_eq!(line(1.0, 2, 1, 13.0)?.to_bits(), 1.0_f64.to_bits());

    // Without a stack behind, and without a slope and a shift, a share
    // stays as it is, in every bit.
    for share in [0.0, 0.1, third, 0.777, 1.0] {
        for (players, place) in [(2, 0), (2, 1), (3, 0), (3, 2), (9, 8)] {
            assert_eq!(line(share, players, place, 0.0)?.to_bits(), share.to_bits());
            let plain = EquityModel::new().without_line();
            let found = plain.realized_share(share, players, place, 13.0);
            assert_eq!(found.map(f64::to_bits), Some(share.to_bits()));
        }
    }

    // What is not a seat of an edge, a share or a stack has no answer.
    for (share, players, place, stack) in [
        (0.2, 1, 0, 1.0),
        (0.2, 10, 0, 1.0),
        (0.2, 3, 3, 1.0),
        (-0.1, 3, 0, 1.0),
        (1.1, 3, 0, 1.0),
        (f64::NAN, 3, 0, 1.0),
        (0.2, 3, 0, -1.0),
        (0.2, 3, 0, f64::INFINITY),
        (0.2, 3, 0, f64::NAN),
    ] {
        assert_eq!(model.realized_share(share, players, place, stack), None);
    }
    Ok(())
}

#[test]
fn the_settings_of_the_line_are_checked() -> TestResult {
    let model = EquityModel::new();
    assert_eq!(
        model.slope().to_bits(),
        EquityModel::DEFAULT_SLOPE.to_bits()
    );
    assert_eq!(
        model.position_shift().to_bits(),
        EquityModel::DEFAULT_POSITION_SHIFT.to_bits()
    );
    let other = model.clone().with_slope(0.75)?.with_position_shift(0.02)?;
    assert!(close(other.slope(), 0.75) && close(other.position_shift(), 0.02));
    assert_ne!(other, model);
    for slope in [-0.1, EquityModel::MAX_SLOPE + 0.1, f64::NAN, f64::INFINITY] {
        assert_eq!(
            model.clone().with_slope(slope),
            Err(ValueError::InvalidSetting)
        );
    }
    for shift in [
        -0.01,
        EquityModel::MAX_POSITION_SHIFT + 0.01,
        f64::NAN,
        f64::INFINITY,
    ] {
        assert_eq!(
            model.clone().with_position_shift(shift),
            Err(ValueError::InvalidSetting)
        );
    }
    assert!(model.clone().with_slope(EquityModel::MAX_SLOPE).is_ok());
    let most = EquityModel::MAX_POSITION_SHIFT;
    assert!(model.clone().with_position_shift(most).is_ok());
    // Without the line is a slope of 0 and a shift of 0.
    let plain = model.clone().without_line();
    assert_eq!(plain.slope().to_bits(), 0.0_f64.to_bits());
    assert_eq!(plain.position_shift().to_bits(), 0.0_f64.to_bits());
    assert_eq!(plain, model.with_slope(0.0)?.with_position_shift(0.0)?);
    Ok(())
}

#[test]
fn an_edge_states_its_game() -> TestResult {
    let all = vec![1.0; CLASSES];
    let two = Edge::new(550.0, 9_750.0, &[&all, &all])?;
    assert_eq!((two.players(), two.game_players()), (2, 2));
    for players in 2..=9 {
        let edge = two.clone().in_game_of(players)?;
        assert_eq!((edge.players(), edge.game_players()), (2, players));
    }
    for players in [0, 1, 10, usize::MAX] {
        assert_eq!(
            two.clone().in_game_of(players),
            Err(ValueError::GamePlayers {
                game: players,
                edge: 2
            })
        );
    }
    let three = Edge::new(750.0, 9_750.0, &[&all, &all, &all])?;
    assert_eq!(three.game_players(), 3);
    assert!(three.clone().in_game_of(2).is_err());
    // The message names what is wrong, for a game that is too small and
    // for one that is too large.
    for (game, edge) in [(2, &three), (10, &two)] {
        let Err(error) = edge.clone().in_game_of(game) else {
            return Err("a game that the edge cannot have".into());
        };
        let text = format!(
            "the game of an edge of {} players has {game} players, but needs {} to 9",
            edge.players(),
            edge.players()
        );
        assert_eq!(error.to_string(), text);
    }
    assert_eq!(three.in_game_of(6)?.game_players(), 6);
    Ok(())
}

#[test]
fn a_flop_of_three_players_is_valued_on_the_line() -> TestResult {
    let ranges = [
        range(&[("AA", 1.0), ("AKs", 0.5), ("76s", 1.0), ("72o", 1.0)])?,
        range(&[("KK", 1.0), ("AQo", 1.0), ("T9s", 0.25), ("32o", 1.0)])?,
        range(&[("QQ", 0.75), ("22", 1.0), ("KJs", 1.0), ("94o", 0.5)])?,
    ];
    let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
    for (stack, rake) in [(9_750.0, 0.0), (300.0, 0.05), (9_750.0, 0.05)] {
        let edge = Edge::new(750.0, stack, &slices)?;
        let model = EquityModel::new().with_rake(rake, 30.0)?;
        let plain = model.clone().without_line().values(&edge)?;
        let found = model.values(&edge)?;
        let pot = 750.0 - (rake * 750.0_f64).min(30.0);
        let mut moved = 0;
        for place in 0..3 {
            let showdown = plain.player(place).ok_or("a player")?;
            let own = found.player(place).ok_or("a player")?;
            for (showdown, own) in showdown.iter().zip(own) {
                let on_line = model
                    .realized_share(showdown / pot, 3, place, stack / 750.0)
                    .ok_or("a share")?;
                assert!((own - pot * on_line).abs() < 1e-9, "{own} {on_line}");
                moved += usize::from((own - showdown).abs() > 1.0);
            }
        }
        assert!(moved > 100, "{moved}");
        // The same edge gives the same bits again.
        assert_eq!(bits(&model.values(&edge)?), bits(&found));
    }
    // A slope and a shift of 0 give the showdown shares in the same bits,
    // however they are set.
    let edge = Edge::new(750.0, 9_750.0, &slices)?;
    let zero = EquityModel::new()
        .with_slope(0.0)?
        .with_position_shift(0.0)?;
    let plain = EquityModel::new().without_line().values(&edge)?;
    assert_eq!(bits(&zero.values(&edge)?), bits(&plain));
    assert_ne!(bits(&EquityModel::new().values(&edge)?), bits(&plain));
    // The game of an edge of three players can be larger. The line is
    // that of the players of the edge.
    let six = EquityModel::new().values(&edge.clone().in_game_of(6)?)?;
    assert_eq!(bits(&six), bits(&EquityModel::new().values(&edge)?));
    Ok(())
}

#[test]
fn a_flop_of_two_players_is_on_the_line_only_in_a_game_of_three_or_more() -> TestResult {
    let first = range(&[("AA", 1.0), ("76s", 0.5), ("72o", 1.0), ("KQo", 1.0)])?;
    let second = range(&[("KK", 1.0), ("AQo", 1.0), ("54s", 1.0), ("T2o", 0.3)])?;
    let (whole, stack) = (550.0, 9_750.0);
    let edge = Edge::new(whole, stack, &[&first, &second])?;
    for (position_edge, rake) in [(0.0, 0.0), (0.1, 0.0), (0.0, 0.05), (0.1, 0.05)] {
        let model = EquityModel::new()
            .with_position_edge(position_edge)?
            .with_rake(rake, 20.0)?;
        // The line moves shares of the pot after the rake. The depth of
        // the stack is counted in pots before the rake.
        let pot = whole - (rake * whole).min(20.0);
        let plain = model.clone().without_line();
        // A game of two players: the line does not exist. Every bit is
        // that of the model without it.
        let showdown = plain.values(&edge)?;
        assert_eq!(bits(&model.values(&edge)?), bits(&showdown));
        let stated = edge.clone().in_game_of(2)?;
        assert_eq!(bits(&model.values(&stated)?), bits(&showdown));
        // The same flop in a game of three or more players: every class
        // is on the line of two players, with the equal share of one
        // half. The position edge is applied before the line.
        for game in [3, 6, 9] {
            let inside = edge.clone().in_game_of(game)?;
            let found = model.values(&inside)?;
            assert_ne!(bits(&found), bits(&showdown));
            // Without the line the game changes nothing.
            assert_eq!(bits(&plain.values(&inside)?), bits(&showdown));
            for place in 0..2 {
                let before = showdown.player(place).ok_or("a player")?;
                let own = found.player(place).ok_or("a player")?;
                for (before, own) in before.iter().zip(own) {
                    let on_line = model
                        .realized_share(before / pot, 2, place, stack / whole)
                        .ok_or("a share")?;
                    assert!((own - pot * on_line).abs() < 1e-9, "{own} {on_line}");
                }
            }
        }
    }
    let pot = whole;

    // Kings against queens, one class each, in a game of three: the two
    // values still sum to the pot, and the kings win more than their
    // equity of 0.82.
    let kings = range(&[("KK", 1.0)])?;
    let queens = range(&[("QQ", 1.0)])?;
    let (king, queen) = (
        class_index("KK".parse::<HandClass>()?),
        class_index("QQ".parse::<HandClass>()?),
    );
    let model = EquityModel::new();
    for (ranges, places) in [
        ([&kings, &queens], [king, queen]),
        ([&queens, &kings], [queen, king]),
    ] {
        let edge = Edge::new(pot, stack, &[ranges[0], ranges[1]])?;
        let showdown = model.values(&edge)?;
        let found = model.values(&edge.in_game_of(3)?)?;
        let value = |values: &EdgeValues, place: usize| -> Option<f64> {
            Some(values.player(place)?[places[place]])
        };
        let before = [value(&showdown, 0), value(&showdown, 1)];
        let after = [value(&found, 0), value(&found, 1)];
        let (Some(first), Some(second)) = (after[0], after[1]) else {
            return Err("two values".into());
        };
        assert!((first + second - pot).abs() < 1e-9, "{first} {second}");
        // The better pair gains, in either seat. The seat in position
        // gains the shift on top.
        let better = usize::from(places[1] == king);
        assert!(after[better] > before[better]);
        assert!(after[1 - better] < before[1 - better]);
    }
    Ok(())
}

#[test]
fn no_stack_behind_keeps_the_showdown_shares() -> TestResult {
    let first = range(&[("AA", 1.0), ("76s", 0.5), ("72o", 1.0)])?;
    let second = range(&[("KK", 1.0), ("AQo", 1.0), ("54s", 1.0)])?;
    let third = range(&[("QQ", 1.0), ("22", 1.0), ("T2o", 1.0)])?;
    let model = EquityModel::new();
    let plain = EquityModel::new().without_line();
    // A main pot with a player who is all-in: the showdown decides it.
    let three = Edge::new(1_350.0, 0.0, &[&first, &second, &third])?;
    assert_eq!(bits(&model.values(&three)?), bits(&plain.values(&three)?));
    let two = Edge::new(900.0, 0.0, &[&first, &second])?.in_game_of(3)?;
    assert_eq!(bits(&model.values(&two)?), bits(&plain.values(&two)?));
    // With a chip behind the line is there.
    let three = Edge::new(1_350.0, 1.0, &[&first, &second, &third])?;
    assert_ne!(bits(&model.values(&three)?), bits(&plain.values(&three)?));
    let two = Edge::new(900.0, 1.0, &[&first, &second])?.in_game_of(3)?;
    assert_ne!(bits(&model.values(&two)?), bits(&plain.values(&two)?));
    Ok(())
}

#[test]
fn a_stack_too_deep_to_count_in_pots_gets_the_whole_line() -> TestResult {
    // The stack of a valid edge divided by its pot can be too large for a
    // number: with the largest stack, and with a tiny pot. Such a depth
    // has no bound, so the slope and the shift have their full size, and
    // every value is a finite number.
    let first = range(&[("AA", 1.0), ("76s", 0.5), ("72o", 1.0)])?;
    let second = range(&[("KK", 1.0), ("AQo", 1.0), ("54s", 1.0)])?;
    let third = range(&[("QQ", 1.0), ("22", 1.0), ("T2o", 1.0)])?;
    let model = EquityModel::new();
    let plain = EquityModel::new().without_line();
    let zero = EquityModel::new()
        .with_slope(0.0)?
        .with_position_shift(0.0)?;
    for (pot, stack) in [(0.75, f64::MAX), (1e-300, 1e300)] {
        assert!(!(stack / pot).is_finite());
        for ranges in [&[&first[..], &second, &third][..], &[&first, &second]] {
            let edge = Edge::new(pot, stack, ranges)?.in_game_of(3)?;
            // Without the line: the showdown shares, in the bits of the
            // same pot without a stack behind.
            let shallow = Edge::new(pot, 0.0, ranges)?.in_game_of(3)?;
            let showdown = plain.values(&shallow)?;
            assert_eq!(bits(&plain.values(&edge)?), bits(&showdown));
            assert_eq!(bits(&zero.values(&edge)?), bits(&showdown));
            // On the line: the values of a depth that can be counted and
            // is far beyond the half values.
            let found = model.values(&edge)?.checked()?;
            assert_ne!(bits(&found), bits(&showdown));
            let counted = model.values(&Edge::new(pot, pot * 1e12, ranges)?.in_game_of(3)?)?;
            for place in 0..ranges.len() {
                let own = found.player(place).ok_or("a player")?;
                let near = counted.player(place).ok_or("a player")?;
                for (own, near) in own.iter().zip(near) {
                    assert!((0.0..=pot).contains(own), "{own}");
                    assert!((own - near).abs() <= 1e-9 * pot, "{own} {near}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_class_that_is_dealt_no_hand_keeps_the_value_zero() -> TestResult {
    // Two players with aces hold all four of them. The third player is
    // dealt no ace. It acts last, and a large shift without a slope would
    // lift a share of nothing above zero.
    let aces = range(&[("AA", 1.0)])?;
    let wide = range(&[("AA", 1.0), ("72o", 1.0)])?;
    let edge = Edge::new(60.0, 600.0, &[&aces, &aces, &wide])?;
    let model = EquityModel::new()
        .with_slope(0.0)?
        .with_position_shift(0.5)?;
    let values = model.values(&edge)?;
    let own = values.player(2).ok_or("the last player")?;
    for name in ["AA", "A5s"] {
        let class = class_index(name.parse::<HandClass>()?);
        assert_eq!(own[class].to_bits(), 0.0_f64.to_bits(), "{name}");
    }
    // A class that is dealt a hand and never wins has the shift.
    let low = own[class_index("72o".parse::<HandClass>()?)];
    assert!(low > 20.0, "{low}");
    Ok(())
}

/// Returns what the players of an edge are paid on average over their
/// ranges, as a share of the pot, and whether a value is at a limit.
fn paid(values: &EdgeValues, ranges: &[&[f64]], pot: f64) -> (f64, bool) {
    let hands = hands();
    let (mut sum, mut limited) = (0.0, false);
    for (place, range) in ranges.iter().enumerate() {
        let Some(own) = values.player(place) else {
            continue;
        };
        let (mut won, mut weight) = (0.0, 0.0);
        for ((value, in_range), hands) in own.iter().zip(*range).zip(&hands) {
            won += in_range * hands * value / pot;
            weight += in_range * hands;
            limited |= *value <= 0.0 || *value >= pot;
        }
        sum += won / weight;
    }
    (sum, limited)
}

#[test]
fn the_line_pays_the_pot_as_closely_as_the_sample_times_the_slope() -> TestResult {
    // With all hands in every range. The shifts of the seats sum to zero
    // and the slope turns around the equal share, so what the players are
    // paid above the pot grows by the factor one plus the slope and by
    // nothing else, as long as no share is at a limit.
    let all = vec![1.0; CLASSES];
    let pot = 750.0;
    for (players, slope, shift) in [(3, 0.3, 0.03), (4, 0.3, 0.02), (6, 0.3, 0.01)] {
        let ranges = vec![all.as_slice(); players];
        for seed in 0..4 {
            let edge = Edge::new(pot, 13.0 * pot, &ranges)?;
            let model = EquityModel::new()
                .with_seed(seed)
                .with_slope(slope)?
                .with_position_shift(shift)?;
            let (before, _) = paid(&model.clone().without_line().values(&edge)?, &ranges, pot);
            let (after, limited) = paid(&model.values(&edge)?, &ranges, pot);
            assert!(!limited, "{players} players");
            let (faded, _) = faded(&model, 13.0);
            let expected = (1.0 + faded) * (before - 1.0);
            assert!(
                (after - 1.0 - expected).abs() < 1e-9,
                "{players} players: {before} {after}"
            );
        }
    }
    Ok(())
}

/// A range with a weight for every class, and a few classes without one.
fn any_range() -> impl Strategy<Value = Vec<f64>> {
    proptest::collection::vec(prop_oneof![Just(0.0), 0.05..=1.0_f64], CLASSES)
        .prop_filter("a range holds a hand", |range| {
            range.iter().any(|weight| *weight > 0.0)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_share_on_the_line_rises_with_the_share_and_with_the_seat(
        slope in 0.0..=2.0_f64,
        shift in 0.0..=0.5_f64,
        players in 2_usize..=9,
        stack in prop_oneof![Just(0.0), 0.0..50.0_f64],
        low in 0.0..=1.0_f64,
        high in 0.0..=1.0_f64,
    ) {
        let model = EquityModel::new()
            .with_slope(slope)
            .and_then(|model| model.with_position_shift(shift))
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let (low, high) = (low.min(high), low.max(high));
        let mut before: Option<(f64, f64)> = None;
        for place in 0..players {
            let found = (
                model.realized_share(low, players, place, stack),
                model.realized_share(high, players, place, stack),
            );
            let (Some(lower), Some(higher)) = found else {
                return Err(TestCaseError::fail("a share on the line"));
            };
            // Between nothing and the pot, and in the order of the shares.
            prop_assert!((0.0..=1.0).contains(&lower) && (0.0..=1.0).contains(&higher));
            prop_assert!(lower <= higher);
            // A later seat gets no less for the same share.
            if let Some((earlier_low, earlier_high)) = before {
                prop_assert!(earlier_low <= lower && earlier_high <= higher);
            }
            before = Some((lower, higher));
            // The same input gives the same bits.
            let again = model.realized_share(high, players, place, stack);
            prop_assert_eq!(again.map(f64::to_bits), Some(higher.to_bits()));
        }
    }

    #[test]
    fn the_shifts_of_the_seats_sum_to_zero(
        shift in 0.0..=0.1_f64,
        slope in 0.0..=2.0_f64,
        players in 2_usize..=9,
        stack in 0.0..50.0_f64,
    ) {
        let model = EquityModel::new()
            .with_slope(slope)
            .and_then(|model| model.with_position_shift(shift))
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        // Every seat with the equal share: the slope moves nothing, and
        // the seats together still have the whole pot.
        let count = f64::from(u8::try_from(players).unwrap_or(1));
        let mut sum = 0.0;
        for place in 0..players {
            let found = model.realized_share(1.0 / count, players, place, stack);
            sum += found.ok_or_else(|| TestCaseError::fail("a share on the line"))?;
        }
        prop_assert!((sum - 1.0).abs() < 1e-12, "{}", sum);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn two_players_in_a_game_of_three_get_the_whole_pot(
        first in any_range(),
        second in any_range(),
        stack in 0.0..20_000.0_f64,
    ) {
        // Class against class, the values of a flop of two players sum to
        // the pot on the line too, where no share is at a limit: the two
        // shares turn around one half, and the shifts are opposite.
        let pot = 550.0;
        let model = EquityModel::new();
        let fail = |error: ValueError| TestCaseError::fail(error.to_string());
        let mut alone = (vec![0.0; CLASSES], vec![0.0; CLASSES]);
        let held = |range: &[f64]| range.iter().position(|weight| *weight > 0.0).unwrap_or(0);
        let (one, other) = (held(&first), held(&second));
        alone.0[one] = 1.0;
        alone.1[other] = 1.0;
        let edge = Edge::new(pot, stack, &[&alone.0, &alone.1])
            .and_then(|edge| edge.in_game_of(3))
            .map_err(fail)?;
        let values = model.values(&edge).map_err(fail)?;
        let found = (
            values.player(0).map(|own| own[one]),
            values.player(1).map(|own| own[other]),
        );
        let (Some(out), Some(inside)) = found else {
            return Err(TestCaseError::fail("two values"));
        };
        if out > 0.0 && out < pot && inside > 0.0 && inside < pot {
            prop_assert!((out + inside - pot).abs() < 1e-9, "{} {}", out, inside);
        }
        // With whole ranges every value stays in the pot, and a plain
        // edge of the same ranges keeps the bits of the model without the
        // line.
        let edge = Edge::new(pot, stack, &[&first, &second]).map_err(fail)?;
        let plain = model.clone().without_line().values(&edge).map_err(fail)?;
        prop_assert_eq!(bits(&model.values(&edge).map_err(fail)?), bits(&plain));
        let inside = model.values(&edge.in_game_of(3).map_err(fail)?).map_err(fail)?;
        for place in 0..2 {
            let own = inside.player(place).unwrap_or(&[]);
            prop_assert!(own.iter().all(|value| (0.0..=pot).contains(value)));
        }
    }
}

#[test]
fn the_values_on_the_line_are_the_same_bits_on_every_platform() -> TestResult {
    // The edge of the pinned values of the sample, with the default line.
    // The line adds, multiplies and divides, which every platform rounds
    // the same way.
    let ranges = [
        range(&[("AA", 1.0), ("AKs", 0.5), ("76s", 1.0)])?,
        range(&[("KK", 1.0), ("AQo", 1.0), ("T9s", 0.25)])?,
        range(&[("QQ", 0.75), ("22", 1.0), ("KJs", 1.0)])?,
    ];
    let edge = Edge::new(900.0, 2_000.0, &[&ranges[0], &ranges[1], &ranges[2]])?;
    let model = EquityModel::new();
    let values = model.values(&edge)?;
    let value = |values: &EdgeValues,
                 place: usize,
                 name: &str|
     -> Result<u64, Box<dyn std::error::Error>> {
        let class = class_index(name.parse::<HandClass>()?);
        Ok(values.player(place).ok_or("a player")?[class].to_bits())
    };
    let found = [
        value(&values, 0, "AA")?,
        value(&values, 0, "76s")?,
        value(&values, 1, "AQo")?,
        value(&values, 2, "22")?,
    ];
    assert_eq!(found, PINNED_ON_THE_LINE, "{found:#x?}");
    // A flop of two of these players in the game of three.
    let two = Edge::new(900.0, 2_000.0, &[&ranges[0], &ranges[1]])?.in_game_of(3)?;
    let inside = model.values(&two)?;
    let found = [value(&inside, 0, "76s")?, value(&inside, 1, "T9s")?];
    assert_eq!(found, PINNED_FOR_TWO, "{found:#x?}");
    // Several threads that ask at once get the same bits.
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| model.values(&edge).map(|values| bits(&values))))
            .collect();
        for thread in threads {
            assert_eq!(thread.join().ok(), Some(Ok(bits(&values))));
        }
    });
    Ok(())
}

const PINNED_ON_THE_LINE: [u64; 4] = [
    0x4088_4e5e_12fc_edec,
    0x4067_4ce9_d6a0_f98f,
    0x4061_5835_baec_c309,
    0x4064_d139_b052_7d25,
];

const PINNED_FOR_TWO: [u64; 2] = [0x406b_9970_ef23_3bc4, 0x4074_b03c_7202_002a];
