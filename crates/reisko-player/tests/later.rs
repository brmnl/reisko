//! Tests of the strategy player on the turn and the river, against a live
//! solve from a pack that the tests write.

// The helper of the study crate solves a small job and writes its pack.
#[path = "../../reisko-study/tests/common/mod.rs"]
mod common;

use common::{
    JOB_WITH_TURN_BETS, TestResult, generated, job_with_river_bets, job_with_turn_values, renamed,
    written_from,
};
use reisko_cards::{Card, SuitPermutation};
use reisko_player::{Choice, Played, Player, Profile};
use reisko_postflop::SolveOptions;
use reisko_reader::PackReader;
use reisko_study::{
    Evaluated, Group, HandCategory, LaterSpot, Library, LiveOptions, NotCovered, ReferenceKind,
    StudyError, TurnSolve,
};
use reisko_tree::{Action, Position};

use Action::{Bet, Call, Check, Fold};

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

/// Solves the turn `2h` after two checks on `Ks 7d 4c`, in the job with a
/// bet of half the pot on the turn.
fn turn() -> Result<TurnSolve, Box<dyn std::error::Error>> {
    let written = written_from("player-later", JOB_WITH_TURN_BETS)?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let options = LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.002)
            .with_max_iterations(200),
    );
    let flop = cards(["Ks", "7d", "4c"])?;
    let solve = library.solve_turn(flop, &[Check, Check], "2h".parse()?, &options, |_| false)?;
    solve.covered().ok_or_else(|| "the line is covered".into())
}

#[test]
fn the_player_follows_the_live_solve_on_the_turn_and_the_river() -> TestResult {
    let solve = turn()?;
    // The hands in the actual cards.
    let hands: Vec<[Card; 2]> = solve
        .hands(Position::OutOfPosition)
        .into_iter()
        .map(|(hand, _)| hand)
        .collect();
    // The hand whose strategy at the start of the turn is the most mixed.
    let mut mixed: Option<([Card; 2], Vec<f64>)> = None;
    for &hand in &hands {
        let Evaluated::Covered(evaluation) = solve.evaluate(&LaterSpot::new(hand))? else {
            continue;
        };
        let frequencies: Vec<f64> = evaluation
            .actions()
            .iter()
            .map(reisko_study::ActionResult::frequency)
            .collect();
        let largest = frequencies.iter().copied().fold(0.0, f64::max);
        if mixed
            .as_ref()
            .is_none_or(|(_, found)| largest < found.iter().copied().fold(0.0, f64::max))
        {
            mixed = Some((hand, frequencies));
        }
    }
    let (hand, frequencies) = mixed.ok_or("a hand")?;
    let player = Player::new(21);
    let deals = 3_000u32;
    let mut counts = vec![0u32; frequencies.len()];
    for deal in 0..deals {
        let choice = player.act_later(&solve, hand, &[], None, u64::from(deal))?;
        let choice = choice.chosen().ok_or("the spot is covered")?;
        assert_eq!(choice.actions(), [Check, Bet(50)]);
        assert_eq!(choice.reference(), &frequencies[..]);
        // The pack of this job holds no values for a safe re-solve.
        assert_eq!(choice.reference_kind(), ReferenceKind::LiveSolve);
        assert_eq!(choice.frequencies(), &frequencies[..]);
        assert_eq!((choice.line(), choice.mapped()), (&[][..], &[][..]));
        counts[choice.index()] += 1;
        if deal < 20 {
            let again = player.act_later(&solve, hand, &[], None, u64::from(deal))?;
            assert_eq!(again.chosen(), Some(choice));
        }
    }
    for (count, frequency) in counts.iter().zip(&frequencies) {
        let mean = f64::from(deals) * frequency;
        let deviation = (f64::from(deals) * frequency * (1.0 - frequency)).sqrt();
        assert!(
            (f64::from(*count) - mean).abs() <= 4.0 * deviation + 1.0,
            "{counts:?} {frequencies:?}"
        );
    }

    // A bet of 70 where the tree has the bet of 50: the other player faces
    // the size of the tree, and the bet stays mapped on the river.
    let queens = cards(["Qh", "Qd"])?;
    let facing = player.act_later(&solve, queens, &[Bet(70)], None, 4)?;
    let facing = facing.chosen().ok_or("the spot is covered")?;
    assert_eq!(
        (facing.actions(), facing.line()),
        (&[Fold, Call][..], &[Bet(50)][..])
    );
    let [mapped] = facing.mapped() else {
        return Err("one mapped size".into());
    };
    assert_eq!(
        (mapped.place(), mapped.played(), mapped.used()),
        (0, Bet(70), Bet(50))
    );
    // The river after the bet and a call has no bets: a check is the only
    // action.
    let river: Card = "9s".parse()?;
    let later = player.act_later(&solve, hands[0], &[Bet(70), Call], Some((river, &[])), 4)?;
    let later = later.chosen().ok_or("the spot is covered")?;
    assert_eq!(
        (later.action(), later.line()),
        (Check, &[Bet(50), Call][..])
    );
    assert_eq!(later.mapped(), [*mapped]);
    // The player in position after a check on that river.
    let last = player.act_later(&solve, queens, &[Bet(50), Call], Some((river, &[Check])), 4)?;
    let last = last.chosen().ok_or("the spot is covered")?;
    assert_eq!(
        (last.action(), last.line()),
        (Check, &[Bet(50), Call, Check][..])
    );
    Ok(())
}

