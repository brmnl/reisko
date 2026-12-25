//! Tests of the safe re-solve of the turn: a pack with the values at the
//! start of the turn, the kind of solve that every result states, the
//! order of the suits, the limits of a solve, the re-solve of one player
//! on a line that the other never takes, and packs that do not hold what a
//! safe re-solve needs. The tests of the guarantee are in `guarantee.rs`.

mod common;

use std::path::PathBuf;
use std::sync::OnceLock;

use common::{TestResult, generated, job_with_turn_values, renamed, rewritten, with_one_action};
use proptest::prelude::*;
use reisko_cards::{Card, SuitPermutation};
use reisko_postflop::{PostflopError, SolveOptions};
use reisko_reader::PackReader;
use reisko_store::{BlockKind, Key, Precision, TURN_VALUE_COLUMNS, ValueBlock};
use reisko_study::{
    Evaluated, LaterSpot, Library, LiveOptions, Lock, NotCovered, ReferenceKind, StudyError,
    TurnSolve, TurnSolved, Viewed,
};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position};

use Action::{Bet, Call, Check};

/// A result of a helper that can fail in several ways.
type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

fn cards<const N: usize>(names: [&str; N]) -> Fallible<[Card; N]> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

/// Returns the path of the pack of the job with the values at the start
/// of the turn. It is written once per process.
fn pack_path() -> Fallible<PathBuf> {
    static PACK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let path = PACK.get_or_init(|| {
        let job = job_with_turn_values()?;
        let written = generated("safe", &job).map_err(|error| error.to_string())?;
        Ok(written.0)
    });
    Ok(path.clone()?)
}

/// Opens the pack of the job with the values at the start of the turn.
fn library() -> Fallible<Library> {
    Ok(Library::new(PackReader::open(pack_path()?)?)?)
}

/// Returns the path of the pack of the same job without the values.
fn plain_path() -> Fallible<PathBuf> {
    static PACK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let path = PACK.get_or_init(|| {
        let job =
            job_with_turn_values()?.replace("\"turn_values\": true", "\"turn_values\": false");
        let written = generated("safe-plain", &job).map_err(|error| error.to_string())?;
        Ok(written.0)
    });
    Ok(path.clone()?)
}

/// Opens the pack of the same job without the values.
fn plain_library() -> Fallible<Library> {
    Ok(Library::new(PackReader::open(plain_path()?)?)?)
}

/// The limits of a solve that runs a fixed number of iterations.
fn limits(iterations: u64) -> LiveOptions {
    LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.0)
            .with_max_iterations(iterations),
    )
}

