use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};
use reisko_cards::Card;
use reisko_preflop::{Decision, PreflopAction};
use reisko_ranges::HandClass;
use reisko_study::{
    ActionResult, Evaluated, HandCategory, LaterSpot, Library, NotCovered, ReferenceKind, Spot,
    StudyError, TurnSolve, bet_to_match, can_be_played, pseudo_harmonic, same_chips,
};
use reisko_tree::{Action, NodeKind};
use reisko_values::class_index;

use crate::profile::Profile;

/// A bet or a raise of the line that was mapped to a size of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mapped {
    place: usize,
    played: Action,
    used: Action,
}

impl Mapped {
    /// Returns the place of the action in the line, counted from 0. On the
    /// turn and the river the count starts at the first action of the
    /// turn.
    #[must_use]
    pub const fn place(&self) -> usize {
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

/// The action that a player chose, and what it was drawn from.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    index: usize,
    actions: Vec<Action>,
    frequencies: Vec<f64>,
    reference: Vec<f64>,
    reference_kind: ReferenceKind,
    line: Vec<Action>,
    mapped: Vec<Mapped>,
}

impl Choice {
    /// Returns the chosen action. It is an action of the tree.
    #[must_use]
    pub fn action(&self) -> Action {
        self.actions[self.index]
    }

    /// Returns the index of the chosen action in [`Choice::actions`].
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Returns the actions of the tree at the decision.
    #[must_use]
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// Returns the frequencies that the action was drawn from: those of
    /// the reference for the hand after the profile.
    #[must_use]
    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Returns the frequencies of the reference for the hand.
    #[must_use]
    pub fn reference(&self) -> &[f64] {
        &self.reference
    }

    /// Returns the kind of the reference: the stored solution for a
    /// decision of the flop, and for a decision of the turn or the river
    /// the kind of the live solve, which is a safe re-solve, a safe
    /// re-solve of one player or a solve from the ranges. A safe re-solve
    /// of one player has no choice for the other player. See
    /// `reisko_study::TurnSolve`.
    #[must_use]
    pub const fn reference_kind(&self) -> ReferenceKind {
        self.reference_kind
    }

    /// Returns the line in the actions of the tree, after the mapping of
    /// sizes: the actions of the flop, or those of the turn followed by
    /// those of the river.
    #[must_use]
    pub fn line(&self) -> &[Action] {
        &self.line
    }

    /// Returns the bets and raises of the line that were mapped to sizes
    /// of the tree. If there are any, the choice belongs to a spot that is
    /// close to the one played, not to that spot.
    #[must_use]
    pub fn mapped(&self) -> &[Mapped] {
        &self.mapped
    }
}

/// The action that a player chose before the flop, and what it was drawn
/// from.
#[derive(Debug, Clone, PartialEq)]
pub struct PreflopChoice {
    index: usize,
    actions: Vec<PreflopAction>,
    frequencies: Vec<f64>,
    reference: Vec<f64>,
}

impl PreflopChoice {
    /// Returns the chosen action.
    #[must_use]
    pub fn action(&self) -> PreflopAction {
        self.actions[self.index]
    }

    /// Returns the index of the chosen action in
    /// [`PreflopChoice::actions`].
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Returns the actions of the decision.
    #[must_use]
    pub fn actions(&self) -> &[PreflopAction] {
        &self.actions
    }

    /// Returns the frequencies that the action was drawn from: those of
    /// the reference for the hand class after the profile.
    #[must_use]
    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Returns the frequencies of the reference for the hand class.
    #[must_use]
    pub fn reference(&self) -> &[f64] {
        &self.reference
    }
}

/// The result of [`Player::act`].
#[derive(Debug, Clone, PartialEq)]
pub enum Played {
    /// The player chose an action.
    Chosen(Choice),
    /// The pack does not cover the spot.
    NotCovered(NotCovered),
}

impl Played {
    /// Returns the choice, or `None` if the spot is not covered.
    #[must_use]
    pub fn chosen(self) -> Option<Choice> {
        match self {
            Played::Chosen(choice) => Some(choice),
            Played::NotCovered(_) => None,
        }
    }
}

/// A player that follows a stored strategy.
///
/// See the [crate documentation](crate) for the randomness, the mapping of
/// sizes and what is covered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    seed: u64,
    profile: Profile,
}

