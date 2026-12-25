use reisko_cards::{Card, SuitPermutation};
use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, SolveOptions, SolveReport, Solver, Subgame};
use reisko_reader::{HandPlace, Lookup, ReaderError};
use reisko_store::{BlockKind, FrequencyBlock};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position, Street};

use crate::canonical::{CanonicalSpot, Weighted, renamed_hand};
use crate::category::HandCategory;
use crate::evaluate::{
    Asked, Evaluated, NotCovered, OffTree, Origin, Place, Reference, ReferenceKind, Translation,
    assemble, resolve, results,
};
use crate::library::{DecisionPoint, Library, StudyError};
use crate::lock::Lock;
use crate::range_view::{HandRow, RangeView, Viewed};
use crate::translate::bet_to_match;

/// The limits and the method of a live solve.
///
/// The defaults are the default settings of the postflop solver, a memory
/// limit of 1 GiB, and a safe re-solve whenever the pack holds the values
/// for it.
///
/// # Examples
///
/// ```
/// use reisko_study::LiveOptions;
///
/// let options = LiveOptions::new();
/// assert!(!options.ranges_only());
/// // Ask for a solve from the ranges, whatever the pack holds.
/// assert!(options.with_ranges_only(true).ranges_only());
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveOptions {
    solve: SolveOptions,
    memory_limit: u64,
    ranges_only: bool,
}

impl LiveOptions {
    /// Creates the default limits.
    #[must_use]
    pub const fn new() -> LiveOptions {
        LiveOptions {
            solve: SolveOptions::new(),
            memory_limit: 1 << 30,
            ranges_only: false,
        }
    }

    /// Sets the target, the iteration limit and the check interval of the
    /// solve.
    #[must_use]
    pub const fn with_solve_options(mut self, solve: SolveOptions) -> LiveOptions {
        self.solve = solve;
        self
    }

    /// Sets the memory limit of the solve in bytes. A safe re-solve holds
    /// three games at a time, and the limit is for their sum. A safe
    /// re-solve of one player holds one of the three.
    #[must_use]
    pub const fn with_memory_limit(mut self, memory_limit: u64) -> LiveOptions {
        self.memory_limit = memory_limit;
        self
    }

    /// Sets whether the solve is a solve from the ranges also when the
    /// pack holds the values for a safe re-solve. The default is `false`:
    /// the solve is a safe re-solve whenever the pack holds the values.
    /// See [`TurnSolve`] for the two kinds.
    #[must_use]
    pub const fn with_ranges_only(mut self, ranges_only: bool) -> LiveOptions {
        self.ranges_only = ranges_only;
        self
    }

    /// Returns `true` if the solve is a solve from the ranges also when
    /// the pack holds the values for a safe re-solve.
    #[must_use]
    pub const fn ranges_only(&self) -> bool {
        self.ranges_only
    }

    /// Returns the settings of the solve.
    #[must_use]
    pub const fn solve_options(&self) -> SolveOptions {
        self.solve
    }

    /// Returns the memory limit in bytes.
    #[must_use]
    pub const fn memory_limit(&self) -> u64 {
        self.memory_limit
    }
}

/// The default limits are those of [`LiveOptions::new`].
impl Default for LiveOptions {
    fn default() -> LiveOptions {
        LiveOptions::new()
    }
}

/// A decision of the turn or the river to evaluate in a [`TurnSolve`].
#[derive(Debug, Clone, PartialEq)]
pub struct LaterSpot {
    hand: [Card; 2],
    turn_line: Vec<Action>,
    river: Option<Card>,
    river_line: Vec<Action>,
    selected: Option<Action>,
    off_tree: OffTree,
    big_blind: Option<f64>,
}

impl LaterSpot {
    /// Creates a spot at the start of the turn, with the actual cards of
    /// the hand of the player to act.
    #[must_use]
    pub const fn new(hand: [Card; 2]) -> LaterSpot {
        LaterSpot {
            hand,
            turn_line: Vec::new(),
            river: None,
            river_line: Vec::new(),
            selected: None,
            off_tree: OffTree::NotCovered,
            big_blind: None,
        }
    }

    /// Sets the actions since the start of the turn.
    #[must_use]
    pub fn after(mut self, turn_line: &[Action]) -> LaterSpot {
        self.turn_line = turn_line.to_vec();
        self
    }

    /// Sets the river card and the actions since the start of the river.
    /// The actions of the turn must then lead to the river.
    #[must_use]
    pub fn on_river(mut self, river: Card, river_line: &[Action]) -> LaterSpot {
        self.river = Some(river);
        self.river_line = river_line.to_vec();
        self
    }

    /// Sets the action that the player selected.
    #[must_use]
    pub const fn selecting(mut self, action: Action) -> LaterSpot {
        self.selected = Some(action);
        self
    }

    /// Sets what happens with a size that the tree does not have. See
    /// [`OffTree`].
    #[must_use]
    pub const fn with_off_tree(mut self, off_tree: OffTree) -> LaterSpot {
        self.off_tree = off_tree;
        self
    }

    /// Sets the size of a big blind in the chips of the pack.
    #[must_use]
    pub const fn with_big_blind(mut self, chips: f64) -> LaterSpot {
        self.big_blind = Some(chips);
        self
    }
}

