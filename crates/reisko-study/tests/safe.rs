//! Tests of the safe re-solve of the turn: a pack with the values at the
//! start of the turn, the kind of solve that every result states, the
//! bound on the exploitability after the stored strategy of the flop, and
//! the order of the suits.

mod common;

use std::path::PathBuf;
use std::sync::OnceLock;

use common::{TestResult, generated, job_with_turn_values, renamed};
use reisko_cards::{Card, SuitPermutation};
use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, SolveOptions, Solver};
use reisko_reader::{Lookup, PackReader};
use reisko_store::{BlockKind, Key, Precision, ValueBlock};
use reisko_study::{
    Evaluated, LaterSpot, Library, LiveOptions, Lock, ReferenceKind, StudyError, TurnSolve,
    TurnSolved, Viewed,
};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position, Street};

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

/// Opens the pack of the job with the values at the start of the turn. It
/// is written once per process.
fn library() -> Fallible<Library> {
    static PACK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let path = PACK.get_or_init(|| {
        let job = job_with_turn_values()?;
        let written = generated("safe", &job).map_err(|error| error.to_string())?;
        Ok(written.0)
    });
    let path = path.as_ref().map_err(Clone::clone)?;
    Ok(Library::new(PackReader::open(path)?)?)
}

/// Opens the pack of the same job without the values.
fn plain_library() -> Fallible<Library> {
    static PACK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let path = PACK.get_or_init(|| {
        let job =
            job_with_turn_values()?.replace("\"turn_values\": true", "\"turn_values\": false");
        let written = generated("safe-plain", &job).map_err(|error| error.to_string())?;
        Ok(written.0)
    });
    let path = path.as_ref().map_err(Clone::clone)?;
    Ok(Library::new(PackReader::open(path)?)?)
}

/// A job on a flop of one suit, with made hands and draws in both ranges
/// and a bet of three quarters of the pot on every street. Its solve stops
/// after ITERATIONS iterations, so the stored solution is rough.
const ROUGH_JOB: &str = r#"{
  "schema": 1,
  "name": "rough",
  "ranges": { "out_of_position": "QQ, AJs, 98s", "in_position": "TT, AQs" },
  "pot": 100,
  "stack": 150,
  "tree": {
    "max_raises": 0,
    "sizes": {
      "flop": {
        "out_of_position": { "bets": [0.75], "raises": [] },
        "in_position": { "bets": [0.75], "raises": [] }
      },
      "turn": {
        "out_of_position": { "bets": [0.75], "raises": [] },
        "in_position": { "bets": [0.75], "raises": [] }
      },
      "river": {
        "out_of_position": { "bets": [0.75], "raises": [] },
        "in_position": { "bets": [0.75], "raises": [] }
      }
    }
  },
  "flops": ["Ks 7s 4s"],
  "solve": { "target": 0.0, "max_iterations": ITERATIONS },
  "pack": { "frequency_bits": 16, "value_bits": 16, "turn_values": true },
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}"#;

