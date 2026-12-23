/// One of the two players of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Player {
    /// The first player. Utilities are stated from this player's view.
    First,
    /// The second player, who receives the negative of the first player's
    /// utility.
    Second,
}

impl Player {
    /// Both players, the first one first.
    pub const ALL: [Player; 2] = [Player::First, Player::Second];

    /// Returns 0 for the first player and 1 for the second.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Player::First => 0,
            Player::Second => 1,
        }
    }

    /// Returns the other player.
    #[must_use]
    pub const fn opponent(self) -> Player {
        match self {
            Player::First => Player::Second,
            Player::Second => Player::First,
        }
    }
}

/// What happens at a state of a game.
#[derive(Debug, Clone, PartialEq)]
pub enum StateKind {
    /// The game is over.
    Terminal {
        /// The payoff of the first player. The second player receives the
        /// negative.
        utility: f64,
    },
    /// Chance moves.
    Chance {
        /// The probability of each outcome. The probabilities are not
        /// negative and sum to one.
        probabilities: Vec<f64>,
    },
    /// A player moves.
    Decision {
        /// The player to move.
        player: Player,
        /// The number of actions, at least one.
        actions: usize,
        /// The key of the information set. Two states have the same key
        /// exactly when the player to move cannot tell them apart.
        info_set: String,
    },
}

/// A two-player zero-sum game in extensive form.
///
/// A game is a tree of states. At each state the game is over, chance moves,
/// or one player chooses an action. A player sees only the information set of
/// a state, not the state itself.
///
/// The game must have perfect recall: a player never forgets an action they
/// took or an information set they were in. [`GameTree::build`] checks this.
///
/// See [`KuhnPoker`] for a complete implementation.
///
/// [`GameTree::build`]: crate::GameTree::build
/// [`KuhnPoker`]: crate::games::KuhnPoker
pub trait Game {
    /// A state of the game: the history of everything that has happened.
    type State;

    /// Returns the state at the start of the game.
    fn initial_state(&self) -> Self::State;

    /// Returns what happens at a state.
    fn kind(&self, state: &Self::State) -> StateKind;

    /// Returns the state after the outcome or action with the given index.
    ///
    /// It is called only for chance and decision states, with an index below
    /// the number of outcomes or actions.
    fn next_state(&self, state: &Self::State, index: usize) -> Self::State;
}
