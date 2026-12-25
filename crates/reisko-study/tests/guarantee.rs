//! Tests of what a safe re-solve of the turn guarantees: the stored values
//! against each turn solved on its own, the exploitability after the stored
//! strategy of the flop with an exact best response in the whole game of a
//! flop, and the numbers that a safe re-solve states about itself.

mod common;

use common::{TestResult, generated, path, renamed, rewritten, with_one_action};
use reisko_cards::{Card, SuitPermutation};
use reisko_cfr::Discount;
use reisko_postflop::{SolveOptions, Solver, Subgame};
use reisko_reader::{Lookup, PackReader};
use reisko_store::{BlockKind, Key, Precision, ValueBlock};
use reisko_study::{
    Evaluated, LaterSpot, Library, LiveOptions, ReferenceKind, TurnSolve, TurnSolved,
};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position, Street};

use Action::{Bet, Call, Check};

/// A result of a helper that can fail in several ways.
type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

/// A job on a flop of one suit, with made hands and draws in both ranges
/// and a bet of three quarters of the pot on every street. The pot is 100
/// and the stack is 150. The settings of the solve and of the pack are
/// filled in by [`open_pack`].
const JOB: &str = r#"{
  "schema": 1,
  "name": "NAME",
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
  "solve": { "target": TARGET, "max_iterations": ITERATIONS },
  "pack": { "frequency_bits": 16, "value_bits": VALUE_BITS, "turn_values": true },
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}"#;

/// The chips that a hand can win at most in the job: the pot and both
/// stacks.
const ALL_CHIPS: f64 = 400.0;

/// The settings of a pack of the job: its name, the target and the
/// iteration limit of the solve of its flop, and the bits of its values.
type Settings = (&'static str, &'static str, u32, u8);

/// A rough solution: the solve of the flop stops after 40 iterations, at
/// an exploitability of about 1.2 chips.
const ROUGH: Settings = ("rough", "0.0", 40, 16);

/// The rough solution with values of 8 bits.
const COARSE: Settings = ("coarse", "0.0", 40, 8);

/// A solution at the default target of a job: 0.3 percent of the pot.
const DEFAULT: Settings = ("default", "0.003", 1_000, 16);

/// Solves the job with the given settings, writes its pack as `generate`
/// does, and opens it. `test` is a name of the test that asks, because
/// tests can run at the same time.
fn open_pack(test: &str, (name, target, iterations, value_bits): Settings) -> Fallible<Library> {
    let job = JOB
        .replace("NAME", name)
        .replace("TARGET", target)
        .replace("ITERATIONS", &iterations.to_string())
        .replace("VALUE_BITS", &value_bits.to_string());
    let (path, _) = generated(&format!("guarantee-{test}-{name}"), &job)?;
    Ok(Library::new(PackReader::open(&path)?)?)
}

/// Solves the flop of the job of a pack again, as `generate` did: the
/// stored solution with its strategy of the turn and the river, which the
/// pack does not hold.
fn solved_again(library: &Library) -> Fallible<Solver> {
    let job = library.job();
    let flop = job.flops()[0];
    let mut solver =
        Solver::with_memory_limit(job.subgame(flop)?, Discount::dcfr(), job.memory_limit())?;
    solver.solve(&job.solve_options());
    Ok(solver)
}

/// The limits of a live solve with a target and at most 2,000 iterations.
fn limits(target: f64) -> LiveOptions {
    LiveOptions::new().with_solve_options(
        SolveOptions::new()
            .with_target(target)
            .with_max_iterations(2_000),
    )
}

/// Solves the turn after a line of a flop, or returns `None` if the stored
/// strategy does not take the line with both players.
fn solved_turn(
    library: &Library,
    (flop, turn): ([Card; 3], Card),
    line: &[Action],
    options: &LiveOptions,
) -> Fallible<Option<TurnSolve>> {
    Ok(
        match library.solve_turn(flop, line, turn, options, |_| false)? {
            TurnSolved::Covered(solve) => Some(*solve),
            TurnSolved::NotCovered(_) => None,
        },
    )
}

/// Pairs every node below a node of the tree of the job with its node in
/// a tree that starts there.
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

