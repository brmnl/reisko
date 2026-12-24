//! Tests of the canonical order of the suits of a live solve: a spot and
//! the same spot with its suits renamed give the same bits, and every
//! function takes and returns the actual cards.
//!
//! The ranges of a job treat all suits alike, so the renamed spot is a
//! spot of the same pack: the flop and the turn card with their suits
//! renamed. The ranges at the turn are then renamed with them.

mod common;

use common::{TestResult, job_with_river_bets, renamed, renamed_locks, written_from};
use proptest::prelude::*;
use reisko_cards::{Card, SuitPermutation};
use reisko_postflop::SolveOptions;
use reisko_reader::PackReader;
use reisko_study::{
    Evaluated, Group, HandCategory, LaterSpot, Library, LiveOptions, Lock, RangeView, TurnSolve,
    Viewed,
};
use reisko_tree::{Action, Position};

use Action::{Bet, Call, Check};

const BOTH: [Position; 2] = [Position::OutOfPosition, Position::InPosition];

/// A decision of the turn or the river: the line of the turn, and for a
/// decision of the river the river card and the line of the river.
type Decision = (&'static [Action], Option<(Card, &'static [Action])>);

/// The lines of the turn that lead to a decision of the turn.
const TURN_LINES: [&[Action]; 3] = [&[], &[Check], &[Bet(50)]];

/// The lines of the turn and of the river that lead to a decision of the
/// river.
const RIVER_LINES: [(&[Action], &[Action]); 5] = [
    (&[Check, Check], &[]),
    (&[Check, Check], &[Check]),
    (&[Check, Check], &[Bet(50)]),
    (&[Bet(50), Call], &[]),
    (&[Check, Bet(50), Call], &[Bet(100)]),
];

/// The river cards that the tests look at. None of them is on a board of
/// the tests, and together they have every suit.
const RIVERS: [&str; 7] = ["9s", "9h", "9d", "9c", "Ad", "Qh", "3s"];

/// The boards of the tests: a flop and a turn card. On the first one
/// every suit is on the board. A renaming of hearts and diamonds keeps the
/// second one, where the two are not on the board, and the third one,
/// where they are the suits of the pair. Every renaming of spades,
/// diamonds and clubs keeps the last one.
const BOARDS: [(&str, [&str; 3], &str); 4] = [
    ("Ks 7d 4c", ["Ks", "7d", "4c"], "2h"),
    ("Ks 7s 4c", ["Ks", "7s", "4c"], "2c"),
    ("8h 8d 3c", ["8h", "8d", "3c"], "2s"),
    ("Kh 7h 4h", ["Kh", "7h", "4h"], "2h"),
];

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

/// The decisions that the tests look at: three of the turn, and five on
/// each river card.
fn decisions() -> Result<Vec<Decision>, Box<dyn std::error::Error>> {
    let mut decisions: Vec<Decision> = TURN_LINES.iter().map(|line| (*line, None)).collect();
    for river in cards(RIVERS)? {
        for (turn_line, river_line) in RIVER_LINES {
            decisions.push((turn_line, Some((river, river_line))));
        }
    }
    Ok(decisions)
}

/// Writes the pack of the job with a bet of half the pot on every street,
/// for one flop, and opens it.
fn library(name: &str, flop: &str) -> Result<Library, Box<dyn std::error::Error>> {
    let job = job_with_river_bets()?;
    if !job.contains("Ks 7d 4c") {
        return Err("the job has another flop".into());
    }
    let written = written_from(name, &job.replace("Ks 7d 4c", flop))?;
    Ok(Library::new(PackReader::open(&written.path)?)?)
}

/// Solves the turn after two checks of the flop for a spot with its suits
/// renamed: the flop, the turn card and the cards of the locks. Every
/// solve runs 40 iterations.
fn solved(
    library: &Library,
    (flop, turn): ([Card; 3], Card),
    locks: &[Lock],
    permutation: SuitPermutation,
) -> Result<TurnSolve, Box<dyn std::error::Error>> {
    let options = LiveOptions::new()
        .with_solve_options(SolveOptions::new().with_target(0.0).with_max_iterations(40));
    let solve = library.solve_turn_locked(
        renamed(permutation, flop),
        &[Check, Check],
        permutation.apply(turn),
        &renamed_locks(permutation, locks),
        &options,
        |_| false,
    )?;
    solve.covered().ok_or_else(|| "the line is covered".into())
}

fn bits(numbers: &[f64]) -> Vec<u64> {
    numbers.iter().map(|number| number.to_bits()).collect()
}