/// Opens the pack of the rough job.
fn rough_library() -> Fallible<Library> {
    static PACK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let path = PACK.get_or_init(|| {
        let job = ROUGH_JOB.replace("ITERATIONS", "40");
        let written = generated("safe-rough", &job).map_err(|error| error.to_string())?;
        Ok(written.0)
    });
    let path = path.as_ref().map_err(Clone::clone)?;
    Ok(Library::new(PackReader::open(path)?)?)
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
        assert_eq!(
            reference.exploitability_share().map(f64::to_bits),
            Some(solve.report().exploitability_share().to_bits())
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

    // A caller can ask for a solve from the ranges.
    let asked = limits(40).with_ranges_only(true);
    let ranges = solved_turn(&library, spot, &line, &asked)?;
    assert_eq!(ranges.kind(), ReferenceKind::LiveSolve);
    assert!(ranges.re_solves().is_none());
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

/// Pairs every node below a node of the tree of the job with its node in
/// the tree of a solve of the turn.
fn pair_nodes(
    full: (&BetTree, NodeId),
    own: (&BetTree, NodeId),
    pairs: &mut Vec<(NodeId, NodeId)>,
) {
    pairs.push((full.1, own.1));
    match (full.0.nodes()[full.1].kind(), own.0.nodes()[own.1].kind()) {
        (
            NodeKind::Decision { children, .. },
            NodeKind::Decision {
                children: own_children,
                ..
            },
        ) => {
            for (&child, &own_child) in children.iter().zip(own_children) {
                pair_nodes((full.0, child), (own.0, own_child), pairs);
            }
        }
        (NodeKind::Chance { child }, NodeKind::Chance { child: own_child }) => {
            pair_nodes((full.0, *child), (own.0, *own_child), pairs);
        }
        _ => {}
    }
}

/// The game of a flop of the job in which one player plays the stored
/// solution, and in which the strategy of that player can be replaced
/// decision by decision. The best response of the other player is exact.
struct Stored<'a> {
    flop: [Card; 3],
    /// The player whose strategy is set.
    player: Position,
    /// The solver of the job after its solve: the stored solution.
    solved: &'a Solver,
    /// The same game without the symmetry of suits and without a solve.
    /// Every decision of the player is set to a strategy. The decisions of
    /// the other player are free, so the best response is over all of
    /// them.
    game: Solver,
}

impl<'a> Stored<'a> {
    fn new(library: &Library, solved: &'a Solver, player: Position) -> Fallible<Stored<'a>> {
        let board = solved.subgame().board();
        let flop = [board[0], board[1], board[2]];
        let game = library.job().subgame(flop)?.with_isomorphism(false);
        let mut stored = Stored {
            flop,
            player,
            solved,
            game: Solver::new(game, Discount::dcfr()),
        };
        stored.set_stored(library)?;
        Ok(stored)
    }

    /// Returns the boards on which a node is played: the cards that are
    /// dealt after the flop.
    fn deals(&self, node: NodeId) -> Vec<Vec<Card>> {
        let free = |used: &[Card]| -> Vec<Card> {
            Card::all()
                .filter(|card| !self.flop.contains(card) && !used.contains(card))
                .collect()
        };
        match self.game.subgame().tree().nodes()[node].street() {
            Street::Flop => vec![Vec::new()],
            Street::Turn => free(&[]).into_iter().map(|turn| vec![turn]).collect(),
            Street::River => free(&[])
                .into_iter()
                .flat_map(|turn| {
                    free(&[turn])
                        .into_iter()
                        .map(move |river| vec![turn, river])
                })
                .collect(),
        }
    }

    /// Sets every decision of the player to the stored solution: on the
    /// flop to the frequencies of the pack, as a reader decodes them, and
    /// on the turn and the river to the strategy of the solver of the job.
    fn set_stored(&mut self, library: &Library) -> TestResult {
        let player = self.player;
        let nodes = self.game.subgame().tree().nodes().to_vec();
        let hands = self.game.subgame().hands(player).to_vec();
        for (node, tree_node) in nodes.iter().enumerate() {
            let NodeKind::Decision {
                player: acting,
                actions,
                ..
            } = tree_node.kind()
            else {
                continue;
            };
            if *acting != player {
                continue;
            }
            if tree_node.street() == Street::Flop {
                let mut strategy = vec![0.0; actions.len() * hands.len()];
                for (index, hand) in hands.iter().enumerate() {
                    let read =
                        library
                            .reader()
                            .frequencies(self.flop, u32::try_from(node)?, *hand)?;
                    let Lookup::Found(read) = read else {
                        return Err("the pack holds the decision".into());
                    };
                    let sum: f64 = read.iter().sum();
                    for (action, frequency) in read.iter().enumerate() {
                        strategy[action * hands.len() + index] = frequency / sum;
                    }
                }
                self.game.lock(node, &[], &strategy)?;
                continue;
            }
            for dealt in self.deals(node) {
                let strategy = self.strategy_of_the_job(node, &dealt)?;
                self.game.lock(node, &dealt, &strategy)?;
            }
        }
        Ok(())
    }

    /// Returns the strategy of the solver of the job at a decision on a
    /// board, action by action.
    fn strategy_of_the_job(&self, node: NodeId, dealt: &[Card]) -> Fallible<Vec<f64>> {
        let found = self.solved.strategy_at(node, dealt).ok_or("a strategy")?;
        let mut strategy = Vec::new();
        for action in 0..found.actions().len() {
            strategy.extend_from_slice(found.action(action).ok_or("an action")?);
        }
        Ok(strategy)
    }

    /// Replaces the strategy of the player below the start of a turn by
    /// that of a solve of the turn, or puts the strategy of the job back
    /// with `None`. `start` is the first node of the turn in the tree of
    /// the job.
    fn set_turn(&mut self, start: NodeId, turn: Card, solve: Option<&TurnSolve>) -> TestResult {
        let player = self.player;
        let hands = self.game.subgame().hands(player).to_vec();
        let full_tree = self.game.subgame().tree().clone();
        let own_tree = BetTree::build(&full_tree.config_at(start).ok_or("a street starts")?)?;
        let mut pairs = Vec::new();
        pair_nodes((&full_tree, start), (&own_tree, 0), &mut pairs);
        for (full_node, own_node) in pairs {
            let tree_node = &own_tree.nodes()[own_node];
            if !matches!(tree_node.kind(), NodeKind::Decision { player: acting, .. } if *acting == player)
            {
                continue;
            }
            let rivers: Vec<Option<Card>> = if tree_node.street() == Street::River {
                let free = Card::all().filter(|card| !self.flop.contains(card) && *card != turn);
                free.map(Some).collect()
            } else {
                vec![None]
            };
            for river in rivers {
                let dealt: Vec<Card> = std::iter::once(turn).chain(river).collect();
                let mut strategy = self.strategy_of_the_job(full_node, &dealt)?;
                if let Some(solve) = solve {
                    let solver = solve.solver();
                    let own_dealt: Vec<Card> = river
                        .map(|card| solve.to_solved(card))
                        .into_iter()
                        .collect();
                    let found = solver
                        .strategy_at(own_node, &own_dealt)
                        .ok_or("a strategy")?;
                    let listed = solver.subgame().hands(player);
                    for (index, hand) in hands.iter().enumerate() {
                        let renamed = solve.hand_to_solved(*hand);
                        let Some(place) = listed.iter().position(|other| *other == renamed) else {
                            // The stored strategy never brings the hand
                            // here, or it holds a card of the board.
                            continue;
                        };
                        for action in 0..found.actions().len() {
                            let row = found.action(action).ok_or("an action")?;
                            strategy[action * hands.len() + index] = row[place];
                        }
                    }
                }
                self.game.lock(full_node, &dealt, &strategy)?;
            }
        }
        Ok(())
    }

    /// Returns what the other player wins in the whole game of the flop
    /// with a best response against the strategy that the player is set
    /// to, in chips.
    fn best_response(&self) -> f64 {
        self.game.best_response_values()[self.player.opponent().index()]
    }
}

/// Walks a line of the flop in the tree of the job and returns the node at
/// which the turn card is dealt, and the first node of the turn.
fn turn_start(tree: &BetTree, line: &[Action]) -> Fallible<(NodeId, NodeId)> {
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
    let NodeKind::Chance { child } = tree.nodes()[node].kind() else {
        return Err("the line does not lead to the turn".into());
    };
    Ok((node, *child))
}

/// The largest error of a stored value at the start of the turn after a
/// line of a flop: half a step of the precision over the range of the
/// values of the block.
fn value_error(library: &Library, flop: [Card; 3], dealt_at: NodeId) -> Fallible<f64> {
    let (canonical, _) = reisko_cards::canonical_flop(flop);
    let node = u32::try_from(dealt_at)?;
    let key = Key::new(canonical.map(Card::id), node, BlockKind::TURN_VALUES)?;
    let Lookup::Found(block) = library.reader().block(&key)? else {
        return Err("the pack holds the values".into());
    };
    let values = ValueBlock::parse(&block)?.decode()?;
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok(Precision::Bits16.value_error() * (high - low))
}

/// How much more the other player can win in the whole game of a flop
/// against a safe re-solve of one turn than against the stored solution,
/// in chips: what the stored numbers and the accuracy of the re-solve
/// allow.
///
/// The re-solve holds every hand of the other player to its stored value
/// at the start of the turn. Three things can let a hand win more:
///
/// - A stored value is too high by up to half a step of its precision
///   over the range of the values of its block.
/// - A stored frequency is off by up to half a step, and the values were
///   computed for the exact frequencies. A hand wins or loses at most the
///   pot and both stacks, 400 chips, and a player has at most two
///   decisions on a line of the flop. The factor 8 covers both players of
///   a pair of hands and both directions.
/// - The re-solve ends at an exploitability above zero. The other player
///   gains at most twice that, because the exploitability is the mean of
///   the gains of both players.
///
/// All three are in chips at the start of the turn. The turn card is one
/// of 45 that the two hands leave, so in the whole game they count with
/// 1/45 at most.
fn bound(library: &Library, flop: [Card; 3], dealt_at: NodeId, safe: &TurnSolve) -> Fallible<f64> {
    let values = value_error(library, flop, dealt_at)?;
    let frequencies = 8.0 * 400.0 * Precision::Bits16.frequency_error(2);
    let accuracy = 2.0 * safe.report().exploitability();
    Ok((values + frequencies + accuracy) / 45.0)
}

/// A turn of the rough job: the line of the flop and the turn card, and
/// the player whose solve from the ranges is known to be exploited.
type RoughTurn = (&'static [Action], &'static str, Option<Position>);

#[test]
fn a_safe_re_solve_is_not_more_exploitable_after_the_stored_flop_strategy() -> TestResult {
    let library = rough_library()?;
    let job = library.job();
    let flop = job.flops()[0];
    // The solve of the job again: the stored solution with its strategy of
    // the turn and the river, which the pack does not hold.
    let mut solved =
        Solver::with_memory_limit(job.subgame(flop)?, Discount::dcfr(), job.memory_limit())?;
    solved.solve(&job.solve_options());
    let mut games = [
        Stored::new(&library, &solved, Position::OutOfPosition)?,
        Stored::new(&library, &solved, Position::InPosition)?,
    ];
    let options = LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(0.000_02)
            .with_max_iterations(2_000),
    );
    let turns: [RoughTurn; 3] = [
        (&[Check, Check], "Jc", Some(Position::InPosition)),
        (&[Bet(75), Call], "8d", Some(Position::OutOfPosition)),
        (&[Check, Bet(75), Call], "2h", None),
    ];
    let mut exploited = 0;
    for (line, turn, weak) in turns {
        let turn: Card = turn.parse()?;
        let (dealt_at, start) = turn_start(job.tree(), line)?;
        let safe = solved_turn(&library, (flop, turn), line, &options)?;
        assert_eq!(safe.kind(), ReferenceKind::SafeResolve);
        assert!(safe.report().converged());
        let from_ranges = options.with_ranges_only(true);
        let ranges = solved_turn(&library, (flop, turn), line, &from_ranges)?;
        assert_eq!(ranges.kind(), ReferenceKind::LiveSolve);
        assert!(ranges.report().converged());
        // About 0.0006 chips, of a pot of 100.
        let allowed = bound(&library, flop, dealt_at, &safe)?;
        assert!(allowed > 0.000_1 && allowed < 0.001, "{allowed}");
        for stored in &mut games {
            let player = stored.player;
            // What the other player wins with a best response against the
            // stored solution, and then with the strategy of this turn
            // replaced by each of the two solves.
            let before = stored.best_response();
            stored.set_turn(start, turn, Some(&safe))?;
            let with_safe = stored.best_response() - before;
            stored.set_turn(start, turn, Some(&ranges))?;
            let with_ranges = stored.best_response() - before;
            stored.set_turn(start, turn, None)?;
            assert_eq!(stored.best_response().to_bits(), before.to_bits());

            // The safe re-solve gives the other player nothing beyond the
            // bound.
            assert!(
                with_safe <= allowed,
                "{line:?} {turn} {player:?}: {with_safe} above {allowed}"
            );
            // The solve from the ranges has no such bound. On two of the
            // turns the other player wins 0.02 chips more against it, more
            // than 20 times the bound, by playing the flop in another way
            // than the ranges assume.
            if weak == Some(player) {
                assert!(
                    with_ranges > 20.0 * allowed && with_ranges > 0.02,
                    "{line:?} {turn} {player:?}: {with_ranges}, allowed {allowed}"
                );
                assert!(with_safe < with_ranges / 100.0);
                exploited += 1;
            }
        }
    }
    assert_eq!(exploited, 2);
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
