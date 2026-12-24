//! Tests of the evaluation of a decision against a pack that the tests
//! write from a solve.

mod common;

use common::{TestResult, Written, precision, shared};
use reisko_cards::Card;
use reisko_reader::{PackReader, ReaderError};
use reisko_store::{PackInfo, PackWriter, hand_index};
use reisko_study::{
    Evaluated, Evaluation, Library, NotCovered, OffTree, ReferenceKind, Spot, StudyError,
};
use reisko_tree::{Action, Position};

use Action::{AllIn, Bet, Call, Check, Fold, Raise};

type Opened = (&'static Written, Library);

fn open() -> Result<Opened, Box<dyn std::error::Error>> {
    let written = shared("evaluate")?;
    Ok((written, Library::new(PackReader::open(&written.path)?)?))
}

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

/// The first flop of the job with the suits as the job file writes them.
fn king_high() -> Result<[Card; 3], Box<dyn std::error::Error>> {
    cards(["Ks", "7d", "4c"])
}

fn covered(library: &Library, spot: &Spot) -> Result<Evaluation, Box<dyn std::error::Error>> {
    match library.evaluate(spot)? {
        Evaluated::Covered(evaluation) => Ok(evaluation),
        Evaluated::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

#[test]
fn the_decisions_of_the_flop_are_listed_by_node() -> TestResult {
    let (written, library) = open()?;
    assert_eq!(library.job(), &written.job);
    assert_eq!(library.reader().entries().len(), 2 * 2 * 14);
    let decisions = library.decisions();
    assert_eq!(decisions.len(), 14);
    assert!(
        decisions
            .windows(2)
            .all(|pair| pair[0].node() < pair[1].node())
    );

    // The start of the flop: the player out of position acts on a pot of
    // 100 with 400 behind.
    let root = &decisions[0];
    assert_eq!(
        (root.node(), root.player(), root.pot()),
        (0, Position::OutOfPosition, 100)
    );
    assert_eq!(root.actions(), [Check, Bet(33), Bet(100), AllIn(400)]);
    assert_eq!(root.line(), []);
    assert_eq!(library.decision(&[]), Some(root));

    // After a check and a bet of a third of the pot, the pot is 133 and a
    // raise of the pot is to 33 + 166.
    let facing = library.decision(&[Check, Bet(33)]).ok_or("a decision")?;
    assert_eq!(
        (facing.player(), facing.pot()),
        (Position::OutOfPosition, 133)
    );
    assert_eq!(facing.actions(), [Fold, Call, Raise(199), AllIn(400)]);
    assert_eq!(facing.line(), [Check, Bet(33)]);
    // A line that the tree does not have, and a line that ends the flop.
    assert_eq!(library.decision(&[Bet(50)]), None);
    assert_eq!(library.decision(&[Check, Check]), None);
    Ok(())
}

#[test]
fn values_frequencies_and_losses_are_those_of_the_solver() -> TestResult {
    let (written, library) = open()?;
    let job = &written.job;
    let frequency_error = |actions: usize| precision(job.frequency_bits()).frequency_error(actions);
    let mut checked = 0;
    for &flop in job.flops() {
        let ids = flop.map(Card::id);
        for point in library.decisions() {
            let table = written.tables.get(&(flop, point.node())).ok_or("a table")?;
            // A value is stored within a share of the range of the values
            // of its block.
            let (low, high) = table
                .values
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                    (low.min(*value), high.max(*value))
                });
            let value_error = precision(job.value_bits()).value_error() * (high - low) + 1e-9;
            for (hand, _) in job.range(point.player()).iter() {
                let Some(place) = hand_index(ids, hand.map(Card::id)) else {
                    continue;
                };
                let solved_values = &table.values[place * table.actions..][..table.actions];
                let solved_frequencies =
                    &table.frequencies[place * table.actions..][..table.actions];
                let spot = Spot::new(flop, hand).after(point.line());
                let evaluation = covered(&library, &spot)?;
                assert_eq!(evaluation.node(), point.node());
                assert_eq!(
                    (evaluation.player(), evaluation.pot()),
                    (point.player(), point.pot())
                );
                assert_eq!(evaluation.actions().len(), point.actions().len());
                assert!(evaluation.selected().is_none() && !evaluation.is_approximate());
                let mut total = 0.0;
                let mut value = 0.0;
                for (index, result) in evaluation.actions().iter().enumerate() {
                    assert_eq!(result.action(), point.actions()[index]);
                    let error = (result.frequency() - solved_frequencies[index]).abs();
                    assert!(error <= frequency_error(table.actions) + 1e-12, "{error}");
                    let error = (result.value() - solved_values[index]).abs();
                    assert!(error <= value_error, "{error} above {value_error}");
                    total += result.frequency();
                    value += result.frequency() * result.value();
                }
                assert!((total - 1.0).abs() < 1e-9);
                assert!((evaluation.value() - value).abs() < 1e-9);

                // The best action has the highest stored value, and the
                // loss of an action is the gap to it.
                let stored: Vec<f64> = evaluation
                    .actions()
                    .iter()
                    .map(reisko_study::ActionResult::value)
                    .collect();
                let highest = stored.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                assert!((stored[evaluation.best()] - highest).abs() < 1e-12);
                assert!(
                    stored[..evaluation.best()]
                        .iter()
                        .all(|value| *value < highest)
                );
                let solved_best = solved_values
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max);
                for (index, &action) in point.actions().iter().enumerate() {
                    let evaluation = covered(&library, &spot.clone().selecting(action))?;
                    let selected = evaluation.selected().ok_or("the selected action")?;
                    assert_eq!(selected.index(), index);
                    let loss = selected.loss();
                    assert!(loss.chips() >= 0.0);
                    assert!((loss.chips() - (highest - stored[index])).abs() < 1e-12);
                    // Against the solver: two values, each within the
                    // error of the block.
                    let solved = solved_best - solved_values[index];
                    assert!((loss.chips() - solved).abs() <= 2.0 * value_error);
                    let share = loss.chips() / f64::from(point.pot());
                    assert!((loss.pot_share() - share).abs() < 1e-12);
                    assert_eq!(loss.big_blinds(), None);
                }
                checked += 1;
            }
        }
    }
    // Both ranges have hands on both flops at all 14 decisions.
    assert!(checked > 14 * 2 * 10, "{checked}");
    Ok(())
}