/// A hand with its suits renamed and its higher card first, as a live
/// solve returns it.
fn listed(permutation: SuitPermutation, hand: [Card; 2]) -> [Card; 2] {
    let [first, second] = renamed(permutation, hand);
    [first.max(second), first.min(second)]
}

/// Evaluates a hand at a decision of a solve of a spot with its suits
/// renamed. The hand and the decision are those of the spot before the
/// renaming. An error is returned as its text.
fn evaluated(
    solve: &TurnSolve,
    permutation: SuitPermutation,
    hand: [Card; 2],
    (turn_line, river): Decision,
) -> Result<Evaluated, String> {
    let spot = LaterSpot::new(renamed(permutation, hand)).after(turn_line);
    let spot = match river {
        Some((card, line)) => spot.on_river(permutation.apply(card), line),
        None => spot,
    };
    solve.evaluate(&spot).map_err(|error| error.to_string())
}

/// Checks that two evaluations are the same in every bit. Returns `true`
/// if they are covered.
fn same_evaluated(
    own: &Result<Evaluated, String>,
    other: &Result<Evaluated, String>,
) -> Result<bool, String> {
    if own != other {
        return Err(format!("{own:?} and {other:?}"));
    }
    let (Ok(Evaluated::Covered(own)), Ok(Evaluated::Covered(other))) = (own, other) else {
        return Ok(false);
    };
    for (own, other) in own.actions().iter().zip(other.actions()) {
        if own.frequency().to_bits() != other.frequency().to_bits()
            || own.value().to_bits() != other.value().to_bits()
        {
            return Err(format!("{own:?} and {other:?}"));
        }
    }
    let shares = [own, other].map(|evaluation| evaluation.reference().exploitability_share());
    if shares[0].map(f64::to_bits) != shares[1].map(f64::to_bits) {
        return Err(format!("{shares:?}"));
    }
    Ok(true)
}

/// Checks that the view of a range and that of the renamed spot are the
/// same in every bit: the row of every hand and that of the renamed hand,
/// and every sum over the rows. `board` is the board of the first view.
/// Returns the number of rows.
///
/// The rows are compared by their hands. They are in the order of the
/// hands of the solver, which both solves share, but a renaming that keeps
/// the spot leaves every row at its place and still moves the hands.
fn same_view(
    own: &RangeView,
    other: &RangeView,
    permutation: SuitPermutation,
    board: &[Card],
) -> Result<usize, Box<dyn std::error::Error>> {
    let place = (own.node(), own.player(), own.pot(), own.actions());
    assert_eq!(
        place,
        (other.node(), other.player(), other.pot(), other.actions())
    );
    assert_eq!(own.hands().len(), other.hands().len());
    let renamed_board: Vec<Card> = board.iter().map(|card| permutation.apply(*card)).collect();
    for own in own.hands() {
        // A row holds the actual cards of its spot, with the higher card
        // first.
        let moved = listed(permutation, own.hand());
        let mut found = other.hands().iter().filter(|row| row.hand() == moved);
        let (Some(other), None) = (found.next(), found.next()) else {
            return Err(format!("{permutation:?}: one row for {moved:?}").into());
        };
        let what = format!("{permutation:?}: {own:?} and {other:?}");
        assert!(own.hand()[0] > own.hand()[1], "{what}");
        assert_eq!(own.weight().to_bits(), other.weight().to_bits(), "{what}");
        assert_eq!(bits(own.frequencies()), bits(other.frequencies()), "{what}");
        assert_eq!(bits(own.values()), bits(other.values()), "{what}");
        // The category is that of the actual hand on the actual board,
        // and a renaming does not change it.
        assert_eq!(own.category(), other.category(), "{what}");
        assert_eq!(
            Some(own.category()),
            HandCategory::on_board(board, own.hand()),
            "{what}"
        );
        assert_eq!(
            Some(other.category()),
            HandCategory::on_board(&renamed_board, other.hand()),
            "{what}"
        );
    }
    // The numbers of the rows are in the same order in both views, so the
    // sums over the rows are the same in every bit.
    for (own, other) in own.hands().iter().zip(other.hands()) {
        assert_eq!(own.weight().to_bits(), other.weight().to_bits());
        assert_eq!(bits(own.frequencies()), bits(other.frequencies()));
        assert_eq!(bits(own.values()), bits(other.values()));
        assert_eq!(own.category(), other.category());
    }
    assert_eq!(own.weight().to_bits(), other.weight().to_bits());
    assert_eq!(own.classes().len(), other.classes().len());
    for (own, other) in own.classes().iter().zip(other.classes()) {
        assert_eq!(
            (own.class(), own.hands(), own.weight().to_bits()),
            (other.class(), other.hands(), other.weight().to_bits())
        );
        assert_eq!(bits(own.frequencies()), bits(other.frequencies()));
        assert_eq!(bits(own.values()), bits(other.values()));
    }
    for (own, other) in own.summary().iter().zip(other.summary()) {
        assert_eq!(own.action(), other.action());
        assert_eq!(own.frequency().to_bits(), other.frequency().to_bits());
        for group in Group::ALL {
            assert_eq!(own.share(group).to_bits(), other.share(group).to_bits());
        }
    }
    Ok(own.hands().len())
}

