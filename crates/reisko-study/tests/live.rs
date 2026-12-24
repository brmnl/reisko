//! Tests of the live solves of the turn and the river from a pack that the
//! tests write from a solve.

mod common;

use common::{JOB_WITH_TURN_BETS, TestResult, precision, shared, written_from};
use reisko_cards::Card;
use reisko_eval::{EquityOptions, equity};
use reisko_postflop::SolveOptions;
use reisko_reader::{PackReader, ReaderError};
use reisko_store::hand_index;
use reisko_study::{
    Evaluated, Evaluation, LaterSpot, Library, LiveOptions, Made, NotCovered, OffTree, PairKind,
    ReferenceKind, StudyError, TurnSolve, TurnSolved, Viewed,
};
use reisko_tree::{Action, Position};

use Action::{AllIn, Bet, Call, Check, Fold};

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

fn king_high() -> Result<[Card; 3], Box<dyn std::error::Error>> {
    cards(["Ks", "7d", "4c"])
}

fn quick() -> LiveOptions {
    LiveOptions::new().with_solve_options(SolveOptions::new().with_max_iterations(40))
}

fn solved(
    library: &Library,
    line: &[Action],
    turn: &str,
) -> Result<TurnSolve, Box<dyn std::error::Error>> {
    match library.solve_turn(king_high()?, line, turn.parse()?, &quick(), |_| false)? {
        TurnSolved::Covered(solve) => Ok(*solve),
        TurnSolved::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

/// The hands of a player in the order of the solver, in the actual cards.
/// The solver of a live solve lists them with their suits renamed.
fn held(solve: &TurnSolve, position: Position) -> Vec<[Card; 2]> {
    let hands = solve.solver().subgame().hands(position).iter();
    let actual: Vec<[Card; 2]> = hands.map(|hand| solve.hand_to_actual(*hand)).collect();
    for (hand, solved) in actual.iter().zip(solve.solver().subgame().hands(position)) {
        assert_eq!(solve.hand_to_solved(*hand), *solved);
    }
    actual
}

fn covered(solve: &TurnSolve, spot: &LaterSpot) -> Result<Evaluation, Box<dyn std::error::Error>> {
    match solve.evaluate(spot)? {
        Evaluated::Covered(evaluation) => Ok(evaluation),
        Evaluated::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

#[test]
fn the_ranges_at_the_turn_are_those_of_the_stored_strategy() -> TestResult {
    let written = shared("live")?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    // The flop as the pack holds it, so that a hand of the job is the hand
    // that the solver numbered.
    let flop = written.job.flops()[0];
    let turn: Card = "2h".parse()?;
    let solve = library.solve_turn(flop, &[Check, Check], turn, &quick(), |_| false)?;
    let solve = solve.covered().ok_or("the line is covered")?;
    assert_eq!(solve.board(), [flop[0], flop[1], flop[2], turn]);
    // The solver has the board in the canonical order of the suits: the
    // renamed flop in ascending order, and the renamed turn card.
    let mut renamed = flop.map(|card| solve.to_solved(card));
    renamed.sort_unstable();
    assert_eq!(
        solve.solver().subgame().board(),
        [renamed[0], renamed[1], renamed[2], solve.to_solved(turn)]
    );
    // Both players checked. A hand comes to the turn with how often it
    // checks: the player out of position at the start of the flop, node 0,
    // and the player in position after the check, node 1.
    let error = precision(written.job.frequency_bits()).frequency_error(4);
    let ids = flop.map(Card::id);
    for (position, node) in [(Position::OutOfPosition, 0), (Position::InPosition, 1)] {
        let table = written
            .tables
            .get(&(written.job.flops()[0], node))
            .ok_or("a table")?;
        let hands = solve.hands(position);
        let mut expected = 0;
        for (hand, weight) in written.job.range(position).iter() {
            let Some(place) = hand_index(ids, hand.map(Card::id)) else {
                continue;
            };
            if hand.contains(&turn) {
                continue;
            }
            // The check is the first action of both decisions.
            let checks = table.frequencies[place * table.actions];
            let found = hands
                .iter()
                .find(|(held, _)| held.contains(&hand[0]) && held.contains(&hand[1]))
                .map_or(0.0, |(_, weight)| *weight);
            assert!(
                (found - weight * checks).abs() <= error + 1e-12,
                "{hand:?}: {found} {checks}"
            );
            if found > 0.0 {
                expected += 1;
            }
        }
        assert_eq!(hands.len(), expected);
        assert!(hands.iter().all(|(_, weight)| *weight > 0.0));
    }
    Ok(())
}

#[test]
fn lines_and_spots_outside_a_live_solve_are_not_covered() -> TestResult {
    let written = shared("live")?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let flop = king_high()?;
    let turn: Card = "2h".parse()?;
    let reason = |line: &[Action]| -> Result<NotCovered, Box<dyn std::error::Error>> {
        match library.solve_turn(flop, line, turn, &quick(), |_| false)? {
            TurnSolved::NotCovered(reason) => Ok(reason),
            TurnSolved::Covered(_) => Err("the line is covered".into()),
        }
    };
    // Lines that do not lead to the turn: one that stops at a decision,
    // one with an action outside the tree, a fold and a called all-in.
    assert_eq!(reason(&[])?, NotCovered::Line(0));
    assert_eq!(reason(&[Check])?, NotCovered::Line(1));
    assert_eq!(reason(&[Check, Bet(50)])?, NotCovered::Line(1));
    assert_eq!(reason(&[Bet(33), Fold])?, NotCovered::Ended);
    assert_eq!(reason(&[AllIn(400), Call])?, NotCovered::Ended);
    assert_eq!(reason(&[Check, Check, Check])?, NotCovered::Line(2));
    assert!(
        library
            .solve_turn(flop, &[Check], turn, &quick(), |_| false)?
            .covered()
            .is_none()
    );
    // Another flop is not in the pack.
    let other = cards(["Qs", "7d", "2c"])?;
    let result = library.solve_turn(other, &[Check, Check], turn, &quick(), |_| false)?;
    assert!(matches!(result, TurnSolved::NotCovered(NotCovered::Flop)));
    // A turn card of the flop is an error.
    let error = library.solve_turn(flop, &[Check, Check], flop[1], &quick(), |_| false);
    assert!(matches!(
        error,
        Err(StudyError::Reader(ReaderError::InvalidCards))
    ));
    // A memory limit that is too small is an error of the solver.
    let tiny = quick().with_memory_limit(16);
    assert_eq!(tiny.memory_limit(), 16);
    assert_eq!(tiny.solve_options().max_iterations(), 40);
    assert_eq!(LiveOptions::default(), LiveOptions::new());
    let error = library.solve_turn(flop, &[Check, Check], turn, &tiny, |_| false);
    assert!(matches!(error, Err(StudyError::Live(_))), "{error:?}");

    let solve = solved(&library, &[Bet(33), Call], "2h")?;
    let aces = cards(["Ah", "Ad"])?;
    let reason = |spot: LaterSpot| -> Result<NotCovered, Box<dyn std::error::Error>> {
        match solve.evaluate(&spot)? {
            Evaluated::NotCovered(reason) => Ok(reason),
            Evaluated::Covered(_) => Err("the spot is covered".into()),
        }
    };
    // The player out of position has no queens.
    assert_eq!(
        reason(LaterSpot::new(cards(["Qh", "Qd"])?))?,
        NotCovered::Hand
    );
    // Actions outside the tree, and a line that goes on after the river.
    assert_eq!(
        reason(LaterSpot::new(aces).after(&[Bet(50)]))?,
        NotCovered::Line(0)
    );
    assert_eq!(
        reason(LaterSpot::new(aces).after(&[Check, Call]))?,
        NotCovered::Line(1)
    );
    // The decision is on the river and the spot has no river card.
    assert_eq!(
        reason(LaterSpot::new(aces).after(&[Check, Check]))?,
        NotCovered::River
    );
    let river: Card = "9s".parse()?;
    // A river card while the turn is not over, and a river that is over.
    assert_eq!(
        reason(LaterSpot::new(aces).on_river(river, &[]))?,
        NotCovered::Line(0)
    );
    let over = LaterSpot::new(aces)
        .after(&[Check, Check])
        .on_river(river, &[Check, Check]);
    assert_eq!(reason(over)?, NotCovered::Ended);
    // A selected action outside the tree.
    assert_eq!(
        reason(LaterSpot::new(aces).selecting(Bet(50)))?,
        NotCovered::Selected
    );
    // A hand or a river card that is on the board is an error.
    for spot in [
        LaterSpot::new(cards(["Ks", "Ad"])?),
        LaterSpot::new(cards(["2h", "Ad"])?),
        LaterSpot::new(aces)
            .after(&[Check, Check])
            .on_river(turn, &[]),
        LaterSpot::new(aces)
            .after(&[Check, Check])
            .on_river(aces[0], &[]),
    ] {
        let error = solve.evaluate(&spot);
        assert!(
            matches!(error, Err(StudyError::Reader(ReaderError::InvalidCards))),
            "{error:?}"
        );
    }
    Ok(())
}

/// Opens the pack of the job with bets on the turn. It is solved once per
/// process.
fn with_turn_bets() -> Result<Library, Box<dyn std::error::Error>> {
    static WRITTEN: std::sync::OnceLock<Result<std::path::PathBuf, String>> =
        std::sync::OnceLock::new();
    let path = WRITTEN.get_or_init(|| {
        written_from("live-turn", JOB_WITH_TURN_BETS)
            .map(|written| written.path)
            .map_err(|error| error.to_string())
    });
    Ok(Library::new(PackReader::open(
        path.as_ref().map_err(Clone::clone)?,
    )?)?)
}

/// Solves the turn after two checks of the flop to 0.2 percent of the pot.
fn turn_after_checks(library: &Library) -> Result<TurnSolve, Box<dyn std::error::Error>> {
    let options = LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.002)
            .with_max_iterations(200),
    );
    let turn: Card = "2h".parse()?;
    let solve = library.solve_turn(king_high()?, &[Check, Check], turn, &options, |_| false)?;
    solve.covered().ok_or_else(|| "the line is covered".into())
}

#[test]
fn a_river_without_bets_is_worth_the_equity_in_the_pot() -> TestResult {
    let library = with_turn_bets()?;
    let flop = king_high()?;
    let turn: Card = "2h".parse()?;
    let solve = turn_after_checks(&library)?;
    // The solver has the cards in the canonical order of the suits. What
    // it lists is renamed to the actual cards, and the river card that it
    // is asked for is renamed for it.
    let solver = solve.solver();
    let hands = held(&solve, Position::OutOfPosition);
    let river: Card = "9s".parse()?;
    assert_ne!(solve.to_solved(river), river);
    assert_eq!(solve.to_actual(solve.to_solved(river)), river);
    // The river after two checks has no bets: a check is the only action,
    // and a hand is worth its exact equity in the pot of 100 against the
    // hands with which the other player comes there.
    let board = [flop[0], flop[1], flop[2], turn, river];
    let mut compared = 0;
    for &hand in &hands {
        if hand.contains(&river) {
            continue;
        }
        let spot = LaterSpot::new(hand)
            .after(&[Check, Check])
            .on_river(river, &[]);
        let evaluation = covered(&solve, &spot)?;
        let [only] = evaluation.actions() else {
            return Err("one action on the river".into());
        };
        assert_eq!((only.action(), evaluation.pot()), (Check, 100));
        assert!((only.frequency() - 1.0).abs() < 1e-12);
        let reach = solver.reach_at(
            evaluation.node(),
            &[solve.to_solved(river)],
            Position::InPosition,
        );
        let other: Vec<([Card; 2], f64)> = held(&solve, Position::InPosition)
            .into_iter()
            .zip(reach.ok_or("the reach")?)
            .filter(|(held, weight)| *weight > 0.0 && !held.contains(&river))
            .collect();
        let against = equity(
            &[vec![(hand, 1.0)], other],
            &board,
            &[],
            &EquityOptions::new(),
        )?;
        let expected = 100.0 * against.players()[0].equity();
        assert!(
            (only.value() - expected).abs() < 1e-6,
            "{hand:?}: {} {expected}",
            only.value()
        );
        compared += 1;
    }
    assert!(compared >= 10, "{compared}");

    Ok(())
}

#[test]
fn a_turn_with_bets_is_evaluated_against_the_live_solver() -> TestResult {
    let library = with_turn_bets()?;
    let flop = king_high()?;
    let turn: Card = "2h".parse()?;
    // A stop check ends the solve at the first check of the exploitability.
    let stopped = library.solve_turn(flop, &[Check, Check], turn, &quick(), |_| true)?;
    let stopped = stopped.covered().ok_or("the line is covered")?;
    assert!(stopped.report().stopped());
    assert!(stopped.report().iterations() < 40);

    let options = LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.002)
            .with_max_iterations(200),
    );
    let solve = library.solve_turn(flop, &[Check, Check], turn, &options, |_| false)?;
    let solve = solve.covered().ok_or("the line is covered")?;
    let report = solve.report();
    assert!(report.converged() && report.exploitability_share() <= 0.002);
    let solver = solve.solver();
    let tree = solver.subgame().tree();

    // The start of the turn: a check or a bet of half the pot of 100.
    let strategy = solver.strategy_at(0, &[]).ok_or("a strategy")?;
    let values = solver.action_values_at(0, &[]).ok_or("values")?;
    // The hands of the solver have the renamed cards, and a spot has the
    // actual cards.
    let hands = held(&solve, Position::OutOfPosition);
    for (index, &hand) in hands.iter().enumerate() {
        let spot = LaterSpot::new(hand).selecting(Check).with_big_blind(20.0);
        let evaluation = covered(&solve, &spot)?;
        let actions: Vec<Action> = evaluation
            .actions()
            .iter()
            .map(reisko_study::ActionResult::action)
            .collect();
        assert_eq!(actions, [Check, Bet(50)]);
        // The numbers are those of the live solver.
        let frequencies = strategy.hand(index).ok_or("the hand")?;
        let worth = values.hand(index).ok_or("the hand")?;
        for (action, (frequency, value)) in evaluation
            .actions()
            .iter()
            .zip(frequencies.iter().zip(&worth))
        {
            assert_eq!(action.frequency().to_bits(), frequency.to_bits());
            assert_eq!(action.value().to_bits(), value.to_bits());
        }
        let best = worth[0].max(worth[1]);
        let loss = evaluation.selected().ok_or("a selected action")?.loss();
        assert!((loss.chips() - (best - worth[0])).abs() < 1e-12);
        assert!((loss.pot_share() - loss.chips() / 100.0).abs() < 1e-12);
        assert_eq!(loss.big_blinds(), Some(loss.chips() / 20.0));
        let reference = evaluation.reference();
        assert_eq!(reference.kind(), ReferenceKind::LiveSolve);
        assert_eq!(
            reference.exploitability_share(),
            Some(report.exploitability_share())
        );
        assert_eq!(
            (reference.job(), reference.generated()),
            ("study-turn", "2026-12-23")
        );
        assert_eq!(reference.solver_version(), env!("CARGO_PKG_VERSION"));
    }

    // After a bet the other player folds or calls, on a pot of 150.
    let queens = cards(["Qh", "Qd"])?;
    let facing = covered(&solve, &LaterSpot::new(queens).after(&[Bet(50)]))?;
    assert_eq!((facing.player(), facing.pot()), (Position::InPosition, 150));
    let actions: Vec<Action> = facing
        .actions()
        .iter()
        .map(reisko_study::ActionResult::action)
        .collect();
    assert_eq!(actions, [Fold, Call]);
    assert_eq!(
        tree.node(facing.node()).map(reisko_tree::Node::pot),
        Some(150)
    );
    // A bet of another size is translated on request.
    let spot = LaterSpot::new(queens).after(&[Bet(70)]);
    assert_eq!(
        solve.evaluate(&spot)?,
        Evaluated::NotCovered(NotCovered::Line(0))
    );
    let translated = covered(&solve, &spot.with_off_tree(OffTree::Translate))?;
    assert!(translated.is_approximate());
    assert_eq!(translated.actions(), facing.actions());

    let river: Card = "9s".parse()?;
    // The river after a bet and a call: a pot of 200 and no more bets. A
    // hand has the numbers of the live solver for that river card.
    let spot = LaterSpot::new(hands[0])
        .after(&[Bet(50), Call])
        .on_river(river, &[]);
    let evaluation = covered(&solve, &spot)?;
    assert_eq!(
        (evaluation.player(), evaluation.pot()),
        (Position::OutOfPosition, 200)
    );
    let worth = solver
        .action_values_at(evaluation.node(), &[solve.to_solved(river)])
        .ok_or("values")?;
    let worth = worth.hand(0).ok_or("the hand")?;
    assert_eq!(
        evaluation.actions()[0].value().to_bits(),
        worth[0].to_bits()
    );
    Ok(())
}