/// Solves the turn after a line of a flop.
fn solved_turn(
    library: &Library,
    (flop, turn): ([Card; 3], Card),
    line: &[Action],
    options: &LiveOptions,
) -> Fallible<TurnSolve> {
    match library.solve_turn(flop, line, turn, options, |_| false)? {
        TurnSolved::Covered(solve) => Ok(*solve),
        TurnSolved::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

/// Returns the frequencies of every hand of the player out of position at
/// the first decision of the turn, with the kind that each evaluation
/// states, sorted by hand.
fn first_decision(solve: &TurnSolve) -> Fallible<Vec<([Card; 2], Vec<f64>)>> {
    let mut rows = Vec::new();
    for (hand, _) in solve.hands(Position::OutOfPosition) {
        let Evaluated::Covered(evaluation) = solve.evaluate(&LaterSpot::new(hand))? else {
            return Err("the first decision is covered".into());
        };
        let reference = evaluation.reference();
        assert_eq!(reference.kind(), solve.kind());
        // The exploitability is that of the game from the ranges, which
        // the frequencies and the values are of.
        assert_eq!(
            reference.exploitability_share().map(f64::to_bits),
            Some(solve.exploitability_share().to_bits())
        );
        assert_eq!(
            reference.re_solve_accuracy_share().map(f64::to_bits),
            solve.re_solve_accuracy_share().map(f64::to_bits)
        );
        let frequencies: Vec<f64> = evaluation
            .actions()
            .iter()
            .map(reisko_study::ActionResult::frequency)
            .collect();
        assert!((frequencies.iter().sum::<f64>() - 1.0).abs() < 1e-6);
        rows.push((hand, frequencies));
    }
    rows.sort_by_key(|(hand, _)| *hand);
    Ok(rows)
}

/// Returns the hands of both players with their weights, sorted by hand.
fn weights(solve: &TurnSolve) -> Vec<([Card; 2], u64)> {
    let mut all = Vec::new();
    for position in Position::ALL {
        let hands = solve.hands(position).into_iter();
        all.extend(hands.map(|(hand, weight)| (hand, weight.to_bits())));
    }
    all.sort_unstable();
    all
}

#[test]
fn a_pack_with_the_values_gives_a_safe_re_solve_and_every_result_says_so() -> TestResult {
    let library = library()?;
    assert!(library.job().turn_values());
    let spot = (cards(["Ks", "7d", "4c"])?, "2h".parse()?);
    let line = [Check, Check];

    // The default: a safe re-solve, which is two solves.
    let safe = solved_turn(&library, spot, &line, &limits(40))?;
    assert_eq!(safe.kind(), ReferenceKind::SafeResolve);
    assert_eq!(safe.locks(), 0);
    let reports = safe.re_solves().ok_or("a safe re-solve has two solves")?;
    for report in reports {
        assert_eq!(report.iterations(), 40);
        assert!(report.exploitability() > 0.0);
    }
    // The report is that of the less accurate one.
    let larger = reports[0].exploitability().max(reports[1].exploitability());
    assert_eq!(safe.report().exploitability().to_bits(), larger.to_bits());
    assert!(reports.contains(safe.report()));
    let safe_rows = first_decision(&safe)?;
    let Viewed::Covered(view) = safe.range_view(&[], None)? else {
        return Err("the first decision is covered".into());
    };
    assert_eq!(view.kind(), ReferenceKind::SafeResolve);
    // The solver of the result holds both strategies in the game from the
    // ranges. Its values sum to the pot of 100, which a game with the
    // choice to end the hand does not do.
    let values = safe.solver().values();
    assert!((values[0] + values[1] - 100.0).abs() < 1e-6, "{values:?}");
    assert_eq!(safe.solver().iterations(), 0);
    assert!(safe.solver().exploitability() > 0.0);
    // The accuracy of the re-solve is a number of its own.
    let accuracy = safe.re_solve_accuracy_share().ok_or("an accuracy")?;
    assert_eq!(accuracy.to_bits(), (larger / 100.0).to_bits());

    // A caller can ask for a solve from the ranges.
    let asked = limits(40).with_ranges_only(true);
    let ranges = solved_turn(&library, spot, &line, &asked)?;
    assert_eq!(ranges.kind(), ReferenceKind::LiveSolve);
    assert!(ranges.re_solves().is_none());
    assert!(ranges.re_solve_accuracy_share().is_none());
    let ranges_rows = first_decision(&ranges)?;
    let Viewed::Covered(view) = ranges.range_view(&[], None)? else {
        return Err("the first decision is covered".into());
    };
    assert_eq!(view.kind(), ReferenceKind::LiveSolve);
    // Both kinds start from the same hands with the same weights.
    assert_eq!(weights(&safe), weights(&ranges));
    // Their strategies differ.
    assert_eq!(safe_rows.len(), ranges_rows.len());
    let differ = safe_rows.iter().zip(&ranges_rows).any(|(own, other)| {
        let pairs = own.1.iter().zip(&other.1);
        own.0 == other.0 && pairs.clone().any(|(own, other)| (own - other).abs() > 0.01)
    });
    assert!(differ, "{safe_rows:?} {ranges_rows:?}");

    // A pack without the values gives the solve from the ranges, whatever
    // the options ask for, and it is the same solve.
    let plain = plain_library()?;
    assert!(!plain.job().turn_values());
    for options in [limits(40), asked] {
        let solve = solved_turn(&plain, spot, &line, &options)?;
        assert_eq!(solve.kind(), ReferenceKind::LiveSolve);
        assert_eq!(solve.report(), ranges.report());
        assert_eq!(first_decision(&solve)?, ranges_rows);
    }

    // A solve with locks is a solve from the ranges.
    let lock = Lock::spread(&[], &[0.5, 0.5]);
    let locked =
        library.solve_turn_locked(spot.0, &line, spot.1, &[lock], &limits(40), |_| false)?;
    let locked = locked.covered().ok_or("the line is covered")?;
    assert_eq!(locked.kind(), ReferenceKind::LockedSolve);
    assert!(locked.re_solves().is_none());

    // The view of a decision of the flop is that of the stored solution.
    let Viewed::Covered(view) = library.range_view(spot.0, &[])? else {
        return Err("the flop is covered".into());
    };
    assert_eq!(view.kind(), ReferenceKind::Stored);
    Ok(())
}

/// Returns the frequencies and the values of every action for every hand
/// of the player who acts after a line of the turn, as bits. `permutation`
/// renames the hands that are asked for, and the rows are in the order of
/// the hands before the renaming.
fn decision_bits(
    solve: &TurnSolve,
    hands: &[[Card; 2]],
    permutation: SuitPermutation,
    turn_line: &[Action],
) -> Fallible<Vec<Vec<(u64, u64)>>> {
    let mut rows = Vec::new();
    for hand in hands {
        let spot = LaterSpot::new(renamed(permutation, *hand)).after(turn_line);
        let Evaluated::Covered(evaluation) = solve.evaluate(&spot)? else {
            return Err(format!("{hand:?} is not covered after {turn_line:?}").into());
        };
        assert_eq!(evaluation.reference().kind(), solve.kind());
        let numbers = evaluation.actions().iter();
        rows.push(
            numbers
                .map(|action| (action.frequency().to_bits(), action.value().to_bits()))
                .collect(),
        );
    }
    Ok(rows)
}

#[test]
fn a_safe_re_solve_and_its_twin_with_renamed_suits_give_the_same_bits() -> TestResult {
    let library = library()?;
    // A turn with every suit on the board, and two turns on a flop of two
    // suits. On the last one two suits are not on the board, so renamings
    // keep the board, and the ranges and the values decide.
    let spots = [
        (cards(["Ks", "7d", "4c"])?, "2h"),
        (cards(["Ks", "7s", "4c"])?, "2d"),
        (cards(["Ks", "7s", "4c"])?, "9c"),
    ];
    let line = [Check, Check];
    for (flop, turn) in spots {
        let turn: Card = turn.parse()?;
        let first = solved_turn(&library, (flop, turn), &line, &limits(40))?;
        assert_eq!(first.kind(), ReferenceKind::SafeResolve);
        let hands = Position::ALL.map(|position| -> Vec<[Card; 2]> {
            let listed = first.hands(position).into_iter();
            listed.map(|(hand, _)| hand).collect()
        });
        // The decisions of the turn: the player out of position first and
        // after a check and a bet, the player in position after a check
        // and after a bet.
        let decisions: [(usize, &[Action]); 4] = [
            (0, &[]),
            (0, &[Check, Bet(50)]),
            (1, &[Check]),
            (1, &[Bet(50)]),
        ];
        let identity = SuitPermutation::IDENTITY;
        let mut own = Vec::new();
        for (player, turn_line) in decisions {
            own.push(decision_bits(&first, &hands[player], identity, turn_line)?);
        }
        for permutation in [5, 14, 23].map(|index| SuitPermutation::ALL[index]) {
            assert_ne!(permutation, identity);
            let spot = (renamed(permutation, flop), permutation.apply(turn));
            let twin = solved_turn(&library, spot, &line, &limits(40))?;
            assert_eq!(twin.kind(), ReferenceKind::SafeResolve);
            // The two solves of the re-solve, and what stands for them.
            assert_eq!(twin.re_solves(), first.re_solves());
            assert_eq!(twin.report(), first.report());
            // The solver got the same cards with the same weights.
            assert_eq!(
                twin.solver().subgame().board(),
                first.solver().subgame().board()
            );
            for position in Position::ALL {
                let weights =
                    |solve: &TurnSolve| solve.solver().reach_at(0, &[], position).map(bits_of);
                assert_eq!(weights(&twin), weights(&first));
                assert_eq!(
                    twin.solver().subgame().hands(position),
                    first.solver().subgame().hands(position)
                );
            }
            // Every hand and its renamed hand have the same numbers.
            for ((player, turn_line), own) in decisions.into_iter().zip(&own) {
                let other = decision_bits(&twin, &hands[player], permutation, turn_line)?;
                assert_eq!(&other, own, "{flop:?} {turn} {turn_line:?}");
            }
        }
    }
    Ok(())
}

fn bits_of(numbers: Vec<f64>) -> Vec<u64> {
    numbers.into_iter().map(f64::to_bits).collect()
}

/// Returns the bytes that a solve of the turn needs, from the error of a
/// solve with a limit of 16 bytes.
fn needed(library: &Library, spot: ([Card; 3], Card), options: LiveOptions) -> Fallible<u64> {
    let tiny = options.with_memory_limit(16);
    match library.solve_turn(spot.0, &[Check, Check], spot.1, &tiny, |_| false) {
        Err(StudyError::Live(PostflopError::MemoryLimit { needed, limit: 16 })) => Ok(needed),
        other => Err(format!("{other:?}").into()),
    }
}

#[test]
fn a_safe_re_solve_keeps_the_limits_of_its_options() -> TestResult {
    let library = library()?;
    let spot = (cards(["Ks", "7d", "4c"])?, "2h".parse()?);
    let line = [Check, Check];

    // The memory limit is for the three games that a safe re-solve holds
    // at a time: one for the strategy of each player, and the game from
    // the ranges without the symmetry of suits.
    let from_ranges = needed(&library, spot, limits(40).with_ranges_only(true))?;
    let safe = needed(&library, spot, limits(40))?;
    assert!(safe > 3 * from_ranges, "{safe} {from_ranges}");
    let enough = limits(40).with_memory_limit(safe);
    assert_eq!(
        solved_turn(&library, spot, &line, &enough)?.kind(),
        ReferenceKind::SafeResolve
    );
    let short = limits(40).with_memory_limit(safe - 1);
    let refused = library.solve_turn(spot.0, &line, spot.1, &short, |_| false);
    assert!(
        matches!(
            refused,
            Err(StudyError::Live(PostflopError::MemoryLimit { needed, limit }))
                if needed == safe && limit == safe - 1
        ),
        "{refused:?}"
    );

    // A caller that stops at once gets a result that says so.
    let stopped = library.solve_turn(spot.0, &line, spot.1, &limits(40), |_| true)?;
    let stopped = stopped.covered().ok_or("the line is covered")?;
    assert_eq!(stopped.kind(), ReferenceKind::SafeResolve);
    assert!(stopped.report().stopped());
    for report in stopped.re_solves().ok_or("two solves")? {
        assert!(report.stopped());
        assert_eq!(report.iterations(), 0);
    }

    // The two solves run in turns, one check interval of 10 iterations at
    // a time. A caller that stops after 30 iterations in all has given 20
    // to the first and 10 to the second, and not all 30 to the first.
    let mut asked = 0;
    let budget = |_| {
        asked += 1;
        asked > 30
    };
    let limited = library.solve_turn(spot.0, &line, spot.1, &limits(1_000), budget)?;
    let limited = limited.covered().ok_or("the line is covered")?;
    let reports = limited.re_solves().ok_or("two solves")?;
    assert_eq!([reports[0].iterations(), reports[1].iterations()], [20, 10]);
    assert!(reports[0].stopped() && reports[1].stopped());

    // Each solve ends at its own target, at a check. With a target that
    // both reach they do not run to the limit.
    let loose = LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.02)
            .with_max_iterations(1_000),
    );
    let solve = solved_turn(&library, spot, &line, &loose)?;
    for report in solve.re_solves().ok_or("two solves")? {
        assert!(report.converged() && !report.stopped());
        assert!(report.iterations() < 1_000 && report.iterations() % 10 == 0);
        assert!(report.exploitability_share() <= 0.02);
    }
    assert!(solve.report().converged());
    Ok(())
}