/// A solve of a spot with what it gives at the decisions of the tests,
/// to compare the solves of the renamed spot with.
struct Shown {
    solve: TurnSolve,
    /// The hands of both players at the start of the turn.
    hands: Vec<[Card; 2]>,
    decisions: Vec<Decision>,
    /// The evaluation of every hand at every decision, decision by
    /// decision.
    evaluated: Vec<Result<Evaluated, String>>,
    /// The view of the range at every decision.
    views: Vec<Viewed>,
}

impl Shown {
    fn new(solve: TurnSolve) -> Result<Shown, Box<dyn std::error::Error>> {
        let mut hands = Vec::new();
        for position in BOTH {
            for (hand, _) in solve.hands(position) {
                assert!(hand[0] > hand[1]);
                assert!(!solve.board().contains(&hand[0]) && !solve.board().contains(&hand[1]));
                hands.push(hand);
            }
        }
        let decisions = decisions()?;
        let mut evaluated = Vec::new();
        let mut views = Vec::new();
        for &decision in &decisions {
            for &hand in &hands {
                evaluated.push(evaluated_at(&solve, hand, decision));
            }
            views.push(solve.range_view(decision.0, decision.1)?);
        }
        Ok(Shown {
            solve,
            hands,
            decisions,
            evaluated,
            views,
        })
    }

    /// Checks that a solve of the spot with its suits renamed is the same
    /// in every bit, after the cards are renamed back: the report, the
    /// hands with their weights, and the evaluations and the views of the
    /// range at decisions of the turn and of the river. Returns the
    /// number of evaluations and of rows that were compared.
    fn same(
        &self,
        second: &TurnSolve,
        permutation: SuitPermutation,
    ) -> Result<(usize, usize), Box<dyn std::error::Error>> {
        let first = &self.solve;
        assert_eq!(second.board(), renamed(permutation, first.board()));
        // The report: the iterations, the values and the exploitability.
        let (own, other) = (first.report(), second.report());
        assert_eq!(own, other, "{permutation:?}");
        assert_eq!(own.iterations(), other.iterations());
        assert_eq!(
            own.exploitability().to_bits(),
            other.exploitability().to_bits()
        );
        assert_eq!(
            own.exploitability_share().to_bits(),
            other.exploitability_share().to_bits()
        );
        assert_eq!(bits(&own.values()), bits(&other.values()));
        assert_eq!(bits(&own.gains()), bits(&other.gains()));
        // The hands with their weights: every hand and the renamed hand.
        for position in BOTH {
            let (own, other) = (first.hands(position), second.hands(position));
            assert_eq!(own.len(), other.len());
            for (hand, weight) in &own {
                let moved = listed(permutation, *hand);
                let mut found = other.iter().filter(|(hand, _)| *hand == moved);
                let (Some((_, other)), None) = (found.next(), found.next()) else {
                    return Err(format!("{permutation:?}: one weight for {moved:?}").into());
                };
                assert_eq!(weight.to_bits(), other.to_bits(), "{hand:?}");
            }
            // The weights are in the same order in both.
            for ((_, weight), (_, other)) in own.iter().zip(&other) {
                assert_eq!(weight.to_bits(), other.to_bits());
            }
        }
        let (mut evaluations, mut rows) = (0, 0);
        let mut own = self.evaluated.iter();
        for (&decision, view) in self.decisions.iter().zip(&self.views) {
            for &hand in &self.hands {
                let own = own.next().ok_or("an evaluation")?;
                let other = evaluated(second, permutation, hand, decision);
                if same_evaluated(own, &other)
                    .map_err(|error| format!("{hand:?} {permutation:?} {decision:?}: {error}"))?
                {
                    evaluations += 1;
                }
            }
            let (turn_line, river) = decision;
            let moved = river.map(|(card, line)| (permutation.apply(card), line));
            let other = second.range_view(turn_line, moved)?;
            let mut board = first.board().to_vec();
            board.extend(river.map(|(card, _)| card));
            match (view, &other) {
                (Viewed::Covered(own), Viewed::Covered(other)) => {
                    rows += same_view(own, other, permutation, &board)?;
                }
                (own, other) => assert_eq!(own, other, "{turn_line:?}"),
            }
        }
        Ok((evaluations, rows))
    }
}

