use reisko_cards::Card;
use reisko_eval::{EquityOptions, WeightedHand, equity};
use reisko_study::HandCategory;
use reisko_tree::Action;

use crate::player::Player;

/// The number of deals that are sampled for the strength of a hand.
const SAMPLES: u32 = 2_000;

/// The share of the pot that a bet or a raise of the rules adds.
const SIZE: f64 = 2.0 / 3.0;

/// How much the showdown share of a hand counts when it faces a bet. A
/// player who bets holds better than a random hand.
const FACING_A_BET: f64 = 0.75;

/// How often a hand that has made nothing and is weak bets as a bluff.
const BLUFFS: f64 = 0.15;

/// A reason why the rules cannot choose an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[non_exhaustive]
pub enum RuleError {
    /// The board does not have three, four or five cards.
    #[error("the board has {0} cards, not 3 to 5")]
    Board(usize),
    /// The cards of the board and the hand are not all different.
    #[error("the board and the hand are not different cards")]
    InvalidCards,
    /// The number of players in the hand is not from 2 to 9.
    #[error("{0} players are in the hand, not 2 to 9")]
    Players(usize),
    /// The pot is empty.
    #[error("the pot is empty")]
    EmptyPot,
    /// The chips to call are more than the pot, which holds the bet that
    /// is to call.
    #[error("the chips to call are more than the pot")]
    CallAbovePot,
}

/// An action that the rules choose.
///
/// The amounts are the chips that the seat puts in now. This differs from
/// the actions of a betting tree, where a raise states the chips of the
/// player on the street after it, and is one reason why the rules have a
/// type of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleAction {
    /// Give up the hand.
    Fold,
    /// Stay in the hand without adding chips, where there is no bet.
    Check,
    /// Match the bet, or put in the rest of the chips if they are fewer.
    Call,
    /// Bet this many chips, where there is no bet.
    Bet(u32),
    /// Put in this many chips, which is more than the call.
    Raise(u32),
    /// Put in all chips, of which there are this many.
    AllIn(u32),
}

impl RuleAction {
    /// Returns the action of a betting tree of the same kind, for the
    /// factors of a profile, which depend on the kind only.
    const fn kind(self) -> Action {
        match self {
            RuleAction::Fold => Action::Fold,
            RuleAction::Check => Action::Check,
            RuleAction::Call => Action::Call,
            RuleAction::Bet(chips) => Action::Bet(chips),
            RuleAction::Raise(chips) => Action::Raise(chips),
            RuleAction::AllIn(chips) => Action::AllIn(chips),
        }
    }
}

/// A decision after the flop that the rules of the player choose an action
/// for. See [`Player::act_by_rules`].
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_player::RuleSpot;
///
/// // Three players see the flop with 300 in the pot. A bet of 200 is to
/// // call, and the seat has 1,500 behind.
/// let board = Card::parse_list("Ks 7d 4c")?;
/// let hand = ["Ah".parse()?, "Kd".parse()?];
/// let spot = RuleSpot::new(&board, hand, 3, 500).with_call(200).with_stack(1_500);
/// assert_eq!((spot.pot(), spot.to_call(), spot.stack()), (500, 200, 1_500));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuleSpot {
    board: Vec<Card>,
    hand: [Card; 2],
    players: usize,
    pot: u32,
    to_call: u32,
    stack: u32,
}

impl RuleSpot {
    /// Creates a spot without a bet to face and without a limit on the
    /// chips of the seat.
    ///
    /// `board` holds the three to five cards on the table. `players` is the
    /// number of players who are still in the hand, the seat included.
    /// `pot` holds all chips in the middle, with the bets of this street,
    /// so the chips to call are never more than the pot.
    #[must_use]
    pub fn new(board: &[Card], hand: [Card; 2], players: usize, pot: u32) -> RuleSpot {
        RuleSpot {
            board: board.to_vec(),
            hand,
            players,
            pot,
            to_call: 0,
            stack: u32::MAX,
        }
    }

    /// Sets the chips that the seat has to add to call. They are a part
    /// of the pot.
    #[must_use]
    pub const fn with_call(mut self, to_call: u32) -> RuleSpot {
        self.to_call = to_call;
        self
    }

    /// Sets the chips that the seat has left.
    #[must_use]
    pub const fn with_stack(mut self, stack: u32) -> RuleSpot {
        self.stack = stack;
        self
    }

    /// Returns the cards on the table.
    #[must_use]
    pub fn board(&self) -> &[Card] {
        &self.board
    }

    /// Returns the hand of the seat.
    #[must_use]
    pub const fn hand(&self) -> [Card; 2] {
        self.hand
    }

    /// Returns the number of players in the hand.
    #[must_use]
    pub const fn players(&self) -> usize {
        self.players
    }

    /// Returns the chips in the middle.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns the chips that the seat has to add to call.
    #[must_use]
    pub const fn to_call(&self) -> u32 {
        self.to_call
    }

    /// Returns the chips that the seat has left.
    #[must_use]
    pub const fn stack(&self) -> u32 {
        self.stack
    }
}