/// Returns the actions that lead from the start of a tree to a node.
fn line_to(tree: &BetTree, target: NodeId) -> Option<Vec<Action>> {
    fn search(tree: &BetTree, node: NodeId, target: NodeId, line: &mut Vec<Action>) -> bool {
        if node == target {
            return true;
        }
        let NodeKind::Decision {
            actions, children, ..
        } = tree.nodes()[node].kind()
        else {
            return false;
        };
        for (action, child) in actions.iter().zip(children) {
            line.push(*action);
            if search(tree, *child, target, line) {
                return true;
            }
            line.pop();
        }
        false
    }
    let mut line = Vec::new();
    search(tree, 0, target, &mut line).then_some(line)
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

/// Returns the strategy of a solver at a decision on a board, action by
/// action.
fn strategy_of(solver: &Solver, node: NodeId, dealt: &[Card]) -> Fallible<Vec<f64>> {
    let found = solver.strategy_at(node, dealt).ok_or("a strategy")?;
    let mut strategy = Vec::new();
    for action in 0..found.actions().len() {
        strategy.extend_from_slice(found.action(action).ok_or("an action")?);
    }
    Ok(strategy)
}

/// Returns the cards that can come after a flop and the cards in `used`.
fn free_cards(flop: [Card; 3], used: &[Card]) -> Vec<Card> {
    Card::all()
        .filter(|card| !flop.contains(card) && !used.contains(card))
        .collect()
}

/// The game of the flop of the job in which one player plays the stored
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
        let turns = free_cards(self.flop, &[]).into_iter();
        match self.game.subgame().tree().nodes()[node].street() {
            Street::Flop => vec![Vec::new()],
            Street::Turn => turns.map(|turn| vec![turn]).collect(),
            Street::River => turns
                .flat_map(|turn| {
                    let rivers = free_cards(self.flop, &[turn]).into_iter();
                    rivers.map(move |river| vec![turn, river])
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
                let strategy = strategy_of(self.solved, node, &dealt)?;
                self.game.lock(node, &dealt, &strategy)?;
            }
        }
        Ok(())
    }

    /// Replaces the strategy of the player below the start of a turn by
    /// that of a solve of the turn, or puts the strategy of the job back
    /// with `None`. `start` is the first node of the turn in the tree of
    /// the job. The solve was asked for the spot with its suits renamed by
    /// the given renaming, and it takes and returns those cards.
    fn set_turn(
        &mut self,
        start: NodeId,
        turn: Card,
        solve: Option<(&TurnSolve, SuitPermutation)>,
    ) -> TestResult {
        let player = self.player;
        let hands = self.game.subgame().hands(player).to_vec();
        let full_tree = self.game.subgame().tree().clone();
        let own_tree = BetTree::build(&full_tree.config_at(start).ok_or("a street starts")?)?;
        let mut pairs = Vec::new();
        pair_nodes((&full_tree, start), (&own_tree, 0), &mut pairs);
        for (full_node, own_node) in pairs {
            let tree_node = &own_tree.nodes()[own_node];
            let acts = matches!(
                tree_node.kind(),
                NodeKind::Decision { player: acting, .. } if *acting == player
            );
            if !acts {
                continue;
            }
            let rivers: Vec<Option<Card>> = if tree_node.street() == Street::River {
                let free = free_cards(self.flop, &[turn]).into_iter();
                free.map(Some).collect()
            } else {
                vec![None]
            };
            for river in rivers {
                let dealt: Vec<Card> = std::iter::once(turn).chain(river).collect();
                let mut strategy = strategy_of(self.solved, full_node, &dealt)?;
                if let Some((solve, renaming)) = solve {
                    let solver = solve.solver();
                    let own_dealt: Vec<Card> = river
                        .map(|card| solve.to_solved(renaming.apply(card)))
                        .into_iter()
                        .collect();
                    let found = solver
                        .strategy_at(own_node, &own_dealt)
                        .ok_or("a strategy")?;
                    let listed = solver.subgame().hands(player);
                    for (index, hand) in hands.iter().enumerate() {
                        let asked = solve.hand_to_solved(renamed(renaming, *hand));
                        let Some(place) = listed.iter().position(|other| *other == asked) else {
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

/// Returns the largest error of a stored value at the start of the turn
/// after a line of a flop: half a step of the precision over the range of
/// the values of the block.
fn value_error(library: &Library, flop: [Card; 3], dealt_at: NodeId) -> Fallible<f64> {
    let (canonical, _) = reisko_cards::canonical_flop(flop);
    let node = u32::try_from(dealt_at)?;
    let key = Key::new(canonical.map(Card::id), node, BlockKind::TURN_VALUES)?;
    let Lookup::Found(block) = library.reader().block(&key)? else {
        return Err("the pack holds the values".into());
    };
    let block = ValueBlock::parse(&block)?;
    assert_eq!(block.precision(), library.job().value_precision());
    let values = block.decode()?;
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok(block.precision().value_error() * (high - low))
}

/// What the stored numbers of a pack allow a hand of the other player to
/// win more on one turn than the stored solution gave it, in chips at the
/// start of the turn, besides the accuracy of the re-solve:
///
/// - A stored value is too high by up to half a step of its precision
///   over the range of the values of its block.
/// - A stored frequency is off by up to half a step of 16 bits, and the
///   values were computed for the exact frequencies. A hand wins or loses
///   at most the pot and both stacks, and a player has at most two
///   decisions on a line of the flop. The factor 8 covers both players of
///   a pair of hands and both directions.
fn stored_error(library: &Library, flop: [Card; 3], dealt_at: NodeId) -> Fallible<f64> {
    let frequencies = 8.0 * ALL_CHIPS * Precision::Bits16.frequency_error(2);
    Ok(value_error(library, flop, dealt_at)? + frequencies)
}

/// How much more the other player can win in the whole game of a flop
/// against a safe re-solve of one turn than against the stored solution,
/// in chips: the error of the stored numbers, see [`stored_error`], and
/// twice the exploitability of the less accurate re-solve in its own
/// game, because that exploitability is the mean of the gains of both
/// players.
///
/// Both are in chips at the start of the turn. The turn card is one of
/// the 45 that two hands leave, so in the whole game they count with 1/45
/// at most.
fn bound(library: &Library, flop: [Card; 3], dealt_at: NodeId, safe: &TurnSolve) -> Fallible<f64> {
    let accuracy = 2.0 * safe.report().exploitability();
    Ok((stored_error(library, flop, dealt_at)? + accuracy) / 45.0)
}

/// Returns what the other player wins more in the whole game of the flop
/// when the strategy of the player of `stored` on one turn is replaced by
/// that of a solve, and puts the stored strategy back.
fn change_on_one_turn(
    stored: &mut Stored<'_>,
    start: NodeId,
    turn: Card,
    solve: (&TurnSolve, SuitPermutation),
) -> Fallible<f64> {
    let before = stored.best_response();
    stored.set_turn(start, turn, Some(solve))?;
    let change = stored.best_response() - before;
    stored.set_turn(start, turn, None)?;
    assert_eq!(stored.best_response().to_bits(), before.to_bits());
    Ok(change)
}

/// A turn of the job: the line of the flop, the turn card, the place of
/// the renaming of the suits under which the solve is asked for, and the
/// player whose solve from the ranges is known to be exploited.
type Turn = (&'static [Action], &'static str, usize, Option<Position>);

#[test]
fn a_safe_re_solve_is_not_more_exploitable_after_the_stored_flop_strategy() -> TestResult {
    let library = open_pack("bound", ROUGH)?;
    let job = library.job();
    let flop = job.flops()[0];
    let solved = solved_again(&library)?;
    let mut games = [
        Stored::new(&library, &solved, Position::OutOfPosition)?,
        Stored::new(&library, &solved, Position::InPosition)?,
    ];
    let options = limits(0.000_02);
    // The solves are asked for with the suits renamed, the first two with
    // another suit for the flop. So the library renames the cards, the
    // ranges and the values on its way to the solver and back.
    let turns: [Turn; 3] = [
        (&[Check, Check], "Jc", 14, Some(Position::InPosition)),
        (&[Bet(75), Call], "8d", 9, Some(Position::OutOfPosition)),
        (&[Check, Bet(75), Call], "2h", 5, None),
    ];
    let mut exploited = 0;
    for (line, turn, renaming, weak) in turns {
        let turn: Card = turn.parse()?;
        let renaming = SuitPermutation::ALL[renaming];
        let asked = (renamed(renaming, flop), renaming.apply(turn));
        let (dealt_at, start) = turn_start(job.tree(), line)?;
        let safe = solved_turn(&library, asked, line, &options)?.ok_or("the line is taken")?;
        assert_eq!(safe.kind(), ReferenceKind::SafeResolve);
        assert!(safe.report().converged());
        let from_ranges = options.with_ranges_only(true);
        let ranges = solved_turn(&library, asked, line, &from_ranges)?.ok_or("the line")?;
        assert_eq!(ranges.kind(), ReferenceKind::LiveSolve);
        // About 0.0007 chips of a pot of 100.
        let allowed = bound(&library, flop, dealt_at, &safe)?;
        assert!(allowed > 0.000_1 && allowed < 0.001, "{allowed}");
        for stored in &mut games {
            let player = stored.player;
            // What the other player wins more with a best response
            // against the stored solution when the strategy of this turn
            // is replaced by each of the solves.
            let with_safe = change_on_one_turn(stored, start, turn, (&safe, renaming))?;
            let with_ranges = change_on_one_turn(stored, start, turn, (&ranges, renaming))?;

            // The safe re-solve gives the other player nothing beyond the
            // bound.
            assert!(
                with_safe <= allowed,
                "{line:?} {turn} {player:?}: {with_safe} above {allowed}"
            );
            // The solve from the ranges has no such bound. On these two
            // turns the other player wins 0.02 chips more against it than
            // against the stored solution, more than 20 times the bound,
            // by playing the flop in another way than the ranges assume.
            // This is about single turns of a rough solution. Over all
            // turns of this pack the solve from the ranges loses less
            // than the stored solution: see the test of all turns below.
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

#[test]
fn a_safe_re_solve_with_values_of_8_bits_stays_within_its_wider_bound() -> TestResult {
    // The rough solution with values of 8 bits. A stored value is off by
    // up to 0.6 chips then, and the bound is wider: about 0.014 chips of a
    // pot of 100.
    let library = open_pack("coarse", COARSE)?;
    let job = library.job();
    assert_eq!(job.value_bits(), 8);
    let flop = job.flops()[0];
    let solved = solved_again(&library)?;
    let line = [Bet(75), Call];
    let turn: Card = "8d".parse()?;
    let renaming = SuitPermutation::ALL[9];
    let asked = (renamed(renaming, flop), renaming.apply(turn));
    let (dealt_at, start) = turn_start(job.tree(), &line)?;
    let safe = solved_turn(&library, asked, &line, &limits(0.000_02))?.ok_or("the line")?;
    assert_eq!(safe.kind(), ReferenceKind::SafeResolve);
    let allowed = bound(&library, flop, dealt_at, &safe)?;
    assert!(allowed > 0.005 && allowed < 0.02, "{allowed}");
    for player in Position::ALL {
        let mut stored = Stored::new(&library, &solved, player)?;
        let change = change_on_one_turn(&mut stored, start, turn, (&safe, renaming))?;
        assert!(change <= allowed, "{player:?}: {change} above {allowed}");
    }
    Ok(())
}

/// Returns the frequencies of every hand of a player at a decision of the
/// turn as bits, by hand.
fn frequencies_of(
    solve: &TurnSolve,
    player: Position,
    turn_line: &[Action],
) -> Fallible<Vec<([Card; 2], Vec<u64>)>> {
    let mut rows = Vec::new();
    for (hand, _) in solve.hands(player) {
        let spot = LaterSpot::new(hand).after(turn_line);
        let Evaluated::Covered(evaluation) = solve.evaluate(&spot)? else {
            return Err(format!("{hand:?} is not covered after {turn_line:?}").into());
        };
        let actions = evaluation.actions().iter();
        rows.push((
            hand,
            actions.map(|action| action.frequency().to_bits()).collect(),
        ));
    }
    rows.sort_unstable();
    Ok(rows)
}

#[test]
fn a_safe_re_solve_of_a_player_does_not_depend_on_how_the_other_player_reaches_the_turn()
-> TestResult {
    let library = open_pack("reach", ROUGH)?;
    let job = library.job();
    let flop = job.flops()[0];
    let ids = flop.map(Card::id);
    // The same pack, in which the player in position never checks a pair
    // of tens behind: the stored strategy bets them all. So these hands of
    // the job do not come to the turn after two checks.
    let behind = library.decision(&[Check]).ok_or("a decision")?;
    let node = u32::try_from(behind.node())?;
    let bet = behind
        .actions()
        .iter()
        .position(|action| *action == Bet(75));
    let bet = bet.ok_or("a bet")?;
    let tens = |hand: [u8; 2]| hand.iter().all(|card| card / 4 == 8);
    let source = path("guarantee-reach-rough");
    let changed = rewritten(&source, "guarantee-reach-partial", |key, block| {
        if (key.flop(), key.node(), key.kind()) == (ids, node, BlockKind::FREQUENCIES) {
            with_one_action(ids, block, bet, tens).ok()
        } else {
            Some(block.to_vec())
        }
    })?;
    let partial = Library::new(PackReader::open(&changed)?)?;

    let spot = (flop, "2h".parse()?);
    let line = [Check, Check];
    let options = limits(0.000_02);
    let whole = solved_turn(&library, spot, &line, &options)?.ok_or("the line is taken")?;
    let fewer = solved_turn(&partial, spot, &line, &options)?.ok_or("the line is taken")?;
    assert_eq!(fewer.kind(), ReferenceKind::SafeResolve);
    // Six hands of the player in position are missing at the turn.
    let reaching = |solve: &TurnSolve| solve.hands(Position::InPosition).len();
    assert_eq!((reaching(&whole), reaching(&fewer)), (10, 4));

    // The re-solve of the player out of position has the range of that
    // player and the stored values of every hand of the other. It does
    // not look at the hands with which the other player comes to the turn,
    // so its strategy is the same in every bit.
    let out_of_position = Position::OutOfPosition;
    for turn_line in [&[][..], &[Check, Bet(75)][..]] {
        assert_eq!(
            frequencies_of(&fewer, out_of_position, turn_line)?,
            frequencies_of(&whole, out_of_position, turn_line)?,
            "{turn_line:?}"
        );
    }
    // A solve from the ranges does: its strategy answers to the hands
    // that come to the turn.
    let from_ranges = options.with_ranges_only(true);
    let whole = solved_turn(&library, spot, &line, &from_ranges)?.ok_or("the line")?;
    let fewer = solved_turn(&partial, spot, &line, &from_ranges)?.ok_or("the line")?;
    assert_ne!(
        frequencies_of(&fewer, out_of_position, &[])?,
        frequencies_of(&whole, out_of_position, &[])?
    );
    Ok(())
}

/// Returns the best response value of every hand of a player at the start
/// of one turn, from a game of that turn alone. The other player has the
/// hands with which the solver of the job comes to the turn, and plays the
/// strategy of that solver on the turn and the river. Nothing of this
/// uses how the values of a pack are computed.
fn values_of_the_turn_alone(
    solved: &Solver,
    start: NodeId,
    turn: Card,
    valued: Position,
) -> Fallible<Vec<([Card; 2], f64)>> {
    let subgame = solved.subgame();
    let flop = [subgame.board()[0], subgame.board()[1], subgame.board()[2]];
    let other = valued.opponent();
    let reach = solved.reach_at(start, &[turn], other).ok_or("a range")?;
    let reaching: Vec<([Card; 2], f64)> = subgame
        .hands(other)
        .iter()
        .copied()
        .zip(reach)
        .filter(|(_, weight)| *weight > 0.0)
        .collect();
    let all: Vec<([Card; 2], f64)> = subgame
        .hands(valued)
        .iter()
        .copied()
        .zip(subgame.weights(valued).iter().copied())
        .filter(|(hand, _)| !hand.contains(&turn))
        .collect();
    let tree = BetTree::build(&subgame.tree().config_at(start).ok_or("a street starts")?)?;
    let board = [flop[0], flop[1], flop[2], turn];
    let ranges = match valued {
        Position::OutOfPosition => [&all, &reaching],
        Position::InPosition => [&reaching, &all],
    };
    let game = Subgame::new(&board, ranges[0], ranges[1], tree.clone())?;
    let mut alone = Solver::new(game.with_isomorphism(false), Discount::dcfr());
    // The other player plays the strategy of the job.
    let listed = alone.subgame().hands(other).to_vec();
    let places: Vec<usize> = listed
        .iter()
        .map(|hand| subgame.hands(other).iter().position(|held| held == hand))
        .collect::<Option<_>>()
        .ok_or("a hand of the job")?;
    let mut pairs = Vec::new();
    pair_nodes((subgame.tree(), start), (&tree, 0), &mut pairs);
    for (full_node, own_node) in pairs {
        let tree_node = &tree.nodes()[own_node];
        let acts = matches!(
            tree_node.kind(),
            NodeKind::Decision { player, .. } if *player == other
        );
        if !acts {
            continue;
        }
        let rivers: Vec<Option<Card>> = if tree_node.street() == Street::River {
            free_cards(flop, &[turn]).into_iter().map(Some).collect()
        } else {
            vec![None]
        };
        for river in rivers {
            let dealt: Vec<Card> = std::iter::once(turn).chain(river).collect();
            let found = solved.strategy_at(full_node, &dealt).ok_or("a strategy")?;
            let mut strategy = Vec::new();
            for action in 0..found.actions().len() {
                let row = found.action(action).ok_or("an action")?;
                strategy.extend(places.iter().map(|place| row[*place]));
            }
            let own_dealt: Vec<Card> = river.into_iter().collect();
            alone.lock(own_node, &own_dealt, &strategy)?;
        }
    }
    let worth = alone
        .best_response_hand_values_at(0, &[], valued)
        .ok_or("values")?;
    let hands = alone.subgame().hands(valued).iter().copied();
    // A hand that shares a card with every hand of the other player has
    // no value.
    Ok(hands
        .zip(worth)
        .filter(|(hand, _)| {
            listed
                .iter()
                .any(|other| !other.iter().any(|card| hand.contains(card)))
        })
        .collect())
}

#[test]
fn the_stored_values_are_the_best_response_values_of_each_turn_on_its_own() -> TestResult {
    let rough = open_pack("values", ROUGH)?;
    let coarse = open_pack("values", COARSE)?;
    let job = rough.job();
    let flop = job.flops()[0];
    let solved = solved_again(&rough)?;
    let mut compared = 0;
    let mut largest: f64 = 0.0;
    for dealt_at in job.turn_nodes() {
        let NodeKind::Chance { child: start } = job.tree().nodes()[dealt_at].kind() else {
            return Err("a chance node".into());
        };
        let node = u32::try_from(dealt_at)?;
        for turn in ["2h", "As", "8d", "Qc", "Jc"] {
            let turn: Card = turn.parse()?;
            for valued in Position::ALL {
                let expected = values_of_the_turn_alone(&solved, *start, turn, valued)?;
                let hands: Vec<[Card; 2]> = expected.iter().map(|(hand, _)| *hand).collect();
                // With 16 bits a value is within about 0.002 chips, and
                // with 8 bits within about 0.6 chips.
                for (library, limit) in [(&rough, 0.003), (&coarse, 0.7)] {
                    let allowed = value_error(library, flop, dealt_at)? + 1e-6;
                    assert!(allowed < limit, "{allowed}");
                    let found = library.reader().turn_values_of(flop, node, turn, &hands)?;
                    let Lookup::Found(found) = found else {
                        return Err("the pack holds the values".into());
                    };
                    for ((hand, value), pair) in expected.iter().zip(&found) {
                        let stored = pair[valued.index()];
                        let difference = (stored - value).abs();
                        assert!(
                            difference <= allowed,
                            "node {dealt_at} {turn} {valued:?} {hand:?}: {stored} stored, \
                             {value} expected"
                        );
                        if allowed < 0.003 {
                            largest = largest.max(difference);
                        }
                        compared += 1;
                    }
                }
            }
        }
    }
    // Three lines, five turn cards, two players, two packs, and 7 to 14
    // hands each.
    assert!(compared > 500, "{compared}");
    // The values are not all alike, and the stored ones are not exact.
    assert!(largest > 1e-4 && largest < 0.003, "{largest}");
    Ok(())
}

/// Returns the bits of two numbers, to compare them exactly.
fn bits(numbers: [f64; 2]) -> [u64; 2] {
    numbers.map(f64::to_bits)
}

/// Returns the largest difference in chips between the values of two
/// actions that a hand of the player out of position both takes at least
/// one time in twenty, at the first decision of the turn.
fn largest_gap_of_mixed_actions(solve: &TurnSolve) -> Fallible<f64> {
    let mut largest: f64 = 0.0;
    for (hand, _) in solve.hands(Position::OutOfPosition) {
        let Evaluated::Covered(evaluation) = solve.evaluate(&LaterSpot::new(hand))? else {
            return Err("the first decision is covered".into());
        };
        let mixed: Vec<f64> = evaluation
            .actions()
            .iter()
            .filter(|action| action.frequency() >= 0.05)
            .map(reisko_study::ActionResult::value)
            .collect();
        let low = mixed.iter().copied().fold(f64::INFINITY, f64::min);
        let high = mixed.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if mixed.len() > 1 {
            largest = largest.max(high - low);
        }
    }
    Ok(largest)
}

#[test]
fn a_safe_re_solve_states_each_of_its_numbers_under_a_true_name() -> TestResult {
    let library = open_pack("numbers", ROUGH)?;
    let flop = library.job().flops()[0];
    let spot = (flop, "Jd".parse()?);
    let line = [Check, Check];
    let options = limits(0.000_02);
    let safe = solved_turn(&library, spot, &line, &options)?.ok_or("the line is taken")?;
    let from_ranges = options.with_ranges_only(true);
    let ranges = solved_turn(&library, spot, &line, &from_ranges)?.ok_or("the line")?;

    // The accuracy of the re-solve: the larger exploitability of its two
    // solves, each in its own game. The target is compared with it.
    let reports = safe.re_solves().ok_or("two solves")?;
    let larger = reports[0]
        .exploitability_share()
        .max(reports[1].exploitability_share());
    let accuracy = safe.re_solve_accuracy_share().ok_or("an accuracy")?;
    assert_eq!(accuracy.to_bits(), larger.to_bits());
    assert_eq!(
        accuracy.to_bits(),
        safe.report().exploitability_share().to_bits()
    );
    assert!(
        safe.report().converged() && accuracy <= 0.000_02,
        "{accuracy}"
    );

    // The exploitability of the two strategies against each other in the
    // game from the ranges, which the frequencies and the values of every
    // answer are of. It is the mean of the gains of that game.
    let played = safe.exploitability_share();
    let gains = safe.gains();
    assert!((played - f64::midpoint(gains[0], gains[1]) / 100.0).abs() < 1e-12);
    assert_eq!(
        played.to_bits(),
        safe.solver().exploitability_share().to_bits()
    );
    assert_eq!(bits(safe.gains()), bits(safe.solver().gains()));
    // On this rough pack it is 0.7 percent of the pot, where the accuracy
    // is 0.002 percent: the two strategies are safe, and they are not
    // best responses to each other. No target holds this number in place:
    // it depends on which of their equilibria the two solves end at, so a
    // change of the rounding of the solver moves it.
    assert!((played - 0.007_3).abs() < 0.000_5, "{played}");
    assert!(played > 100.0 * accuracy);

    // The values are those of the game from the ranges, and they sum to
    // the pot of 100. The values of the report are those of the game of a
    // re-solve, with the choice to end the hand, and they do not.
    let values = safe.values();
    assert_eq!(bits(values), bits(safe.solver().values()));
    assert!((values[0] + values[1] - 100.0).abs() < 1e-6, "{values:?}");
    let own = safe.report().values();
    assert!((own[0] + own[1] - 100.0).abs() > 1.0, "{own:?}");

    // Every evaluation states both numbers, each under its name.
    let (hand, _) = safe.hands(Position::OutOfPosition)[0];
    let Evaluated::Covered(evaluation) = safe.evaluate(&LaterSpot::new(hand))? else {
        return Err("the first decision is covered".into());
    };
    let reference = evaluation.reference();
    assert_eq!(reference.kind(), ReferenceKind::SafeResolve);
    assert_eq!(
        reference.exploitability_share().map(f64::to_bits),
        Some(played.to_bits())
    );
    assert_eq!(
        reference.re_solve_accuracy_share().map(f64::to_bits),
        Some(accuracy.to_bits())
    );

    // A solve from the ranges has one number: what the solve reached in
    // its own game, which is the game from the ranges.
    assert!(ranges.re_solve_accuracy_share().is_none());
    let reached = ranges.report().exploitability_share();
    assert_eq!(ranges.exploitability_share().to_bits(), reached.to_bits());
    assert_eq!(bits(ranges.values()), bits(ranges.report().values()));
    assert_eq!(bits(ranges.gains()), bits(ranges.report().gains()));
    assert!(reached <= 0.000_02);
    let Evaluated::Covered(evaluation) = ranges.evaluate(&LaterSpot::new(hand))? else {
        return Err("the first decision is covered".into());
    };
    let reference = evaluation.reference();
    assert!(reference.re_solve_accuracy_share().is_none());
    assert_eq!(
        reference.exploitability_share().map(f64::to_bits),
        Some(reached.to_bits())
    );

    // The actions that a hand mixes are worth the same in a solve from
    // the ranges, and not in a safe re-solve: its values are those against
    // the re-solved strategy of the other player, and a safe strategy need
    // not be a best response to that.
    let gaps = [
        largest_gap_of_mixed_actions(&safe)?,
        largest_gap_of_mixed_actions(&ranges)?,
    ];
    assert!(gaps[0] > 1.0 && gaps[1] < 0.1, "{gaps:?}");
    Ok(())
}

/// Replaces the strategy of both players on every turn of the given lines
/// by that of a solve of the turn, one player at a time, and returns what
/// the other player wins more with a best response in the whole game of
/// the flop than against the stored solution, in chips: first against the
/// re-solved player out of position, then against the one in position.
/// A line that the stored strategy does not take with both players stays
/// as it is.
fn change_over_all_turns(
    library: &Library,
    solved: &Solver,
    lines: &[NodeId],
    options: &LiveOptions,
) -> Fallible<[f64; 2]> {
    let job = library.job();
    let flop = job.flops()[0];
    let mut games = [
        Stored::new(library, solved, Position::OutOfPosition)?,
        Stored::new(library, solved, Position::InPosition)?,
    ];
    let before = [games[0].best_response(), games[1].best_response()];
    for &dealt_at in lines {
        let line = line_to(job.tree(), dealt_at).ok_or("a line")?;
        let (_, start) = turn_start(job.tree(), &line)?;
        for turn in free_cards(flop, &[]) {
            let Some(solve) = solved_turn(library, (flop, turn), &line, options)? else {
                continue;
            };
            for stored in &mut games {
                stored.set_turn(start, turn, Some((&solve, SuitPermutation::IDENTITY)))?;
            }
        }
    }
    Ok([
        games[0].best_response() - before[0],
        games[1].best_response() - before[1],
    ])
}

/// The slack of the guarantee for the turns of one line, in chips: twice
/// the target of the re-solve times the pot at the start of the turn, and
/// the error of the stored numbers. See decision record 0020.
fn slack(library: &Library, dealt_at: NodeId, target: f64) -> Fallible<f64> {
    let job = library.job();
    let pot = f64::from(job.tree().nodes()[dealt_at].pot());
    Ok(2.0 * target * pot + stored_error(library, job.flops()[0], dealt_at)?)
}

#[test]
fn turns_at_the_default_target_stay_within_the_slack_of_the_guarantee() -> TestResult {
    // A safe re-solve at the default target of 0.3 percent of the pot can
    // lose to the stored solution. What it loses stays within the slack:
    // 0.6 percent of the pot of the turn, and the error of the stored
    // numbers. Six turns after two checks are replaced here. The test of
    // all turns below replaces every turn of every line.
    let library = open_pack("slack", ROUGH)?;
    let job = library.job();
    let flop = job.flops()[0];
    let solved = solved_again(&library)?;
    let (dealt_at, start) = turn_start(job.tree(), &[Check, Check])?;
    let allowed = slack(&library, dealt_at, 0.003)?;
    assert!(allowed > 0.6 && allowed < 0.64, "{allowed}");
    let options = LiveOptions::new();
    assert!((options.solve_options().target() - 0.003).abs() < 1e-12);
    let mut games = [
        Stored::new(&library, &solved, Position::OutOfPosition)?,
        Stored::new(&library, &solved, Position::InPosition)?,
    ];
    let before = [games[0].best_response(), games[1].best_response()];
    for turn in ["2h", "As", "8d", "Qc", "Jc", "6c"] {
        let turn: Card = turn.parse()?;
        let safe = solved_turn(&library, (flop, turn), &[Check, Check], &options)?;
        let safe = safe.ok_or("the line is taken")?;
        assert_eq!(safe.kind(), ReferenceKind::SafeResolve);
        let accuracy = safe.re_solve_accuracy_share().ok_or("an accuracy")?;
        assert!(safe.report().converged() && accuracy <= 0.003);
        for stored in &mut games {
            stored.set_turn(start, turn, Some((&safe, SuitPermutation::IDENTITY)))?;
        }
    }
    let changes = [
        games[0].best_response() - before[0],
        games[1].best_response() - before[1],
    ];
    assert!(
        changes.iter().all(|change| *change <= allowed),
        "{changes:?}"
    );
    // The re-solve does lose here, against the player in position: the
    // slack is used, and the guarantee without it would not hold.
    assert!(changes[1] > 0.01, "{changes:?}");
    Ok(())
}

/// What the other player wins more than against the stored solution when
/// every turn of every line is replaced, as decision record 0020 states
/// it: the pack, the target of the solves of the turn, and the change
/// against a safe re-solve and against a solve from the ranges, each
/// against the re-solved player out of position and then in position.
type Recorded = (Settings, f64, [f64; 2], [f64; 2]);

/// The table of decision record 0020, measured again with the solver of
/// today. The record states the numbers of its day. They move with every
/// change of the rounding of the solver, because the solves of the turn end
/// at other equilibria of their games.
const RECORDED: [Recorded; 4] = [
    (ROUGH, 0.003, [0.251, 0.246], [-0.229, -0.539]),
    (ROUGH, 0.000_02, [-0.149, -0.074], [-0.526, -0.600]),
    (DEFAULT, 0.003, [0.546, 0.350], [0.218, 0.147]),
    (DEFAULT, 0.000_02, [-0.008, -0.010], [-0.100, 0.108]),
];

#[test]
#[ignore = "replaces all 147 turns of two packs four times, which takes minutes"]
fn the_change_over_all_turns_is_as_recorded() -> TestResult {
    for (settings, target, safe, ranges) in RECORDED {
        let library = open_pack("all", settings)?;
        let solved = solved_again(&library)?;
        let lines = library.job().turn_nodes();
        assert_eq!(lines.len(), 3);
        let options = limits(target);
        let found = change_over_all_turns(&library, &solved, &lines, &options)?;
        let from_ranges = options.with_ranges_only(true);
        let other = change_over_all_turns(&library, &solved, &lines, &from_ranges)?;
        for (found, expected) in found.iter().zip(safe).chain(other.iter().zip(ranges)) {
            assert!(
                (found - expected).abs() < 0.000_6,
                "{} at {target}: {found} for {expected}",
                settings.0
            );
        }
        // The slack of the guarantee holds for every line on its own, and
        // so for all of them: twice the target times the largest pot of a
        // turn, which is 250.
        let largest = lines.iter().map(|line| slack(&library, *line, target));
        let largest = largest.collect::<Fallible<Vec<f64>>>()?;
        let largest = largest.into_iter().fold(0.0, f64::max);
        assert!(found.iter().all(|change| *change <= largest), "{found:?}");
        // The solves at the tight target take long, and the slack is
        // checked line by line for the loose one.
        let each: &[NodeId] = if target > 0.001 { &lines } else { &[] };
        for line in each {
            let allowed = slack(&library, *line, target)?;
            let found = change_over_all_turns(&library, &solved, &[*line], &options)?;
            assert!(found.iter().all(|change| *change <= allowed), "{found:?}");
        }
    }
    // The stored solutions: 1.18 chips after 40 iterations, and 0.22
    // chips at the default target of a job.
    let rough = solved_again(&open_pack("all", ROUGH)?)?.exploitability();
    let default = solved_again(&open_pack("all", DEFAULT)?)?.exploitability();
    assert!((rough - 1.183).abs() < 0.001 && (default - 0.222).abs() < 0.001);
    Ok(())
}