impl Player {
    /// Creates a player with a seed that plays the reference strategy.
    #[must_use]
    pub const fn new(seed: u64) -> Player {
        Player {
            seed,
            profile: Profile::reference(),
        }
    }

    /// Sets the style of the player.
    #[must_use]
    pub const fn with_profile(mut self, profile: Profile) -> Player {
        self.profile = profile;
        self
    }

    /// Returns the seed.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns the style of the player.
    #[must_use]
    pub const fn profile(&self) -> Profile {
        self.profile
    }

    /// Returns a number from 0 to 1 that belongs to a deal and a place in
    /// its line, for this seed.
    pub(crate) fn draw(&self, deal: u64, place: usize) -> f64 {
        // The three numbers are mixed into one seed with the finalizer of
        // SplitMix64, so that neighboring deals and places are unrelated.
        let mix = |value: u64| {
            let mut mixed = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            mixed ^ (mixed >> 31)
        };
        let place = u64::try_from(place).unwrap_or(u64::MAX);
        let seed = mix(self.seed ^ mix(deal ^ mix(place)));
        ChaCha8Rng::seed_from_u64(seed).random::<f64>()
    }

    /// Returns the line in the actions of the tree. A size that the tree
    /// does not have is mapped at random to one of the sizes around it.
    fn follow(
        &self,
        library: &Library,
        line: &[Action],
        deal: u64,
    ) -> Result<(Vec<Action>, Vec<Mapped>), NotCovered> {
        let mut followed = Vec::with_capacity(line.len());
        let mut mapped = Vec::new();
        for (place, &played) in line.iter().enumerate() {
            let point = library
                .decision(&followed)
                .ok_or(NotCovered::AfterTheFlop)?;
            let drawn = self.draw(deal, place);
            let (used, was_mapped) = Player::stand_in(
                point.actions(),
                (point.pot(), point.facing()),
                played,
                drawn,
            )
            .ok_or(NotCovered::Line(place))?;
            if was_mapped {
                mapped.push(Mapped {
                    place,
                    played,
                    used,
                });
            }
            followed.push(used);
        }
        Ok((followed, mapped))
    }

    /// Chooses an action for the seat that is to act.
    ///
    /// `flop` and `hand` are the actual cards, and `line` holds the actions
    /// since the start of the flop as they were played. `deal` is the
    /// number of the hand that is being played: every deal has its own
    /// randomness, and within a deal every place of the line has its own.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Library::evaluate`].
    pub fn act(
        &self,
        library: &Library,
        flop: [Card; 3],
        hand: [Card; 2],
        line: &[Action],
        deal: u64,
    ) -> Result<Played, StudyError> {
        let (followed, mapped) = match self.follow(library, line, deal) {
            Ok(found) => found,
            Err(reason) => return Ok(Played::NotCovered(reason)),
        };
        let spot = Spot::new(flop, hand).after(&followed);
        let evaluation = match library.evaluate(&spot)? {
            Evaluated::Covered(evaluation) => evaluation,
            Evaluated::NotCovered(reason) => return Ok(Played::NotCovered(reason)),
        };
        // The cards were checked by the evaluation, so the hand has a
        // category.
        let category = HandCategory::on_flop(flop, hand);
        Ok(Played::Chosen(self.choose(
            &evaluation,
            category.as_ref(),
            self.draw(deal, line.len()),
            followed,
            mapped,
        )))
    }

