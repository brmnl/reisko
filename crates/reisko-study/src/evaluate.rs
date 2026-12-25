use std::sync::Arc;

use reisko_cards::{Card, canonical_flop};
use reisko_reader::Lookup;
use reisko_tree::{Action, NodeId, Position};

use crate::library::{DecisionPoint, Library, StudyError};
use crate::translate::{can_be_played, same_chips, translate};

/// What to do with a bet or a raise of a size that the tree does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OffTree {
    /// The spot is not covered.
    #[default]
    NotCovered,
    /// The size becomes a size of the tree. A bet below the smallest size
    /// of the tree becomes the smallest one, and a bet above the largest
    /// size the largest one. A bet between two sizes becomes the one that
    /// the pseudo-harmonic mapping of Ganzfried and Sandholm (IJCAI 2013)
    /// gives the larger probability: with the sizes `a` and `b` as shares
    /// of the pot, the smaller one up to a bet of
    /// `(a + b + 2ab) / (a + b + 2)`.
    ///
    /// A raise is compared by the chips that the player has put in on the
    /// street after it. An all-in of the tree counts as its largest size.
    /// A size that cannot be played is not translated: a bet of no chips,
    /// a bet where there is a bet to face, and a raise to no more chips
    /// than the bet that it faces.
    /// The result of an evaluation lists every translation and is marked
    /// as approximate.
    Translate,
}

/// A decision to evaluate: a flop, the actions since the start of the
/// flop, the hand of the player to act, and optionally the action that the
/// player selected.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    flop: [Card; 3],
    hand: [Card; 2],
    line: Vec<Action>,
    selected: Option<Action>,
    off_tree: OffTree,
    big_blind: Option<f64>,
}

impl Spot {
    /// Creates a spot at the start of a flop, with the actual cards of the
    /// flop and of the hand.
    #[must_use]
    pub const fn new(flop: [Card; 3], hand: [Card; 2]) -> Spot {
        Spot {
            flop,
            hand,
            line: Vec::new(),
            selected: None,
            off_tree: OffTree::NotCovered,
            big_blind: None,
        }
    }

    /// Sets the actions since the start of the flop, in the order in which
    /// they were taken.
    #[must_use]
    pub fn after(mut self, line: &[Action]) -> Spot {
        self.line = line.to_vec();
        self
    }

    /// Sets the action that the player selected. Its loss is part of the
    /// result.
    #[must_use]
    pub const fn selecting(mut self, action: Action) -> Spot {
        self.selected = Some(action);
        self
    }

    /// Sets what happens with a bet or a raise of a size that the tree does
    /// not have. The default is [`OffTree::NotCovered`].
    #[must_use]
    pub const fn with_off_tree(mut self, off_tree: OffTree) -> Spot {
        self.off_tree = off_tree;
        self
    }

    /// Sets the size of a big blind in the chips of the pack, so that a
    /// loss is also stated in big blinds.
    #[must_use]
    pub const fn with_big_blind(mut self, chips: f64) -> Spot {
        self.big_blind = Some(chips);
        self
    }

    /// Returns the flop.
    #[must_use]
    pub const fn flop(&self) -> [Card; 3] {
        self.flop
    }

    /// Returns the hand of the player to act.
    #[must_use]
    pub const fn hand(&self) -> [Card; 2] {
        self.hand
    }

    /// Returns the actions since the start of the flop.
    #[must_use]
    pub fn line(&self) -> &[Action] {
        &self.line
    }

    /// Returns the selected action, if any.
    #[must_use]
    pub const fn selected(&self) -> Option<Action> {
        self.selected
    }

    /// Returns what happens with a size that the tree does not have.
    #[must_use]
    pub const fn off_tree(&self) -> OffTree {
        self.off_tree
    }

    /// Returns the size of a big blind in chips, if it was set.
    #[must_use]
    pub const fn big_blind(&self) -> Option<f64> {
        self.big_blind
    }
}

