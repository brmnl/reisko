//! Tests of the strategy player on the turn and the river, against a live
//! solve from a pack that the tests write.

// The helper of the study crate solves a small job and writes its pack.
#[path = "../../reisko-study/tests/common/mod.rs"]
mod common;

use common::{JOB_WITH_TURN_BETS, TestResult, written_from};
use reisko_cards::Card;
use reisko_player::{Played, Player, Profile};
use reisko_postflop::SolveOptions;
use reisko_reader::PackReader;
use reisko_study::{
    Evaluated, Group, HandCategory, LaterSpot, Library, LiveOptions, NotCovered, TurnSolve,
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
    let hands = solve
        .solver()
        .subgame()
        .hands(Position::OutOfPosition)
        .to_vec();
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
    let board = solve.solver().subgame().board().to_vec();
    let never_bluffs = Player::new(3).with_profile(Profile::new(1.0, 1.0, 0.0)?);
    let reference = Player::new(3);
    let mut without_a_made_hand = 0;
    for position in [Position::OutOfPosition, Position::InPosition] {
        let line: &[Action] = if position == Position::OutOfPosition {
            &[]
        } else {
            &[Check]
        };
        for &hand in solve.solver().subgame().hands(position) {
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