/// Evaluates a hand at a decision of a solve, in the cards of its spot.
fn evaluated_at(
    solve: &TurnSolve,
    hand: [Card; 2],
    decision: Decision,
) -> Result<Evaluated, String> {
    evaluated(solve, SuitPermutation::IDENTITY, hand, decision)
}

/// Solves a board of the tests with locks, and checks that the solve of
/// every renaming of the spot gives the same bits. Returns the solve.
fn every_renaming(
    name: &str,
    board: usize,
    locks: &[Lock],
) -> Result<TurnSolve, Box<dyn std::error::Error>> {
    let (text, flop, turn) = BOARDS[board];
    let library = library(&format!("suits-{name}-{board}"), text)?;
    let board = (cards(flop)?, turn.parse()?);
    let first = Shown::new(solved(&library, board, locks, SuitPermutation::IDENTITY)?)?;
    assert_eq!(first.solve.report().iterations(), 40);
    for permutation in SuitPermutation::ALL {
        let second = solved(&library, board, locks, permutation)?;
        let (evaluations, rows) = first.same(&second, permutation)?;
        assert!(evaluations >= 400 && rows >= 300, "{evaluations} {rows}");
    }
    Ok(first.solve)
}

#[test]
fn every_renaming_of_a_spot_gives_the_same_bits() -> TestResult {
    for board in 0..BOARDS.len() {
        every_renaming("plain", board, &[])?;
    }
    Ok(())
}

#[test]
fn every_renaming_of_a_spot_with_locks_gives_the_same_bits() -> TestResult {
    // A lock on the turn and a lock on the river, for the player in
    // position. Both name hands by their suits, and the one on the river
    // names its river card. On the third board a renaming of hearts and
    // diamonds keeps the flop, the turn card and the ranges, and the
    // locks are all that tells the two suits apart.
    let river: Card = "9s".parse()?;
    let locks = [
        Lock::exact(
            &[Bet(50)],
            &[
                (cards(["Ah", "Qh"])?, vec![0.0, 1.0]),
                (cards(["Qc", "Qd"])?, vec![0.5, 0.5]),
                (cards(["Jh", "Js"])?, vec![1.0, 0.0]),
            ],
            &[0.3, 0.7],
        ),
        Lock::exact(
            &[Check, Check],
            &[(cards(["Jh", "Jc"])?, vec![1.0, 0.0])],
            &[0.25, 0.75],
        )
        .on_river(river, &[Bet(50)]),
    ];
    // How often a hand folds to a bet on the turn, or to a bet on a river
    // card after two checks.
    let folds = |solve: &TurnSolve, hand: [Card; 2], river: Option<Card>| {
        let spot = match river {
            Some(river) => LaterSpot::new(hand)
                .after(&[Check, Check])
                .on_river(river, &[Bet(50)]),
            None => LaterSpot::new(hand).after(&[Bet(50)]),
        };
        let evaluated = solve.evaluate(&spot).ok().and_then(Evaluated::covered);
        evaluated.map(|evaluation| evaluation.actions()[0].frequency())
    };
    for board in [0, 2] {
        let first = every_renaming("locks", board, &locks)?;
        assert_eq!(first.locks(), 2);
        // The locks hold for the actual cards: the listed hands and the
        // river card of the spot, and not the same hands in other suits.
        for (hand, river, expected) in [
            (["Ah", "Qh"], None, 0.0),
            (["Ad", "Qd"], None, 0.3),
            (["Jh", "Jc"], Some(river), 1.0),
            (["Jd", "Jc"], Some(river), 0.25),
        ] {
            let found = folds(&first, cards(hand)?, river).ok_or("covered")?;
            assert!((found - expected).abs() < 1e-6, "{hand:?}: {found}");
        }
    }
    Ok(())
}

#[test]
fn every_renaming_of_a_spot_with_locks_that_name_no_suit_gives_the_same_bits() -> TestResult {
    // Every hand folds to a bet on the turn 30 percent of the time. Such
    // a lock names no suit, so the renamings that keep the board and the
    // ranges keep the spot: six of them on the last board. A solve with
    // locks does not use the symmetry of suits. It solves the hands that
    // such a renaming maps to each other one by one, and they still have
    // the same numbers.
    let turn = Lock::spread(&[Bet(50)], &[0.3, 0.7]);
    let first = every_renaming("spread", 3, std::slice::from_ref(&turn))?;
    assert_eq!(first.solver().subgame().symmetry_count(), 1);
    // With a lock on a river card of spades, hearts and diamonds are
    // still alike on the third board.
    let river = Lock::spread(&[Check, Check], &[0.25, 0.75]).on_river("9s".parse()?, &[Bet(50)]);
    every_renaming("spread", 2, &[turn, river])?;
    Ok(())
}