/// Why a spot is not covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NotCovered {
    /// The pack does not hold the flop.
    Flop,
    /// The action at this place of the line, counted from 0, is not an
    /// action of the tree there.
    Line(usize),
    /// The line leaves the flop: the decision is on the turn or the river,
    /// or the hand is over. A pack holds the decisions of the flop.
    AfterTheFlop,
    /// The player to act does not hold the hand in the range of the
    /// situation.
    Hand,
    /// The selected action is not an action of the tree at the decision.
    Selected,
    /// The pack holds the decision in an encoding that this version does
    /// not read.
    Unsupported,
    /// A live solve: no hand of a player comes to the end of the line of
    /// the flop, so there are no ranges to solve from. A pack with the
    /// values at the start of the turn needs the hands of one player
    /// only: see [`ReferenceKind::SafeResolveOfOnePlayer`].
    Unreached,
    /// A safe re-solve of one player: the decision is one of the other
    /// player, whom the stored strategy never brings to the turn on the
    /// line of the flop. The pack holds no range of that player there, so
    /// the solve has no answer for a hand of that player. See
    /// [`ReferenceKind::SafeResolveOfOnePlayer`].
    UnreachedByOnePlayer,
    /// A live solve: the line ends the hand, or goes on where the solved
    /// streets have no decision.
    Ended,
    /// A live solve: the decision is on the river and the spot has no
    /// river card.
    River,
}

/// A bet or a raise that was replaced by a size of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Translation {
    pub(crate) place: Option<usize>,
    pub(crate) played: Action,
    pub(crate) used: Action,
}

impl Translation {
    /// Returns the place of the action in the line, counted from 0, or
    /// `None` for the selected action.
    #[must_use]
    pub const fn place(&self) -> Option<usize> {
        self.place
    }

    /// Returns the action as it was played.
    #[must_use]
    pub const fn played(&self) -> Action {
        self.played
    }

    /// Returns the action of the tree that stands for it.
    #[must_use]
    pub const fn used(&self) -> Action {
        self.used
    }
}

/// An action of a decision with what the stored strategy says about it for
/// a hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionResult {
    action: Action,
    frequency: f64,
    value: f64,
}

impl ActionResult {
    /// Returns the action.
    #[must_use]
    pub const fn action(&self) -> Action {
        self.action
    }

    /// Returns how often the stored strategy takes the action with the
    /// hand, from 0 to 1.
    #[must_use]
    pub const fn frequency(&self) -> f64 {
        self.frequency
    }

    /// Returns the value of the action for the hand in chips: the expected
    /// result of the player who takes the action and follows the stored
    /// strategy afterward, against the stored strategy of the other
    /// player. It is counted from the start of the flop and includes the
    /// pot at that point.
    #[must_use]
    pub const fn value(&self) -> f64 {
        self.value
    }
}

/// What a selected action loses against the best action.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loss {
    chips: f64,
    big_blinds: Option<f64>,
    pot_share: f64,
}

impl Loss {
    /// Returns the loss in chips: the value of the best action less the
    /// value of the selected one. It is never negative.
    #[must_use]
    pub const fn chips(&self) -> f64 {
        self.chips
    }

    /// Returns the loss in big blinds, if the spot states the size of a
    /// big blind.
    #[must_use]
    pub const fn big_blinds(&self) -> Option<f64> {
        self.big_blinds
    }

    /// Returns the loss as a share of the pot at the decision.
    #[must_use]
    pub const fn pot_share(&self) -> f64 {
        self.pot_share
    }
}

/// The selected action of a spot and its loss.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selected {
    index: usize,
    loss: Loss,
}

impl Selected {
    /// Returns the index of the action of the tree that stands for the
    /// selected action, in [`Evaluation::actions`].
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Returns what the action loses against the best action.
    #[must_use]
    pub const fn loss(&self) -> Loss {
        self.loss
    }
}