/// Walks a line of the flop in the tree of a job and returns the node at
/// which the turn card is dealt.
fn dealt_at(tree: &BetTree, line: &[Action]) -> Fallible<NodeId> {
    let mut node = 0;
    for played in line {
        let NodeKind::Decision {
            actions, children, ..
        } = tree.nodes()[node].kind()
        else {
            return Err("the line leaves the tree".into());
        };
        let index = actions.iter().position(|action| action == played);
        node = children[index.ok_or("an action of the tree")?];
    }
    Ok(node)
}

/// Returns the reason why the turn after a line is not solved.
fn not_covered(
    library: &Library,
    spot: ([Card; 3], Card),
    line: &[Action],
    options: &LiveOptions,
) -> Fallible<NotCovered> {
    match library.solve_turn(spot.0, line, spot.1, options, |_| false)? {
        TurnSolved::NotCovered(reason) => Ok(reason),
        TurnSolved::Covered(solve) => Err(format!("solved as {:?}", solve.kind()).into()),
    }
}

/// Returns the pack of the job with the values, in which one player takes
/// one action with every hand at a decision of the flop, on every flop.
/// `at` is the line that leads to the decision. Only the frequencies of
/// that decision change: the strategy of the other player and the values
/// at the start of the turn are those of the job.
fn with_one_choice(
    name: &str,
    source: &PathBuf,
    at: &[Action],
    taken: Action,
) -> Fallible<Library> {
    let library = Library::new(PackReader::open(source)?)?;
    let decision = library.decision(at).ok_or("a decision")?;
    let node = u32::try_from(decision.node())?;
    let index = decision
        .actions()
        .iter()
        .position(|action| *action == taken);
    let index = index.ok_or("an action of the decision")?;
    let changed = rewritten(source, name, |key, block| {
        if (key.node(), key.kind()) == (node, BlockKind::FREQUENCIES) {
            with_one_action(key.flop(), block, index, |_| true).ok()
        } else {
            Some(block.to_vec())
        }
    })?;
    Ok(Library::new(PackReader::open(&changed)?)?)
}