/// A solve of the turn and the river after a line of the flop of a pack.
///
/// # What it is
///
/// A pack holds the decisions of the flop. [`Library::solve_turn`] takes
/// the hands with which the stored strategy brings both players to the
/// turn, each with how often it takes the line, and solves the rest of the
/// hand from there with the betting tree of the job. There are two kinds
/// of such a solve. [`TurnSolve::kind`] states which one a result is, and
/// so does the reference of every evaluation and every range view.
///
/// Values are in chips, counted from the start of the turn and including
/// the pot at that point.
///
/// ## A safe re-solve
///
/// A job can ask for the values of the hands at the start of the turn
/// with its setting `pack.turn_values`. If the pack holds them, the solve
/// is a safe re-solve: [`ReferenceKind::SafeResolve`]. The method is the
/// re-solving of Burch, Johanson and Bowling, "Solving Imperfect
/// Information Games Using Decomposition" (2014). See
/// `Subgame::with_fixed_values` of the `reisko-postflop` crate.
///
/// The strategy of a player is solved in a game in which the other player
/// holds every hand of the range of the job and may end the hand for the
/// value that the stored solution gave that hand. The method gives the
/// strategy of one player at a time, so a safe re-solve is two solves.
/// They run in turns, one check interval at a time, and each ends at its
/// own target. On a line of the flop that the stored strategy takes with
/// one player only, it is the one solve of that player: see the section
/// on a line that one player never takes.
///
/// ### The guarantee and its slack
///
/// Played after the stored strategy of the flop, the strategy of a player
/// cannot be exploited more than the stored solution, up to a slack. On a
/// turn that is reached, the other player can win more than against the
/// stored solution by at most:
///
/// - twice the accuracy of the re-solve, in chips. A solve that reached
///   its target is accurate to the target times the pot at the start of
///   the turn, so this part is at most twice the target times that pot.
///   With the default target of 0.3 percent it is 0.6 percent of the pot
///   of the turn, on every turn.
/// - the error of the stored numbers: half a step of the precision of a
///   value over the range of the values of its block, and the error of
///   the stored frequencies.
///
/// So a safe re-solve with a loose target can be more exploitable than
/// the stored solution, and more than a solve from the ranges with the
/// same target. Decision record 0020 of the repository has measured
/// numbers. A tighter target makes the slack smaller.
///
/// ### The numbers of a safe re-solve
///
/// The two strategies are put into the game from the ranges. The
/// frequencies, the values and the weights of the result are those of the
/// two strategies played against each other from the ranges at the start
/// of the turn. A value of an action is the value against the re-solved
/// strategy of the other player. A safe strategy need not be a best
/// response to that strategy, so actions that a hand mixes can differ in
/// value.
///
/// A safe re-solve states two numbers about itself, each under its own
/// name:
///
/// - [`TurnSolve::re_solve_accuracy_share`]: the larger exploitability of
///   the two solves, each in its own game with the choice to end the hand.
///   The target is compared with this number, and the slack of the
///   guarantee follows from it. [`TurnSolve::report`] is the report of
///   that solve, and [`TurnSolve::re_solves`] returns both.
/// - [`TurnSolve::exploitability_share`]: the exploitability of the two
///   strategies against each other in the game from the ranges, with
///   [`TurnSolve::values`] and [`TurnSolve::gains`]. A safe re-solve does
///   not minimize it, and it can be far above the target. It is the
///   number that fits the values and the frequencies of an evaluation.
///
/// ### A line that one player never takes
///
/// The stored strategy can take a line of the flop with one player and
/// never with the other: a bet after a check that no hand makes, or a
/// call that no hand makes. The pack then has a range for the first
/// player on that line and none for the other. It still holds the value
/// of every hand of the other player at the start of the turn. A value is
/// a best response value against the stored strategy of the first player,
/// and it does not depend on how often the hand itself takes the line.
///
/// The range of a player and the stored values of the other are all that
/// the re-solve of that player needs. So the turn is solved for the
/// first player alone: [`ReferenceKind::SafeResolveOfOnePlayer`]. It is
/// the one solve that a safe re-solve of both players makes for this
/// player, with the same steps and the same result.
/// [`TurnSolve::covered_player`] names the player.
///
/// What holds for the covered player:
///
/// - The guarantee and its slack are those stated above, word for word.
///   Played after the stored strategy of the flop, the re-solved strategy
///   gives the other player at most what the stored solution gave, and
///   the slack on top. The best response that this is measured against
///   plays the flop in any way, so it is free to take the line with any
///   hand of the range of the job.
///
/// What does not hold, and what the result does not have:
///
/// - The guarantee compares with the stored solution and with nothing
///   else. The strategy keeps every hand of the other player to what the
///   stored solution gave that hand on this line. It is not a best reply
///   to the hands with which a player in fact takes the line, and it does
///   not try to win the most from a player who takes it by mistake.
/// - The result has no answer for the other player. The pack holds no
///   range of that player on the line, so there is nothing to weight an
///   answer with. A decision of the other player is
///   [`NotCovered::UnreachedByOnePlayer`], and [`TurnSolve::hands`] is
///   empty for that player.
/// - There is no game from the ranges, so the result states no
///   exploitability of two strategies against each other. The reference
///   of an evaluation has `None` for it. The one number of the solve is
///   its accuracy, [`TurnSolve::re_solve_accuracy_share`], which the
///   target is compared with and the slack follows from.
/// - The frequencies of an answer are the result. Its values are numbers
///   of the game of the re-solve: the value of an action is the value
///   against the hands with which the other player plays on in that game
///   in place of taking the stored value, and against the strategy of
///   that player there. They are not values against a range of the
///   stored solution. [`TurnSolve::plays_on_share`] states how much of
///   the range of the other player these hands are. A solve starts with
///   every hand playing on half the time. A stored solution that is not
///   exact gives the hands of the other player more than they can win
///   against the re-solved strategy, so with every iteration more of
///   them take the stored value. Measured on two packs of one job, over
///   the 49 turns of four such lines each: with a target of 0.002 percent
///   the share was below one percent on 329 of 392 turns, and with the
///   default target of 0.3 percent on 6 of 392. So with a tight target
///   the values rest on few hands, and with a loose target on hands that
///   the solve was still sorting out. Either way the values and the loss
///   of a selected action say little. Actions that a hand mixes can
///   differ in value, as in a re-solve of both players. Decision record
///   0024 of the repository has the numbers.
///
/// A solve from the ranges and a solve with locks need the ranges of both
/// players. For them such a line stays [`NotCovered::Unreached`].
///
/// ### A pack that does not hold what it states
///
/// A pack whose job states the values and that lacks the block of a line
/// is an error, [`StudyError::MissingTurnValues`], and not a solve from
/// the ranges. A stored value that no hand can have, one that is not
/// finite or not from 0 to the pot and both stacks of the job, is the
/// error [`StudyError::InvalidTurnValue`].
///
/// ## A solve from the ranges
///
/// Without the values, or when [`LiveOptions::with_ranges_only`] asks for
/// it, the solve is a solve from the ranges: [`ReferenceKind::LiveSolve`].
/// It is not a safe re-solve. Its strategy is a best reply to the ranges
/// as they are, and it can differ from what the full solution would play
/// on the turn. Nothing bounds how much it can be exploited after the
/// stored strategy of the flop. The exploitability of the reference is
/// what the solve reached within its own game, the game from the ranges.
///
/// A solve with locks, [`Library::solve_turn_locked`], is always a solve
/// from the ranges: [`ReferenceKind::LockedSolve`]. A lock declares a
/// strategy that is not that of the stored solution, so the stored values
/// do not say what a hand is worth against it, and the guarantee of a safe
/// re-solve has no meaning there.
///
/// # The order of the suits
///
/// Suits have no strength, so a spot and the same spot with its suits
/// renamed are the same game. A solver adds its numbers in the order of
/// the cards, and a renaming changes that order. Two solves of the same
/// game would then differ in their last bits, and more with every
/// iteration. So the solve runs in a canonical order of the suits: the
/// flop, the turn card, the hands of both ranges, the hands with the
/// values of a safe re-solve and the cards of the locks are renamed to
/// one form, which is the same for every renaming of the spot, and the
/// solver gets that form. A spot and the same spot with
/// its suits renamed give the same bits: the same report, and the same
/// frequencies, values and weights for the hands that the renaming maps
/// to each other.
///
/// Among the 24 renamings of the suits, the canonical form is the one
/// with the smallest flop, as a set of cards in ascending order. Then the
/// turn card decides, then the range of the player out of position, then
/// the range of the player in position, then the hands and the values of
/// a safe re-solve, and then the locks. The ranges, the values and the
/// locks decide between suits that the board does not tell apart.
///
/// Every function takes and returns the actual cards: the hand and the
/// river card of a [`LaterSpot`], the river card and the hands of a range
/// view, the hands with their weights, and the cards of a [`Lock`]. The
/// one exception is [`TurnSolve::solver`]. The solver has the renamed
/// cards. [`TurnSolve::to_solved`] and [`TurnSolve::hand_to_solved`]
/// rename an actual card and an actual hand for it, and
/// [`TurnSolve::to_actual`] and [`TurnSolve::hand_to_actual`] rename its
/// cards and hands back.
///
/// The hands of [`TurnSolve::hands`] and the rows of
/// [`TurnSolve::range_view`] are in the order in which the solver holds
/// the hands: by the renamed cards, highest hand first. This is not the
/// order of the actual cards. A spot and its renaming hold the same
/// numbers in the same order, so sums over the rows give the same bits
/// too.
///
/// A renaming of the suits can keep a spot: it maps the board, the ranges
/// and the locks to themselves. On a flop of three spades with a spade on
/// the turn, any renaming of the other three suits does, if the ranges
/// and the locks treat these suits alike. Hands and river cards that such
/// a renaming maps to each other are in the same situation. An evaluation
/// and a range view read the numbers of all of them at one place of the
/// solver: the smallest river card, and then the smallest hand, among
/// those that are in the same situation. So these hands have the same
/// numbers, also in a solve with locks, where the solver solves them one
/// by one.
#[derive(Debug)]
pub struct TurnSolve {
    solver: Solver,
    report: SolveReport,
    /// What the strategies of the result give in the game from the
    /// ranges. For a solve from the ranges it is the report of the solve.
    played: SolveReport,
    /// The reports of the two solves of a safe re-solve: first the one
    /// that gave the strategy of the player out of position.
    re_solves: Option<[SolveReport; 2]>,
    reference: Reference,
    /// The player that a safe re-solve of one player covers.
    one_player: Option<Position>,
    locks: usize,
    /// The actual cards of the flop, as they were given, and the turn
    /// card.
    board: [Card; 4],
    /// The renaming of the suits from the actual cards to the cards of the
    /// solver.
    renaming: SuitPermutation,
    /// The renaming from the cards of the solver to the actual cards.
    inverse: SuitPermutation,
    /// Every renaming from the actual cards to the cards of the solver
    /// that gives the solver the same input. The first one is `renaming`.
    /// There is more than one if a renaming of the suits keeps the spot.
    renamings: Vec<SuitPermutation>,
}

/// What a live solve starts from, in the actual cards.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Start<'a> {
    pub(crate) flop: [Card; 3],
    pub(crate) turn: Card,
    /// The range of the player out of position and that of the player in
    /// position at the start of the turn.
    pub(crate) ranges: &'a [Weighted; 2],
    pub(crate) locks: &'a [Lock],
}

/// What a safe re-solve has besides the ranges, in the actual cards, for
/// the player out of position and then for the player in position.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fixed {
    /// Every hand that a player can hold at the start of the turn, with
    /// its weight in the range of the job.
    pub(crate) held: [Weighted; 2],
    /// The same hands with their values at the start of the turn, as the
    /// pack holds them.
    pub(crate) values: [Weighted; 2],
}

/// Runs the solves of a safe re-solve in turns, one check interval at a
/// time, until each has reached its target, was stopped or is at the
/// iteration limit. Returns the report of each. A safe re-solve has two
/// solves. A safe re-solve of one player has one, which runs through the
/// same steps as it does next to a second one.
///
/// The exploitability of a solve is checked once at its start and once
/// after every step: at the multiples of the check interval and at the
/// limit. This holds for options with predicted checks too, whose step is
/// 10 iterations: the two solves take turns, so every step ends with a
/// check. A single call with a fixed interval checks at the same
/// iterations, so the result does not depend on the steps.
///
/// `stop` is asked before every iteration of a solve, with the number of
/// iterations that this solve has run. A time limit of the caller ends two
/// solves after about the same number of iterations.
fn solve_in_turns<const N: usize>(
    solvers: &mut [Solver; N],
    options: &SolveOptions,
    mut stop: impl FnMut(u64) -> bool,
) -> [SolveReport; N] {
    let interval = options.check_interval().max(1);
    let limit = options.max_iterations();
    let done = |report: &SolveReport| {
        report.converged() || report.stopped() || report.iterations() >= limit
    };
    // The check at the start: a call with a limit of no iterations runs
    // nothing and reports.
    let start = options.with_max_iterations(0);
    let mut reports = solvers
        .each_mut()
        .map(|solver| solver.solve_until(&start, |_| false));
    let mut next = 0_u64;
    while !reports.iter().all(done) {
        next = next.saturating_add(interval).min(limit);
        for (solver, report) in solvers.iter_mut().zip(&mut reports) {
            if !done(report) {
                *report = run_to(solver, options, next, &mut stop);
            }
        }
    }
    reports
}

/// Runs a solve on to a number of iterations, which is a multiple of the
/// check interval or the limit, and checks its exploitability there, once.
/// If `stop` says so before an iteration, the solve ends there with a
/// report that is marked as stopped.
fn run_to(
    solver: &mut Solver,
    options: &SolveOptions,
    next: u64,
    mut stop: impl FnMut(u64) -> bool,
) -> SolveReport {
    while solver.iterations() < next {
        if stop(solver.iterations()) {
            // A call that is stopped before its first iteration runs
            // nothing, and its report says that it was stopped.
            let ahead = options.with_max_iterations(solver.iterations().saturating_add(1));
            return solver.solve_until(&ahead, |_| true);
        }
        solver.run(1);
    }
    // The limit of this call is reached, so it runs nothing and reports.
    solver.solve_until(&options.with_max_iterations(next), |_| false)
}