#[test]
fn the_range_at_a_later_decision_is_that_of_the_live_solver() -> TestResult {
    let library = with_turn_bets()?;
    let solve = turn_after_checks(&library)?;
    let solver = solve.solver();
    // The start of the turn: every hand of the player out of position
    // with its weight at the turn, and the numbers of an evaluation.
    let Viewed::Covered(view) = solve.range_view(&[], None)? else {
        return Err("the view is covered".into());
    };
    assert_eq!(
        (view.node(), view.player(), view.pot()),
        (0, Position::OutOfPosition, 100)
    );
    assert_eq!(view.actions(), [Check, Bet(50)]);
    let weights = solve.hands(Position::OutOfPosition);
    assert_eq!(view.hands().len(), weights.len());
    for (row, (hand, weight)) in view.hands().iter().zip(&weights) {
        assert_eq!(row.hand(), *hand);
        assert_eq!(row.weight().to_bits(), weight.to_bits());
        let evaluation = covered(&solve, &LaterSpot::new(*hand))?;
        for (index, action) in evaluation.actions().iter().enumerate() {
            assert_eq!(
                row.frequencies()[index].to_bits(),
                action.frequency().to_bits()
            );
            assert_eq!(row.values()[index].to_bits(), action.value().to_bits());
        }
    }
    // The board is K-7-4-2: aces are an overpair, and seven-six is a pair
    // of sevens, the second card of the board.
    for row in view.hands() {
        let class = reisko_ranges::HandClass::of(row.hand()).to_string();
        let expected = match class.as_str() {
            "AA" => Made::Pair(PairKind::Over),
            "KK" => Made::ThreeOfAKind,
            "AKs" => Made::Pair(PairKind::Top),
            _ => Made::Pair(PairKind::Middle),
        };
        assert_eq!(row.category().made(), expected, "{class}");
    }
    // The summary is how often the range bets, with the weights.
    let summary = view.summary();
    let bets: f64 = view
        .hands()
        .iter()
        .map(|row| row.weight() * row.frequencies()[1])
        .sum();
    assert!((summary[1].frequency() - bets / view.weight()).abs() < 1e-12);

    // After a bet the other player decides, and a hand arrives with its
    // weight at the turn: the player has not acted on the turn yet.
    let Viewed::Covered(facing) = solve.range_view(&[Bet(50)], None)? else {
        return Err("the view is covered".into());
    };
    assert_eq!((facing.player(), facing.pot()), (Position::InPosition, 150));
    let weights = solve.hands(Position::InPosition);
    for (row, (_, weight)) in facing.hands().iter().zip(&weights) {
        assert!((row.weight() - weight).abs() < 1e-12);
    }
    // The player out of position on the river after a bet and a call: a
    // hand arrives with how often it bet, and hands with the river card
    // are left out.
    let river: Card = "9s".parse()?;
    let Viewed::Covered(later) = solve.range_view(&[Bet(50), Call], Some((river, &[])))? else {
        return Err("the view is covered".into());
    };
    assert_eq!(
        (later.player(), later.pot()),
        (Position::OutOfPosition, 200)
    );
    assert!(later.hands().iter().all(|row| !row.hand().contains(&river)));
    let reach = solver
        .reach_at(
            later.node(),
            &[solve.to_solved(river)],
            Position::OutOfPosition,
        )
        .ok_or("the reach")?;
    for row in later.hands() {
        let first = view
            .hands()
            .iter()
            .find(|start| start.hand() == row.hand())
            .ok_or("the hand")?;
        assert!((row.weight() - first.weight() * first.frequencies()[1]).abs() < 1e-9);
    }
    assert!(reach.len() >= later.hands().len());

    // Not covered, as for an evaluation.
    assert_eq!(
        solve.range_view(&[Call], None)?,
        Viewed::NotCovered(NotCovered::Line(0))
    );
    assert_eq!(
        solve.range_view(&[Check, Check], None)?,
        Viewed::NotCovered(NotCovered::River)
    );
    assert_eq!(
        solve.range_view(&[Bet(50), Fold], None)?,
        Viewed::NotCovered(NotCovered::Ended)
    );
    // A size outside the tree is not translated in a view.
    assert_eq!(
        solve.range_view(&[Bet(70)], None)?,
        Viewed::NotCovered(NotCovered::Line(0))
    );
    let turn: Card = "2h".parse()?;
    assert!(
        solve
            .range_view(&[Check, Check], Some((turn, &[])))
            .is_err()
    );
    Ok(())
}