/// Opens the pack in which the player in position never bets after a
/// check: every hand checks behind. The player out of position still
/// checks and calls with a range, and the pack holds the values of every
/// hand of the other player after that line.
fn never_bets_behind(test: &str) -> Fallible<Library> {
    let name = format!("safe-one-player-{test}");
    with_one_choice(&name, &pack_path()?, &[Check], Check)
}

/// Returns the frequencies of every hand of a player at a decision of the
/// turn, sorted by hand.
fn frequencies_at(
    solve: &TurnSolve,
    player: Position,
    turn_line: &[Action],
) -> Fallible<Vec<([Card; 2], Vec<f64>)>> {
    let mut rows = Vec::new();
    for (hand, _) in solve.hands(player) {
        let spot = LaterSpot::new(hand).after(turn_line);
        let Evaluated::Covered(evaluation) = solve.evaluate(&spot)? else {
            return Err(format!("{hand:?} is not covered after {turn_line:?}").into());
        };
        assert_eq!(evaluation.reference().kind(), solve.kind());
        assert_eq!(evaluation.player(), player);
        let actions = evaluation.actions().iter();
        rows.push((
            hand,
            actions.map(reisko_study::ActionResult::frequency).collect(),
        ));
    }
    rows.sort_by_key(|(hand, _)| *hand);
    Ok(rows)
}

#[test]
fn a_line_that_one_player_never_takes_is_re_solved_for_the_other_player() -> TestResult {
    let library = library()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let spot = (flop, "2h".parse()?);
    let line = [Check, Bet(50), Call];
    let both = solved_turn(&library, spot, &line, &limits(40))?;
    assert_eq!(both.kind(), ReferenceKind::SafeResolve);
    assert_eq!(both.covered_player(), None);

    let one = never_bets_behind("kinds")?;
    let alone = solved_turn(&one, spot, &line, &limits(40))?;
    // The result states that it is a safe re-solve of one player, and of
    // which one.
    let (covered, other) = (Position::OutOfPosition, Position::InPosition);
    assert_eq!(alone.kind(), ReferenceKind::SafeResolveOfOnePlayer);
    assert_eq!(alone.covered_player(), Some(covered));
    assert_eq!(alone.locks(), 0);
    // It is one solve: the one that a safe re-solve of both players makes
    // for this player, with the same range, the same values and the same
    // steps. On this board every suit is told apart, so both get the same
    // cards, and the two reports are the same in every bit.
    assert!(alone.re_solves().is_none());
    let reports = both.re_solves().ok_or("two solves")?;
    assert_eq!(alone.report(), &reports[covered.index()]);
    assert_eq!(alone.report().iterations(), 40);
    let accuracy = alone.re_solve_accuracy_share().ok_or("an accuracy")?;
    assert_eq!(
        accuracy.to_bits(),
        alone.report().exploitability_share().to_bits()
    );
    assert!(accuracy > 0.0);

    // The covered player has the hands that the stored strategy brings to
    // the turn, and the other player has none.
    let bits = |solve: &TurnSolve, position| -> Vec<([Card; 2], u64)> {
        let hands = solve.hands(position).into_iter();
        hands
            .map(|(hand, weight)| (hand, weight.to_bits()))
            .collect()
    };
    assert_eq!(bits(&alone, covered), bits(&both, covered));
    assert!(alone.hands(covered).len() > 10);
    assert_eq!(alone.hands(other).len(), 0);

    // The strategy of the covered player is that of the same solve in
    // the re-solve of both players, at both decisions of that player. The
    // re-solve of both players stores it again with 32 bits, so the
    // numbers agree to seven digits. The pot of the turn is 200, so the
    // bet of half the pot is 100.
    for turn_line in [&[][..], &[Check, Bet(100)][..]] {
        let own = frequencies_at(&alone, covered, turn_line)?;
        let same = frequencies_at(&both, covered, turn_line)?;
        assert_eq!(own.len(), same.len());
        for ((hand, own), (other_hand, same)) in own.iter().zip(&same) {
            assert_eq!(hand, other_hand);
            assert!((own.iter().sum::<f64>() - 1.0).abs() < 1e-6);
            for (own, same) in own.iter().zip(same) {
                assert!((own - same).abs() < 1e-6, "{hand:?}: {own} {same}");
            }
        }
    }

    // The result states how much of the range of the other player plays
    // on in the game of the re-solve: the weight of the hands that play,
    // as a share of all hands that the other player can hold. On this
    // rough pack it is below one percent, because the stored values are
    // more than these hands can win against the re-solved strategy.
    let share = alone.plays_on_share().ok_or("a share")?;
    let playing = alone.solver().reach_at(0, &[], other).ok_or("a range")?;
    let held = alone.solver().subgame().weights(other);
    assert_eq!(held.len(), 20);
    let expected = playing.iter().sum::<f64>() / held.iter().sum::<f64>();
    assert_eq!(share.to_bits(), expected.to_bits());
    assert!(share > 0.0 && share < 0.01, "{share}");
    assert!(both.plays_on_share().is_none());
    Ok(())
}

