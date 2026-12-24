use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, SolveOptions, SolveReport, Solver, Subgame};
use reisko_reader::{HandPlace, Lookup, ReaderError};
use reisko_store::{BlockKind, FrequencyBlock};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position};

use crate::category::HandCategory;
use crate::evaluate::{
    Asked, Evaluated, NotCovered, OffTree, Place, Reference, ReferenceKind, Translation, assemble,
    resolve, results,
};
use crate::library::{DecisionPoint, Library, StudyError};
use crate::lock::Lock;
use crate::range_view::{HandRow, RangeView, Viewed};
use crate::translate::bet_to_match;

/// The limits of a live solve.
///
/// The defaults are the default settings of the postflop solver and a
/// memory limit of 1 GiB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveOptions {
    solve: SolveOptions,
    memory_limit: u64,
}

impl LiveOptions {
    /// Creates the default limits.
    #[must_use]
    pub const fn new() -> LiveOptions {
        LiveOptions {
            solve: SolveOptions::new(),
            memory_limit: 1 << 30,
        }
    }

    /// Sets the target, the iteration limit and the check interval of the
    /// solve.
    #[must_use]
    pub const fn with_solve_options(mut self, solve: SolveOptions) -> LiveOptions {
        self.solve = solve;
        self
    }

    /// Sets the memory limit of the solve in bytes.
    #[must_use]
    pub const fn with_memory_limit(mut self, memory_limit: u64) -> LiveOptions {
        self.memory_limit = memory_limit;
        self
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
/// hand from there with the betting tree of the job.
///
/// This is a solve from ranges. It is not a safe re-solve: a safe one
/// also needs the values that the stored solution had for the hands of one
/// player at the turn, and a pack does not hold them. The strategy of the
/// live solve is a best reply to the ranges as they are, and it can
/// differ from what the full solution would play on the turn. Every
/// evaluation states [`ReferenceKind::LiveSolve`] and the exploitability
/// that the live solve reached within its own game.
///
/// Values are in chips, counted from the start of the turn and including
/// the pot at that point.
#[derive(Debug)]
pub struct TurnSolve {
    solver: Solver,
    report: SolveReport,
    reference: Reference,
    locks: usize,
}

impl TurnSolve {
    /// Returns the solver with the solved subgame: its board, its hands
    /// and its betting tree.
    #[must_use]
    pub const fn solver(&self) -> &Solver {
        &self.solver
    }

    /// Returns what the solve reached: the iterations, the exploitability
    /// and whether it met its target or was stopped.
    ///
    /// With locks the exploitability leaves the locked decisions as they
    /// are. The gain of the player who is not locked is what a best
    /// response still wins against the declared strategy.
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
    #[must_use]
    pub fn hands(&self, position: Position) -> Vec<([Card; 2], f64)> {
        let subgame = self.solver.subgame();
        let reach = self.solver.reach_at(0, &[], position).unwrap_or_default();
        subgame.hands(position).iter().copied().zip(reach).collect()
    }

    /// Evaluates a decision of the turn or the river against the live
    /// solve.
    ///
    /// The result is that of [`Library::evaluate`] for a decision of the
    /// flop: every action with its frequency and its value for the hand,
    /// the best action and the loss of the selected one.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] with `InvalidCards` if the hand or
    /// the river card is a card of the board or the two share a card.
    pub fn evaluate(&self, spot: &LaterSpot) -> Result<Evaluated, StudyError> {
        let subgame = self.solver.subgame();
        let invalid = || StudyError::Reader(ReaderError::InvalidCards);
        let mut seen: Vec<Card> = subgame.board().to_vec();
        for card in spot.hand.iter().chain(&spot.river) {
            if seen.contains(card) {
                return Err(invalid());
            }
            seen.push(*card);
        }
        let mut translations = Vec::new();
        let lines = (&spot.turn_line[..], spot.river, &spot.river_line[..]);
        Ok(match self.locate(lines, spot.off_tree, &mut translations) {
            Ok((node, dealt, street_start)) => {
                self.decision(spot, node, (&dealt, street_start), translations)
            }
            Err(reason) => Evaluated::NotCovered(reason),
        })
    }

    /// Walks a line in the tree of the solve. See [`locate`]. The third
    /// result is what each player had put in when the street of the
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
        let mut board = subgame.board().to_vec();
        if let Some((card, _)) = river {
            if board.contains(&card) {
                return Err(StudyError::Reader(ReaderError::InvalidCards));
            }
            board.push(card);
        }
        let lines = (
            turn_line,
            river.map(|(card, _)| card),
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
        let (Some(strategy), Some(values), Some(reach)) = (
            self.solver.strategy_at(node, &dealt),
            self.solver.action_values_at(node, &dealt),
            self.solver.reach_at(node, &dealt, *player),
        ) else {
            return Ok(Viewed::NotCovered(NotCovered::Ended));
        };
        let mut rows = Vec::new();
        for (index, (&hand, weight)) in subgame.hands(*player).iter().zip(reach).enumerate() {
            // A hand with the river card cannot be held.
            let Some(category) = HandCategory::on_board(&board, hand) else {
                continue;
            };
            if let (Some(frequencies), Some(values)) = (strategy.hand(index), values.hand(index)) {
                rows.push(HandRow::new(hand, weight, frequencies, values, category));
            }
        }
        Ok(Viewed::Covered(RangeView::assemble(
            node,
            *player,
            tree_node.pot(),
            actions.clone(),
            rows,
        )))
    }

    /// Evaluates the decision at a node for the hand of a spot.
    fn decision(
        &self,
        spot: &LaterSpot,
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
        let same = |hand: &[Card; 2]| {
            (hand[0] == spot.hand[0] && hand[1] == spot.hand[1])
                || (hand[0] == spot.hand[1] && hand[1] == spot.hand[0])
        };
        let Some(index) = subgame.hands(player).iter().position(same) else {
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

/// The hands of a player with their weights.
type Weighted = Vec<([Card; 2], f64)>;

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

    /// Solves the turn and the river after a line of the flop, from the
    /// ranges that the stored strategy brings to the turn. See
    /// [`TurnSolve`] for what the result is and is not.
    ///
    /// `flop` and `turn` are the actual cards. `line` holds the actions of
    /// the flop in the sizes of the tree, and must lead to the turn.
    /// `stop` is called with the number of iterations before each check
    /// of the exploitability, and ends the solve when it returns `true`.
    /// It is how a caller sets a time limit.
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
    /// A solve with locks does not use the symmetry of suits, because a
    /// lock is for the actual cards. It needs more time and memory than
    /// the same solve without locks. Without locks this is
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
        let tree = BetTree::build(&config)?;
        let subgame = match Subgame::new(&board, &ranges[0], &ranges[1], tree) {
            Ok(subgame) => subgame,
            // Every hand of one player shares a card with every hand of the
            // other: no deal comes to the turn.
            Err(PostflopError::NoCompatibleHands) => {
                return Ok(TurnSolved::NotCovered(NotCovered::Unreached));
            }
            Err(error) => return Err(error.into()),
        };
        // A lock is for the actual cards, so a solve with locks does not
        // use the symmetry of suits.
        let subgame = subgame.with_isomorphism(locks.is_empty());
        let mut solver =
            Solver::with_memory_limit(subgame, Discount::dcfr(), options.memory_limit)?;
        for (index, lock) in locks.iter().enumerate() {
            if lock.river().is_some_and(|river| board.contains(&river)) {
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
        let info = self.reader().manifest().info();
        Ok(TurnSolved::Covered(Box::new(TurnSolve {
            reference: Reference {
                kind: if locks.is_empty() {
                    ReferenceKind::LiveSolve
                } else {
                    ReferenceKind::LockedSolve
                },
                exploitability_share: Some(report.exploitability_share()),
                solver_version: env!("CARGO_PKG_VERSION").to_owned(),
                generated: info.generated().to_owned(),
                job: self.job().name().to_owned(),
            },
            solver,
            report,
            locks: locks.len(),
        })))
    }

    /// Returns, for both players, the hands of the range that can be held
    /// on a flop and a turn card, each with its weight in the range times
    /// how often the stored strategy takes the actions of the player on a
    /// line of the flop. Hands that never take the line are left out.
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
            if range.is_empty() {
                return Ok(Err(NotCovered::Unreached));
            }
        }
        Ok(Ok(ranges))
    }
}