    /// Draws an action from the frequencies of an evaluation after the
    /// profile. `drawn` is a number from 0 to 1.
    fn choose(
        &self,
        evaluation: &reisko_study::Evaluation,
        category: Option<&HandCategory>,
        drawn: f64,
        line: Vec<Action>,
        mapped: Vec<Mapped>,
    ) -> Choice {
        let actions: Vec<Action> = evaluation
            .actions()
            .iter()
            .map(ActionResult::action)
            .collect();
        let reference: Vec<f64> = evaluation
            .actions()
            .iter()
            .map(ActionResult::frequency)
            .collect();
        let frequencies = category.map_or_else(
            || reference.clone(),
            |category| self.profile.apply(&actions, &reference, category),
        );
        Choice {
            index: pick(&frequencies, drawn),
            actions,
            frequencies,
            reference,
            reference_kind: evaluation.reference().kind(),
            line,
            mapped,
        }
    }

    /// Chooses an action before the flop, from a decision of a solved
    /// preflop tree.
    ///
    /// `decision` is the decision of the seat in the solution of a preflop
    /// solver, `node` the number of its node in the tree, and `hand` the
    /// cards of the seat. The action is drawn with the frequencies of the
    /// hand class of the hand after the profile. `deal` is the number of
    /// the hand that is being played, as in [`Player::act`]. The same
    /// player, node, hand class and deal give the same action.
    ///
    /// Returns `None` if the two cards of the hand are the same card.
    #[must_use]
    pub fn act_preflop(
        &self,
        decision: &Decision,
        node: usize,
        hand: [Card; 2],
        deal: u64,
    ) -> Option<PreflopChoice> {
        if hand[0] == hand[1] {
            return None;
        }
        let class = class_index(HandClass::of(hand));
        let actions = decision.actions().to_vec();
        let reference: Vec<f64> = (0..actions.len())
            .filter_map(|action| decision.frequencies(action))
            .map(|frequencies| frequencies[class])
            .collect();
        let frequencies = self.profile.apply_preflop(&actions, &reference);
        // The places before the flop come after those of the flop, the
        // turn and the river.
        let drawn = self.draw(deal, node.wrapping_add(1 << 17));
        Some(PreflopChoice {
            index: pick(&frequencies, drawn),
            actions,
            frequencies,
            reference,
        })
    }

    /// Returns the action of the tree that stands for a played action at a
    /// decision, or `None` if no action of the tree does. A size that the
    /// tree does not have is mapped at random to one of the sizes around
    /// it, with the given number from 0 to 1.
    fn stand_in(
        actions: &[Action],
        (pot, facing): (u32, u32),
        played: Action,
        drawn: f64,
    ) -> Option<(Action, bool)> {
        if let Some(index) = actions.iter().position(|action| *action == played) {
            return Some((actions[index], false));
        }
        // An action that cannot be taken here stands for nothing.
        let chips = sized(played).filter(|_| can_be_played(played, facing))?;
        // The same chips under another name: a bet of all chips is the
        // all-in.
        if let Some(index) = actions
            .iter()
            .position(|action| same_chips(played, *action))
        {
            return Some((actions[index], false));
        }
        let sizes: Vec<(Action, u32)> = actions
            .iter()
            .filter_map(|action| Some((*action, sized(*action)?)))
            .collect();
        let amounts: Vec<u32> = sizes.iter().map(|(_, amount)| *amount).collect();
        let mapping = pseudo_harmonic(pot, &amounts, chips)?;
        let index = if drawn < mapping.smaller_probability() {
            mapping.smaller()
        } else {
            mapping.larger()
        };
        Some((sizes[index].0, true))
    }