#[test]
fn a_safe_re_solve_of_one_player_answers_for_that_player_only() -> TestResult {
    let library = library()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let spot = (flop, "2h".parse()?);
    let line = [Check, Bet(50), Call];
    let both = solved_turn(&library, spot, &line, &limits(40))?;
    let one = never_bets_behind("answers")?;
    let alone = solved_turn(&one, spot, &line, &limits(40))?;
    let covered = Position::OutOfPosition;
    assert_eq!(alone.covered_player(), Some(covered));
    let accuracy = alone.re_solve_accuracy_share().ok_or("an accuracy")?;
    let share = alone.plays_on_share().ok_or("a share")?;

    // An evaluation of a hand of the covered player states the kind and
    // two numbers: the accuracy of the re-solve, and the share of the
    // range of the other player that its values are values against. It
    // states no exploitability, because there is no game from the ranges.
    let (hand, _) = alone.hands(covered)[0];
    let Evaluated::Covered(evaluation) = alone.evaluate(&LaterSpot::new(hand))? else {
        return Err("the first decision is covered".into());
    };
    let reference = evaluation.reference();
    assert_eq!(reference.kind(), ReferenceKind::SafeResolveOfOnePlayer);
    assert_eq!(evaluation.player(), covered);
    assert!(reference.exploitability_share().is_none());
    assert_eq!(
        reference.re_solve_accuracy_share().map(f64::to_bits),
        Some(accuracy.to_bits())
    );
    assert_eq!(
        reference.plays_on_share().map(f64::to_bits),
        Some(share.to_bits())
    );
    let Viewed::Covered(view) = alone.range_view(&[], None)? else {
        return Err("the first decision is covered".into());
    };
    assert_eq!(view.kind(), ReferenceKind::SafeResolveOfOnePlayer);
    assert_eq!(view.player(), covered);
    assert_eq!(view.hands().len(), alone.hands(covered).len());

    // A decision of the other player stays not covered, for a hand of
    // the range of that player and for any other hand. The other player
    // acts after a check.
    let held: [Card; 2] = cards(["Qh", "Qd"])?;
    for asked in [held, hand] {
        let later = LaterSpot::new(asked).after(&[Check]);
        assert_eq!(
            alone.evaluate(&later)?,
            Evaluated::NotCovered(NotCovered::UnreachedByOnePlayer),
            "{asked:?}"
        );
    }
    assert!(matches!(
        alone.range_view(&[Check], None)?,
        Viewed::NotCovered(NotCovered::UnreachedByOnePlayer)
    ));
    // The same decision is covered in a re-solve of both players.
    let later = LaterSpot::new(held).after(&[Check]);
    assert!(matches!(both.evaluate(&later)?, Evaluated::Covered(_)));
    // A hand that the covered player does not hold is named as such.
    let later = LaterSpot::new(held);
    assert_eq!(
        alone.evaluate(&later)?,
        Evaluated::NotCovered(NotCovered::Hand)
    );

    // A solve from the ranges has no range to solve from, with the values
    // or without them, and neither has a solve with locks.
    let from_ranges = limits(40).with_ranges_only(true);
    assert_eq!(
        not_covered(&one, spot, &line, &from_ranges)?,
        NotCovered::Unreached
    );
    let lock = Lock::spread(&[], &[0.5, 0.5]);
    let locked = one.solve_turn_locked(spot.0, &line, spot.1, &[lock], &limits(40), |_| false)?;
    assert!(matches!(
        locked,
        TurnSolved::NotCovered(NotCovered::Unreached)
    ));
    let plain = with_one_choice("safe-one-player-plain", &plain_path()?, &[Check], Check)?;
    assert_eq!(
        not_covered(&plain, spot, &line, &limits(40))?,
        NotCovered::Unreached
    );
    // The lines that both players take are solved as before.
    let checked = solved_turn(&one, spot, &[Check, Check], &limits(40))?;
    assert_eq!(checked.kind(), ReferenceKind::SafeResolve);
    assert_eq!(checked.covered_player(), None);
    Ok(())
}

/// Returns the spot of the tests on a flop: the flop with the turn card
/// `2h`.
fn spot_of(flop: [Card; 3]) -> Fallible<([Card; 3], Card)> {
    Ok((flop, "2h".parse()?))
}

/// A pack in which one player never takes a line of the flop: a name, the
/// line that leads to a decision of the flop, the one action that the
/// player takes there with every hand, the line that the player then
/// never takes, and the player that the re-solve of that line covers.
type OneChoice = (
    &'static str,
    &'static [Action],
    Action,
    &'static [Action],
    Position,
);

