//! Tests of the reports across flops and of the spot sampler against a
//! pack that the tests write from a solve.

mod common;

use common::{TestResult, Written, shared};
use proptest::prelude::*;
use reisko_cards::{Card, Rank};
use reisko_reader::PackReader;
use reisko_study::{
    Evaluated, FlopType, Library, NotCovered, Report, Reported, SpotFilter, SuitPattern, Viewed,
};
use reisko_tree::{Action, Position};

use Action::{Bet, Call, Check};

fn open() -> Result<(&'static Written, Library), Box<dyn std::error::Error>> {
    let written = shared("report")?;
    Ok((written, Library::new(PackReader::open(&written.path)?)?))
}

fn report(library: &Library, line: &[Action]) -> Result<Report, Box<dyn std::error::Error>> {
    match library.report(line)? {
        Reported::Covered(report) => Ok(report),
        Reported::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

#[test]
fn the_flops_of_a_pack_stand_for_their_actual_flops() -> TestResult {
    let (written, library) = open()?;
    let flops = library.flops();
    // The pack holds a flop of three ranks and three suits, which stands
    // for 4 * 3 * 2 = 24 flops, and a flop with a pair, which stands for
    // 6 pairs of suits times 2 suits for the third card: 12 flops.
    let mut expected: Vec<([Card; 3], u32)> = written
        .job
        .flops()
        .iter()
        .map(|&flop| {
            (
                flop,
                if FlopType::of(flop).is_paired() {
                    12
                } else {
                    24
                },
            )
        })
        .collect();
    expected.sort_by_key(|(flop, _)| flop.map(Card::id));
    assert_eq!(flops, expected);
    let types: Vec<FlopType> = flops.iter().map(|(flop, _)| FlopType::of(*flop)).collect();
    assert!(
        types
            .iter()
            .all(|flop_type| flop_type.suits() == SuitPattern::Rainbow)
    );
    assert!(types.iter().all(|flop_type| !flop_type.is_connected()));
    let high: Vec<Rank> = types.iter().map(FlopType::high_card).collect();
    assert!(high.contains(&Rank::King) && high.contains(&Rank::Eight));
    Ok(())
}

#[test]
fn a_report_is_the_sum_of_its_flops() -> TestResult {
    let (_, library) = open()?;
    for point in library.decisions() {
        let report = report(&library, point.line())?;
        assert_eq!(
            (report.node(), report.player(), report.pot()),
            (point.node(), point.player(), point.pot())
        );
        assert_eq!(report.actions(), point.actions());
        assert_eq!(report.flops().len(), 2);
        let total = report.total();
        let mut weight = 0.0;
        let mut taken = vec![0.0; report.actions().len()];
        for line in report.flops() {
            // A flop of the report is the view of the range on that flop,
            // times the number of flops it stands for.
            let Viewed::Covered(view) = library.range_view(line.flop(), point.line())? else {
                return Err("the view is covered".into());
            };
            let count = f64::from(line.stands_for());
            assert!((line.totals().weight() - count * view.weight()).abs() < 1e-9);
            assert_eq!(line.flop_type(), FlopType::of(line.flop()));
            for (index, summary) in view.summary().iter().enumerate() {
                if let Some(frequency) = line.totals().frequency(index) {
                    assert!((frequency - summary.frequency()).abs() < 1e-9);
                }
                taken[index] += line.totals().taken()[index];
            }
            // The mean value of a hand at the decision.
            let value: f64 = view
                .hands()
                .iter()
                .map(|row| {
                    let hand: f64 = row
                        .frequencies()
                        .iter()
                        .zip(row.values())
                        .map(|(f, v)| f * v)
                        .sum();
                    row.weight() * hand
                })
                .sum();
            if let Some(mean) = line.totals().mean_value() {
                assert!((mean - value / view.weight()).abs() < 1e-6);
            }
            weight += line.totals().weight();
        }
        assert!((total.weight() - weight).abs() < 1e-9);
        for (index, taken) in taken.iter().enumerate() {
            assert!((total.taken()[index] - taken).abs() < 1e-9);
        }
        // The frequencies of the actions sum to one.
        if weight > 0.0 {
            let sum: f64 = (0..report.actions().len())
                .filter_map(|index| total.frequency(index))
                .sum();
            assert!((sum - 1.0).abs() < 1e-9, "{sum}");
        }
        assert_eq!(total.frequency(report.actions().len()), None);

        // The flops with a pair and the flops without one are all flops.
        let paired = report.over(FlopType::is_paired);
        let unpaired = report.over(|flop_type| !flop_type.is_paired());
        assert!((paired.weight() + unpaired.weight() - weight).abs() < 1e-9);
        for index in 0..report.actions().len() {
            let sum = paired.taken()[index] + unpaired.taken()[index];
            assert!((sum - total.taken()[index]).abs() < 1e-9);
        }
        // No flop of the pack has one suit.
        let monotone = report.over(FlopType::is_monotone);
        assert_eq!(
            (
                monotone.weight(),
                monotone.frequency(0),
                monotone.mean_value()
            ),
            (0.0, None, None)
        );
    }
    Ok(())
}

#[test]
fn the_weights_of_a_report_are_checked_by_hand_at_the_start_of_the_flop() -> TestResult {
    let (_, library) = open()?;
    let report = report(&library, &[])?;
    // The range out of position is KK+, AKs and 76s. On Ks 7d 4c it has
    // 3 + 6 + 3 + 3 = 15 hands, and the flop stands for 24 flops. On
    // 8h 8d 3c it has 6 + 6 + 4 + 4 = 20 hands, and the flop stands for 12.
    let weights: Vec<(bool, f64)> = report
        .flops()
        .iter()
        .map(|line| (line.flop_type().is_paired(), line.totals().weight()))
        .collect();
    assert!(weights.contains(&(false, 24.0 * 15.0)), "{weights:?}");
    assert!(weights.contains(&(true, 12.0 * 20.0)), "{weights:?}");
    assert!((report.total().weight() - 600.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn a_report_outside_the_pack_is_not_covered() -> TestResult {
    let (_, library) = open()?;
    assert_eq!(
        library.report(&[Call])?,
        Reported::NotCovered(NotCovered::Line(0))
    );
    assert_eq!(
        library.report(&[Check, Check])?,
        Reported::NotCovered(NotCovered::AfterTheFlop)
    );
    assert_eq!(library.report(&[Bet(50)])?.covered(), None);
    Ok(())
}

#[test]
fn the_sampler_is_reproducible_and_follows_the_filter() -> TestResult {
    let (_, library) = open()?;
    let everything = SpotFilter::new();
    let spots = library.sample(&everything, 200, 7)?;
    assert_eq!(spots.len(), 200);
    assert_eq!(library.sample(&everything, 200, 7)?, spots);
    assert_ne!(library.sample(&everything, 200, 8)?, spots);
    // A shorter sample is the start of a longer one.
    assert_eq!(library.sample(&everything, 50, 7)?[..], spots[..50]);
    for sampled in &spots {
        // A sampled spot is covered, and its gap is the one of its values.
        let Evaluated::Covered(evaluation) = library.evaluate(sampled.spot())? else {
            return Err("a sampled spot is covered".into());
        };
        assert_eq!(evaluation.node(), sampled.node());
        assert_eq!(sampled.flop_type(), FlopType::of(sampled.spot().flop()));
        let mut values: Vec<f64> = evaluation
            .actions()
            .iter()
            .map(reisko_study::ActionResult::value)
            .collect();
        values.sort_by(|first, second| second.total_cmp(first));
        let gap = (values[0] - values[1]) / f64::from(evaluation.pot());
        assert!(
            sampled
                .gap()
                .is_some_and(|found| (found - gap).abs() < 1e-12)
        );
    }
    // The flop without a pair stands for twice as many flops. With 200
    // draws about 133 are on it. The standard deviation is 6.7.
    let unpaired = spots
        .iter()
        .filter(|sampled| !sampled.flop_type().is_paired())
        .count();
    assert!((105..=160).contains(&unpaired), "{unpaired}");
    // Every decision of the flop is drawn.
    let mut nodes: Vec<usize> = spots.iter().map(reisko_study::SampledSpot::node).collect();
    nodes.sort_unstable();
    nodes.dedup();
    assert_eq!(nodes.len(), library.decisions().len());

    // A filter by player, line, flop type and difficulty.
    let filter = SpotFilter::new()
        .with_position(Position::InPosition)
        .with_lines(&[vec![Check], vec![Bet(33)]])
        .with_paired(true)
        .with_high_card(Rank::Six, Rank::Nine)
        .with_gap(0.0, 0.3);
    assert_eq!(filter.position(), Some(Position::InPosition));
    assert_eq!(filter.lines().map(<[Vec<Action>]>::len), Some(2));
    assert_eq!(filter.gap(), Some((0.0, 0.3)));
    let spots = library.sample(&filter, 60, 1)?;
    assert_ne!(spots, Vec::new());
    for sampled in &spots {
        let line = sampled.spot().line();
        assert!(line == [Check] || line == [Bet(33)], "{line:?}");
        assert!(sampled.flop_type().is_paired());
        assert_eq!(sampled.flop_type().high_card(), Rank::Eight);
        assert!(sampled.gap().is_some_and(|gap| (0.0..=0.3).contains(&gap)));
    }

    // Filters that accept nothing give no spots.
    for filter in [
        SpotFilter::new().with_monotone(true),
        SpotFilter::new().with_connected(true),
        SpotFilter::new().with_high_card(Rank::Ace, Rank::Ace),
        SpotFilter::new().with_lines(&[vec![Bet(50)]]),
        SpotFilter::new().with_gap(5.0, 9.0),
    ] {
        assert_eq!(library.sample(&filter, 10, 1)?, Vec::new(), "{filter:?}");
    }
    assert_eq!(library.sample(&everything, 0, 1)?, Vec::new());
    // A count far above what a filter accepts is no problem.
    let nothing = SpotFilter::new().with_monotone(true);
    assert_eq!(library.sample(&nothing, usize::MAX, 1)?, Vec::new());
    // The other settings of the flop type accept both flops.
    let both = SpotFilter::new().with_monotone(false).with_connected(false);
    assert_eq!(library.sample(&both, 20, 1)?.len(), 20);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn sampled_spots_follow_the_filter_for_every_seed(
        seed in any::<u64>(),
        count in 0usize..30,
        position in proptest::option::of(any::<bool>()),
        paired in proptest::option::of(any::<bool>()),
        largest in proptest::option::of(0.0f64..0.5),
    ) {
        let fail = |error: &dyn std::fmt::Display| TestCaseError::fail(error.to_string());
        let written = shared("report").map_err(|error| fail(&error))?;
        let reader = PackReader::open(&written.path).map_err(|error| fail(&error))?;
        let library = Library::new(reader).map_err(|error| fail(&error))?;
        let mut filter = SpotFilter::new();
        let position = position.map(|first| if first { Position::OutOfPosition } else { Position::InPosition });
        if let Some(position) = position {
            filter = filter.with_position(position);
        }
        if let Some(paired) = paired {
            filter = filter.with_paired(paired);
        }
        if let Some(largest) = largest {
            filter = filter.with_gap(0.0, largest);
        }
        let spots = library.sample(&filter, count, seed).map_err(|error| fail(&error))?;
        prop_assert!(spots.len() <= count);
        prop_assert_eq!(&library.sample(&filter, count, seed).map_err(|error| fail(&error))?, &spots);
        for sampled in &spots {
            let evaluated = library.evaluate(sampled.spot()).map_err(|error| fail(&error))?;
            let Evaluated::Covered(evaluation) = evaluated else {
                return Err(TestCaseError::fail("a sampled spot is covered"));
            };
            prop_assert!(position.is_none_or(|position| position == evaluation.player()));
            prop_assert!(paired.is_none_or(|paired| paired == sampled.flop_type().is_paired()));
            prop_assert!(filter.accepts_flop(&sampled.flop_type()));
            if let Some(largest) = largest {
                prop_assert!(sampled.gap().is_some_and(|gap| (0.0..=largest).contains(&gap)));
            }
        }
    }
}