/// An action that the rules chose, with what it was chosen from.
///
/// This is not a solved strategy. See [`Player::act_by_rules`] for the
/// rules, and [`RuleAction`] for what the amounts of the actions mean.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleChoice {
    actions: Vec<RuleAction>,
    rule: Vec<f64>,
    frequencies: Vec<f64>,
    index: usize,
    showdown_share: f64,
}

impl RuleChoice {
    /// Returns the action that was chosen.
    #[must_use]
    pub fn action(&self) -> RuleAction {
        self.actions[self.index]
    }

    /// Returns the index of the chosen action.
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Returns the actions that the rules chose from.
    #[must_use]
    pub fn actions(&self) -> &[RuleAction] {
        &self.actions
    }

    /// Returns how often the rules take each action, before the profile.
    #[must_use]
    pub fn rule(&self) -> &[f64] {
        &self.rule
    }

    /// Returns how often the player takes each action, after the profile.
    /// The action was drawn with these frequencies.
    #[must_use]
    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Returns the strength that the rules used: the share of the pot that
    /// the hand wins at a showdown against a random hand for every other
    /// player.
    #[must_use]
    pub const fn showdown_share(&self) -> f64 {
        self.showdown_share
    }
}

/// Returns 0 at `from` and below, 1 at `to` and above, and a straight line
/// in between.
fn ramp(value: f64, from: f64, to: f64) -> f64 {
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

/// Returns two thirds of some chips, rounded to whole chips and at least 1.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share of a chip count is not negative and not above the count"
)]
fn share_of(chips: u32) -> u32 {
    ((SIZE * f64::from(chips)).round() as u32).max(1)
}

/// Returns the number of players of a spot as a small number. The callers
/// have checked that it is at most 9.
fn count(players: usize) -> u8 {
    u8::try_from(players).unwrap_or(u8::MAX)
}

/// Returns the share of the pot that the hand of a spot wins at a showdown
/// against a random hand for every other player.
fn showdown_share(spot: &RuleSpot) -> Result<f64, RuleError> {
    let known: Vec<Card> = spot.board.iter().chain(&spot.hand).copied().collect();
    let free: Vec<Card> = Card::all().filter(|card| !known.contains(card)).collect();
    let mut others: Vec<WeightedHand> = Vec::with_capacity(free.len() * free.len() / 2);
    for (place, &first) in free.iter().enumerate() {
        for &second in &free[place + 1..] {
            others.push(([first, second], 1.0));
        }
    }
    let mut players = vec![vec![(spot.hand, 1.0)]];
    players.resize(spot.players, others);
    // The seed follows from the cards, so the strength of a hand on a
    // board is the same number for every player and every deal. The cards
    // of the board and those of the hand are each put in order first, so
    // that the order in which they are given does not matter.
    let mut board: Vec<u8> = spot.board.iter().map(|card| card.id()).collect();
    board.sort_unstable();
    let mut hand = spot.hand.map(Card::id);
    hand.sort_unstable();
    let seed = board
        .iter()
        .chain(&hand)
        .fold(u64::from(count(spot.players)), |seed, id| {
            seed * 64 + u64::from(*id) + 1
        });
    let options = EquityOptions::new().with_samples(SAMPLES).with_seed(seed);
    let result =
        equity(&players, &spot.board, &[], &options).map_err(|_| RuleError::InvalidCards)?;
    Ok(result
        .players()
        .first()
        .map_or(0.0, reisko_eval::PlayerEquity::equity))
}

