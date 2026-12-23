//! Tests of the position values from a pack that the tests write from a
//! solve.

mod common;

use common::{JOB_WITH_TURN_BETS, TestResult, shared, written_from};
use reisko_cards::Card;
use reisko_preflop::{PreflopConfig, PreflopTree, SolveOptions, solve_heads_up};
use reisko_ranges::HandClass;
use reisko_reader::PackReader;
use reisko_study::{Library, NotCovered, RootValues, StudyError};
use reisko_tree::Position;
use reisko_values::{Edge, EquityModel, PositionValues, ValueKind, class_index};

const CLASSES: usize = HandClass::COUNT;

fn same(first: [Card; 2], second: [Card; 2]) -> bool {
    first.contains(&second[0]) && first.contains(&second[1])
}

#[test]
fn the_values_at_the_start_of_a_flop_are_those_of_the_solver() -> TestResult {
    // The job with 16 bits for frequencies and values: stored numbers are
    // within a few thousandths of a chip of the solver's.
    let precise = written_from("values-precise", JOB_WITH_TURN_BETS)?;
    // The job with 8 bits for frequencies, raises and the all-in. A
    // frequency is within 0.003 of the solver's, and the values of the
    // actions of a hand differ by up to a few hundred chips.
    let coarse = shared("values")?;
    for (written, tolerance) in [(&precise, 0.05), (coarse, 3.0)] {
        let library = Library::new(PackReader::open(&written.path)?)?;
        for &flop in written.job.flops() {
            let RootValues::Covered(values) = library.root_values(flop)? else {
                return Err("the flop is covered".into());
            };
            let expected = written
                .hand_values
                .get(&flop)
                .ok_or("the values of the solver")?;
            for position in [Position::OutOfPosition, Position::InPosition] {
                let (found, solved) = (&values[position.index()], &expected[position.index()]);
                assert_eq!(found.len(), solved.len());
                assert!(found.len() >= 12, "{}", found.len());
                for &(hand, value) in found {
                    let &(_, solved) = solved
                        .iter()
                        .find(|(held, _)| same(*held, hand))
                        .ok_or("a hand of the solver")?;
                    assert!(
                        (value - solved).abs() <= tolerance,
                        "{position:?} {hand:?}: {value} against {solved}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn flops_outside_the_pack_have_no_values() -> TestResult {
    let written = shared("values")?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let other = ["Qs".parse()?, "7d".parse()?, "2c".parse()?];
    assert_eq!(
        library.root_values(other)?,
        RootValues::NotCovered(NotCovered::Flop)
    );
    let twice = ["Qs".parse()?, "Qs".parse()?, "2c".parse()?];
    assert!(matches!(
        library.root_values(twice),
        Err(StudyError::Reader(_))
    ));
    Ok(())
}

#[test]
fn a_class_is_the_mean_over_the_flops_and_its_hands() -> TestResult {
    let written = shared("values")?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let model = EquityModel::new();
    let source = library.position_values(&model)?;
    assert!((source.pot() - 100.0).abs() < 1e-12 && (source.stack() - 400.0).abs() < 1e-12);
    // The pack holds a flop that stands for 24 flops and one that stands
    // for 12, of 22,100.
    assert!((source.coverage() - 36.0 / 22_100.0).abs() < 1e-12);

    // By hand for every class of both ranges: the hands of the class on
    // each flop, times the number of flops that the flop stands for.
    for position in [Position::OutOfPosition, Position::InPosition] {
        let mut sums = vec![(0.0, 0.0); CLASSES];
        for (flop, stands_for) in library.flops() {
            let RootValues::Covered(values) = library.root_values(flop)? else {
                return Err("the flop is covered".into());
            };
            for &(hand, value) in &values[position.index()] {
                let slot = &mut sums[class_index(HandClass::of(hand))];
                slot.0 += f64::from(stands_for) * value;
                slot.1 += f64::from(stands_for);
            }
        }
        let mut stored = 0;
        for (index, class) in HandClass::all().into_iter().enumerate() {
            let (sum, count) = sums[index];
            match source.class(position, class) {
                Some(value) => {
                    assert!((value - sum / count).abs() < 1e-9, "{class}");
                    stored += 1;
                }
                None => assert!(count == 0.0, "{class}"),
            }
        }
        // Each range has four classes: KK+, AKs and 76s, and QQ-JJ, AQs
        // and 98s.
        assert_eq!(stored, 4);
    }
    // Aces are 6 hands on the first flop and 6 on the second:
    // 24 * 6 + 12 * 6 hands in all.
    let aces = "AA".parse::<HandClass>()?;
    assert!(
        source
            .class(Position::OutOfPosition, aces)
            .is_some_and(|value| value > 50.0)
    );
    assert_eq!(source.class(Position::InPosition, aces), None);
    Ok(())
}

#[test]
fn an_edge_gets_the_stored_values_scaled_to_its_pot() -> TestResult {
    let written = shared("values")?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let model = EquityModel::new();
    // The pack holds 36 of 22,100 flops. By default that is too few, and
    // the model answers alone.
    let ones = vec![1.0; CLASSES];
    let edge = Edge::new(500.0, 2_000.0, &[&ones, &ones])?;
    let unused = library.position_values(&model)?;
    assert_eq!(unused.values(&edge)?, model.values(&edge)?);

    let source = library
        .position_values(&model)?
        .with_minimum_coverage(0.001);
    // The pot of the edge is five times the pot of the job, and the stack
    // has the same ratio to it.
    let values = source.values(&edge)?;
    let fallback = model.values(&edge)?;
    // With full ranges some classes have no stored value: a model.
    assert_eq!(values.kind(), ValueKind::Model);
    for (player, position) in [Position::OutOfPosition, Position::InPosition]
        .into_iter()
        .enumerate()
    {
        let found = values.player(player).ok_or("the player")?;
        let other = fallback.player(player).ok_or("the player")?;
        for (index, class) in HandClass::all().into_iter().enumerate() {
            match source.class(position, class) {
                Some(stored) => assert!((found[index] - 5.0 * stored).abs() < 1e-9, "{class}"),
                None => assert!((found[index] - other[index]).abs() < 1e-12, "{class}"),
            }
        }
    }
    // Ranges that hold only classes of the job: every value is stored.
    let range = |names: &[&str]| -> Result<Vec<f64>, Box<dyn std::error::Error>> {
        let mut range = vec![0.0; CLASSES];
        for name in names {
            range[class_index(name.parse::<HandClass>()?)] = 1.0;
        }
        Ok(range)
    };
    let (first, second) = (range(&["AA", "AKs"])?, range(&["QQ", "98s"])?);
    let narrow = Edge::new(500.0, 2_000.0, &[&first, &second])?;
    assert_eq!(source.values(&narrow)?.kind(), ValueKind::Solved);
    // A class outside the job in one range makes the result a model.
    let wide = range(&["QQ", "TT"])?;
    let mixed = Edge::new(500.0, 2_000.0, &[&first, &wide])?;
    assert_eq!(source.values(&mixed)?.kind(), ValueKind::Model);

    // A stack of another ratio to the pot, within the tolerance and
    // outside it, and an edge of three players.
    let close = Edge::new(500.0, 2_030.0, &[&first, &second])?;
    assert_eq!(source.values(&close)?.kind(), ValueKind::Solved);
    let far = Edge::new(500.0, 2_100.0, &[&first, &second])?;
    assert_eq!(source.values(&far)?, model.values(&far)?);
    let wider = source.clone().with_tolerance(0.1);
    assert_eq!(wider.values(&far)?.kind(), ValueKind::Solved);
    let three = Edge::new(500.0, 2_000.0, &[&ones, &ones, &ones])?;
    assert_eq!(source.values(&three)?, model.values(&three)?);
    assert!(format!("{source:?}").contains("coverage"));
    Ok(())
}

#[test]
fn the_heads_up_preflop_solver_takes_its_flops_from_a_pack() -> TestResult {
    let written = shared("values")?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let model = EquityModel::new();
    let source = library
        .position_values(&model)?
        .with_minimum_coverage(0.001);
    // Blinds of 50 and 100 and stacks of 2,250: after an open to 250 and a
    // call the pot is 500 and the stacks are 2,000, which is the ratio of
    // the job. The other flops of the tree have other ratios.
    let tree = PreflopTree::build(&PreflopConfig::new(2, 2_250, 50, 100)?)?;
    let options = SolveOptions::new().with_target(0.0).with_max_iterations(20);
    let with_pack = solve_heads_up(&tree, &source, &options)?;
    let with_model = solve_heads_up(&tree, &model, &options)?;
    assert_eq!(with_pack.iterations(), 20);
    // The values of the pack change the solve.
    assert_ne!(with_pack.values(), with_model.values());
    // The same input gives the same output.
    assert_eq!(solve_heads_up(&tree, &source, &options)?, with_pack);
    Ok(())
}