/// Puts the strategies of the two solves of a safe re-solve into the game
/// from the ranges: every decision of a player gets the strategy of the
/// solve that was made for that player. The solver then answers for the
/// two strategies played against each other.
fn put_together(whole: &mut Solver, solves: &[Solver; 2]) -> Result<(), StudyError> {
    let tree = whole.subgame().tree().clone();
    let board = whole.subgame().board().to_vec();
    // The place of every hand of the game in the solve of its player. The
    // two list the same hands, because both got the same range.
    let places = Position::ALL.map(|player| {
        let listed = solves[player.index()].subgame().hands(player);
        let held = whole.subgame().hands(player).iter();
        held.map(|hand| listed.iter().position(|other| other == hand))
            .collect::<Vec<Option<usize>>>()
    });
    let mut set = Vec::new();
    for (node, tree_node) in tree.nodes().iter().enumerate() {
        let NodeKind::Decision {
            player, actions, ..
        } = tree_node.kind()
        else {
            continue;
        };
        // A decision of the river has a strategy for every river card.
        let deals: Vec<Vec<Card>> = if tree_node.street() == Street::River {
            Card::all()
                .filter(|card| !board.contains(card))
                .map(|card| vec![card])
                .collect()
        } else {
            vec![Vec::new()]
        };
        let places = &places[player.index()];
        for dealt in deals {
            let Some(found) = solves[player.index()].strategy_at(node, &dealt) else {
                continue;
            };
            let even = 1.0 / f64::from(u32::try_from(actions.len()).unwrap_or(u32::MAX));
            let mut strategy = Vec::with_capacity(actions.len() * places.len());
            for action in 0..actions.len() {
                let row = found.action(action);
                strategy.extend(places.iter().map(|place| {
                    let probability = place.and_then(|place| row?.get(place));
                    probability.copied().unwrap_or(even)
                }));
            }
            whole.lock(node, &dealt, &strategy)?;
            set.push((node, dealt));
        }
    }
    // The decisions are free again, so the best responses of the solver
    // are those against the two strategies. No iteration runs after this.
    for (node, dealt) in &set {
        whole.unlock(*node, dealt);
    }
    Ok(())
}