#[test]
fn the_result_states_the_reference_and_its_accuracy() -> TestResult {
    let (written, library) = open()?;
    let flop = king_high()?;
    let spot = Spot::new(flop, cards(["Ah", "Ad"])?)
        .selecting(Check)
        .with_big_blind(20.0);
    assert_eq!((spot.flop(), spot.hand()), (flop, cards(["Ah", "Ad"])?));
    assert_eq!(
        (spot.selected(), spot.off_tree()),
        (Some(Check), OffTree::NotCovered)
    );
    assert_eq!(spot.big_blind(), Some(20.0));
    let evaluation = covered(&library, &spot)?;
    let reference = evaluation.reference();
    assert_eq!(reference.kind(), ReferenceKind::Stored);
    // The exploitability that the solve of this flop reached.
    let share = written.shares.get(&written.job.flops()[0]).copied();
    assert!(share.is_some_and(|share| share > 0.0));
    assert_eq!(reference.exploitability_share(), share);
    assert_eq!(reference.solver_version(), "0.1.0");
    assert_eq!(reference.generated(), "2026-12-23");
    assert_eq!(reference.job(), "study");
    // The loss in big blinds of 20 chips.
    let loss = evaluation.selected().ok_or("the selected action")?.loss();
    let big_blinds = loss.big_blinds().ok_or("big blinds")?;
    assert!((big_blinds - loss.chips() / 20.0).abs() < 1e-12);
    // A big blind of no chips states no loss in big blinds.
    let spot = spot.with_big_blind(0.0);
    let loss = covered(&library, &spot)?
        .selected()
        .ok_or("the selected action")?
        .loss();
    assert_eq!(loss.big_blinds(), None);
    Ok(())
}

