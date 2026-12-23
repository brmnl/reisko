//! Tests of the range views against a pack that the tests write from a
//! solve.

mod common;

use common::{TestResult, Written, shared};
use reisko_cards::Card;
use reisko_ranges::HandClass;
use reisko_reader::{PackReader, ReaderError};
use reisko_study::{
    Evaluated, Group, Library, Made, NotCovered, PairKind, RangeView, Spot, StudyError, Viewed,
};
use reisko_tree::{Action, Position};

use Action::{Bet, Call, Check, Fold};

fn open() -> Result<(&'static Written, Library), Box<dyn std::error::Error>> {
    let written = shared("range-view")?;
    Ok((written, Library::new(PackReader::open(&written.path)?)?))
}

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

fn view(
    library: &Library,
    flop: [Card; 3],
    line: &[Action],
) -> Result<RangeView, Box<dyn std::error::Error>> {
    match library.range_view(flop, line)? {
        Viewed::Covered(view) => Ok(view),
        Viewed::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

#[test]
fn the_view_at_the_start_of_the_flop_lists_the_range_by_hand_and_class() -> TestResult {
    let (_, library) = open()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let view = view(&library, flop, &[])?;
    assert_eq!(
        (view.node(), view.player(), view.pot()),
        (0, Position::OutOfPosition, 100)
    );
    assert_eq!(view.actions().len(), 4);
    // The range out of position is KK+, AKs and 76s. The king of spades
    // and the seven of diamonds are on the flop: 3 kings, 6 aces, 3
    // ace-king suited and 3 seven-six suited are left.
    assert_eq!(view.hands().len(), 3 + 6 + 3 + 3);
    let names: Vec<String> = view
        .classes()
        .iter()
        .map(|row| row.class().to_string())
        .collect();
    assert_eq!(names, ["AA", "AKs", "KK", "76s"]);
    let counts: Vec<usize> = view
        .classes()
        .iter()
        .map(reisko_study::ClassRow::hands)
        .collect();
    assert_eq!(counts, [6, 3, 3, 3]);
    // At the start every hand has its weight of the range: 1.
    assert!(
        view.hands()
            .iter()
            .all(|row| (row.weight() - 1.0).abs() < 1e-12)
    );
    assert!((view.weight() - 15.0).abs() < 1e-12);

    // A row holds what the evaluation of the hand gives.
    for row in view.hands() {
        let evaluated = library.evaluate(&Spot::new(flop, row.hand()))?;
        let Evaluated::Covered(evaluation) = evaluated else {
            return Err("a hand of the range is covered".into());
        };
        for (index, action) in evaluation.actions().iter().enumerate() {
            assert_eq!(
                row.frequencies()[index].to_bits(),
                action.frequency().to_bits()
            );
            assert_eq!(row.values()[index].to_bits(), action.value().to_bits());
        }
    }

    // The categories, checked by hand: aces are an overpair, kings a set,
    // ace-king is top pair, and seven-six is middle pair.
    for row in view.hands() {
        let expected = match HandClass::of(row.hand()).to_string().as_str() {
            "AA" => Made::Pair(PairKind::Over),
            "KK" => Made::ThreeOfAKind,
            "AKs" => Made::Pair(PairKind::Top),
            _ => Made::Pair(PairKind::Middle),
        };
        assert_eq!(row.category().made(), expected, "{:?}", row.hand());
    }
    assert_eq!(view.group(Group::Made).count(), 15);
    assert_eq!(
        view.group(Group::Draw).count() + view.group(Group::Nothing).count(),
        0
    );
    Ok(())
}

#[test]
fn groups_are_checked_by_hand_on_the_other_flop() -> TestResult {
    let (_, library) = open()?;
    // On 8h 8d 3c the player in position holds QQ-JJ, AQs and 98s after a
    // check. Queens and jacks are two pair with the eights. Ace-queen has
    // nothing: the pair is on the flop. Nine-eight has three eights, and
    // two of its four hands hold an eight of the flop.
    let flop = cards(["8h", "8d", "3c"])?;
    let view = view(&library, flop, &[Check])?;
    assert_eq!(view.player(), Position::InPosition);
    assert_eq!(view.hands().len(), 6 + 6 + 4 + 2);
    let group = |group: Group| -> Vec<String> {
        let mut classes: Vec<String> = view
            .group(group)
            .map(|row| HandClass::of(row.hand()).to_string())
            .collect();
        classes.dedup();
        classes
    };
    assert_eq!(group(Group::Made), ["QQ", "JJ", "98s"]);
    assert_eq!(group(Group::Nothing), ["AQs"]);
    assert_eq!(group(Group::Draw), Vec::<String>::new());
    assert_eq!(view.group(Group::Made).count(), 14);
    assert_eq!(view.group(Group::Nothing).count(), 4);
    let trips = view
        .group(Group::Made)
        .filter(|row| row.category().made() == Made::ThreeOfAKind);
    assert_eq!(trips.count(), 2);
    Ok(())
}

#[test]
fn classes_and_the_summary_add_up_to_the_hands() -> TestResult {
    let (written, library) = open()?;
    for &flop in written.job.flops() {
        for point in library.decisions() {
            let view = view(&library, flop, point.line())?;
            assert_eq!(
                (view.node(), view.actions()),
                (point.node(), point.actions())
            );
            let actions = view.actions().len();
            let summary = view.summary();
            assert_eq!(summary.len(), actions);
            let weight = view.weight();
            let mut total = 0.0;
            for (index, action) in summary.iter().enumerate() {
                assert_eq!(action.action(), view.actions()[index]);
                // The sum over the hands and the sum over the classes.
                let by_hand: f64 = view
                    .hands()
                    .iter()
                    .map(|row| row.weight() * row.frequencies()[index])
                    .sum();
                let by_class: f64 = view
                    .classes()
                    .iter()
                    .map(|row| row.weight() * row.frequencies()[index])
                    .sum();
                assert!((by_hand - by_class).abs() < 1e-9, "{by_hand} {by_class}");
                let values: f64 = view
                    .hands()
                    .iter()
                    .map(|row| row.weight() * row.values()[index])
                    .sum();
                let class_values: f64 = view
                    .classes()
                    .iter()
                    .map(|row| row.weight() * row.values()[index])
                    .sum();
                assert!(
                    (values - class_values).abs() < 1e-6,
                    "{values} {class_values}"
                );
                if weight > 0.0 {
                    assert!((action.frequency() - by_hand / weight).abs() < 1e-12);
                }
                total += action.frequency();
                // The shares of the groups sum to one if the action is
                // taken, and each is the part of its group.
                let shares: f64 = Group::ALL.iter().map(|group| action.share(*group)).sum();
                if by_hand > 0.0 {
                    assert!((shares - 1.0).abs() < 1e-9);
                    for group in Group::ALL {
                        let part: f64 = view
                            .group(group)
                            .map(|row| row.weight() * row.frequencies()[index])
                            .sum();
                        assert!((action.share(group) - part / by_hand).abs() < 1e-12);
                    }
                } else {
                    assert!(shares.abs() < 1e-12);
                }
            }
            if weight > 0.0 {
                assert!((total - 1.0).abs() < 1e-9, "{total}");
            }
            let hands: usize = view
                .classes()
                .iter()
                .map(reisko_study::ClassRow::hands)
                .sum();
            assert_eq!(hands, view.hands().len());
            let class_weight: f64 = view
                .classes()
                .iter()
                .map(reisko_study::ClassRow::weight)
                .sum();
            assert!((class_weight - weight).abs() < 1e-9);
        }
    }
    Ok(())
}

#[test]
fn a_hand_counts_with_how_often_it_takes_the_line() -> TestResult {
    let (_, library) = open()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    // The player out of position checks, faces a bet of 33 and decides
    // again. A hand arrives with its frequency of the check.
    let root = view(&library, flop, &[])?;
    let later = view(&library, flop, &[Check, Bet(33)])?;
    assert_eq!(later.player(), Position::OutOfPosition);
    assert_eq!(later.hands().len(), root.hands().len());
    let check = root
        .actions()
        .iter()
        .position(|action| *action == Check)
        .ok_or("a check")?;
    for (first, second) in root.hands().iter().zip(later.hands()) {
        assert_eq!(first.hand(), second.hand());
        assert!((second.weight() - first.frequencies()[check]).abs() < 1e-12);
    }
    // The range that arrives is what the summary of the check says.
    let share = root.summary()[check].frequency();
    assert!((later.weight() - share * root.weight()).abs() < 1e-9);
    // The other player has acted once on this line, with a bet.
    let facing = view(&library, flop, &[Check])?;
    let bet = facing
        .actions()
        .iter()
        .position(|action| *action == Bet(33))
        .ok_or("a bet")?;
    let after = view(&library, flop, &[Check, Bet(33), Call])
        .err()
        .map(|error| error.to_string());
    assert_eq!(after.as_deref(), Some("not covered: AfterTheFlop"));
    assert!(facing.summary()[bet].frequency() >= 0.0);
    Ok(())
}

#[test]
fn views_outside_the_pack_are_not_covered() -> TestResult {
    let (_, library) = open()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let reason =
        |flop: [Card; 3], line: &[Action]| -> Result<NotCovered, Box<dyn std::error::Error>> {
            match library.range_view(flop, line)? {
                Viewed::NotCovered(reason) => Ok(reason),
                Viewed::Covered(_) => Err("the view is covered".into()),
            }
        };
    assert_eq!(reason(cards(["Qs", "7d", "2c"])?, &[])?, NotCovered::Flop);
    assert_eq!(reason(flop, &[Call])?, NotCovered::Line(0));
    assert_eq!(reason(flop, &[Check, Bet(50)])?, NotCovered::Line(1));
    assert_eq!(reason(flop, &[Check, Check])?, NotCovered::AfterTheFlop);
    assert_eq!(reason(flop, &[Bet(33), Fold])?, NotCovered::AfterTheFlop);
    assert_eq!(
        library
            .range_view(cards(["Qs", "7d", "2c"])?, &[])?
            .covered(),
        None
    );
    // A flop with a card twice is an error.
    let error = library.range_view(cards(["Ks", "Ks", "4c"])?, &[]);
    assert!(
        matches!(error, Err(StudyError::Reader(ReaderError::InvalidCards))),
        "{error:?}"
    );
    // A flop with other suits gives the same view with the suits renamed.
    let renamed = view(&library, cards(["Kh", "7s", "4d"])?, &[])?;
    let plain = view(&library, flop, &[])?;
    assert_eq!(renamed.summary(), plain.summary());
    Ok(())
}