impl TurnSolve {
    /// Solves the turn and the river from the ranges at the start of the
    /// turn, in the canonical order of the suits. `source` holds the date
    /// of the pack and the name of its job, for the reference of the
    /// evaluations. Returns `None` if no deal comes to the turn: every
    /// hand of one player shares a card with every hand of the other.
    pub(crate) fn from_ranges(
        start: &Start<'_>,
        tree: BetTree,
        options: &LiveOptions,
        stop: impl FnMut(u64) -> bool,
        (generated, job): (&str, &str),
    ) -> Result<Option<TurnSolve>, StudyError> {
        let canonical = CanonicalSpot::of(start.flop, start.turn, start.ranges, start.locks);
        let [out_of_position, in_position] = &canonical.ranges;
        let subgame = match Subgame::new(&canonical.board, out_of_position, in_position, tree) {
            Ok(subgame) => subgame,
            Err(PostflopError::NoCompatibleHands) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        // A lock tells the suits apart, so a solve with locks does not
        // use the symmetry of suits.
        let subgame = subgame.with_isomorphism(start.locks.is_empty());
        let mut solver =
            Solver::with_memory_limit(subgame, Discount::dcfr(), options.memory_limit)?;
        // The locks have the cards of the solver here.
        for (index, lock) in canonical.locks.iter().enumerate() {
            if lock
                .river()
                .is_some_and(|river| canonical.board.contains(&river))
            {
                return Err(StudyError::Reader(ReaderError::InvalidCards));
            }
            let lines = (lock.turn_line(), lock.river(), lock.river_line());
            let tree = solver.subgame().tree();
            let (node, dealt, _) = locate(tree, lines, OffTree::NotCovered, &mut Vec::new())
                .map_err(|reason| StudyError::Lock {
                    lock: index,
                    reason,
                })?;
            let strategy = lock.strategy(solver.subgame(), node, &dealt)?;
            solver.lock(node, &dealt, &strategy)?;
        }
        let report = solver.solve_until(&options.solve, stop);
        Ok(Some(TurnSolve {
            reference: Reference {
                kind: if start.locks.is_empty() {
                    ReferenceKind::LiveSolve
                } else {
                    ReferenceKind::LockedSolve
                },
                exploitability_share: Some(report.exploitability_share()),
                re_solve_accuracy_share: None,
                plays_on_share: None,
                origin: Origin::new(env!("CARGO_PKG_VERSION"), generated, job),
            },
            solver,
            report,
            played: report,
            re_solves: None,
            one_player: None,
            locks: start.locks.len(),
            board: [start.flop[0], start.flop[1], start.flop[2], start.turn],
            renaming: canonical.renaming,
            inverse: canonical.renaming.inverse(),
            renamings: canonical.renamings,
        }))
    }

    /// Solves the turn and the river as a safe re-solve, in the canonical
    /// order of the suits: one solve for the strategy of each player, in
    /// which the other player holds every hand of the range of the job and
    /// may end the hand for its stored value. See [`TurnSolve`]. Returns
    /// `None` if no deal comes to the turn.
    pub(crate) fn safe(
        start: &Start<'_>,
        fixed: &Fixed,
        tree: &BetTree,
        options: &LiveOptions,
        stop: impl FnMut(u64) -> bool,
        (generated, job): (&str, &str),
    ) -> Result<Option<TurnSolve>, StudyError> {
        // The hands and their values are renamed with the ranges, and
        // they decide between renamings that keep the board and the
        // ranges.
        let [held_first, held_second] = fixed.held.clone();
        let [values_first, values_second] = fixed.values.clone();
        let extras = [held_first, held_second, values_first, values_second];
        let canonical = CanonicalSpot::of_with(start.flop, start.turn, start.ranges, &extras, &[]);
        let game = |ranges: [&Weighted; 2]| match Subgame::new(
            &canonical.board,
            ranges[0],
            ranges[1],
            tree.clone(),
        ) {
            Ok(subgame) => Ok(Some(subgame)),
            Err(PostflopError::NoCompatibleHands) => Ok(None),
            Err(error) => Err(StudyError::from(error)),
        };
        // The game from the ranges, which holds the two strategies in the
        // end. A strategy is set decision by decision, and that needs a
        // game without the symmetry of suits.
        let Some(whole) = game([&canonical.ranges[0], &canonical.ranges[1]])? else {
            return Ok(None);
        };
        let whole = whole.with_isomorphism(false);
        let mut games = Vec::with_capacity(2);
        for player in Position::ALL {
            let other = player.opponent();
            let own = &canonical.ranges[player.index()];
            let held = &canonical.extras[other.index()];
            let values = &canonical.extras[2 + other.index()];
            let ranges = match player {
                Position::OutOfPosition => [own, held],
                Position::InPosition => [held, own],
            };
            let Some(subgame) = game(ranges)? else {
                return Ok(None);
            };
            games.push(subgame.with_fixed_values(other, values)?);
        }
        let (Some(second), Some(first)) = (games.pop(), games.pop()) else {
            return Ok(None);
        };
        // The three games are in memory at the same time.
        let needed = whole
            .memory_bytes()
            .saturating_add(first.memory_bytes())
            .saturating_add(second.memory_bytes());
        if needed > options.memory_limit {
            return Err(PostflopError::MemoryLimit {
                needed,
                limit: options.memory_limit,
            }
            .into());
        }
        let mut pair = [
            Solver::new(first, Discount::dcfr()),
            Solver::new(second, Discount::dcfr()),
        ];
        let reports = solve_in_turns(&mut pair, &options.solve, stop);
        let mut solver = Solver::new(whole, Discount::dcfr());
        put_together(&mut solver, &pair)?;
        // What the two strategies give against each other from the
        // ranges: the values and the best responses of the game that the
        // answers are read from. The call runs no iteration.
        let played = solver.solve_until(&options.solve.with_max_iterations(0), |_| false);
        // The less accurate of the two solves stands for the re-solve.
        let report = if reports[1].exploitability() > reports[0].exploitability() {
            reports[1]
        } else {
            reports[0]
        };
        Ok(Some(TurnSolve {
            reference: Reference {
                kind: ReferenceKind::SafeResolve,
                exploitability_share: Some(played.exploitability_share()),
                re_solve_accuracy_share: Some(report.exploitability_share()),
                plays_on_share: None,
                origin: Origin::new(env!("CARGO_PKG_VERSION"), generated, job),
            },
            solver,
            report,
            played,
            re_solves: Some(reports),
            one_player: None,
            locks: 0,
            board: [start.flop[0], start.flop[1], start.flop[2], start.turn],
            renaming: canonical.renaming,
            inverse: canonical.renaming.inverse(),
            renamings: canonical.renamings,
        }))
    }

    /// Solves the turn and the river as a safe re-solve of one player, in
    /// the canonical order of the suits: the solve that
    /// [`TurnSolve::safe`] makes for the strategy of this player, and no
    /// other. The other player holds every hand of the range of the job
    /// and may end the hand for its stored value. The range of the other
    /// player at the start of the turn is empty and is not used. See
    /// [`TurnSolve`]. Returns `None` if no deal comes to the turn.
    pub(crate) fn safe_of_one(
        start: &Start<'_>,
        fixed: &Fixed,
        player: Position,
        tree: BetTree,
        options: &LiveOptions,
        stop: impl FnMut(u64) -> bool,
        (generated, job): (&str, &str),
    ) -> Result<Option<TurnSolve>, StudyError> {
        let other = player.opponent();
        // Only what this solve uses is renamed and decides between
        // renamings: the range of the player, and the hands of the other
        // player with their weights and their values.
        let extras = [
            fixed.held[other.index()].clone(),
            fixed.values[other.index()].clone(),
        ];
        let canonical = CanonicalSpot::of_with(start.flop, start.turn, start.ranges, &extras, &[]);
        let own = &canonical.ranges[player.index()];
        let (held, values) = (&canonical.extras[0], &canonical.extras[1]);
        let ranges = match player {
            Position::OutOfPosition => [own, held],
            Position::InPosition => [held, own],
        };
        let subgame = match Subgame::new(&canonical.board, ranges[0], ranges[1], tree) {
            Ok(subgame) => subgame,
            Err(PostflopError::NoCompatibleHands) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let subgame = subgame.with_fixed_values(other, values)?;
        // One game is in memory, and the limit is for it.
        let solver = Solver::with_memory_limit(subgame, Discount::dcfr(), options.memory_limit)?;
        let mut solvers = [solver];
        let [report] = solve_in_turns(&mut solvers, &options.solve, stop);
        let [solver] = solvers;
        // How much of the range of the other player plays on in the game
        // of the re-solve: the hands that the values of an answer are
        // values against.
        let playing: f64 = solver
            .reach_at(0, &[], other)
            .unwrap_or_default()
            .iter()
            .sum();
        let held: f64 = solver.subgame().weights(other).iter().sum();
        let plays_on_share = if held > 0.0 {
            (playing / held).min(1.0)
        } else {
            0.0
        };
        Ok(Some(TurnSolve {
            reference: Reference {
                kind: ReferenceKind::SafeResolveOfOnePlayer,
                // The other player has no range, so there is no game from
                // the ranges that an exploitability could be of.
                exploitability_share: None,
                re_solve_accuracy_share: Some(report.exploitability_share()),
                plays_on_share: Some(plays_on_share),
                origin: Origin::new(env!("CARGO_PKG_VERSION"), generated, job),
            },
            solver,
            report,
            played: report,
            re_solves: None,
            one_player: Some(player),
            locks: 0,
            board: [start.flop[0], start.flop[1], start.flop[2], start.turn],
            renaming: canonical.renaming,
            inverse: canonical.renaming.inverse(),
            renamings: canonical.renamings,
        }))
    }

    /// Returns the kind of the solve: [`ReferenceKind::SafeResolve`] for a
    /// safe re-solve with the values of the pack,
    /// [`ReferenceKind::SafeResolveOfOnePlayer`] for a safe re-solve of
    /// the one player who takes the line of the flop,
    /// [`ReferenceKind::LiveSolve`] for a solve from the ranges, and
    /// [`ReferenceKind::LockedSolve`] for a solve with locks. Every
    /// evaluation and every range view of the solve states the same kind.
    #[must_use]
    pub const fn kind(&self) -> ReferenceKind {
        self.reference.kind
    }

    /// Returns the one player that the solve covers, for a safe re-solve
    /// of one player: [`ReferenceKind::SafeResolveOfOnePlayer`]. It is
    /// `None` for every other kind, which covers both players.
    ///
    /// The solve answers for the decisions of this player. A decision of
    /// the other player is [`NotCovered::UnreachedByOnePlayer`], and
    /// [`TurnSolve::hands`] is empty for the other player. See the section
    /// on a line that one player never takes of [`TurnSolve`].
    #[must_use]
    pub const fn covered_player(&self) -> Option<Position> {
        self.one_player
    }

    /// Returns how much of the range of the other player plays on in the
    /// game of a safe re-solve of one player, from 0 to 1. It is `None`
    /// for every other kind. The values of the answers are values against
    /// these hands. See [`Reference::plays_on_share`].
    #[must_use]
    pub const fn plays_on_share(&self) -> Option<f64> {
        self.reference.plays_on_share
    }

    /// Returns the reports of the two solves of a safe re-solve: first
    /// that of the solve for the strategy of the player out of position,
    /// then that for the player in position. It is `None` for a solve
    /// from the ranges, and for a safe re-solve of one player, which is
    /// one solve with the report of [`TurnSolve::report`].
    ///
    /// The values, the gains and the exploitability of each report are
    /// those of its game with the choice to end the hand, and not what the
    /// players win on the turn. See [`TurnSolve::report`] for what they
    /// are.
    #[must_use]
    pub const fn re_solves(&self) -> Option<&[SolveReport; 2]> {
        self.re_solves.as_ref()
    }

    /// Returns the expected result of each player in chips when both play
    /// the strategies of the result from the ranges at the start of the
    /// turn, the player out of position first. The values include the pot
    /// at the start of the turn, so without rake they sum to that pot.
    ///
    /// These are the values of the game that every evaluation and every
    /// range view is read from, for both kinds of live solve.
    ///
    /// A safe re-solve of one player has no game from the ranges. Its
    /// answers are read from the game of the re-solve, and these are the
    /// values of that game, as [`TurnSolve::report`] describes them: they
    /// do not sum to the pot, and they are not what the players win on
    /// the turn.
    #[must_use]
    pub const fn values(&self) -> [f64; 2] {
        self.played.values()
    }

    /// Returns what each player gains in chips with a best response on the
    /// turn and the river against the strategy of the other, from the
    /// ranges at the start of the turn. With locks the locked decisions
    /// stay as they are.
    ///
    /// For a safe re-solve of one player these are the gains in the game
    /// of the re-solve, in which the other player may end the hand. See
    /// [`TurnSolve::values`].
    #[must_use]
    pub const fn gains(&self) -> [f64; 2] {
        self.played.gains()
    }

    /// Returns the exploitability of the strategies of the result against
    /// each other in the game from the ranges at the start of the turn, as
    /// a share of the pot at that point: the mean of the two
    /// [`TurnSolve::gains`]. It is the number that the reference of every
    /// evaluation states: see [`Reference::exploitability_share`].
    ///
    /// For a solve from the ranges this is what the solve reached. A safe
    /// re-solve does not minimize it, and its number can be far above the
    /// target of the solve. See the section on a safe re-solve of
    /// [`TurnSolve`].
    ///
    /// A safe re-solve of one player has no game from the ranges. The
    /// number is then the accuracy of the re-solve in its own game, which
    /// [`TurnSolve::re_solve_accuracy_share`] returns too. The reference
    /// of an evaluation states it under that name only, and states no
    /// exploitability.
    #[must_use]
    pub fn exploitability_share(&self) -> f64 {
        self.played.exploitability_share()
    }

    /// Returns the accuracy of a safe re-solve as a share of the pot at
    /// the start of the turn: the larger exploitability of its two solves,
    /// each in its own game with the choice to end the hand. For a safe
    /// re-solve of one player it is the exploitability of its one solve
    /// in that game. It is `None` for a solve from the ranges. See
    /// [`Reference::re_solve_accuracy_share`].
    #[must_use]
    pub const fn re_solve_accuracy_share(&self) -> Option<f64> {
        self.reference.re_solve_accuracy_share
    }

    /// Returns the solver with the solved subgame: its board, its hands
    /// and its betting tree.
    ///
    /// The solver works in the renamed cards of the canonical order of
    /// the suits, not in the actual cards. See the section on the order of
    /// the suits of [`TurnSolve`]. Its board is the renamed flop in
    /// ascending order and then the renamed turn card, its hands are
    /// renamed hands, and a river card that it is asked for is a renamed
    /// card. Rename a card with [`TurnSolve::to_solved`] and a hand with
    /// [`TurnSolve::hand_to_solved`] before the solver gets it, and rename
    /// what the solver returns with [`TurnSolve::to_actual`] and
    /// [`TurnSolve::hand_to_actual`]. The betting tree has no cards and
    /// needs no renaming.
    ///
    /// The solver gives the numbers of the hand and the river card that it
    /// is asked for. If a renaming of the suits keeps the spot,
    /// [`TurnSolve::evaluate`] and [`TurnSolve::range_view`] read the
    /// numbers of a hand at a hand and a river card that are in the same
    /// situation. A solve without locks has the same numbers at both. A
    /// solve with locks solves them one by one, and their numbers can
    /// differ in the last bits.
    ///
    /// For a safe re-solve this is the game from the ranges with the two
    /// strategies of the re-solve put in. It has run no iteration. Its
    /// values, its gains and its exploitability are those of the two
    /// strategies against each other from the ranges at the start of the
    /// turn, which [`TurnSolve::values`], [`TurnSolve::gains`] and
    /// [`TurnSolve::exploitability_share`] return. The guarantee of a safe
    /// re-solve is about play after the stored strategy of the flop, and
    /// not about this exploitability.
    ///
    /// For a safe re-solve of one player this is the solver of the game
    /// of the re-solve, as it ended. Its subgame has the fixed values of
    /// the other player, who holds every hand of the range of the job
    /// there. The strategy of the covered player is the result. The
    /// strategy of the other player in that game is not a result, and
    /// neither are the hands with which that player plays on.
    #[must_use]
    pub const fn solver(&self) -> &Solver {
        &self.solver
    }

    /// Returns the actual cards of the board at the start of the solve:
    /// the flop as it was given, and then the turn card.
    #[must_use]
    pub const fn board(&self) -> [Card; 4] {
        self.board
    }

    /// Returns the card of the solver that stands for an actual card. The
    /// rank is kept.
    #[must_use]
    pub const fn to_solved(&self, card: Card) -> Card {
        self.renaming.apply(card)
    }

    /// Returns the actual card that a card of the solver stands for. The
    /// rank is kept.
    #[must_use]
    pub const fn to_actual(&self, card: Card) -> Card {
        self.inverse.apply(card)
    }

    /// Returns the hand of the solver that stands for an actual hand, with
    /// its higher card first, as the solver lists its hands.
    #[must_use]
    pub fn hand_to_solved(&self, hand: [Card; 2]) -> [Card; 2] {
        renamed_hand(self.renaming, hand)
    }

    /// Returns the actual hand that a hand of the solver stands for, with
    /// its higher card first.
    #[must_use]
    pub fn hand_to_actual(&self, hand: [Card; 2]) -> [Card; 2] {
        renamed_hand(self.inverse, hand)
    }

    /// Returns what the solve reached: the iterations, the exploitability
    /// and whether it met its target or was stopped.
    ///
    /// With locks the exploitability leaves the locked decisions as they
    /// are. The gain of the player who is not locked is what a best
    /// response still wins against the declared strategy.
    ///
    /// # A safe re-solve
    ///
    /// A safe re-solve is two solves. This is the report of the one with
    /// the larger exploitability. If it reached the target, both did.
    /// [`TurnSolve::re_solves`] returns both reports. A safe re-solve of
    /// one player is one solve, and this is its report.
    ///
    /// Every number of such a report is a number of the game that the
    /// solve was run in, in which one player may end the hand for a
    /// stored value before the turn is played:
    ///
    /// - The iterations, the target and whether the solve was stopped are
    ///   those of the run.
    /// - The exploitability is the accuracy of the re-solve in that game.
    ///   It is not the exploitability of the strategies of the result
    ///   against each other. That is [`TurnSolve::exploitability_share`].
    /// - The value of the player with the stored values counts the stored
    ///   value for every hand that ends the hand. The value of the other
    ///   player counts nothing against these hands. So the two values do
    ///   not sum to the pot. In a solve in which the first player ends
    ///   the hand with almost every hand, the value of the other player
    ///   is close to 0. They are not what the players win on the turn.
    ///   That is [`TurnSolve::values`].
    #[must_use]
    pub const fn report(&self) -> &SolveReport {
        &self.report
    }

    /// Returns the number of locks that the solve was given. It is 0 for
    /// [`Library::solve_turn`]. Two locks for the same decision count
    /// twice, and the later one decides.
    #[must_use]
    pub const fn locks(&self) -> usize {
        self.locks
    }

    /// Returns the weight of every hand of a player at the start of the
    /// turn: its weight in the range times how often the stored strategy
    /// takes the line of the flop with it.
    ///
    /// The hands are the actual cards, each with its higher card first.
    /// They are in the order of the hands of the solver. See the section
    /// on the order of the suits of [`TurnSolve`].
    ///
    /// A safe re-solve of one player has no hands of the other player:
    /// the stored strategy never takes the line of the flop with that
    /// player, so the result is empty.
    #[must_use]
    pub fn hands(&self, position: Position) -> Vec<([Card; 2], f64)> {
        // In the game of a safe re-solve of one player the other player
        // holds the hands of the job. They are not hands that the stored
        // strategy brings to the turn.
        if self.one_player.is_some_and(|covered| covered != position) {
            return Vec::new();
        }
        let subgame = self.solver.subgame();
        let reach = self.solver.reach_at(0, &[], position).unwrap_or_default();
        let hands = subgame.hands(position).iter();
        hands
            .map(|hand| self.hand_to_actual(*hand))
            .zip(reach)
            .collect()
    }

    /// Evaluates a decision of the turn or the river against the live
    /// solve.
    ///
    /// The result is that of [`Library::evaluate`] for a decision of the
    /// flop: every action with its frequency and its value for the hand,
    /// the best action and the loss of the selected one. The hand and the
    /// river card of the spot are the actual cards.
    ///
    /// A safe re-solve of one player answers for the decisions of the
    /// player that it covers. A decision of the other player is
    /// [`NotCovered::UnreachedByOnePlayer`], whatever the hand is. The
    /// values of its answers are those of the game of the re-solve: see
    /// the section on a line that one player never takes of
    /// [`TurnSolve`].
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] with `InvalidCards` if the hand or
    /// the river card is a card of the board or the two share a card.
    pub fn evaluate(&self, spot: &LaterSpot) -> Result<Evaluated, StudyError> {
        let invalid = || StudyError::Reader(ReaderError::InvalidCards);
        let mut seen: Vec<Card> = self.board.to_vec();
        for card in spot.hand.iter().chain(&spot.river) {
            if seen.contains(card) {
                return Err(invalid());
            }
            seen.push(*card);
        }
        let mut translations = Vec::new();
        // The solver has the renamed hand and the renamed river card.
        let (river, hand) = self.read_at(spot.hand, spot.river);
        let lines = (&spot.turn_line[..], river, &spot.river_line[..]);
        Ok(match self.locate(lines, spot.off_tree, &mut translations) {
            Ok((node, dealt, street_start)) => {
                self.decision((spot, hand), node, (&dealt, street_start), translations)
            }
            Err(reason) => Evaluated::NotCovered(reason),
        })
    }

    /// Returns the river card and the hand of the solver at which the
    /// numbers of an actual hand are read, for a decision on an actual
    /// river card or on the turn.
    ///
    /// If a renaming of the suits keeps the spot, several renamings lead
    /// from the actual cards to the cards of the solver, and each of them
    /// gives a river card and a hand that are in the same situation. The
    /// smallest of them is used, first by the river card and then by the
    /// hand. So hands that are in the same situation have the same
    /// numbers, also where the solver has solved them one by one.
    fn read_at(&self, hand: [Card; 2], river: Option<Card>) -> (Option<Card>, [Card; 2]) {
        let renamed = |renaming: &SuitPermutation| {
            (
                river.map(|card| renaming.apply(card)),
                renamed_hand(*renaming, hand),
            )
        };
        let places = self.renamings.iter().map(renamed);
        places.min().unwrap_or_else(|| renamed(&self.renaming))
    }

    /// Walks a line in the tree of the solve. See [`locate`]. The river
    /// card is that of the solver, and so is the one in the result. The
    /// third result is what each player had put in when the street of the
    /// decision began.
    fn locate(
        &self,
        lines: (&[Action], Option<Card>, &[Action]),
        off_tree: OffTree,
        translations: &mut Vec<Translation>,
    ) -> Result<(NodeId, Vec<Card>, u32), NotCovered> {
        locate(self.solver.subgame().tree(), lines, off_tree, translations)
    }

    /// Returns the view of the range of the player who acts at a decision
    /// of the turn or the river, as [`Library::range_view`] does for the
    /// flop.
    ///
    /// `turn_line` holds the actions since the start of the turn in the
    /// sizes of the tree. For a decision of the river, `river` holds the
    /// river card and the actions since the start of the river. A hand
    /// counts with its weight at the decision in the live solve, and its
    /// category is that on the board of the decision.
    ///
    /// A safe re-solve of one player has a view for the decisions of the
    /// player that it covers. A decision of the other player is
    /// [`NotCovered::UnreachedByOnePlayer`].
    ///
    /// The river card and the hands of the rows are the actual cards, each
    /// hand with its higher card first. The rows are in the order of the
    /// hands of the solver, and not in that of the actual cards. See the
    /// section on the order of the suits of [`TurnSolve`].
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] with `InvalidCards` if the river card
    /// is a card of the board.
    pub fn range_view(
        &self,
        turn_line: &[Action],
        river: Option<(Card, &[Action])>,
    ) -> Result<Viewed, StudyError> {
        let subgame = self.solver.subgame();
        // The actual board, for the categories of the actual hands.
        let mut board = self.board.to_vec();
        if let Some((card, _)) = river {
            if board.contains(&card) {
                return Err(StudyError::Reader(ReaderError::InvalidCards));
            }
            board.push(card);
        }
        // The renaming that gives the smallest river card of the solver,
        // and the renamings that give the same card. Without a river card
        // every renaming counts. See `read_at`.
        let river_card = river.map(|(card, _)| card);
        let of = |renaming: &SuitPermutation| river_card.map(|card| renaming.apply(card));
        let lead = self.renamings.iter().min_by_key(|renaming| of(renaming));
        let lead = lead.copied().unwrap_or(self.renaming);
        let alike: Vec<SuitPermutation> = self
            .renamings
            .iter()
            .copied()
            .filter(|renaming| of(renaming) == of(&lead))
            .collect();
        let back = lead.inverse();
        let lines = (
            turn_line,
            of(&lead),
            river.map_or(&[][..], |(_, line)| line),
        );
        let (node, dealt, _) = match self.locate(lines, OffTree::NotCovered, &mut Vec::new()) {
            Ok(found) => found,
            Err(reason) => return Ok(Viewed::NotCovered(reason)),
        };
        let Some(tree_node) = subgame.tree().node(node) else {
            return Ok(Viewed::NotCovered(NotCovered::Ended));
        };
        let NodeKind::Decision {
            player, actions, ..
        } = tree_node.kind()
        else {
            return Ok(Viewed::NotCovered(NotCovered::Ended));
        };
        // A safe re-solve of one player has no answer for the other.
        if self.one_player.is_some_and(|covered| covered != *player) {
            return Ok(Viewed::NotCovered(NotCovered::UnreachedByOnePlayer));
        }
        let (Some(strategy), Some(values), Some(reach)) = (
            self.solver.strategy_at(node, &dealt),
            self.solver.action_values_at(node, &dealt),
            self.solver.reach_at(node, &dealt, *player),
        ) else {
            return Ok(Viewed::NotCovered(NotCovered::Ended));
        };
        let mut rows = Vec::new();
        let held = subgame.hands(*player);
        for (index, &solved) in held.iter().enumerate() {
            let hand = renamed_hand(back, solved);
            // A hand with the river card cannot be held.
            let Some(category) = HandCategory::on_board(&board, hand) else {
                continue;
            };
            // The numbers are those of the smallest hand of the solver
            // that is in the same situation.
            let index = if alike.len() > 1 {
                let least = alike.iter().map(|renaming| renamed_hand(*renaming, hand));
                let least = least.min().unwrap_or(solved);
                held.iter().position(|held| *held == least).unwrap_or(index)
            } else {
                index
            };
            if let (Some(frequencies), Some(values), Some(weight)) =
                (strategy.hand(index), values.hand(index), reach.get(index))
            {
                rows.push(HandRow::new(hand, *weight, frequencies, values, category));
            }
        }
        Ok(Viewed::Covered(RangeView::assemble(
            self.reference.kind,
            (node, *player, tree_node.pot()),
            actions.clone(),
            rows,
        )))
    }