impl Player {
    /// Chooses an action by rules, for a decision after the flop that no
    /// stored solution covers: a pot with three or more players.
    ///
    /// The result is not a solved strategy, and its type keeps it apart
    /// from the choices that follow a reference. The rules are simple on
    /// purpose, so that an application can describe them:
    ///
    /// - **Strength.** The share of the pot that the hand wins at a
    ///   showdown against a random hand for every other player. It is
    ///   sampled over 2,000 deals with a seed that follows from the cards,
    ///   or counted exactly where few deals are left. The relative
    ///   strength is this share times the number of players: 1 is the
    ///   strength of an average hand.
    /// - **No bet to face.** The seat checks or bets two thirds of the pot.
    ///   It bets for value with a relative strength above 1.2, more often
    ///   the stronger the hand is, and always from 1.8. A hand that has
    ///   made nothing and has a relative strength below 0.8 bets as a
    ///   bluff 15 percent of the time.
    /// - **Facing a bet.** The price is the chips to call as a share of
    ///   the pot after the call. The strength counts three quarters,
    ///   because a player who bets holds better than a random hand. The
    ///   seat folds below the price and continues above it, with a band of
    ///   three hundredths on each side in which it mixes. A hand that
    ///   continues raises from 0.25 above the price, more often the
    ///   stronger it is, and always from 0.4 above. A raise adds two
    ///   thirds of the pot after the call.
    /// - **Chips.** A bet or a raise that needs the rest of the chips or
    ///   more is an all-in. A seat that cannot cover the call folds or
    ///   calls with what it has, and a seat without chips checks or calls.
    ///
    /// The profile of the player then scales these frequencies like those
    /// of a reference: folds, bets and raises, and bets and raises with a
    /// hand that has made nothing. A profile uses the cards of the seat
    /// and the board only.
    ///
    /// `deal` is the number of the hand that is being played and `place`
    /// the number of the decision within it. The choice depends on them,
    /// on the seed of the player and on the spot, and on nothing else.
    ///
    /// # Errors
    ///
    /// Returns a [`RuleError`] if the board does not have three to five
    /// cards, if a card is used twice, if the number of players is not
    /// from 2 to 9, if the pot is empty, or if the chips to call are more
    /// than the pot.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_cards::Card;
    /// use reisko_player::{Player, RuleAction, RuleSpot};
    ///
    /// // Three kings on the flop against two other players.
    /// let board = Card::parse_list("Ks 7d 4c")?;
    /// let hand = ["Kh".parse()?, "Kd".parse()?];
    /// let spot = RuleSpot::new(&board, hand, 3, 300);
    /// let choice = Player::new(7).act_by_rules(&spot, 1, 0)?;
    /// assert_eq!(choice.actions(), [RuleAction::Check, RuleAction::Bet(200)]);
    /// // A hand this strong always bets.
    /// assert_eq!(choice.action(), RuleAction::Bet(200));
    /// assert!(choice.showdown_share() > 0.8);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn act_by_rules(
        &self,
        spot: &RuleSpot,
        deal: u64,
        place: usize,
    ) -> Result<RuleChoice, RuleError> {
        if !(3..=5).contains(&spot.board.len()) {
            return Err(RuleError::Board(spot.board.len()));
        }
        if !(2..=9).contains(&spot.players) {
            return Err(RuleError::Players(spot.players));
        }
        if spot.pot == 0 {
            return Err(RuleError::EmptyPot);
        }
        if spot.to_call > spot.pot {
            return Err(RuleError::CallAbovePot);
        }
        let category =
            HandCategory::on_board(&spot.board, spot.hand).ok_or(RuleError::InvalidCards)?;
        let share = showdown_share(spot)?;
        let (actions, rule) = if spot.to_call == 0 {
            RuleSpot::first_in(spot, share, category)
        } else {
            RuleSpot::facing_a_bet(spot, share)
        };
        let kinds: Vec<Action> = actions.iter().map(|action| action.kind()).collect();
        let frequencies = self.profile().apply(&kinds, &rule, &category);
        let drawn = self.draw(deal, place.wrapping_add(1 << 18));
        let mut index = 0;
        let mut below = 0.0;
        for (action, frequency) in frequencies.iter().enumerate() {
            if *frequency > 0.0 {
                index = action;
                below += frequency;
                if drawn < below {
                    break;
                }
            }
        }
        Ok(RuleChoice {
            actions,
            rule,
            frequencies,
            index,
            showdown_share: share,
        })
    }
}

impl RuleSpot {
    /// Returns the actions and their frequencies where there is no bet to
    /// face.
    fn first_in(
        spot: &RuleSpot,
        share: f64,
        category: HandCategory,
    ) -> (Vec<RuleAction>, Vec<f64>) {
        if spot.stack == 0 {
            return (vec![RuleAction::Check], vec![1.0]);
        }
        let relative = share * f64::from(count(spot.players));
        let value = ramp(relative, 1.2, 1.8);
        let nothing = category.group() != reisko_study::Group::Made;
        let bluff = if nothing && relative < 0.8 {
            BLUFFS
        } else {
            0.0
        };
        let bets = value.max(bluff);
        let chips = share_of(spot.pot);
        let bet = if chips >= spot.stack {
            RuleAction::AllIn(spot.stack)
        } else {
            RuleAction::Bet(chips)
        };
        (vec![RuleAction::Check, bet], vec![1.0 - bets, bets])
    }

    /// Returns the actions and their frequencies where a bet is to call.
    fn facing_a_bet(spot: &RuleSpot, share: f64) -> (Vec<RuleAction>, Vec<f64>) {
        if spot.stack == 0 {
            // A seat without chips has nothing to pay and nothing to fold.
            return (vec![RuleAction::Call], vec![1.0]);
        }
        let call = spot.to_call.min(spot.stack);
        let after = f64::from(spot.pot) + f64::from(call);
        let price = f64::from(call) / after;
        let counted = FACING_A_BET * share;
        let continues = ramp(counted, price - 0.03, price + 0.03);
        if spot.to_call >= spot.stack {
            // The call is for the rest of the chips.
            return (
                vec![RuleAction::Fold, RuleAction::Call],
                vec![1.0 - continues, continues],
            );
        }
        let raises = ramp(counted, price + 0.25, price + 0.4);
        let chips = spot
            .to_call
            .saturating_add(share_of(spot.pot.saturating_add(spot.to_call)));
        let raise = if chips >= spot.stack {
            RuleAction::AllIn(spot.stack)
        } else {
            RuleAction::Raise(chips)
        };
        (
            vec![RuleAction::Fold, RuleAction::Call, raise],
            vec![
                1.0 - continues,
                continues * (1.0 - raises),
                continues * raises,
            ],
        )
    }
}