#[test]
fn a_profile_looks_at_the_board_of_the_decision() -> TestResult {
    let solve = turn()?;
    // The actual board. The solver has it with its suits renamed.
    let board = solve.board().to_vec();
    let never_bluffs = Player::new(3).with_profile(Profile::new(1.0, 1.0, 0.0)?);
    let reference = Player::new(3);
    let mut without_a_made_hand = 0;
    for position in [Position::OutOfPosition, Position::InPosition] {
        let line: &[Action] = if position == Position::OutOfPosition {
            &[]
        } else {
            &[Check]
        };
        for (hand, _) in solve.hands(position) {
            let stored = reference
                .act_later(&solve, hand, line, None, 9)?
                .chosen()
                .ok_or("covered")?;
            let adjusted = never_bluffs
                .act_later(&solve, hand, line, None, 9)?
                .chosen()
                .ok_or("covered")?;
            assert_eq!(adjusted.reference(), stored.frequencies());
            let category = HandCategory::on_board(&board, hand).ok_or("a category")?;
            if category.group() == Group::Made {
                // A made hand plays the reference.
                assert_eq!(adjusted.frequencies(), stored.frequencies());
                continue;
            }
            without_a_made_hand += 1;
            // Without a made hand the bet goes, unless the reference only
            // bets.
            let checks = stored.frequencies()[0];
            if checks > 0.0 {
                assert_eq!(adjusted.frequencies(), [1.0, 0.0]);
                assert_eq!(adjusted.action(), Check);
            } else {
                assert_eq!(adjusted.frequencies(), stored.frequencies());
            }
        }
    }
    // Ace-queen and nine-eight have made nothing on K-7-4-2.
    assert!(without_a_made_hand >= 4, "{without_a_made_hand}");
    Ok(())
}

#[test]
fn spots_outside_the_live_solve_are_not_covered() -> TestResult {
    let solve = turn()?;
    let player = Player::new(1);
    let aces = cards(["Ah", "Ad"])?;
    let river: Card = "9s".parse()?;
    let reason = |hand: [Card; 2],
                  line: &[Action],
                  river: Option<(Card, &[Action])>|
     -> Result<NotCovered, Box<dyn std::error::Error>> {
        match player.act_later(&solve, hand, line, river, 0)? {
            Played::NotCovered(reason) => Ok(reason),
            Played::Chosen(_) => Err("the spot is covered".into()),
        }
    };
    // The player out of position has no queens.
    assert_eq!(reason(cards(["Qh", "Qd"])?, &[], None)?, NotCovered::Hand);
    // A call without a bet, and a raise where the tree has none.
    assert_eq!(reason(aces, &[Call], None)?, NotCovered::Line(0));
    assert_eq!(
        reason(aces, &[Bet(50), Bet(200)], None)?,
        NotCovered::Line(1)
    );
    // A decision of the river without a river card, and a line that ends
    // the hand.
    assert_eq!(reason(aces, &[Check, Check], None)?, NotCovered::River);
    assert_eq!(reason(aces, &[Bet(50), Fold], None)?, NotCovered::Ended);
    assert_eq!(
        reason(aces, &[Check, Check], Some((river, &[Check, Check])))?,
        NotCovered::Ended
    );
    // A hand or a river card of the board is an error.
    assert!(
        player
            .act_later(&solve, cards(["Ks", "Ad"])?, &[], None, 0)
            .is_err()
    );
    assert!(
        player
            .act_later(&solve, aces, &[Check, Check], Some((aces[0], &[])), 0)
            .is_err()
    );
    Ok(())
}

/// A place of a deal: the player who acts, the line of the turn as it was
/// played, and the line of the river if the place is on the river.
type Place = (Position, &'static [Action], Option<&'static [Action]>);