#[test]
fn the_suits_of_a_spot_are_the_real_ones() -> TestResult {
    let (_, library) = open()?;
    // The same spot with hearts for spades, spades for diamonds and
    // diamonds for clubs.
    let first = Spot::new(king_high()?, cards(["Ah", "Kd"])?).after(&[Check]);
    let second = Spot::new(cards(["Kh", "7s", "4d"])?, cards(["Ac", "Ks"])?).after(&[Check]);
    // Ace-king suited is in the range of the player out of position only,
    // so the player in position does not hold this hand.
    assert_eq!(
        library.evaluate(&first)?,
        Evaluated::NotCovered(NotCovered::Hand)
    );
    assert_eq!(
        library.evaluate(&second)?,
        Evaluated::NotCovered(NotCovered::Hand)
    );
    let first = Spot::new(king_high()?, cards(["Qh", "Qd"])?).after(&[Check]);
    let second = Spot::new(cards(["Kh", "7s", "4d"])?, cards(["Qc", "Qs"])?).after(&[Check]);
    let (first, second) = (covered(&library, &first)?, covered(&library, &second)?);
    assert_eq!(first, second);
    // The order of the cards does not matter.
    let third = Spot::new(cards(["4d", "Kh", "7s"])?, cards(["Qs", "Qc"])?).after(&[Check]);
    assert_eq!(covered(&library, &third)?, first);
    Ok(())
}

#[test]
fn spots_outside_the_pack_are_not_covered() -> TestResult {
    let (_, library) = open()?;
    let flop = king_high()?;
    let aces = cards(["Ah", "Ad"])?;
    let queens = cards(["Qh", "Qd"])?;
    let reason = |spot: Spot| -> Result<NotCovered, Box<dyn std::error::Error>> {
        match library.evaluate(&spot)? {
            Evaluated::NotCovered(reason) => Ok(reason),
            Evaluated::Covered(_) => Err("the spot is covered".into()),
        }
    };
    // A flop that the pack does not hold.
    let other = cards(["Qs", "7d", "2c"])?;
    assert_eq!(reason(Spot::new(other, aces))?, NotCovered::Flop);
    // A call without a bet, and a bet of a size that the tree does not
    // have.
    assert_eq!(
        reason(Spot::new(flop, aces).after(&[Call]))?,
        NotCovered::Line(0)
    );
    assert_eq!(
        reason(Spot::new(flop, queens).after(&[Bet(50)]))?,
        NotCovered::Line(0)
    );
    assert_eq!(
        reason(Spot::new(flop, aces).after(&[Check, Bet(60)]))?,
        NotCovered::Line(1)
    );
    // Two checks lead to the turn, and a fold ends the hand.
    assert_eq!(
        reason(Spot::new(flop, aces).after(&[Check, Check]))?,
        NotCovered::AfterTheFlop
    );
    let folded = Spot::new(flop, aces).after(&[Bet(33), Fold]);
    assert_eq!(reason(folded)?, NotCovered::AfterTheFlop);
    let beyond = Spot::new(flop, aces).after(&[Bet(33), Call, Check]);
    assert_eq!(reason(beyond)?, NotCovered::AfterTheFlop);
    // The player out of position has no queens.
    assert_eq!(reason(Spot::new(flop, queens))?, NotCovered::Hand);
    // A selected action that the tree does not have.
    assert_eq!(
        reason(Spot::new(flop, aces).selecting(Bet(50)))?,
        NotCovered::Selected
    );
    assert_eq!(
        reason(Spot::new(flop, aces).selecting(Fold))?,
        NotCovered::Selected
    );
    assert_eq!(
        reason(Spot::new(flop, aces).selecting(Raise(199)))?,
        NotCovered::Selected
    );
    assert_eq!(library.evaluate(&Spot::new(other, aces))?.covered(), None);

    // A hand that holds a card of the flop is an error.
    for hand in [
        cards(["Ks", "Kd"])?,
        cards(["Ah", "Ah"])?,
        cards(["Qd", "7d"])?,
    ] {
        let error = library.evaluate(&Spot::new(flop, hand));
        assert!(
            matches!(error, Err(StudyError::Reader(ReaderError::InvalidCards))),
            "{error:?}"
        );
    }
    Ok(())
}