    /// Evaluates the decision at a node for the hand of a spot. `hand` is
    /// the hand of the solver at which the numbers are read, and `dealt`
    /// holds the river card of the solver, if one was dealt.
    fn decision(
        &self,
        (spot, hand): (&LaterSpot, [Card; 2]),
        node: NodeId,
        (dealt, street_start): (&[Card], u32),
        translations: Vec<Translation>,
    ) -> Evaluated {
        let subgame = self.solver.subgame();
        let Some(NodeKind::Decision {
            player, actions, ..
        }) = subgame.tree().node(node).map(reisko_tree::Node::kind)
        else {
            return Evaluated::NotCovered(NotCovered::Ended);
        };
        let player = *player;
        // A safe re-solve of one player has no answer for the other.
        if self.one_player.is_some_and(|covered| covered != player) {
            return Evaluated::NotCovered(NotCovered::UnreachedByOnePlayer);
        }
        // The solver lists the renamed hand, with its higher card first.
        let mut held = subgame.hands(player).iter();
        let Some(index) = held.position(|held| *held == hand) else {
            return Evaluated::NotCovered(NotCovered::Hand);
        };
        let strategy = self.solver.strategy_at(node, dealt);
        let values = self.solver.action_values_at(node, dealt);
        let (Some(frequencies), Some(values)) = (
            strategy.and_then(|strategy| strategy.hand(index)),
            values.and_then(|values| values.hand(index)),
        ) else {
            return Evaluated::NotCovered(NotCovered::Ended);
        };
        let tree_node = subgame.tree().node(node);
        let place = Place {
            node,
            player,
            pot: tree_node.map_or(0, reisko_tree::Node::pot),
            facing: tree_node.map_or(0, |tree_node| bet_to_match(tree_node, player, street_start)),
        };
        let asked = Asked {
            selected: spot.selected,
            off_tree: spot.off_tree,
            big_blind: spot.big_blind,
        };
        assemble(
            &place,
            results(actions, &frequencies, &values),
            &asked,
            translations,
            self.reference.clone(),
        )
    }
}