    /// Chooses an action for the seat that is to act on the turn or the
    /// river, from a live solve of the turn.
    ///
    /// `hand` holds the actual cards and `turn_line` the actions since the
    /// start of the turn as they were played. For a decision of the river,
    /// `river` holds the river card and the actions since the start of the
    /// river. `deal` is the number of the hand that is being played, as in
    /// [`Player::act`].
    ///
    /// Sizes outside the tree are mapped as on the flop. The profile looks
    /// at what the hand has made on the board of the decision.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`TurnSolve::evaluate`].
    pub fn act_later(
        &self,
        solve: &TurnSolve,
        hand: [Card; 2],
        turn_line: &[Action],
        river: Option<(Card, &[Action])>,
        deal: u64,
    ) -> Result<Played, StudyError> {
        // The betting tree has no cards, so it is the same for the actual
        // cards and for the renamed cards of the solver.
        let tree = solve.solver().subgame().tree();
        // The places of the turn and the river come after every place of a
        // flop, so that their draws differ from those of the flop.
        let first = 1 << 16;
        let river_line = river.map_or(&[][..], |(_, line)| line);
        let mut followed = [Vec::new(), Vec::new()];
        let mut mapped = Vec::new();
        let mut node = Some(0);
        let mut street_start = 0;
        for (place, (&played, street)) in turn_line
            .iter()
            .map(|action| (action, 0))
            .chain(river_line.iter().map(|action| (action, 1)))
            .enumerate()
        {
            // The river starts behind the node at which its card is dealt.
            // Both players have put in the same chips there.
            if let Some(dealing) = node.and_then(|id| tree.node(id))
                && let NodeKind::Chance { child } = dealing.kind()
                && street == 1
            {
                street_start = dealing.invested(reisko_tree::Position::OutOfPosition);
                node = Some(*child);
            }
            let decision = node
                .and_then(|id| tree.node(id))
                .and_then(|found| match found.kind() {
                    NodeKind::Decision {
                        player,
                        actions,
                        children,
                    } => {
                        let facing = bet_to_match(found, *player, street_start);
                        Some(((found.pot(), facing), actions, children))
                    }
                    _ => None,
                });
            // An action where the tree has no decision, or an action that
            // nothing stands for, is passed on as it is. The evaluation
            // below then says why the spot is not covered.
            let stand_in = decision.and_then(|(chips, actions, children)| {
                let drawn = self.draw(deal, place.wrapping_add(first));
                let (used, was_mapped) = Player::stand_in(actions, chips, played, drawn)?;
                let index = actions.iter().position(|action| *action == used)?;
                Some((used, was_mapped, children[index]))
            });
            if let Some((used, was_mapped, next)) = stand_in {
                if was_mapped {
                    mapped.push(Mapped {
                        place,
                        played,
                        used,
                    });
                }
                followed[street].push(used);
                node = Some(next);
            } else {
                followed[street].push(played);
                node = None;
            }
        }
        let [turn_actions, river_actions] = followed;
        let mut spot = LaterSpot::new(hand).after(&turn_actions);
        // The actual board, for the category of the actual hand. The
        // solver of a live solve has the board with its suits renamed.
        let mut board = solve.board().to_vec();
        if let Some((card, _)) = river {
            spot = spot.on_river(card, &river_actions);
            board.push(card);
        }
        let evaluation = match solve.evaluate(&spot)? {
            Evaluated::Covered(evaluation) => evaluation,
            Evaluated::NotCovered(reason) => return Ok(Played::NotCovered(reason)),
        };
        let category = HandCategory::on_board(&board, hand);
        let place_after = turn_line.len().wrapping_add(river_line.len());
        let drawn = self.draw(deal, place_after.wrapping_add(first));
        let line = turn_actions.into_iter().chain(river_actions).collect();
        Ok(Played::Chosen(self.choose(
            &evaluation,
            category.as_ref(),
            drawn,
            line,
            mapped,
        )))
    }
}

/// Returns the index of the action whose share of the frequencies holds a
/// number from 0 to 1. The frequencies sum to one, so an action with a
/// positive frequency is always found.
fn pick(frequencies: &[f64], drawn: f64) -> usize {
    let mut passed = 0.0;
    let mut index = 0;
    for (candidate, frequency) in frequencies.iter().enumerate() {
        if *frequency > 0.0 {
            index = candidate;
            passed += frequency;
            if drawn < passed {
                break;
            }
        }
    }
    index
}

/// Returns the chips of a bet, a raise or an all-in, or `None` for the
/// other actions.
const fn sized(action: Action) -> Option<u32> {
    match action {
        Action::Bet(chips) | Action::Raise(chips) | Action::AllIn(chips) => Some(chips),
        Action::Fold | Action::Check | Action::Call => None,
    }
}