/// The kind of strategy that an evaluation compares with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReferenceKind {
    /// A solution of the solver that is stored in a pack.
    Stored,
    /// A solve of the turn and the river that was made on request, from
    /// the ranges that a stored strategy brings to the turn. It is not a
    /// safe re-solve: the ranges are taken as given, without the values
    /// that the stored solution had for them. Nothing bounds how much the
    /// strategy can be exploited after the stored strategy of the flop.
    LiveSolve,
    /// A safe re-solve of the turn and the river that was made on
    /// request, with the values that the pack holds for the hands at the
    /// start of the turn. Played after the stored strategy of the flop,
    /// the strategy of each player cannot be exploited more than the
    /// stored solution, up to a slack: on a turn that is reached, twice
    /// the accuracy of the re-solve, which is at most twice its target
    /// times the pot of the turn, and the error of the stored numbers.
    /// See [`TurnSolve`](crate::TurnSolve).
    SafeResolve,
    /// A safe re-solve of the turn and the river for one player alone, on
    /// a line of the flop that the stored strategy takes with this player
    /// and never with the other. It was made on request, from the range
    /// of this player and the values that the pack holds for the hands of
    /// the other player at the start of the turn.
    ///
    /// The strategy of this player has the guarantee of
    /// [`ReferenceKind::SafeResolve`], with the same slack: played after
    /// the stored strategy of the flop, it cannot be exploited more than
    /// the stored solution, also by a player who takes the line with
    /// hands that the stored strategy never takes it with.
    ///
    /// The solve answers for the decisions of this player only. The pack
    /// holds no range of the other player on the line, so a decision of
    /// the other player is [`NotCovered::UnreachedByOnePlayer`]. The
    /// value of an action is that in the game of the re-solve: against
    /// the hands with which the other player plays on there instead of
    /// taking the stored value. It is not a value against a range of the
    /// stored solution, which has none on this line.
    /// [`Reference::plays_on_share`] states how much of the range of the
    /// other player these hands are. See [`TurnSolve`](crate::TurnSolve).
    SafeResolveOfOnePlayer,
    /// A live solve in which one or more decisions were fixed to a
    /// declared strategy. The frequencies and the values are those of
    /// play around that strategy, not of an equilibrium, and the
    /// exploitability leaves the fixed decisions as they are.
    LockedSolve,
}

/// The strategy that an evaluation compares with, and how accurate it is.
///
/// The settings of the solve are the job of the pack, which
/// [`Library::job`] returns.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub(crate) kind: ReferenceKind,
    pub(crate) exploitability_share: Option<f64>,
    pub(crate) re_solve_accuracy_share: Option<f64>,
    pub(crate) plays_on_share: Option<f64>,
    /// The texts of the reference. Every evaluation of a pack or of a live
    /// solve shares them, so an evaluation stays small.
    pub(crate) origin: Arc<Origin>,
}

/// Where a reference comes from: the version of the solver, the date of
/// the pack and the name of its job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) solver_version: String,
    pub(crate) generated: String,
    pub(crate) job: String,
}

impl Origin {
    /// Puts the texts of a reference together.
    pub(crate) fn new(solver_version: &str, generated: &str, job: &str) -> Arc<Origin> {
        Arc::new(Origin {
            solver_version: solver_version.to_owned(),
            generated: generated.to_owned(),
            job: job.to_owned(),
        })
    }
}

impl Reference {
    /// Returns the kind of the reference.
    #[must_use]
    pub const fn kind(&self) -> ReferenceKind {
        self.kind
    }

    /// Returns the exploitability of the strategy that the evaluation
    /// compares with, in the game that its frequencies and values are of,
    /// as a share of the pot at the start of that game.
    ///
    /// For a stored solution this is the game of the flop, and the number
    /// is `None` if the manifest of the pack does not state it. For a live
    /// solve of both players it is the game from the ranges at the start
    /// of the turn: half of what the two players gain together, each with
    /// a best response on the turn and the river against the strategy of
    /// the other.
    ///
    /// It is `None` for a safe re-solve of one player. The other player
    /// has no range on the line, so there is no game from the ranges. The
    /// one number of such a solve is its accuracy:
    /// [`Reference::re_solve_accuracy_share`].
    ///
    /// A solve from the ranges minimizes this number. A safe re-solve does
    /// not: its two strategies are solved one by one, each against a
    /// player who may end the hand for a stored value, and they need not
    /// be best responses to each other. So the number of a safe re-solve
    /// can be far above the target of the solve, and actions that a hand
    /// mixes can differ in value. The number says nothing about play
    /// after the stored strategy of the flop, which is what a safe
    /// re-solve bounds. See [`Reference::re_solve_accuracy_share`].
    #[must_use]
    pub const fn exploitability_share(&self) -> Option<f64> {
        self.exploitability_share
    }

    /// Returns the accuracy of a safe re-solve, as a share of the pot at
    /// the start of the turn, and `None` for every other kind of
    /// reference.
    ///
    /// A safe re-solve is two solves, one for the strategy of each
    /// player, each in its own game: the other player holds every hand of
    /// the range of the job and may end the hand for its stored value.
    /// The accuracy is the larger exploitability of the two, each in its
    /// own game. A safe re-solve of one player is one solve, and the
    /// accuracy is its exploitability in its game. It is what the target
    /// of the solve is compared with, and twice this number, times the
    /// pot of the turn, is what the re-solve can lose to the stored
    /// solution on a turn that is reached. It is not the exploitability
    /// of the two strategies against each other: see
    /// [`Reference::exploitability_share`].
    #[must_use]
    pub const fn re_solve_accuracy_share(&self) -> Option<f64> {
        self.re_solve_accuracy_share
    }

