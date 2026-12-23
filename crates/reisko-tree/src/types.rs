use std::fmt;

/// A betting round after the flop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Street {
    /// The round after the first three board cards.
    Flop,
    /// The round after the fourth board card.
    Turn,
    /// The round after the fifth board card.
    River,
}

impl Street {
    /// All streets in the order they are played.
    pub const ALL: [Street; 3] = [Street::Flop, Street::Turn, Street::River];

    /// Returns 0 for the flop, 1 for the turn and 2 for the river.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Street::Flop => 0,
            Street::Turn => 1,
            Street::River => 2,
        }
    }

    /// Returns the street that follows, or `None` after the river.
    #[must_use]
    pub const fn next(self) -> Option<Street> {
        match self {
            Street::Flop => Some(Street::Turn),
            Street::Turn => Some(Street::River),
            Street::River => None,
        }
    }
}

impl fmt::Display for Street {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Street::Flop => "flop",
            Street::Turn => "turn",
            Street::River => "river",
        })
    }
}

/// One of the two players of a heads-up subgame, named by position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Position {
    /// The player who acts first on every street after the flop.
    OutOfPosition,
    /// The player who acts last on every street after the flop.
    InPosition,
}

impl Position {
    /// Both positions, the player who acts first first.
    pub const ALL: [Position; 2] = [Position::OutOfPosition, Position::InPosition];

    /// Returns 0 for the player out of position and 1 for the player in
    /// position.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Position::OutOfPosition => 0,
            Position::InPosition => 1,
        }
    }

    /// Returns the other player.
    #[must_use]
    pub const fn opponent(self) -> Position {
        match self {
            Position::OutOfPosition => Position::InPosition,
            Position::InPosition => Position::OutOfPosition,
        }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Position::OutOfPosition => "OOP",
            Position::InPosition => "IP",
        })
    }
}

/// An action at a decision node. Amounts are in chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Give up the pot.
    Fold,
    /// Pass without a bet to face.
    Check,
    /// Match the bet to face.
    Call,
    /// Bet the given number of chips.
    Bet(u32),
    /// Raise so that the player's chips on this street total the given
    /// number.
    Raise(u32),
    /// Bet or raise all remaining chips, so that the player's chips on this
    /// street total the given number.
    AllIn(u32),
}

impl Action {
    /// Returns `true` for a bet, a raise or an all-in.
    #[must_use]
    pub const fn is_aggressive(self) -> bool {
        matches!(self, Action::Bet(_) | Action::Raise(_) | Action::AllIn(_))
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Action::Fold => f.write_str("fold"),
            Action::Check => f.write_str("check"),
            Action::Call => f.write_str("call"),
            Action::Bet(chips) => write!(f, "bet {chips}"),
            Action::Raise(chips) => write!(f, "raise to {chips}"),
            Action::AllIn(chips) => write!(f, "all-in {chips}"),
        }
    }
}