/// Walks the line of the turn, and that of the river if there is one, to
/// the decision that it leads to in the tree of a live solve. Returns the
/// node of the decision and the river card, if it was dealt on the way.
/// Sizes that were translated are added to `translations`.
fn locate(
    tree: &BetTree,
    (turn_line, river, river_line): (&[Action], Option<Card>, &[Action]),
    off_tree: OffTree,
    translations: &mut Vec<Translation>,
) -> Result<(NodeId, Vec<Card>, u32), NotCovered> {
    let mut node: NodeId = 0;
    let mut dealt: Vec<Card> = Vec::new();
    // What each player had put in when the street began.
    let mut street_start = 0;
    let steps = turn_line.iter().map(|action| (action, false));
    let steps = steps.chain(river_line.iter().map(|action| (action, true)));
    let mut place = 0;
    let mut pending = steps.peekable();
    loop {
        let tree_node = tree.node(node).ok_or(NotCovered::Ended)?;
        match tree_node.kind() {
            NodeKind::Chance { child } => {
                let river = river.ok_or(NotCovered::River)?;
                // The actions of the turn must be used up here.
                if dealt.is_empty() && pending.peek().is_some_and(|(_, on_river)| !on_river) {
                    return Err(NotCovered::Line(place));
                }
                dealt.push(river);
                street_start = tree_node.invested(Position::OutOfPosition);
                node = *child;
            }
            NodeKind::Decision {
                player,
                actions,
                children,
            } => {
                let Some((&played, on_river)) = pending.next() else {
                    // The decision that was asked for. A river card
                    // without a river is a line that stops too early.
                    if river.is_some() && dealt.is_empty() {
                        return Err(NotCovered::Line(place));
                    }
                    return Ok((node, dealt, street_start));
                };
                if on_river == dealt.is_empty() {
                    return Err(NotCovered::Line(place));
                }
                let chips = (
                    tree_node.pot(),
                    bet_to_match(tree_node, *player, street_start),
                );
                let (index, translated) =
                    resolve(actions, chips, played, off_tree).ok_or(NotCovered::Line(place))?;
                if translated {
                    translations.push(Translation {
                        place: Some(place),
                        played,
                        used: actions[index],
                    });
                }
                node = children[index];
                place += 1;
            }
            _ => return Err(NotCovered::Ended),
        }
    }
}

/// A decision on a line of the flop and the index of the action taken
/// there.
type Step<'a> = (&'a DecisionPoint, usize);

/// The result of [`Library::solve_turn`].
#[derive(Debug)]
pub enum TurnSolved {
    /// The turn was solved.
    Covered(Box<TurnSolve>),
    /// The pack does not cover the line of the flop.
    NotCovered(NotCovered),
}

impl TurnSolved {
    /// Returns the solve, or `None` if the line is not covered.
    #[must_use]
    pub fn covered(self) -> Option<TurnSolve> {
        match self {
            TurnSolved::Covered(solve) => Some(*solve),
            TurnSolved::NotCovered(_) => None,
        }
    }
}

impl Library {
    /// Returns the decisions on a line of the flop, each with the index of
    /// the action taken there, and the node that the line leads to.
    fn steps(&self, line: &[Action]) -> Result<(Vec<Step<'_>>, NodeId), NotCovered> {
        let mut point = self.at(0).ok_or(NotCovered::AfterTheFlop)?;
        let mut steps = Vec::with_capacity(line.len());
        for (place, played) in line.iter().enumerate() {
            let index = point
                .actions()
                .iter()
                .position(|action| action == played)
                .ok_or(NotCovered::Line(place))?;
            steps.push((point, index));
            let next = point.children()[index];
            if place + 1 == line.len() {
                return Ok((steps, next));
            }
            point = self.at(next).ok_or(NotCovered::Line(place + 1))?;
        }
        Ok((steps, 0))
    }

    /// Solves the turn and the river after a line of the flop, for the
    /// ranges that the stored strategy brings to the turn.
    ///
    /// If the pack holds the values of the hands at the start of the
    /// turn, the result is a safe re-solve. If not, or if the options ask
    /// for it with [`LiveOptions::with_ranges_only`], it is a solve from
    /// the ranges alone. [`TurnSolve::kind`] states which one it is. See
    /// [`TurnSolve`] for what each kind is and is not.
    ///
    /// If the stored strategy takes the line with one player and never
    /// with the other, a pack with the values gives a safe re-solve of
    /// the player who takes it: [`ReferenceKind::SafeResolveOfOnePlayer`].
    /// The result answers for that player only.
    /// [`TurnSolve::covered_player`] names the player. Without the values,
    /// or with [`LiveOptions::with_ranges_only`], such a line is
    /// [`NotCovered::Unreached`], and so is a line that neither player
    /// takes.
    ///
    /// `flop` and `turn` are the actual cards. The solve runs in a
    /// canonical order of the suits: the same spot with its suits renamed
    /// gives the same bits, and the result takes and returns the actual
    /// cards. See the section on the order of the suits of [`TurnSolve`].
    ///
    /// `line` holds the actions of the flop in the sizes of the tree, and
    /// must lead to the turn.
    ///
    /// `stop` is asked before every iteration, with the number of
    /// iterations that the solve has run, and ends the solve when it
    /// returns `true`. It is how a caller sets a time limit. A safe
    /// re-solve is two solves that run in turns, one check interval at a
    /// time. `stop` is then asked before every iteration of either, with
    /// the number of iterations of the one that is about to run: with the
    /// default interval of 10 it sees 0 to 9 for the first solve, 0 to 9
    /// for the second, 10 to 19 for the first, and so on. When it returns
    /// `true`, that solve ends. The other one is asked again when it is
    /// its turn. A safe re-solve of one player is one solve, and `stop`
    /// sees its iterations in order.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] if the four cards are not all
    /// different or the pack cannot be read, [`StudyError::Tree`] if the
    /// tree of the turn cannot be built, and [`StudyError::Live`] if the
    /// subgame cannot be set up or needs more memory than the limit.
    pub fn solve_turn(
        &self,
        flop: [Card; 3],
        line: &[Action],
        turn: Card,
        options: &LiveOptions,
        stop: impl FnMut(u64) -> bool,
    ) -> Result<TurnSolved, StudyError> {
        self.solve_turn_locked(flop, line, turn, &[], options, stop)
    }