    /// Returns how much of the range of the other player plays on in the
    /// game of a safe re-solve of one player, from 0 to 1, and `None` for
    /// every other kind of reference.
    ///
    /// In that game the other player holds every hand of the range of the
    /// job and chooses for each hand between its stored value and playing
    /// the turn. The number is the weight of the hands that play, each
    /// counted with how often it plays, as a share of the weight of all
    /// hands that the other player can hold on the board.
    ///
    /// The values of an evaluation of this kind are values against these
    /// hands. The smaller the share, the fewer hands the values rest on.
    /// A share close to 0 says that hardly any hand of the other player
    /// gains by taking the line against the re-solved strategy. A solve
    /// starts with every hand playing on half the time, so a larger share
    /// after few iterations says that the solve has not settled which
    /// hands play on. In both cases the values and the loss of a selected
    /// action say little. The frequencies are the result in every case.
    #[must_use]
    pub const fn plays_on_share(&self) -> Option<f64> {
        self.plays_on_share
    }

    /// Returns the version of the solver that wrote the pack, or that
    /// made the live solve.
    #[must_use]
    pub fn solver_version(&self) -> &str {
        &self.origin.solver_version
    }

    /// Returns the date on which the pack was generated.
    #[must_use]
    pub fn generated(&self) -> &str {
        &self.origin.generated
    }

    /// Returns the name of the job of the pack.
    #[must_use]
    pub fn job(&self) -> &str {
        &self.origin.job
    }
}

/// The evaluation of a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    node: NodeId,
    player: Position,
    pot: u32,
    actions: Vec<ActionResult>,
    best: usize,
    selected: Option<Selected>,
    translations: Vec<Translation>,
    reference: Reference,
}

impl Evaluation {
    /// Returns the number of the decision node in the betting tree.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// Returns the player who acts.
    #[must_use]
    pub const fn player(&self) -> Position {
        self.player
    }

    /// Returns the chips in the pot at the decision.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns every action of the tree at the decision, with its
    /// frequency and its value for the hand.
    #[must_use]
    pub fn actions(&self) -> &[ActionResult] {
        &self.actions
    }

    /// Returns the index of the action with the highest value. If several
    /// actions have the highest value, it is the first of them.
    #[must_use]
    pub const fn best(&self) -> usize {
        self.best
    }

    /// Returns the value of the hand at the decision in chips: the values
    /// of the actions weighted with their frequencies.
    #[must_use]
    pub fn value(&self) -> f64 {
        self.actions
            .iter()
            .map(|action| action.frequency * action.value)
            .sum()
    }

    /// Returns the selected action and its loss, if the spot selects an
    /// action.
    #[must_use]
    pub const fn selected(&self) -> Option<Selected> {
        self.selected
    }

    /// Returns the bets and raises of the spot that were replaced by sizes
    /// of the tree.
    #[must_use]
    pub fn translations(&self) -> &[Translation] {
        &self.translations
    }

    /// Returns `true` if a size was translated. The numbers then belong to
    /// a spot that is close to the one asked for, not to that spot.
    #[must_use]
    pub fn is_approximate(&self) -> bool {
        !self.translations.is_empty()
    }

    /// Returns the strategy that the evaluation compares with, and its
    /// accuracy.
    #[must_use]
    pub const fn reference(&self) -> &Reference {
        &self.reference
    }
}

/// The result of [`Library::evaluate`].
#[derive(Debug, Clone, PartialEq)]
pub enum Evaluated {
    /// The pack covers the spot.
    Covered(Evaluation),
    /// The pack does not cover the spot.
    NotCovered(NotCovered),
}

impl Evaluated {
    /// Returns the evaluation, or `None` if the spot is not covered.
    #[must_use]
    pub fn covered(self) -> Option<Evaluation> {
        match self {
            Evaluated::Covered(evaluation) => Some(evaluation),
            Evaluated::NotCovered(_) => None,
        }
    }
}

/// Returns the chips of a bet, a raise or an all-in, or `None` for the
/// other actions.
const fn sized(action: Action) -> Option<u32> {
    match action {
        Action::Bet(chips) | Action::Raise(chips) | Action::AllIn(chips) => Some(chips),
        Action::Fold | Action::Check | Action::Call => None,
    }
}