#[test]
fn the_player_draws_the_same_actions_for_a_renamed_deal() -> TestResult {
    // A deal and the same deal with its suits renamed: the flop, the turn
    // card, the hand and the river card. The live solve gives the same
    // frequencies for both, so a player with the same seed draws the same
    // action. The profile looks at what the hand has made on the actual
    // board, which a renaming does not change.
    //
    // The job has a bet of half the pot on the river too, so that the
    // solve has decisions on every river card.
    let written = written_from("player-renamed", &job_with_river_bets()?)?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let options = LiveOptions::new()
        .with_solve_options(SolveOptions::new().with_target(0.0).with_max_iterations(40));
    let flop = cards(["Ks", "7d", "4c"])?;
    let turn: Card = "2h".parse()?;
    let river: Card = "9s".parse()?;
    // The places of the deal: the player, the line of the turn as it was
    // played, and the river card with the line of the river. A bet of 70
    // is a size that the tree does not have.
    let places: [Place; 6] = [
        (Position::OutOfPosition, &[], None),
        (Position::InPosition, &[Check], None),
        (Position::InPosition, &[Bet(70)], None),
        (Position::OutOfPosition, &[Check, Bet(50)], None),
        (Position::OutOfPosition, &[Bet(70), Call], Some(&[])),
        (Position::InPosition, &[Check, Check], Some(&[Bet(50)])),
    ];
    let players = [
        Player::new(21),
        Player::new(21).with_profile(Profile::new(1.0, 1.0, 0.0)?),
        Player::new(8).with_profile(Profile::aggressive()),
    ];
    let solve = |permutation: SuitPermutation| {
        let flop = renamed(permutation, flop);
        let turn = permutation.apply(turn);
        library.solve_turn(flop, &[Check, Check], turn, &options, |_| false)
    };
    // Every choice of a solve of the deal with its suits renamed, in the
    // order of the players, the places, the hands and four deals.
    let first = solve(SuitPermutation::IDENTITY)?;
    let first = first.covered().ok_or("the line is covered")?;
    let played = |solve: &TurnSolve, permutation: SuitPermutation| {
        let mut played = Vec::new();
        for player in players {
            for (position, turn_line, river_line) in places {
                let on_river = river_line.map(|line| (permutation.apply(river), line));
                for (hand, _) in first.hands(position) {
                    // A hand with the river card cannot be held there.
                    if river_line.is_some() && hand.contains(&river) {
                        continue;
                    }
                    let hand = renamed(permutation, hand);
                    for deal in 0..4 {
                        played.push(player.act_later(solve, hand, turn_line, on_river, deal)?);
                    }
                }
            }
        }
        Ok::<Vec<Played>, StudyError>(played)
    };
    let expected = played(&first, SuitPermutation::IDENTITY)?;
    // The deals are covered, the players do not always take the same
    // action, and a size was mapped.
    let chosen: Vec<Choice> = expected
        .iter()
        .cloned()
        .filter_map(Played::chosen)
        .collect();
    assert_eq!(chosen.len(), expected.len());
    for action in [Check, Bet(50), Fold, Call] {
        assert!(chosen.iter().any(|choice| choice.action() == action));
    }
    assert!(chosen.iter().any(|choice| !choice.mapped().is_empty()));
    // The profiles change what the players do with some hands.
    let adjusted = |choice: &Choice| choice.frequencies() != choice.reference();
    assert!(chosen.iter().any(adjusted));
    for permutation in SuitPermutation::ALL {
        let second = solve(permutation)?.covered().ok_or("the line is covered")?;
        assert_eq!(second.board(), renamed(permutation, first.board()));
        assert!(played(&second, permutation)? == expected, "{permutation:?}");
    }
    Ok(())
}

#[test]
fn a_choice_states_the_kind_of_the_live_solve() -> TestResult {
    // A pack with the values at the start of the turn.
    let (path, _) = generated("player-safe", &job_with_turn_values()?)?;
    let library = Library::new(PackReader::open(&path)?)?;
    let options = LiveOptions::new()
        .with_solve_options(SolveOptions::new().with_target(0.0).with_max_iterations(40));
    let flop = cards(["Ks", "7d", "4c"])?;
    let turn: Card = "2h".parse()?;
    let player = Player::new(5);
    for (options, kind) in [
        (options, ReferenceKind::SafeResolve),
        (options.with_ranges_only(true), ReferenceKind::LiveSolve),
    ] {
        let solve = library
            .solve_turn(flop, &[Check, Check], turn, &options, |_| false)?
            .covered()
            .ok_or("the line is covered")?;
        assert_eq!(solve.kind(), kind);
        let (hand, _) = solve.hands(Position::OutOfPosition)[0];
        let choice = player.act_later(&solve, hand, &[], None, 1)?;
        let choice = choice.chosen().ok_or("the spot is covered")?;
        assert_eq!(choice.reference_kind(), kind);
        // On the river too.
        let river: Card = "9s".parse()?;
        let line = (river, &[][..]);
        let later = player.act_later(&solve, hand, &[Check, Check], Some(line), 1)?;
        let later = later.chosen().ok_or("the spot is covered")?;
        assert_eq!(later.reference_kind(), kind);
    }
    Ok(())
}