#[test]
fn a_live_solve_is_solved_once_for_all_renamings_of_its_spot() -> TestResult {
    // The solver of every renaming of a spot has the same cards: the
    // board, the hands and the weights of the canonical form. The cards of
    // the spot are found there with the functions that rename them.
    let (text, flop, turn) = BOARDS[0];
    let library = library("suits-solver", text)?;
    let board = (cards(flop)?, turn.parse()?);
    let first = solved(&library, board, &[], SuitPermutation::IDENTITY)?;
    let river: Card = "9s".parse()?;
    for permutation in SuitPermutation::ALL {
        let second = solved(&library, board, &[], permutation)?;
        let (own, other) = (first.solver().subgame(), second.solver().subgame());
        assert_eq!(own.board(), other.board());
        for position in BOTH {
            assert_eq!(own.hands(position), other.hands(position));
            assert_eq!(bits(own.weights(position)), bits(other.weights(position)));
            for (index, hand) in other.hands(position).iter().enumerate() {
                let actual = second.hand_to_actual(*hand);
                assert_eq!(second.hands(position)[index].0, actual);
                assert_eq!(second.hand_to_solved(actual), *hand);
                assert_eq!(second.hand_to_solved([actual[1], actual[0]]), *hand);
            }
        }
        for card in second.board() {
            assert!(other.board().contains(&second.to_solved(card)));
            assert_eq!(second.to_actual(second.to_solved(card)), card);
        }
        // The same card of the solver stands for the river card of every
        // renaming, and the solver has the same numbers.
        let moved = permutation.apply(river);
        assert_eq!(second.to_solved(moved), first.to_solved(river));
        assert_eq!(second.to_actual(first.to_solved(river)), moved);
        for node in 0..own.tree().len() {
            assert_eq!(
                first.solver().strategy(node),
                second.solver().strategy(node)
            );
        }
    }
    Ok(())
}

/// The solves of the property test: the first board with the suits of the
/// spot renamed in each of the 24 ways. They are solved once per process.
fn renamings() -> Result<&'static [TurnSolve], String> {
    static SOLVES: std::sync::OnceLock<Result<Vec<TurnSolve>, String>> = std::sync::OnceLock::new();
    let solve = || -> Result<Vec<TurnSolve>, Box<dyn std::error::Error>> {
        let (text, flop, turn) = BOARDS[0];
        let library = library("suits-props", text)?;
        let board = (cards(flop)?, turn.parse()?);
        let solves =
            SuitPermutation::ALL.map(|permutation| solved(&library, board, &[], permutation));
        solves.into_iter().collect()
    };
    SOLVES
        .get_or_init(|| solve().map_err(|error| error.to_string()))
        .as_deref()
        .map_err(Clone::clone)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn an_evaluation_is_the_same_for_a_renamed_spot(
        permutation in 0usize..SuitPermutation::COUNT,
        river in 0u8..52,
        hand in 0usize..64,
        position in 0usize..2,
        decision in 0usize..TURN_LINES.len() + RIVER_LINES.len(),
    ) {
        let fail = |error: &dyn std::fmt::Display| TestCaseError::fail(error.to_string());
        let solves = renamings().map_err(|error| fail(&error))?;
        let (first, second) = (&solves[0], &solves[permutation]);
        let permutation = SuitPermutation::ALL[permutation];
        let hands = first.hands(BOTH[position]);
        let hand = hands[hand % hands.len()].0;
        let river = Card::from_id(river).ok_or_else(|| fail(&"a card"))?;
        let decision: Decision = match decision.checked_sub(TURN_LINES.len()) {
            None => (TURN_LINES[decision], None),
            Some(index) => (RIVER_LINES[index].0, Some((river, RIVER_LINES[index].1))),
        };
        let own = evaluated_at(first, hand, decision);
        let other = evaluated(second, permutation, hand, decision);
        let covered = same_evaluated(&own, &other).map_err(|error| fail(&error))?;
        // A river card of the board or of the hand is an error for both
        // spots.
        let taken = first.board().contains(&river) || hand.contains(&river);
        prop_assert_eq!(own.is_err(), decision.1.is_some() && taken);
        prop_assert!(!covered || own.is_ok());
    }
}