#[test]
fn a_size_outside_the_tree_is_translated_on_request() -> TestResult {
    let (_, library) = open()?;
    let flop = king_high()?;
    let aces = cards(["Ah", "Ad"])?;
    let queens = cards(["Qh", "Qd"])?;
    // The tree has bets of 33 and 100 into a pot of 100, and the all-in of
    // 400. Between 33 and 100 the point of the mapping is at
    // (0.33 + 1 + 0.66) / (0.33 + 1 + 2) of the pot: 59.8 chips.
    for (played, used) in [
        (Bet(10), Bet(33)),
        (Bet(59), Bet(33)),
        (Bet(60), Bet(100)),
        (Bet(90), Bet(100)),
        (Bet(150), Bet(100)),
        (Bet(390), AllIn(400)),
        (Bet(999), AllIn(400)),
    ] {
        let exact = covered(&library, &Spot::new(flop, aces).selecting(used))?;
        let spot = Spot::new(flop, aces)
            .selecting(played)
            .with_off_tree(OffTree::Translate);
        let translated = covered(&library, &spot)?;
        assert!(translated.is_approximate() && !exact.is_approximate());
        let [translation] = translated.translations() else {
            return Err("one translation".into());
        };
        assert_eq!(translation.place(), None);
        assert_eq!(
            (translation.played(), translation.used()),
            (played, used),
            "{played:?}"
        );
        // The numbers are those of the size of the tree.
        assert_eq!(translated.actions(), exact.actions());
        assert_eq!(translated.selected(), exact.selected());
    }
    // A bet of all chips is the all-in of the tree, without a translation.
    let all_in = covered(&library, &Spot::new(flop, aces).selecting(Bet(400)))?;
    assert!(!all_in.is_approximate());
    assert_eq!(all_in.selected().map(|selected| selected.index()), Some(3));

    // A size in the line: the player in position faces a bet of 40, which
    // becomes the bet of 33, and raises to 250, which becomes the raise to
    // 199 of the tree.
    let spot = Spot::new(flop, aces)
        .after(&[Check, Bet(40)])
        .selecting(Raise(250))
        .with_off_tree(OffTree::Translate);
    let translated = covered(&library, &spot)?;
    let exact = Spot::new(flop, aces)
        .after(&[Check, Bet(33)])
        .selecting(Raise(199));
    let exact = covered(&library, &exact)?;
    assert_eq!(translated.node(), exact.node());
    assert_eq!(translated.actions(), exact.actions());
    let places: Vec<Option<usize>> = translated
        .translations()
        .iter()
        .map(reisko_study::Translation::place)
        .collect();
    assert_eq!(places, [Some(1), None]);
    assert_eq!(translated.translations()[0].used(), Bet(33));
    assert_eq!(translated.translations()[1].used(), Raise(199));

    // An action without a size is never translated.
    let spot = Spot::new(flop, queens)
        .after(&[Call])
        .with_off_tree(OffTree::Translate);
    assert_eq!(
        library.evaluate(&spot)?,
        Evaluated::NotCovered(NotCovered::Line(0))
    );
    // A raise where the tree has only a fold and a call cannot be
    // translated.
    let spot = Spot::new(flop, queens)
        .after(&[AllIn(400)])
        .selecting(Raise(800))
        .with_off_tree(OffTree::Translate);
    assert_eq!(
        library.evaluate(&spot)?,
        Evaluated::NotCovered(NotCovered::Selected)
    );
    Ok(())
}