#[test]
fn a_turn_that_no_deal_reaches_is_not_covered() -> TestResult {
    // Both players hold aces only. With an ace on the turn, three aces are
    // left, and every two of them share a card with every other two.
    let job = common::JOB
        .replace("KK+, AKs, 76s", "AA")
        .replace("QQ-JJ, AQs, 98s", "AA")
        .replace("\"Ks 7d 4c\", \"8h 8d 3c\"", "\"Kc 7d 2h\"");
    let written = written_from("live-aces", &job)?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let flop = cards(["Kc", "7d", "2h"])?;
    let result = library.solve_turn(flop, &[Check, Check], "As".parse()?, &quick(), |_| false)?;
    assert!(matches!(
        result,
        TurnSolved::NotCovered(NotCovered::Unreached)
    ));
    // Another turn card leaves deals, and the turn is solved.
    let result = library.solve_turn(flop, &[Check, Check], "5s".parse()?, &quick(), |_| false)?;
    assert!(result.covered().is_some());
    // A flop of three aces is not in the pack. No hand of the ranges fits
    // it, and it is still not covered.
    let aces = cards(["As", "Ah", "Ad"])?;
    assert_eq!(
        library.range_view(aces, &[])?,
        Viewed::NotCovered(NotCovered::Flop)
    );
    assert!(!library.holds(aces)?);
    Ok(())
}