    /// Solves the turn and the river like [`Library::solve_turn`], with
    /// decisions that are fixed to a declared strategy: node locking.
    ///
    /// Each [`Lock`] fixes one decision of the turn or the river. The
    /// solve leaves these decisions as they are and adapts everything
    /// else, for both players. The result shows how to play around the
    /// declared strategy, and what a hand is worth against it.
    /// Evaluations and range views of the result state
    /// [`ReferenceKind::LockedSolve`].
    ///
    /// A solve with locks is a solve from the ranges, also when the pack
    /// holds the values for a safe re-solve. The values say what a hand is
    /// worth against the stored solution, and a lock declares another
    /// strategy. See [`TurnSolve`].
    ///
    /// The river card and the hands of a lock are the actual cards. A
    /// solve with locks does not use the symmetry of suits, because a
    /// lock tells the suits apart. It needs more time and memory than
    /// the same solve without locks. It still runs in the canonical order
    /// of the suits, with the cards of the locks renamed too: a spot with
    /// its locks and the same spot with the suits of its cards and of its
    /// locks renamed give the same bits. Without locks this is
    /// [`Library::solve_turn`].
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Library::solve_turn`]. Returns
    /// [`StudyError::Lock`] if the line of a lock does not lead to a
    /// decision, [`StudyError::Reader`] with `InvalidCards` if the river
    /// card of a lock is a card of the board, and [`StudyError::Live`]
    /// with `InvalidStrategy` if a lock does not hold one frequency per
    /// action, or frequencies that are negative or do not sum to one.
    pub fn solve_turn_locked(
        &self,
        flop: [Card; 3],
        line: &[Action],
        turn: Card,
        locks: &[Lock],
        options: &LiveOptions,
        stop: impl FnMut(u64) -> bool,
    ) -> Result<TurnSolved, StudyError> {
        let board = [flop[0], flop[1], flop[2], turn];
        if (0..4).any(|first| (0..first).any(|second| board[first] == board[second])) {
            return Err(StudyError::Reader(ReaderError::InvalidCards));
        }
        let (steps, last) = match self.steps(line) {
            Ok(found) => found,
            Err(reason) => return Ok(TurnSolved::NotCovered(reason)),
        };
        // The line must end where the turn is dealt.
        let job_tree = self.job().tree();
        let Some(NodeKind::Chance { child }) = job_tree.node(last).map(reisko_tree::Node::kind)
        else {
            let reason = if self.at(last).is_some() {
                NotCovered::Line(line.len())
            } else {
                NotCovered::Ended
            };
            return Ok(TurnSolved::NotCovered(reason));
        };
        let Some(config) = job_tree.config_at(*child) else {
            return Ok(TurnSolved::NotCovered(NotCovered::Ended));
        };
        let ranges = match self.reaches(flop, turn, &steps)? {
            Ok(ranges) => ranges,
            Err(reason) => return Ok(TurnSolved::NotCovered(reason)),
        };
        // A safe re-solve needs the values of the pack. Locks and the
        // options can rule it out.
        let safe = locks.is_empty() && !options.ranges_only && self.job().turn_values();
        // A line that the stored strategy never takes with a player has no
        // ranges to solve from. With the values, the player who does take
        // the line is re-solved alone.
        let alone = match [ranges[0].is_empty(), ranges[1].is_empty()] {
            [false, false] => None,
            [false, true] if safe => Some(Position::OutOfPosition),
            [true, false] if safe => Some(Position::InPosition),
            _ => return Ok(TurnSolved::NotCovered(NotCovered::Unreached)),
        };
        let tree = BetTree::build(&config)?;
        let start = Start {
            flop,
            turn,
            ranges: &ranges,
            locks,
        };
        let info = self.reader().manifest().info();
        let source = (info.generated(), self.job().name());
        let fixed = if safe {
            match self.fixed(flop, last, turn)? {
                Ok(fixed) => Some(fixed),
                Err(reason) => return Ok(TurnSolved::NotCovered(reason)),
            }
        } else {
            None
        };
        let solve = match (&fixed, alone) {
            (Some(fixed), Some(player)) => {
                TurnSolve::safe_of_one(&start, fixed, player, tree, options, stop, source)?
            }
            (Some(fixed), None) => TurnSolve::safe(&start, fixed, &tree, options, stop, source)?,
            (None, _) => TurnSolve::from_ranges(&start, tree, options, stop, source)?,
        };
        // Without a solve, every hand of one player shares a card with
        // every hand of the other: no deal comes to the turn.
        Ok(match solve {
            Some(solve) => TurnSolved::Covered(Box::new(solve)),
            None => TurnSolved::NotCovered(NotCovered::Unreached),
        })
    }

    /// Returns what a safe re-solve of the turn needs besides the ranges,
    /// for a pack whose job states the values at the start of the turn.
    /// `node` is the node at which the turn card is dealt.
    ///
    /// The values are checked where they are read: each is finite and from
    /// 0 to the pot and both stacks of the job, with one step of their
    /// precision over that range as the tolerance. A hand can always
    /// check and fold from the start of the turn on, so its best response
    /// value is not below 0, and it cannot win more than all chips.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::MissingTurnValues`] if the pack does not hold
    /// the block, and [`StudyError::InvalidTurnValue`] if a value is not
    /// one that a hand can have.
    fn fixed(
        &self,
        flop: [Card; 3],
        node: NodeId,
        turn: Card,
    ) -> Result<Result<Fixed, NotCovered>, StudyError> {
        let config = self.job().tree().config();
        let limit = f64::from(config.starting_pot()) + 2.0 * f64::from(config.effective_stack());
        let tolerance = 2.0 * self.job().value_precision().value_error() * limit;
        let key_node = u32::try_from(node).unwrap_or(u32::MAX);
        let mut held = [Vec::new(), Vec::new()];
        let mut values = [Vec::new(), Vec::new()];
        for player in Position::ALL {
            // Every hand of the range that fits the board, with the weight
            // of the range. The stored strategy may never bring it here.
            let hands: Weighted = self
                .job()
                .range(player)
                .iter()
                .filter(|(hand, weight)| *weight > 0.0 && !hand.contains(&turn))
                .filter(|(hand, _)| HandPlace::locate(flop, *hand).is_ok())
                .collect();
            let cards: Vec<[Card; 2]> = hands.iter().map(|(hand, _)| *hand).collect();
            let found = match self.reader().turn_values_of(flop, key_node, turn, &cards)? {
                Lookup::Found(found) => found,
                // The job states the values, and the pack holds the flop.
                Lookup::NotCovered => return Err(StudyError::MissingTurnValues { node }),
                Lookup::Unsupported => return Ok(Err(NotCovered::Unsupported)),
            };
            for (hand, pair) in cards.iter().zip(&found) {
                let value = pair[player.index()];
                if !(value.is_finite() && value >= -tolerance && value <= limit + tolerance) {
                    return Err(StudyError::InvalidTurnValue { node, value, limit });
                }
                values[player.index()].push((*hand, value));
            }
            held[player.index()] = hands;
        }
        Ok(Ok(Fixed { held, values }))
    }

    /// Returns, for both players, the hands of the range that can be held
    /// on a flop and a turn card, each with its weight in the range times
    /// how often the stored strategy takes the actions of the player on a
    /// line of the flop. Hands that never take the line are left out, so
    /// the range of a player who never takes the line is empty.
    fn reaches(
        &self,
        flop: [Card; 3],
        turn: Card,
        steps: &[Step<'_>],
    ) -> Result<Result<[Weighted; 2], NotCovered>, StudyError> {
        let decode = |error| StudyError::Reader(ReaderError::Block(error));
        let mut ranges = [Vec::new(), Vec::new()];
        for (player, range) in [Position::OutOfPosition, Position::InPosition]
            .into_iter()
            .zip(&mut ranges)
        {
            let held: Vec<([Card; 2], f64, HandPlace)> = self
                .job()
                .range(player)
                .iter()
                .filter(|(hand, weight)| *weight > 0.0 && !hand.contains(&turn))
                .filter_map(|(hand, weight)| {
                    Some((hand, weight, HandPlace::locate(flop, hand).ok()?))
                })
                .collect();
            let Some((_, _, any)) = held.first() else {
                return Ok(Err(NotCovered::Unreached));
            };
            // The blocks of the decisions of this player on the line.
            let mut blocks = Vec::new();
            for &(point, index) in steps {
                if point.player() != player {
                    continue;
                }
                let node = u32::try_from(point.node()).unwrap_or(u32::MAX);
                let key = any.key(node, BlockKind::FREQUENCIES)?;
                match self.reader().block(&key)? {
                    Lookup::Found(bytes) => blocks.push((bytes, index, point)),
                    Lookup::NotCovered => return Ok(Err(NotCovered::Flop)),
                    Lookup::Unsupported => return Ok(Err(NotCovered::Unsupported)),
                }
            }
            for (hand, weight, place) in held {
                let mut reach = weight;
                for (bytes, index, point) in &blocks {
                    let block = FrequencyBlock::parse(bytes).map_err(decode)?;
                    let taken = block.hand(place.position()).map_err(decode)?;
                    let Some(frequency) = taken.get(*index) else {
                        return Err(StudyError::Shape {
                            node: point.node(),
                            expected: point.actions().len(),
                            found: taken.len(),
                        });
                    };
                    reach *= frequency;
                }
                if reach > 0.0 {
                    range.push((hand, reach));
                }
            }
        }
        Ok(Ok(ranges))
    }
}

#[cfg(test)]
mod tests {
    use reisko_cards::{Rank, Suit};
    use reisko_tree::{BetSizes, Street, TreeConfig};

    use super::*;

    use Action::{Bet, Call, Check};

    /// A tree of the turn and the river with a bet of half the pot on
    /// both streets.
    fn tree() -> BetTree {
        let config = TreeConfig::new(Street::Turn, 100, 400)
            .with_sizes(&BetSizes::new(&[0.5], &[]))
            .with_all_in(false)
            .with_max_raises(0);
        BetTree::build(&config).unwrap()
    }

    fn cards<const N: usize>(codes: &str) -> [Card; N] {
        Card::parse_list(codes).unwrap().try_into().unwrap()
    }