#[test]
fn either_player_can_be_the_one_that_a_safe_re_solve_covers() -> TestResult {
    let flop = cards(["Ks", "7d", "4c"])?;
    let spot = spot_of(flop)?;
    for (index, (name, _, _, line, covered)) in ONE_CHOICES.into_iter().enumerate() {
        let one = one_choice_library(index)?;
        let alone = solved_turn(&one, spot, line, &limits(40))?;
        assert_eq!(alone.kind(), ReferenceKind::SafeResolveOfOnePlayer);
        assert_eq!(alone.covered_player(), Some(covered), "{name}");
        assert_eq!(alone.hands(covered.opponent()).len(), 0);
        // The player out of position acts first on the turn, and the
        // player in position after a check.
        let decisions: [(&[Action], Position); 2] = [
            (&[], Position::OutOfPosition),
            (&[Check], Position::InPosition),
        ];
        for (turn_line, acting) in decisions {
            let view = alone.range_view(turn_line, None)?;
            if acting == covered {
                let view = view.covered().ok_or("the decision is covered")?;
                assert_eq!(view.player(), covered);
                assert_eq!(view.kind(), ReferenceKind::SafeResolveOfOnePlayer);
                assert_eq!(
                    frequencies_at(&alone, covered, turn_line)?.len(),
                    view.hands().len()
                );
            } else {
                assert!(matches!(
                    view,
                    Viewed::NotCovered(NotCovered::UnreachedByOnePlayer)
                ));
            }
        }
    }
    Ok(())
}

/// Returns the bytes that a solve of the turn after a line needs, from
/// the error of a solve with a limit of 16 bytes.
fn needed_after(library: &Library, spot: ([Card; 3], Card), line: &[Action]) -> Fallible<u64> {
    let tiny = limits(40).with_memory_limit(16);
    match library.solve_turn(spot.0, line, spot.1, &tiny, |_| false) {
        Err(StudyError::Live(PostflopError::MemoryLimit { needed, limit: 16 })) => Ok(needed),
        other => Err(format!("{other:?}").into()),
    }
}

#[test]
fn a_safe_re_solve_of_one_player_keeps_the_limits_of_its_options() -> TestResult {
    let library = library()?;
    let one = never_bets_behind("limits")?;
    let spot = spot_of(cards(["Ks", "7d", "4c"])?)?;
    let line = [Check, Bet(50), Call];
    let kind = ReferenceKind::SafeResolveOfOnePlayer;

    // The memory limit is for the one game that the solve holds. A safe
    // re-solve of both players holds that game and two more.
    let both = needed_after(&library, spot, &line)?;
    let alone = needed_after(&one, spot, &line)?;
    assert_eq!((alone, both), (27_880, 83_240));
    let enough = limits(40).with_memory_limit(alone);
    let solve = solved_turn(&one, spot, &line, &enough)?;
    assert_eq!(solve.kind(), kind);
    assert_eq!(solve.solver().subgame().memory_bytes(), alone);
    let short = limits(40).with_memory_limit(alone - 1);
    let refused = one.solve_turn(spot.0, &line, spot.1, &short, |_| false);
    assert!(
        matches!(
            refused,
            Err(StudyError::Live(PostflopError::MemoryLimit { needed, limit }))
                if needed == alone && limit == alone - 1
        ),
        "{refused:?}"
    );

    // The iteration limit ends the solve.
    assert_eq!(solve.report().iterations(), 40);
    assert!(!solve.report().converged() && !solve.report().stopped());

    // A caller that stops at once gets a result that says so.
    let stopped = one.solve_turn(spot.0, &line, spot.1, &limits(40), |_| true)?;
    let stopped = stopped.covered().ok_or("the line is covered")?;
    assert_eq!(stopped.kind(), kind);
    assert!(stopped.report().stopped());
    assert_eq!(stopped.report().iterations(), 0);

    // `stop` is asked before every iteration, with the number of
    // iterations that the solve has run. A caller that stops after 30
    // questions has given all 30 iterations to the one solve.
    let mut asked = Vec::new();
    let budget = |iterations| {
        asked.push(iterations);
        asked.len() > 30
    };
    let limited = one.solve_turn(spot.0, &line, spot.1, &limits(1_000), budget)?;
    let limited = limited.covered().ok_or("the line is covered")?;
    assert!(limited.report().stopped());
    assert_eq!(limited.report().iterations(), 30);
    assert_eq!(asked, (0..=30).collect::<Vec<u64>>());

    // The solve ends at its target, at a check: at the same iteration and
    // with the same numbers as the solve of this player in a re-solve of
    // both. It checks after every 10 iterations, as that solve does. The
    // loose target is reached at the first check, and the tight one at
    // the third, where a solve that predicts its checks does not look.
    for (target, iterations) in [(0.02, 10), (0.000_01, 30)] {
        let options = LiveOptions::new().with_solve_options(
            SolveOptions::new()
                .with_target(target)
                .with_max_iterations(1_000),
        );
        let solve = solved_turn(&one, spot, &line, &options)?;
        let report = solve.report();
        assert!(report.converged() && !report.stopped());
        assert_eq!(report.iterations(), iterations, "{target}");
        assert!(report.exploitability_share() <= target);
        let both = solved_turn(&library, spot, &line, &options)?;
        assert_eq!(report, &both.re_solves().ok_or("two solves")?[0]);
    }
    Ok(())
}