/// Returns the index of the action with the highest value, and the first
/// of them if several actions have it.
fn best(actions: &[ActionResult]) -> usize {
    let mut best = 0;
    for (index, action) in actions.iter().enumerate() {
        if action.value > actions[best].value {
            best = index;
        }
    }
    best
}

/// Returns the index of the action of a decision that stands for a played
/// action, and whether it was translated. Returns `None` if no action of
/// the tree stands for it.
pub(crate) fn resolve(
    actions: &[Action],
    (pot, facing): (u32, u32),
    played: Action,
    off_tree: OffTree,
) -> Option<(usize, bool)> {
    if let Some(index) = actions.iter().position(|action| *action == played) {
        return Some((index, false));
    }
    // An action that cannot be taken here stands for nothing: a bet of no
    // chips, a bet into a bet, or a raise that is not more than a call.
    let chips = sized(played).filter(|_| can_be_played(played, facing))?;
    // The same chips under another name: a bet of all chips is the all-in.
    if let Some(index) = actions
        .iter()
        .position(|action| same_chips(played, *action))
    {
        return Some((index, false));
    }
    if off_tree == OffTree::NotCovered {
        return None;
    }
    // The sizes of the tree are in rising order.
    let sizes: Vec<(usize, u32)> = actions
        .iter()
        .enumerate()
        .filter_map(|(index, action)| Some((index, sized(*action)?)))
        .collect();
    let chips_of: Vec<u32> = sizes.iter().map(|(_, chips)| *chips).collect();
    let used = translate(pot, &chips_of, chips)?;
    Some((sizes[used].0, true))
}

impl Library {
    /// Returns the decision that the line of a spot leads to, and adds the
    /// sizes that were translated on the way to `translations`.
    fn locate(
        &self,
        spot: &Spot,
        translations: &mut Vec<Translation>,
    ) -> Result<&DecisionPoint, NotCovered> {
        let mut point = self.at(0).ok_or(NotCovered::AfterTheFlop)?;
        for (place, &played) in spot.line.iter().enumerate() {
            let (index, translated) = resolve(
                point.actions(),
                (point.pot(), point.facing()),
                played,
                spot.off_tree,
            )
            .ok_or(NotCovered::Line(place))?;
            if translated {
                translations.push(Translation {
                    place: Some(place),
                    played,
                    used: point.actions()[index],
                });
            }
            point = self
                .at(point.children()[index])
                .ok_or(NotCovered::AfterTheFlop)?;
        }
        Ok(point)
    }

    /// Reads what the pack holds for the hand of a spot at a decision.
    fn stored(
        &self,
        spot: &Spot,
        point: &DecisionPoint,
    ) -> Result<Result<Vec<ActionResult>, NotCovered>, StudyError> {
        if self.job().range(point.player()).weight(spot.hand) <= 0.0 {
            // A hand that holds a card of the flop is an error and not a
            // hand outside the range.
            reisko_reader::HandPlace::locate(spot.flop, spot.hand)?;
            return Ok(Err(NotCovered::Hand));
        }
        let node = u32::try_from(point.node()).unwrap_or(u32::MAX);
        let frequencies = self.reader().frequencies(spot.flop, node, spot.hand)?;
        let values = self.reader().values(spot.flop, node, spot.hand)?;
        let (frequencies, values) = match (frequencies, values) {
            (Lookup::Found(frequencies), Lookup::Found(values)) => (frequencies, values),
            (Lookup::Unsupported, _) | (_, Lookup::Unsupported) => {
                return Ok(Err(NotCovered::Unsupported));
            }
            _ => return Ok(Err(NotCovered::Flop)),
        };
        let expected = point.actions().len();
        for found in [frequencies.len(), values.len()] {
            if found != expected {
                return Err(StudyError::Shape {
                    node: point.node(),
                    expected,
                    found,
                });
            }
        }
        Ok(Ok(point
            .actions()
            .iter()
            .zip(frequencies.iter().zip(&values))
            .map(|(&action, (&frequency, &value))| ActionResult {
                action,
                frequency,
                value,
            })
            .collect()))
    }

