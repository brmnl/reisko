//! Tests of node locking in a live solve: decisions of the turn and the
//! river that are fixed to a declared strategy.

mod common;

use common::{JOB_WITH_TURN_BETS, TestResult, written_from};
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::{EquityOptions, equity};
use reisko_postflop::{PostflopError, SolveOptions, Solver, Subgame};
use reisko_reader::{PackReader, ReaderError};
use reisko_study::{
    Evaluated, Evaluation, LaterSpot, Library, LiveOptions, Lock, NotCovered, ReferenceKind,
    StudyError, TurnSolve, TurnSolved, Viewed,
};
use reisko_tree::{Action, BetTree, Position};

use Action::{Bet, Call, Check, Fold};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

/// The library of the job with a bet of half the pot on the flop and on
/// the turn, and no bets on the river.
fn library(name: &str) -> Result<Library, Box<dyn std::error::Error>> {
    let written = written_from(name, JOB_WITH_TURN_BETS)?;
    Ok(Library::new(PackReader::open(&written.path)?)?)
}

fn options(iterations: u64) -> LiveOptions {
    LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.0)
            .with_max_iterations(iterations),
    )
}

/// Solves the turn `2h` after two checks on the flop with the given locks.
fn locked(
    library: &Library,
    locks: &[Lock],
    iterations: u64,
) -> Result<TurnSolve, Box<dyn std::error::Error>> {
    let flop = cards(["Ks", "7d", "4c"])?;
    let turn = "2h".parse()?;
    let options = options(iterations);
    match library.solve_turn_locked(flop, &[Check, Check], turn, locks, &options, |_| false)? {
        TurnSolved::Covered(solve) => Ok(*solve),
        TurnSolved::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

/// The hands of a player at the start of the turn, in the actual cards.
/// The solver of a live solve lists them with their suits renamed.
fn held(solve: &TurnSolve, position: Position) -> Vec<[Card; 2]> {
    let hands = solve.solver().subgame().hands(position).iter();
    hands.map(|hand| solve.hand_to_actual(*hand)).collect()
}

fn covered(solve: &TurnSolve, spot: &LaterSpot) -> Result<Evaluation, Box<dyn std::error::Error>> {
    match solve.evaluate(spot)? {
        Evaluated::Covered(evaluation) => Ok(evaluation),
        Evaluated::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

#[test]
fn against_a_player_who_always_folds_a_bet_wins_the_pot() -> TestResult {
    let library = library("locks-fold")?;
    // The player in position folds to every bet on the turn.
    let lock = Lock::spread(&[Bet(50)], &[1.0, 0.0]);
    let solve = locked(&library, &[lock], 60)?;
    assert_eq!(solve.locks(), 1);

    // The locked decision shows the declared strategy for every hand.
    let hands = held(&solve, IP);
    assert!(hands.len() >= 10);
    for &hand in &hands {
        let evaluation = covered(&solve, &LaterSpot::new(hand).after(&[Bet(50)]))?;
        assert_eq!(evaluation.reference().kind(), ReferenceKind::LockedSolve);
        let [fold, call] = evaluation.actions() else {
            return Err("fold and call".into());
        };
        assert_eq!((fold.action(), call.action()), (Fold, Call));
        assert!((fold.frequency() - 1.0).abs() < 1e-6 && call.frequency().abs() < 1e-6);
    }

    // A bet wins the pot of 100 with every hand, whatever the hand is.
    let hands = held(&solve, OOP);
    let mut bets = 0;
    for &hand in &hands {
        let evaluation = covered(&solve, &LaterSpot::new(hand))?;
        let [check, bet] = evaluation.actions() else {
            return Err("check and bet".into());
        };
        assert_eq!((check.action(), bet.action()), (Check, Bet(50)));
        assert!(
            (bet.value() - 100.0).abs() < 1e-6,
            "{hand:?}: {}",
            bet.value()
        );
        // A hand that gets less from a check bets.
        if check.value() < 99.0 {
            assert!(bet.frequency() > 0.9, "{hand:?}: {}", bet.frequency());
            bets += 1;
        }
    }
    assert!(bets >= 5, "{bets}");
    // The player who is not locked has almost nothing left to gain.
    assert!(solve.report().gains()[OOP.index()] < 1.0);
    Ok(())
}

#[test]
fn against_a_player_who_always_calls_a_bet_is_worth_its_equity() -> TestResult {
    let library = library("locks-call")?;
    let lock = Lock::spread(&[Bet(50)], &[0.0, 1.0]);
    let solve = locked(&library, &[lock], 40)?;
    // The actual board. The solver has it with its suits renamed.
    let board = solve.board().to_vec();
    // The other player calls with every hand that comes to the turn. The
    // river has no bets, so a bet of 50 into 100 wins a pot of 200 with
    // the equity of the hand, and costs 50.
    let callers: Vec<([Card; 2], f64)> = solve
        .hands(IP)
        .into_iter()
        .filter(|(_, weight)| *weight > 0.0)
        .collect();
    let mut compared = 0;
    for (hand, weight) in solve.hands(OOP) {
        if weight <= 0.0 {
            continue;
        }
        let evaluation = covered(&solve, &LaterSpot::new(hand))?;
        let bet = evaluation.actions()[1];
        let against = equity(
            &[vec![(hand, 1.0)], callers.clone()],
            &board,
            &[],
            &EquityOptions::new(),
        )?;
        let expected = 200.0 * against.players()[0].equity() - 50.0;
        assert!(
            (bet.value() - expected).abs() < 1e-6,
            "{hand:?}: {} {expected}",
            bet.value()
        );
        compared += 1;
    }
    assert!(compared >= 10, "{compared}");
    Ok(())
}

#[test]
fn a_locked_solve_is_the_solve_of_the_solver_with_the_same_lock() -> TestResult {
    let library = library("locks-same")?;
    // Aces of the player in position call a bet, and the other hands
    // fold 30 percent of the time.
    let free = locked(&library, &[], 30)?;
    assert_eq!(free.locks(), 0);
    let aces_or_queens: Vec<[Card; 2]> = held(&free, IP)
        .into_iter()
        .filter(|hand| hand[0].rank() == hand[1].rank())
        .take(3)
        .collect();
    assert_eq!(aces_or_queens.len(), 3);
    let listed: Vec<([Card; 2], Vec<f64>)> = aces_or_queens
        .iter()
        // The cards in the other order, to show that the order is free.
        .map(|hand| ([hand[1], hand[0]], vec![0.0, 1.0]))
        .collect();
    let lock = Lock::exact(&[Bet(50)], &listed, &[0.3, 0.7]);
    let solve = locked(&library, std::slice::from_ref(&lock), 30)?;

    // By hand with the solver: the same ranges and tree, no symmetry of
    // suits, and the lock at the same node. The live solve runs in the
    // canonical order of the suits, so the board is that of its solver,
    // and the hands and the lock are renamed like it.
    let subgame = free.solver().subgame();
    let renamed = |position: Position| -> Vec<([Card; 2], f64)> {
        let hands = free.hands(position).into_iter();
        hands
            .map(|(hand, weight)| (free.hand_to_solved(hand), weight))
            .collect()
    };
    let own = Subgame::new(
        subgame.board(),
        &renamed(OOP),
        &renamed(IP),
        BetTree::build(subgame.tree().config())?,
    )?
    .with_isomorphism(false);
    let node = covered(&solve, &LaterSpot::new(aces_or_queens[0]).after(&[Bet(50)]))?.node();
    let hands = own.hands(IP).to_vec();
    let mut strategy = vec![0.0; 2 * hands.len()];
    for (index, hand) in hands.iter().enumerate() {
        let calls = if aces_or_queens.contains(&solve.hand_to_actual(*hand)) {
            1.0
        } else {
            0.7
        };
        strategy[index] = 1.0 - calls;
        strategy[hands.len() + index] = calls;
    }
    let mut solver = Solver::new(own, Discount::dcfr());
    solver.lock(node, &[], &strategy)?;
    solver.run(30);
    assert!(solve.solver().is_locked(node, &[]));
    for position in [OOP, IP] {
        assert_eq!(
            solve.solver().hand_values(position),
            solver.hand_values(position)
        );
    }
    for node in 0..solver.subgame().tree().len() {
        assert_eq!(
            solve.solver().strategy(node),
            solver.strategy(node),
            "{node}"
        );
    }

    // The range view of the locked decision shows the declared strategy.
    let Viewed::Covered(view) = solve.range_view(&[Bet(50)], None)? else {
        return Err("the decision is covered".into());
    };
    for row in view.hands() {
        let calls = if aces_or_queens.contains(&row.hand()) {
            1.0
        } else {
            0.7
        };
        assert!(
            (row.frequencies()[1] - calls).abs() < 1e-6,
            "{:?}",
            row.hand()
        );
    }
    Ok(())
}

#[test]
fn a_lock_on_the_river_is_for_its_river_card() -> TestResult {
    let library = library("locks-river")?;
    // After a bet and a call on the turn the river has one action for
    // each player, a check. A lock there changes nothing but is taken.
    let river: Card = "9s".parse()?;
    let lock = Lock::spread(&[Bet(50), Call], &[1.0]).on_river(river, &[]);
    assert_eq!((lock.river(), lock.river_line()), (Some(river), &[][..]));
    let solve = locked(&library, &[lock], 10)?;
    let hand = solve.hands(OOP)[0].0;
    let spot = LaterSpot::new(hand).after(&[Bet(50), Call]);
    let node = covered(&solve, &spot.clone().on_river(river, &[]))?.node();
    // The solver is asked with the renamed river card.
    assert!(solve.solver().is_locked(node, &[solve.to_solved(river)]));
    let other: Card = "9d".parse()?;
    assert!(!solve.solver().is_locked(node, &[solve.to_solved(other)]));
    // The suit of the nine of spades has another name in the solver. The
    // actual card is not locked there unless it is its own image.
    assert_ne!(solve.to_solved(river), river);
    Ok(())
}

#[test]
fn a_lock_on_a_river_bet_holds_for_its_card_only() -> TestResult {
    // The same job with a bet of half the pot on the river.
    let no_bets = "\"river\": {\n        \"out_of_position\": { \"bets\": [], \"raises\": [] },\n        \"in_position\": { \"bets\": [], \"raises\": [] }";
    assert!(JOB_WITH_TURN_BETS.contains(no_bets));
    let job = JOB_WITH_TURN_BETS.replace(
        no_bets,
        &no_bets.replace("[], \"raises\"", "[0.5], \"raises\""),
    );
    let written = written_from("locks-river-bets", &job)?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let turn: Card = "2h".parse()?;
    // After two checks on the turn, the player in position calls every
    // bet on the river nine of spades, and only there. Two locks name the
    // decision: the later one counts. A listed hand with the river card
    // cannot be held there, and its entry is ignored.
    let river: Card = "9s".parse()?;
    let with_river = cards(["9s", "8s"])?;
    let first = Lock::spread(&[Check, Check], &[1.0, 0.0]).on_river(river, &[Bet(50)]);
    let second = Lock::exact(
        &[Check, Check],
        &[(with_river, vec![0.2, 0.2])],
        &[0.0, 1.0],
    )
    .on_river(river, &[Bet(50)]);
    let locks = [first, second];
    let solve = library
        .solve_turn_locked(flop, &[Check, Check], turn, &locks, &options(60), |_| false)?
        .covered()
        .ok_or("covered")?;
    assert_eq!(solve.locks(), 2);

    // Without the lock, the hands of this player fold to a bet on a nine:
    // the other player bets the better hand only. So the other nine shows
    // that the lock is for its card.
    let other: Card = "9d".parse()?;
    let mut compared = 0;
    for (hand, weight) in solve.hands(IP) {
        if weight <= 0.0 || hand.contains(&river) || hand.contains(&other) {
            continue;
        }
        let facing = |card: Card| {
            LaterSpot::new(hand)
                .after(&[Check, Check])
                .on_river(card, &[Bet(50)])
        };
        let locked = covered(&solve, &facing(river))?;
        assert_eq!(locked.actions()[1].action(), Call);
        assert!(
            (locked.actions()[1].frequency() - 1.0).abs() < 1e-6,
            "{hand:?}"
        );
        let free = covered(&solve, &facing(other))?;
        assert!(free.actions()[1].frequency() < 0.5, "{hand:?}");
        let renamed = [solve.to_solved(river), solve.to_solved(other)];
        assert!(solve.solver().is_locked(locked.node(), &renamed[..1]));
        assert!(!solve.solver().is_locked(free.node(), &renamed[1..]));
        compared += 1;
    }
    assert!(compared >= 8, "{compared}");
    // A bet on the nine of spades is always called: it wins a pot of 200
    // with the share of the hand at a showdown against the hands that the
    // other player has there, and costs 50. On the other nine the same
    // bet mostly wins the pot of 100.
    let bluff = cards(["7h", "6h"])?;
    let first_in = |card: Card| {
        LaterSpot::new(bluff)
            .after(&[Check, Check])
            .on_river(card, &[])
    };
    let called = covered(&solve, &first_in(river))?;
    let reach = solve
        .solver()
        .reach_at(called.node(), &[solve.to_solved(river)], IP)
        .ok_or("the reach")?;
    let callers: Vec<([Card; 2], f64)> = held(&solve, IP)
        .into_iter()
        .zip(reach)
        .filter(|(hand, weight)| *weight > 0.0 && !hand.contains(&river))
        .collect();
    let board = [flop[0], flop[1], flop[2], turn, river];
    let share = equity(
        &[vec![(bluff, 1.0)], callers],
        &board,
        &[],
        &EquityOptions::new(),
    )?
    .players()[0]
        .equity();
    let bet = called.actions()[1];
    assert_eq!(bet.action(), Bet(50));
    assert!(
        (bet.value() - (200.0 * share - 50.0)).abs() < 1e-6,
        "{} {share}",
        bet.value()
    );
    assert!(covered(&solve, &first_in(other))?.actions()[1].value() > bet.value() + 20.0);
    Ok(())
}

#[test]
fn a_lock_is_for_the_actual_cards_on_a_board_with_like_suits() -> TestResult {
    // On a flop with a pair in hearts and diamonds and a turn card of
    // another suit, hearts and diamonds are alike, and a solve without
    // locks treats them as one. A lock tells them apart.
    let job = JOB_WITH_TURN_BETS.replace("Ks 7d 4c", "8h 8d 3c");
    let written = written_from("locks-suits", &job)?;
    let library = Library::new(PackReader::open(&written.path)?)?;
    let flop = cards(["8h", "8d", "3c"])?;
    let turn: Card = "2s".parse()?;
    let options = options(20);
    let plain = library
        .solve_turn(flop, &[Check, Check], turn, &options, |_| false)?
        .covered()
        .ok_or("covered")?;
    assert!(plain.solver().subgame().symmetry_count() > 1);

    // Ace-queen of hearts calls a bet, and every other hand folds.
    let hearts = cards(["Ah", "Qh"])?;
    let diamonds = cards(["Ad", "Qd"])?;
    // The hand is listed twice, and the last entry counts.
    let listed = [(hearts, vec![1.0, 0.0]), (hearts, vec![0.0, 1.0])];
    let lock = Lock::exact(&[Bet(50)], &listed, &[1.0, 0.0]);
    let solve = library
        .solve_turn_locked(flop, &[Check, Check], turn, &[lock], &options, |_| false)?
        .covered()
        .ok_or("covered")?;
    assert_eq!(solve.solver().subgame().symmetry_count(), 1);
    for (hand, calls) in [(hearts, 1.0), (diamonds, 0.0)] {
        let evaluation = covered(&solve, &LaterSpot::new(hand).after(&[Bet(50)]))?;
        let call = evaluation.actions()[1];
        assert!((call.frequency() - calls).abs() < 1e-6, "{hand:?}");
    }
    Ok(())
}

#[test]
fn a_lock_that_does_not_fit_is_an_error() -> TestResult {
    let library = library("locks-errors")?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let turn: Card = "2h".parse()?;
    let options = options(5);
    let solve = |locks: &[Lock]| {
        library.solve_turn_locked(flop, &[Check, Check], turn, locks, &options, |_| false)
    };
    let good = Lock::spread(&[Bet(50)], &[0.5, 0.5]);

    // A line that is not in the tree, a line that ends the hand, and a
    // line that leads to the river without a river card. The number is
    // the place of the lock in the list.
    for (line, reason) in [
        (&[Bet(60)][..], NotCovered::Line(0)),
        (&[Bet(50), Fold][..], NotCovered::Ended),
        (&[Bet(50), Call][..], NotCovered::River),
    ] {
        let wrong = Lock::spread(line, &[0.5, 0.5]);
        match solve(&[good.clone(), wrong]) {
            Err(StudyError::Lock {
                lock: 1,
                reason: found,
            }) => assert_eq!(found, reason),
            other => return Err(format!("{line:?}: {other:?}").into()),
        }
    }
    // Frequencies that are not one per action, that do not sum to one, or
    // that are negative, for all hands or for one.
    let aces = cards(["As", "Ad"])?;
    for wrong in [
        Lock::spread(&[Bet(50)], &[1.0]),
        Lock::spread(&[Bet(50)], &[0.5, 0.5, 0.0]),
        Lock::spread(&[Bet(50)], &[0.5, 0.6]),
        Lock::spread(&[Bet(50)], &[1.5, -0.5]),
        Lock::exact(&[Bet(50)], &[(aces, vec![1.0])], &[0.5, 0.5]),
    ] {
        assert!(
            matches!(
                solve(std::slice::from_ref(&wrong)),
                Err(StudyError::Live(PostflopError::InvalidStrategy))
            ),
            "{wrong:?}"
        );
    }
    // A river card that is on the board.
    let wrong = Lock::spread(&[Bet(50), Call], &[1.0]).on_river(turn, &[]);
    assert!(matches!(
        solve(&[wrong]),
        Err(StudyError::Reader(ReaderError::InvalidCards))
    ));
    // A hand that the player cannot hold is ignored.
    let absent = cards(["2c", "2d"])?;
    let lock = Lock::exact(&[Bet(50)], &[(absent, vec![1.0, 0.0])], &[0.5, 0.5]);
    assert!(solve(&[lock])?.covered().is_some());
    Ok(())
}

#[test]
fn without_locks_the_solve_is_the_plain_live_solve() -> TestResult {
    let library = library("locks-none")?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let turn: Card = "2h".parse()?;
    let options = options(20);
    let plain = library
        .solve_turn(flop, &[Check, Check], turn, &options, |_| false)?
        .covered()
        .ok_or("covered")?;
    let none = locked(&library, &[], 20)?;
    assert_eq!(plain.report(), none.report());
    assert_eq!(
        plain.solver().hand_values(OOP),
        none.solver().hand_values(OOP)
    );
    let hand = plain.hands(IP)[0].0;
    let spot = LaterSpot::new(hand).after(&[Bet(50)]);
    assert_eq!(
        covered(&plain, &spot)?.reference().kind(),
        ReferenceKind::LiveSolve
    );
    assert_eq!(covered(&plain, &spot)?, covered(&none, &spot)?);
    Ok(())
}