#[test]
fn a_safe_re_solve_of_one_player_and_its_twin_with_renamed_suits_give_the_same_bits() -> TestResult
{
    let one = never_bets_behind("suits")?;
    // A turn with every suit on the board, and two turns on a flop of two
    // suits. On the last one two suits are not on the board, so renamings
    // keep the board, and the range and the values decide.
    let spots = [
        (cards(["Ks", "7d", "4c"])?, "2h"),
        (cards(["Ks", "7s", "4c"])?, "2d"),
        (cards(["Ks", "7s", "4c"])?, "9c"),
    ];
    let line = [Check, Bet(50), Call];
    let covered = Position::OutOfPosition;
    for (flop, turn) in spots {
        let turn: Card = turn.parse()?;
        let first = solved_turn(&one, (flop, turn), &line, &limits(40))?;
        assert_eq!(first.kind(), ReferenceKind::SafeResolveOfOnePlayer);
        let listed = first.hands(covered).into_iter();
        let hands: Vec<[Card; 2]> = listed.map(|(hand, _)| hand).collect();
        assert!(hands.len() > 10);
        let decisions: [&[Action]; 2] = [&[], &[Check, Bet(100)]];
        let identity = SuitPermutation::IDENTITY;
        let mut own = Vec::new();
        for turn_line in decisions {
            own.push(decision_bits(&first, &hands, identity, turn_line)?);
        }
        for permutation in [5, 14, 23].map(|index| SuitPermutation::ALL[index]) {
            let spot = (renamed(permutation, flop), permutation.apply(turn));
            let twin = solved_turn(&one, spot, &line, &limits(40))?;
            assert_eq!(twin.kind(), ReferenceKind::SafeResolveOfOnePlayer);
            assert_eq!(twin.covered_player(), Some(covered));
            assert_eq!(twin.report(), first.report());
            assert_eq!(
                twin.plays_on_share().map(f64::to_bits),
                first.plays_on_share().map(f64::to_bits)
            );
            assert_eq!(
                twin.solver().subgame().board(),
                first.solver().subgame().board()
            );
            // Every hand and its renamed hand have the same numbers.
            for (turn_line, own) in decisions.into_iter().zip(&own) {
                let other = decision_bits(&twin, &hands, permutation, turn_line)?;
                assert_eq!(&other, own, "{flop:?} {turn} {turn_line:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_pack_that_states_the_values_and_lacks_them_is_damaged() -> TestResult {
    let library = library()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let ids = reisko_cards::canonical_flop(flop).0.map(Card::id);
    let spot = (flop, "2h".parse()?);
    let line = [Check, Check];
    let missing = dealt_at(library.job().tree(), &line)?;
    let node = u32::try_from(missing)?;
    // The pack without the block of the values after two checks. Its job
    // still states the values.
    let changed = rewritten(&pack_path()?, "safe-missing", |key, block| {
        let dropped = (key.flop(), key.node(), key.kind()) == (ids, node, BlockKind::TURN_VALUES);
        (!dropped).then(|| block.to_vec())
    })?;
    let damaged = Library::new(PackReader::open(&changed)?)?;
    assert!(damaged.job().turn_values());

    // The solve is not silently one from the ranges.
    let error = damaged.solve_turn(spot.0, &line, spot.1, &limits(40), |_| false);
    assert!(
        matches!(error, Err(StudyError::MissingTurnValues { node }) if node == missing),
        "{error:?}"
    );
    assert_eq!(
        StudyError::MissingTurnValues { node: 7 }.to_string(),
        "the pack is damaged: its job states the values at the start of the turn, and the \
         block of the node 7 is missing"
    );
    // A caller who asks for a solve from the ranges gets one, and a line
    // whose block is there is re-solved safely.
    let from_ranges = limits(40).with_ranges_only(true);
    assert_eq!(
        solved_turn(&damaged, spot, &line, &from_ranges)?.kind(),
        ReferenceKind::LiveSolve
    );
    assert_eq!(
        solved_turn(&damaged, spot, &[Bet(50), Call], &limits(40))?.kind(),
        ReferenceKind::SafeResolve
    );
    Ok(())
}

#[test]
fn stored_values_that_no_hand_can_have_are_an_error() -> TestResult {
    let library = library()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let ids = reisko_cards::canonical_flop(flop).0.map(Card::id);
    let spot = (flop, "2h".parse()?);
    let line = [Check, Check];
    let dealt = dealt_at(library.job().tree(), &line)?;
    let node = u32::try_from(dealt)?;
    // The job has a pot of 100 and stacks of 400, so no hand is worth
    // more than 900 chips or less than 0.
    for (name, shift) in [("high", 1e6), ("huge", 1e300), ("low", -1_000.0)] {
        let moved = |key: Key, block: &[u8]| {
            if (key.flop(), key.node(), key.kind()) != (ids, node, BlockKind::TURN_VALUES) {
                return Some(block.to_vec());
            }
            let values = ValueBlock::parse(block).ok()?.decode().ok()?;
            let values: Vec<f64> = values.iter().map(|value| value + shift).collect();
            ValueBlock::encode(&values, TURN_VALUE_COLUMNS, Precision::Bits16).ok()
        };
        let changed = rewritten(&pack_path()?, &format!("safe-values-{name}"), moved)?;
        let damaged = Library::new(PackReader::open(&changed)?)?;
        let error = damaged.solve_turn(spot.0, &line, spot.1, &limits(40), |_| false);
        let (node, value, limit) = match error {
            Err(StudyError::InvalidTurnValue { node, value, limit }) => (node, value, limit),
            other => return Err(format!("{name}: {other:?}").into()),
        };
        assert_eq!(node, dealt);
        assert!((limit - 900.0).abs() < 1e-9);
        assert!(!(0.0..=901.0).contains(&value), "{name}: {value}");
        let message = StudyError::InvalidTurnValue { node, value, limit }.to_string();
        assert!(
            message.starts_with("the pack is damaged: the value "),
            "{message}"
        );
        assert!(message.ends_with("is not from 0 to 900 chips"), "{message}");
        // A solve from the ranges does not read the values.
        let from_ranges = limits(40).with_ranges_only(true);
        assert_eq!(
            solved_turn(&damaged, spot, &line, &from_ranges)?.kind(),
            ReferenceKind::LiveSolve
        );
    }
    Ok(())
}

/// Four packs with a line that one player never takes. In the first the
/// player in position never bets after a check, in the second the player
/// out of position never bets, in the third that player never calls a bet
/// after a check, and in the fourth the player in position never calls a
/// bet.
const ONE_CHOICES: [OneChoice; 4] = [
    (
        "bets",
        &[Check],
        Check,
        &[Check, Bet(50), Call],
        Position::OutOfPosition,
    ),
    ("lead", &[], Check, &[Bet(50), Call], Position::InPosition),
    (
        "call",
        &[Check, Bet(50)],
        Action::Fold,
        &[Check, Bet(50), Call],
        Position::InPosition,
    ),
    (
        "behind",
        &[Bet(50)],
        Action::Fold,
        &[Bet(50), Call],
        Position::OutOfPosition,
    ),
];

/// Opens one of the packs of [`ONE_CHOICES`]. Each is written once per
/// process.
fn one_choice_library(index: usize) -> Fallible<Library> {
    static PACKS: [OnceLock<Result<PathBuf, String>>; 4] = [const { OnceLock::new() }; 4];
    let (name, at, taken, ..) = ONE_CHOICES[index];
    let path = PACKS[index].get_or_init(|| {
        let name = format!("safe-one-choice-{name}");
        let source = pack_path().map_err(|error| error.to_string())?;
        let library =
            with_one_choice(&name, &source, at, taken).map_err(|error| error.to_string())?;
        drop(library);
        Ok(common::path(&name))
    });
    Ok(Library::new(PackReader::open(path.clone()?)?)?)
}

/// What a solve gives for every hand of the covered player at the first
/// decision of that player on the turn: the bits of the frequency and of
/// the value of every action.
fn first_answers(solve: &TurnSolve, covered: Position) -> Fallible<Vec<Vec<[u64; 2]>>> {
    let turn_line: &[Action] = match covered {
        Position::OutOfPosition => &[],
        Position::InPosition => &[Check],
    };
    let mut rows = Vec::new();
    for (hand, weight) in solve.hands(covered) {
        if !(weight > 0.0 && weight.is_finite()) {
            return Err(format!("{hand:?} has the weight {weight}").into());
        }
        let spot = LaterSpot::new(hand).after(turn_line);
        let Evaluated::Covered(evaluation) = solve.evaluate(&spot)? else {
            return Err(format!("{hand:?} is not covered").into());
        };
        if evaluation.player() != covered || evaluation.reference().kind() != solve.kind() {
            return Err("the evaluation is of another player or kind".into());
        }
        let actions = evaluation.actions();
        let total: f64 = actions
            .iter()
            .map(reisko_study::ActionResult::frequency)
            .sum();
        let best = actions[evaluation.best()].value();
        let sound = actions.iter().all(|action| {
            (0.0..=1.0).contains(&action.frequency())
                && action.value().is_finite()
                && action.value() <= best
        });
        if !sound || (total - 1.0).abs() > 1e-9 {
            return Err(format!("{hand:?}: {actions:?}").into());
        }
        let bits = |action: &reisko_study::ActionResult| {
            [action.frequency().to_bits(), action.value().to_bits()]
        };
        rows.push(actions.iter().map(bits).collect());
    }
    Ok(rows)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_safe_re_solve_of_one_player_is_consistent(
        case in 0usize..4,
        flop in 0usize..2,
        turn in 0u8..52,
        iterations in 0u64..40,
        renaming in 0usize..24,
    ) {
        let fail = |error: Box<dyn std::error::Error>| TestCaseError::fail(error.to_string());
        let (_, _, _, line, covered) = ONE_CHOICES[case];
        let library = one_choice_library(case).map_err(fail)?;
        let flop = library.job().flops()[flop];
        let turn = Card::from_id(turn).ok_or_else(|| TestCaseError::fail("a card"))?;
        prop_assume!(!flop.contains(&turn));
        let options = limits(iterations);
        let solved = library
            .solve_turn(flop, line, turn, &options, |_| false)
            .map_err(|error| fail(error.into()))?;
        let TurnSolved::Covered(solve) = solved else {
            return Err(TestCaseError::fail("the line is taken by one player"));
        };

        // The result names its kind and the one player that it covers.
        prop_assert_eq!(solve.kind(), ReferenceKind::SafeResolveOfOnePlayer);
        prop_assert_eq!(solve.covered_player(), Some(covered));
        prop_assert!(solve.re_solves().is_none());
        prop_assert_eq!(solve.report().iterations(), iterations);
        let accuracy = solve.re_solve_accuracy_share();
        prop_assert!(accuracy.is_some_and(|share| share >= 0.0 && share.is_finite()));
        let share = solve.plays_on_share();
        prop_assert!(share.is_some_and(|share| (0.0..=1.0).contains(&share)));

        // The covered player has hands and answers. The other player has
        // neither.
        let answers = first_answers(&solve, covered).map_err(fail)?;
        prop_assert!(!answers.is_empty());
        let other = covered.opponent();
        prop_assert_eq!(solve.hands(other).len(), 0);
        let other_line: &[Action] = match other {
            Position::OutOfPosition => &[],
            Position::InPosition => &[Check],
        };
        let (hand, _) = solve.hands(covered)[0];
        let asked = solve.evaluate(&LaterSpot::new(hand).after(other_line));
        prop_assert_eq!(
            asked.ok(),
            Some(Evaluated::NotCovered(NotCovered::UnreachedByOnePlayer))
        );

        // The same spot with its suits renamed gives the same bits: the
        // report, the share and the answers of the hands in the order of
        // the solver, which is the same for both.
        let permutation = SuitPermutation::ALL[renaming];
        let twin = library
            .solve_turn(renamed(permutation, flop), line, permutation.apply(turn), &options, |_| false)
            .map_err(|error| fail(error.into()))?;
        let TurnSolved::Covered(twin) = twin else {
            return Err(TestCaseError::fail("the renamed line is taken by one player"));
        };
        prop_assert_eq!(twin.report(), solve.report());
        prop_assert_eq!(twin.plays_on_share().map(f64::to_bits), share.map(f64::to_bits));
        prop_assert_eq!(first_answers(&twin, covered).map_err(fail)?, answers);
    }
}
