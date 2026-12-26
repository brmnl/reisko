//! Tests of the safe re-solve of the turn: a pack with the values at the
//! start of the turn, the kind of solve that every result states, the
//! order of the suits, the limits of a solve, and packs that do not hold
//! what a safe re-solve needs. The tests of the guarantee are in
//! `guarantee.rs`.

mod common;

use std::path::PathBuf;
use std::sync::OnceLock;

use common::{TestResult, generated, job_with_turn_values, renamed, rewritten, with_one_action};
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
        assert_eq!(evaluation.reference().kind(), ReferenceKind::SafeResolve);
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

#[test]
fn a_line_that_one_player_never_takes_is_named_and_not_solved() -> TestResult {
    let library = library()?;
    let flop = cards(["Ks", "7d", "4c"])?;
    let ids = reisko_cards::canonical_flop(flop).0.map(Card::id);
    let spot = (flop, "2h".parse()?);
    let line = [Check, Bet(50), Call];
    assert_eq!(
        solved_turn(&library, spot, &line, &limits(40))?.kind(),
        ReferenceKind::SafeResolve
    );

    // The same pack, in which the player in position never bets after a
    // check: every hand checks behind. The player out of position still
    // checks and calls with a range, and the pack holds the values of
    // every hand of the other player after that line.
    let behind = library.decision(&[Check]).ok_or("a decision")?;
    let node = u32::try_from(behind.node())?;
    let check = behind.actions().iter().position(|action| *action == Check);
    let check = check.ok_or("a check")?;
    let never_bets = |key: Key, block: &[u8]| {
        if (key.flop(), key.node(), key.kind()) == (ids, node, BlockKind::FREQUENCIES) {
            with_one_action(ids, block, check, |_| true).ok()
        } else {
            Some(block.to_vec())
        }
    };
    let changed = rewritten(&pack_path()?, "safe-one-player", never_bets)?;
    let one = Library::new(PackReader::open(&changed)?)?;

    // The pack holds what a safe re-solve of the player who takes the line
    // needs. It is not made, and the reason names the case: see decision
    // record 0024.
    assert_eq!(
        not_covered(&one, spot, &line, &limits(40))?,
        NotCovered::UnreachedByOnePlayer
    );
    // A solve from the ranges has no range to solve from, with the values
    // or without them.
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
    let plain = Library::new(PackReader::open(&plain_path()?)?)?;
    assert_eq!(
        solved_turn(&plain, spot, &line, &limits(40))?.kind(),
        ReferenceKind::LiveSolve
    );
    let changed = rewritten(&plain_path()?, "safe-one-player-plain", never_bets)?;
    let plain = Library::new(PackReader::open(&changed)?)?;
    assert_eq!(
        not_covered(&plain, spot, &line, &limits(40))?,
        NotCovered::Unreached
    );
    // The lines that both players take are solved as before.
    assert_eq!(
        solved_turn(&one, spot, &[Check, Check], &limits(40))?.kind(),
        ReferenceKind::SafeResolve
    );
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
