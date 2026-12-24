use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};
use reisko_cards::Card;
use reisko_study::{
    ActionResult, Evaluated, HandCategory, Library, NotCovered, Spot, StudyError, pseudo_harmonic,
};
use reisko_tree::Action;

use crate::profile::Profile;

/// A bet or a raise of the line that was mapped to a size of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mapped {
    place: usize,
    played: Action,
    used: Action,
}

impl Mapped {
    /// Returns the place of the action in the line, counted from 0.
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

    /// Returns the line in the actions of the tree, after the mapping of
    /// sizes.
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
    fn draw(&self, deal: u64, place: usize) -> f64 {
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
            let actions = point.actions();
            let chips = sized(played);
            // The action itself, or the same chips under another name: a
            // bet of all chips is the all-in.
            let same = actions.iter().position(|action| {
                *action == played || (chips.is_some() && sized(*action) == chips)
            });
            let used = match (same, chips) {
                (Some(index), _) => actions[index],
                (None, None) => return Err(NotCovered::Line(place)),
                (None, Some(chips)) => {
                    let sizes: Vec<(Action, u32)> = actions
                        .iter()
                        .filter_map(|action| Some((*action, sized(*action)?)))
                        .collect();
                    let amounts: Vec<u32> = sizes.iter().map(|(_, amount)| *amount).collect();
                    let mapping = pseudo_harmonic(point.pot(), &amounts, chips)
                        .ok_or(NotCovered::Line(place))?;
                    let smaller = self.draw(deal, place) < mapping.smaller_probability();
                    let index = if smaller {
                        mapping.smaller()
                    } else {
                        mapping.larger()
                    };
                    let used = sizes[index].0;
                    mapped.push(Mapped {
                        place,
                        played,
                        used,
                    });
                    used
                }
            };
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
        // The cards were checked by the evaluation, so the hand has a
        // category.
        let frequencies = HandCategory::on_flop(flop, hand).map_or_else(
            || reference.clone(),
            |category| self.profile.apply(&actions, &reference, &category),
        );
        // The action whose share of the frequencies holds the drawn number.
        let drawn = self.draw(deal, line.len());
        let mut passed = 0.0;
        let mut index = None;
        for (candidate, frequency) in frequencies.iter().enumerate() {
            if *frequency > 0.0 {
                index = Some(candidate);
                passed += frequency;
                if drawn < passed {
                    break;
                }
            }
        }
        // The frequencies sum to one, so an action is always found.
        Ok(Played::Chosen(Choice {
            index: index.unwrap_or(0),
            actions,
            frequencies,
            reference,
            line: followed,
            mapped,
        }))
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