    /// Returns the suited hands of pairs of ranks and the pairs of ranks,
    /// with a weight for every hand. With `alike` every hand has the same
    /// weight. Without it every hand has its own, so that no renaming of
    /// the suits keeps the range.
    fn range(suited: &[(Rank, Rank)], pairs: &[Rank], alike: bool) -> Weighted {
        let mut hands = Weighted::new();
        let mut add = |hand: [Card; 2]| {
            let own = 1.0 / f64::from(u32::try_from(hands.len()).unwrap() + 2);
            hands.push((hand, if alike { 0.5 } else { own }));
        };
        for &(high, low) in suited {
            for suit in Suit::ALL {
                add([Card::new(high, suit), Card::new(low, suit)]);
            }
        }
        for &rank in pairs {
            for (index, first) in Suit::ALL.into_iter().enumerate() {
                for second in Suit::ALL.into_iter().skip(index + 1) {
                    add([Card::new(rank, first), Card::new(rank, second)]);
                }
            }
        }
        hands
    }

    fn ranges(alike: bool) -> [Weighted; 2] {
        use Rank::{Ace, Jack, Nine, Queen, Six, Ten};
        [
            range(&[(Ace, Queen), (Jack, Ten)], &[Nine], alike),
            range(&[(Ace, Jack), (Queen, Ten)], &[Six], alike),
        ]
    }

    /// Solves a spot with its suits renamed: the board, the hands of the
    /// ranges and the cards of the locks.
    fn solved(
        permutation: SuitPermutation,
        (flop, turn): ([Card; 3], Card),
        ranges: &[Weighted; 2],
        locks: &[Lock],
    ) -> TurnSolve {
        let moved = |range: &Weighted| -> Weighted {
            range
                .iter()
                .map(|(hand, weight)| (hand.map(|card| permutation.apply(card)), *weight))
                .collect()
        };
        let locks: Vec<Lock> = locks
            .iter()
            .map(|lock| {
                let listed: Vec<([Card; 2], Vec<f64>)> = lock
                    .hands()
                    .iter()
                    .map(|(hand, own)| (hand.map(|card| permutation.apply(card)), own.clone()))
                    .collect();
                let moved = Lock::exact(lock.turn_line(), &listed, lock.others());
                match lock.river() {
                    Some(river) => moved.on_river(permutation.apply(river), lock.river_line()),
                    None => moved,
                }
            })
            .collect();
        let start = Start {
            flop: flop.map(|card| permutation.apply(card)),
            turn: permutation.apply(turn),
            ranges: &[moved(&ranges[0]), moved(&ranges[1])],
            locks: &locks,
        };
        let options = LiveOptions::new()
            .with_solve_options(SolveOptions::new().with_target(0.0).with_max_iterations(20));
        TurnSolve::from_ranges(&start, tree(), &options, |_| false, ("", ""))
            .unwrap()
            .unwrap()
    }

    /// The weight of a hand at the start of the turn, and its evaluation
    /// at every decision of the tests with the bits of the frequency and
    /// of the value of every action. An evaluation is `None` for a hand
    /// with the river card of the decision.
    type Shown = (u64, Vec<(Option<Evaluated>, Vec<[u64; 2]>)>);

    /// A decision of the turn or the river: the line of the turn, and for
    /// a decision of the river the river card and the line of the river.
    type Decision = (&'static [Action], Option<(Card, &'static [Action])>);

    /// Returns the hands of both players at the start of the turn.
    fn hands(solve: &TurnSolve) -> Vec<(Position, [Card; 2])> {
        let both = [Position::OutOfPosition, Position::InPosition];
        let of = |position: Position| {
            let hands = solve.hands(position).into_iter();
            hands.map(move |(hand, _)| (position, hand))
        };
        both.into_iter().flat_map(of).collect()
    }

    /// Returns what a solve of a spot with its suits renamed gives for
    /// hands of the spot before the renaming: the report, and for every
    /// hand its weight and its evaluations at decisions of the turn and
    /// the river, with their bits.
    fn shown(
        solve: &TurnSolve,
        permutation: SuitPermutation,
        hands: &[(Position, [Card; 2])],
    ) -> (SolveReport, Vec<Shown>) {
        let mut decisions: Vec<Decision> = vec![(&[], None), (&[Check], None), (&[Bet(50)], None)];
        for river in cards::<3>("8s 8h 8c") {
            decisions.push((&[Check, Check], Some((river, &[Bet(50)]))));
            decisions.push((&[Bet(50), Call], Some((river, &[Check]))));
        }
        let of = |&(position, hand): &(Position, [Card; 2])| {
            let listed = renamed_hand(permutation, hand);
            let held = solve.hands(position);
            let weight = held.iter().find(|(held, _)| *held == listed).unwrap().1;
            let evaluated = |&(turn_line, river): &Decision| {
                let spot = LaterSpot::new(hand.map(|card| permutation.apply(card)));
                let spot = spot.after(turn_line);
                let spot = match river {
                    Some((card, line)) => spot.on_river(permutation.apply(card), line),
                    None => spot,
                };
                let evaluated = solve.evaluate(&spot).ok();
                let bits = match &evaluated {
                    Some(Evaluated::Covered(evaluation)) => evaluation
                        .actions()
                        .iter()
                        .map(|action| [action.frequency().to_bits(), action.value().to_bits()])
                        .collect(),
                    _ => Vec::new(),
                };
                (evaluated, bits)
            };
            (weight.to_bits(), decisions.iter().map(evaluated).collect())
        };
        (*solve.report(), hands.iter().map(of).collect())
    }

    /// Returns the number of evaluations that are covered.
    fn covered(shown: &[Shown]) -> usize {
        let all = shown.iter().flat_map(|(_, evaluated)| evaluated);
        all.filter(|(_, bits)| !bits.is_empty()).count()
    }

    /// The boards of the tests. Every suit is on the first one. A
    /// renaming of two suits keeps the second one, where the two are not
    /// on the board, and the third one, where they are the suits of the
    /// pair. Every renaming of three suits keeps the last one.
    fn boards() -> [([Card; 3], Card); 4] {
        ["Ks 7d 4c 2h", "Ks 7s 4c 2c", "5h 5d 3c 2s", "Kh 7h 4h 2h"].map(|codes| {
            let [first, second, third, turn] = cards::<4>(codes);
            ([first, second, third], turn)
        })
    }

    #[test]
    fn ranges_that_tell_the_suits_apart_give_the_same_bits_for_every_renaming() {
        // Every hand has a weight of its own, so the ranges decide between
        // the suits that a board does not tell apart. Two of the boards
        // are solved with locks that name hands and a river card.
        let ranges = ranges(false);
        let locks = [
            Lock::exact(
                &[Bet(50)],
                &[
                    (cards("Ah Jh"), vec![0.0, 1.0]),
                    (cards("6c 6d"), vec![0.5, 0.5]),
                ],
                &[0.3, 0.7],
            ),
            Lock::exact(
                &[Check, Check],
                &[(cards("6h 6c"), vec![1.0, 0.0])],
                &[0.25, 0.75],
            )
            .on_river(cards::<1>("8s")[0], &[Bet(50)]),
        ];
        let [all_suits, two_free, paired, one_suit] = boards();
        for (board, locks) in [
            (all_suits, &locks[..]),
            (two_free, &[][..]),
            (paired, &locks[..]),
            (one_suit, &[][..]),
        ] {
            let first = solved(SuitPermutation::IDENTITY, board, &ranges, locks);
            assert_eq!(first.renamings.len(), 1);
            let hands = hands(&first);
            let expected = shown(&first, SuitPermutation::IDENTITY, &hands);
            assert!(covered(&expected.1) >= 100);
            for permutation in SuitPermutation::ALL {
                let second = solved(permutation, board, &ranges, locks);
                // The solver has the same cards and weights.
                let (own, other) = (first.solver.subgame(), second.solver.subgame());
                assert_eq!(own.board(), other.board());
                for position in [Position::OutOfPosition, Position::InPosition] {
                    assert_eq!(own.hands(position), other.hands(position));
                    assert_eq!(own.weights(position), other.weights(position));
                }
                let found = shown(&second, permutation, &hands);
                assert!(found == expected, "{board:?} {permutation:?}");
            }
        }
    }

    #[test]
    fn ranges_that_treat_the_suits_alike_give_the_same_bits_for_a_renamed_spot() {
        // Every hand has the same weight, so a renaming that keeps the
        // board keeps the spot: two renamings give the canonical form of
        // the board with a pair, and six that of the board of one suit.
        // The lock of the second pass names no suit, and as many renamings
        // keep the spot. The lock of the third pass names a river card of
        // spades, which leaves two of the six. A solve with locks does not
        // use the symmetry of suits, and hands that are alike still have
        // the same numbers.
        let ranges = ranges(true);
        let locks = [
            Lock::spread(&[Bet(50)], &[0.3, 0.7]),
            Lock::spread(&[Check, Check], &[0.25, 0.75]).on_river(cards::<1>("8s")[0], &[Bet(50)]),
        ];
        let [.., paired, one_suit] = boards();
        for (locks, on) in [
            (&[][..], [(paired, 2), (one_suit, 6)]),
            (&locks[..1], [(paired, 2), (one_suit, 6)]),
            (&locks[..], [(paired, 2), (one_suit, 2)]),
        ] {
            for (board, alike) in on {
                let first = solved(SuitPermutation::IDENTITY, board, &ranges, locks);
                assert_eq!(first.renamings.len(), alike, "{board:?}");
                let hands = hands(&first);
                let expected = shown(&first, SuitPermutation::IDENTITY, &hands);
                assert!(covered(&expected.1) >= 100);
                // The tests of the crate solve every renaming of such
                // spots from a pack. Four renamings are solved here.
                for permutation in [1, 8, 15, 23].map(|index| SuitPermutation::ALL[index]) {
                    let second = solved(permutation, board, &ranges, locks);
                    assert_eq!(second.renamings.len(), alike);
                    let found = shown(&second, permutation, &hands);
                    assert!(found == expected, "{board:?} {permutation:?}");
                }
            }
        }
    }
}