    /// Evaluates a decision against the stored strategy.
    ///
    /// The result lists every action of the tree at the decision with its
    /// frequency and its value for the hand, names the best action, and
    /// states what the selected action loses against it. See
    /// [`Evaluated::NotCovered`] and [`NotCovered`] for the spots that a
    /// pack does not cover.
    ///
    /// The numbers are those that the solver wrote, within the precision
    /// of the pack: a frequency within `Precision::frequency_error` and a
    /// value within `Precision::value_error` times the range of the values
    /// of its block. Both are defined in `reisko-store`.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Reader`] if the cards of the spot are not all
    /// different or the pack cannot be read, and [`StudyError::Shape`] if
    /// the pack does not fit its own settings.
    pub fn evaluate(&self, spot: &Spot) -> Result<Evaluated, StudyError> {
        let mut translations = Vec::new();
        let point = match self.locate(spot, &mut translations) {
            Ok(point) => point,
            Err(reason) => return Ok(Evaluated::NotCovered(reason)),
        };
        let actions = match self.stored(spot, point)? {
            Ok(actions) => actions,
            Err(reason) => return Ok(Evaluated::NotCovered(reason)),
        };
        let info = self.reader().manifest().info();
        let (canonical, _) = canonical_flop(spot.flop);
        let reference = Reference {
            kind: ReferenceKind::Stored,
            re_solve_accuracy_share: None,
            plays_on_share: None,
            exploitability_share: info.exploitability(canonical.map(Card::id)),
            origin: Origin::new(info.solver_version(), info.generated(), self.job().name()),
        };
        let place = Place {
            node: point.node(),
            player: point.player(),
            pot: point.pot(),
            facing: point.facing(),
        };
        let asked = Asked {
            selected: spot.selected,
            off_tree: spot.off_tree,
            big_blind: spot.big_blind,
        };
        Ok(assemble(&place, actions, &asked, translations, reference))
    }
}

/// Where a decision is.
pub(crate) struct Place {
    pub(crate) node: NodeId,
    pub(crate) player: Position,
    pub(crate) pot: u32,
    /// The bet to match: the chips of the other player on the street, or
    /// 0 if there is no bet.
    pub(crate) facing: u32,
}

/// What a spot asks about the decision.
pub(crate) struct Asked {
    pub(crate) selected: Option<Action>,
    pub(crate) off_tree: OffTree,
    pub(crate) big_blind: Option<f64>,
}

/// Returns the action results of a decision from its actions and the
/// numbers of a hand.
pub(crate) fn results(
    actions: &[Action],
    frequencies: &[f64],
    values: &[f64],
) -> Vec<ActionResult> {
    actions
        .iter()
        .zip(frequencies.iter().zip(values))
        .map(|(&action, (&frequency, &value))| ActionResult {
            action,
            frequency,
            value,
        })
        .collect()
}

/// Puts an evaluation together: the best action, and the selected action
/// with its loss.
pub(crate) fn assemble(
    place: &Place,
    actions: Vec<ActionResult>,
    asked: &Asked,
    mut translations: Vec<Translation>,
    reference: Reference,
) -> Evaluated {
    let best = best(&actions);
    let selected = match asked.selected {
        None => None,
        Some(played) => {
            let tree: Vec<Action> = actions.iter().map(|result| result.action).collect();
            let Some((index, translated)) =
                resolve(&tree, (place.pot, place.facing), played, asked.off_tree)
            else {
                return Evaluated::NotCovered(NotCovered::Selected);
            };
            if translated {
                translations.push(Translation {
                    place: None,
                    played,
                    used: tree[index],
                });
            }
            let chips = (actions[best].value - actions[index].value).max(0.0);
            let big_blind = asked.big_blind.filter(|size| *size > 0.0);
            Some(Selected {
                index,
                loss: Loss {
                    chips,
                    big_blinds: big_blind.map(|size| chips / size),
                    pot_share: chips / f64::from(place.pot.max(1)),
                },
            })
        }
    };
    Evaluated::Covered(Evaluation {
        node: place.node,
        player: place.player,
        pot: place.pot,
        actions,
        best,
        selected,
        translations,
        reference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_action_is_the_first_with_the_highest_value() {
        let actions = |values: &[f64]| -> Vec<ActionResult> {
            values
                .iter()
                .map(|&value| ActionResult {
                    action: Action::Check,
                    frequency: 0.0,
                    value,
                })
                .collect()
        };
        assert_eq!(best(&actions(&[1.0, 3.0, 2.0])), 1);
        assert_eq!(best(&actions(&[-5.0, -7.0])), 0);
        // Equal values: the first one.
        assert_eq!(best(&actions(&[0.0, 0.0, 0.0])), 0);
        assert_eq!(best(&actions(&[1.0, 4.0, 4.0, 2.0])), 1);
    }
}
