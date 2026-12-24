use reisko_cards::{Card, SuitPermutation};
use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, SolveOptions, SolveReport, Solver, Subgame};
use reisko_reader::{HandPlace, Lookup, ReaderError};
use reisko_store::{BlockKind, FrequencyBlock};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position};

use crate::canonical::{CanonicalSpot, Weighted, renamed_hand};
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
///
/// # The order of the suits
///
/// Suits have no strength, so a spot and the same spot with its suits
/// renamed are the same game. A solver adds its numbers in the order of
/// the cards, and a renaming changes that order. Two solves of the same
/// game would then differ in their last bits, and more with every
/// iteration. So the solve runs in a canonical order of the suits: the
/// flop, the turn card, the hands of both ranges and the cards of the
/// locks are renamed to one form, which is the same for every renaming of
/// the spot, and the solver gets that form. A spot and the same spot with
/// its suits renamed give the same bits: the same report, and the same
/// frequencies, values and weights for the hands that the renaming maps
/// to each other.
///
/// Among the 24 renamings of the suits, the canonical form is the one
/// with the smallest flop, as a set of cards in ascending order. Then the
/// turn card decides, then the range of the player out of position, then
/// the range of the player in position, and then the locks. The ranges
/// and the locks decide between suits that the board does not tell apart.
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
    reference: Reference,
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
                solver_version: env!("CARGO_PKG_VERSION").to_owned(),
                generated: generated.to_owned(),
                job: job.to_owned(),
            },
            solver,
            report,
            locks: start.locks.len(),
            board: [start.flop[0], start.flop[1], start.flop[2], start.turn],
            renaming: canonical.renaming,
            inverse: canonical.renaming.inverse(),
            renamings: canonical.renamings,
        }))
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
    #[must_use]
    pub fn hands(&self, position: Position) -> Vec<([Card; 2], f64)> {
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
            node,
            *player,
            tree_node.pot(),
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

    /// Solves the turn and the river after a line of the flop, from the
    /// ranges that the stored strategy brings to the turn. See
    /// [`TurnSolve`] for what the result is and is not.
    ///
    /// `flop` and `turn` are the actual cards. The solve runs in a
    /// canonical order of the suits: the same spot with its suits renamed
    /// gives the same bits, and the result takes and returns the actual
    /// cards. See the section on the order of the suits of [`TurnSolve`].
    ///
    /// `line` holds the actions of the flop in the sizes of the tree, and
    /// must lead to the turn. `stop` is called with the number of iterations before each check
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
        let tree = BetTree::build(&config)?;
        let start = Start {
            flop,
            turn,
            ranges: &ranges,
            locks,
        };
        let info = self.reader().manifest().info();
        let source = (info.generated(), self.job().name());
        // Without a solve, every hand of one player shares a card with
        // every hand of the other: no deal comes to the turn.
        Ok(
            match TurnSolve::from_ranges(&start, tree, options, stop, source)? {
                Some(solve) => TurnSolved::Covered(Box::new(solve)),
                None => TurnSolved::NotCovered(NotCovered::Unreached),
            },
        )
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