#[test]
fn a_pack_without_a_job_is_refused() -> TestResult {
    // A valid pack whose settings are not a job.
    let info = PackInfo::new("0.1.0", "2026-12-23")
        .with_settings(serde_json::json!({ "tree": "none" }))
        .with_license("CC-BY-4.0")
        .with_origin("Example Lab", "none.json");
    let path = common::path("no-job");
    common::write(&path, &PackWriter::new().finish(&info)?)?;
    let error = Library::new(PackReader::open(&path)?);
    let Err(StudyError::Settings(message)) = error else {
        return Err("the settings are refused".into());
    };
    assert!(message.len() <= 200, "{message}");
    let text = StudyError::Settings(message).to_string();
    assert!(
        text.starts_with("the settings of the manifest are not a job: "),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_size_that_cannot_be_played_is_not_translated() -> TestResult {
    let (_, library) = open()?;
    let flop = king_high()?;
    let aces = cards(["Ah", "Ad"])?;
    let queens = cards(["Qh", "Qd"])?;
    // A size that cannot be played is not translated: a bet of no chips,
    // a raise where there is no bet, a bet into a bet, and a raise that is
    // not more than the call of 33.
    for (line, selected) in [
        (&[][..], Bet(0)),
        (&[][..], Raise(100)),
        (&[Bet(33)][..], Bet(60)),
        (&[Bet(33)][..], Raise(33)),
        (&[Bet(33)][..], Raise(20)),
    ] {
        let hand = if line.is_empty() { aces } else { queens };
        let spot = Spot::new(flop, hand)
            .after(line)
            .selecting(selected)
            .with_off_tree(OffTree::Translate);
        assert_eq!(
            library.evaluate(&spot)?,
            Evaluated::NotCovered(NotCovered::Selected),
            "{selected:?}"
        );
    }
    // The same in a line.
    let spot = Spot::new(flop, queens)
        .after(&[Raise(100)])
        .with_off_tree(OffTree::Translate);
    assert_eq!(
        library.evaluate(&spot)?,
        Evaluated::NotCovered(NotCovered::Line(0))
    );
    // A raise above the call is translated: the tree has the raise to 199.
    let spot = Spot::new(flop, queens)
        .after(&[Bet(33)])
        .selecting(Raise(34))
        .with_off_tree(OffTree::Translate);
    assert_eq!(
        covered(&library, &spot)?.translations()[0].used(),
        Raise(199)
    );
    Ok(())
}

#[test]
fn a_raise_is_compared_with_the_bet_it_faces_not_with_the_call() -> TestResult {
    // A tree with two raises. The player out of position bets 33 and is
    // raised to 199: 166 more to call, and a bet of 199 to match. A raise
    // states the chips of the player on the street after it.
    let job = common::JOB
        .replace("\"max_raises\": 1", "\"max_raises\": 2")
        .replace("\"stack\": 400", "\"stack\": 1000")
        .replace("\"Ks 7d 4c\", \"8h 8d 3c\"", "\"Ks 7d 4c\"");
    let written = common::written_from("evaluate-raises", &job)?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let flop = king_high()?;
    let aces = cards(["Ah", "Ad"])?;
    let line = [Bet(33), Raise(199)];
    let point = library.decision(&line).ok_or("a decision")?;
    assert_eq!((point.to_call(), point.facing()), (166, 199));
    // A raise by the pot would be most of the chips that are left, so the
    // tree has the all-in in its place.
    assert_eq!(point.actions(), [Fold, Call, AllIn(1_000)]);

    // A raise to the bet is a call, and a raise to less is less than a
    // call, also where it is more than the 166 chips of the call.
    for total in [199, 198, 167, 166, 100, 34] {
        let spot = Spot::new(flop, aces)
            .after(&line)
            .selecting(Raise(total))
            .with_off_tree(OffTree::Translate);
        assert_eq!(
            library.evaluate(&spot)?,
            Evaluated::NotCovered(NotCovered::Selected),
            "{total}"
        );
    }
    // One chip more is a raise, and is translated to the size of the tree.
    let spot = Spot::new(flop, aces)
        .after(&line)
        .selecting(Raise(200))
        .with_off_tree(OffTree::Translate);
    assert_eq!(
        covered(&library, &spot)?.translations()[0].used(),
        AllIn(1_000)
    );
    // The same in a line: a raise to the bet does not stand for a raise.
    let queens = cards(["Qh", "Qd"])?;
    let spot = Spot::new(flop, queens)
        .after(&[Bet(33), Raise(199), Raise(199)])
        .with_off_tree(OffTree::Translate);
    assert_eq!(
        library.evaluate(&spot)?,
        Evaluated::NotCovered(NotCovered::Line(2))
    );
    Ok(())
}
