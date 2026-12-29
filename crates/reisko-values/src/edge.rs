use reisko_ranges::HandClass;

/// The largest number of players at an edge.
const MAX_PLAYERS: usize = 9;

/// Returns the position of a hand class in a range of an [`Edge`]: its
/// position in [`HandClass::all`].
#[must_use]
pub fn class_index(class: HandClass) -> usize {
    usize::from(class.row()) * 13 + usize::from(class.col())
}

/// A reason why position values could not be given.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ValueError {
    /// The pot is not a positive finite number.
    #[error("the pot must be a positive finite number")]
    InvalidPot,
    /// The stack is negative or not finite.
    #[error("the stack must be a finite number that is not negative")]
    InvalidStack,
    /// An edge has fewer than two or more than nine players.
    #[error("an edge has {0} players, but needs 2 to 9")]
    PlayerCount(usize),
    /// The range of a player does not have one weight per hand class, has a
    /// weight that is negative or not finite, or has no weight above zero.
    #[error("the range of player {0} is not valid")]
    InvalidRange(usize),
    /// The game of an edge has fewer players than the edge or more than
    /// nine.
    #[error("the game of an edge of {edge} players has {game} players, but needs {edge} to 9")]
    GamePlayers {
        /// The number of players of the game.
        game: usize,
        /// The number of players of the edge.
        edge: usize,
    },
    /// A setting of a model is outside its range.
    #[error("a setting of the model is outside its range")]
    InvalidSetting,
    /// The source of the values does not cover the position.
    #[error("the position is not covered")]
    NotCovered,
    /// A source returned a value that is not a finite number.
    #[error("a position value is not a finite number")]
    NotFinite,
}

/// A position at the edge of what a solver solves.
///
/// The players are in the order in which they act after the edge: the first
/// is out of position to all others, and the last is in position.
///
/// The range of a player has one weight per hand class, in the order of
/// [`HandClass::all`]. The weight of a class is the weight of each of its
/// hands: how often the player comes to the edge with that hand, on any
/// scale.
///
/// # The game of an edge
///
/// An edge also states how many players the game has that it belongs to.
/// The players of the edge are those who are left in the pot. The game can
/// have more: a flop of two players after a fold of a third belongs to a
/// game of three. [`Edge::new`] takes the players of the edge as the
/// players of the game, and [`Edge::in_game_of`] states a larger game. A
/// source of values may value an edge by its game:
/// [`EquityModel`](crate::EquityModel) does.
///
/// # Examples
///
/// ```
/// use reisko_ranges::HandClass;
/// use reisko_values::Edge;
///
/// let all = vec![1.0; HandClass::COUNT];
/// // A flop of two players in a game of two players.
/// let edge = Edge::new(500.0, 9_750.0, &[&all, &all])?;
/// assert_eq!((edge.players(), edge.game_players()), (2, 2));
/// // The same flop after a fold of a third player.
/// let edge = edge.in_game_of(3)?;
/// assert_eq!((edge.players(), edge.game_players()), (2, 3));
/// // A game has at least the players of its edge.
/// assert!(edge.in_game_of(1).is_err());
/// # Ok::<(), reisko_values::ValueError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Edge<'a> {
    pot: f64,
    stack: f64,
    ranges: Vec<&'a [f64]>,
    game_players: usize,
}

impl<'a> Edge<'a> {
    /// Creates an edge from the pot, the smallest stack that the players
    /// have left, and the ranges of the players.
    ///
    /// # Errors
    ///
    /// Returns a [`ValueError`] if the pot is not positive and finite, if
    /// the stack is negative or not finite, if there are fewer than two or
    /// more than nine players, or if a range does not have 169 weights that
    /// are finite and not negative, with at least one above zero.
    pub fn new(pot: f64, stack: f64, ranges: &[&'a [f64]]) -> Result<Edge<'a>, ValueError> {
        if !(pot.is_finite() && pot > 0.0) {
            return Err(ValueError::InvalidPot);
        }
        if !(stack.is_finite() && stack >= 0.0) {
            return Err(ValueError::InvalidStack);
        }
        if !(2..=MAX_PLAYERS).contains(&ranges.len()) {
            return Err(ValueError::PlayerCount(ranges.len()));
        }
        for (player, range) in ranges.iter().enumerate() {
            let valid = range.len() == HandClass::COUNT
                && range
                    .iter()
                    .all(|weight| weight.is_finite() && *weight >= 0.0)
                && range.iter().any(|weight| *weight > 0.0);
            if !valid {
                return Err(ValueError::InvalidRange(player));
            }
        }
        Ok(Edge {
            pot,
            stack,
            ranges: ranges.to_vec(),
            game_players: ranges.len(),
        })
    }

    /// States the number of players of the game that the edge belongs to:
    /// the players who were dealt a hand, also those who folded before the
    /// edge. Without this call it is the number of players of the edge.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::GamePlayers`] if the game has fewer players
    /// than the edge or more than nine.
    pub fn in_game_of(mut self, players: usize) -> Result<Edge<'a>, ValueError> {
        if !(self.ranges.len()..=MAX_PLAYERS).contains(&players) {
            return Err(ValueError::GamePlayers {
                game: players,
                edge: self.ranges.len(),
            });
        }
        self.game_players = players;
        Ok(self)
    }

    /// Returns the pot in chips.
    #[must_use]
    pub const fn pot(&self) -> f64 {
        self.pot
    }

    /// Returns the smallest stack that the players have left, in chips.
    #[must_use]
    pub const fn stack(&self) -> f64 {
        self.stack
    }

    /// Returns the ranges of the players, the first to act first.
    #[must_use]
    pub fn ranges(&self) -> &[&'a [f64]] {
        &self.ranges
    }

    /// Returns the number of players.
    #[must_use]
    pub fn players(&self) -> usize {
        self.ranges.len()
    }

    /// Returns the number of players of the game that the edge belongs to.
    /// It is at least the number of players of the edge.
    #[must_use]
    pub const fn game_players(&self) -> usize {
        self.game_players
    }
}

/// Where position values come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ValueKind {
    /// The values come from solved play after the edge.
    Solved,
    /// The values come from a model of the play after the edge.
    Model,
}

/// The value of every hand class of every player at an [`Edge`].
///
/// The value of a class is what the player gets from the pot on average, in
/// chips, when holding a hand of the class at the edge against the ranges
/// of the others. Chips that a player still has behind are not part of it.
/// A class that fits no hand of the others, because every such pair shares
/// a card, has the value 0.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeValues {
    kind: ValueKind,
    values: Vec<Vec<f64>>,
}

impl EdgeValues {
    /// Creates the values of an edge: one list of 169 values per player.
    #[must_use]
    pub const fn new(kind: ValueKind, values: Vec<Vec<f64>>) -> EdgeValues {
        EdgeValues { kind, values }
    }

    /// Returns where the values come from.
    #[must_use]
    pub const fn kind(&self) -> ValueKind {
        self.kind
    }

    /// Checks that every value is a finite number. A solver calls this on
    /// what a source returns, because one value that is not a number would
    /// spread through all of its results.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::NotFinite`] otherwise.
    pub fn checked(self) -> Result<EdgeValues, ValueError> {
        if self.values.iter().flatten().all(|value| value.is_finite()) {
            Ok(self)
        } else {
            Err(ValueError::NotFinite)
        }
    }

    /// Returns the number of players.
    #[must_use]
    pub fn players(&self) -> usize {
        self.values.len()
    }

    /// Returns the value of every hand class of a player, in the order of
    /// [`HandClass::all`], or `None` if there is no player with this index.
    #[must_use]
    pub fn player(&self, index: usize) -> Option<&[f64]> {
        self.values.get(index).map(Vec::as_slice)
    }
}

/// A source of position values.
///
/// A solver calls it with the ranges that its current strategy brings to an
/// edge, and may call it again when the ranges change.
pub trait PositionValues {
    /// Returns the value of every hand class of every player at an edge.
    ///
    /// # Errors
    ///
    /// Returns [`ValueError::NotCovered`] if the source has no values for
    /// the position. A source never answers with the values of another
    /// position instead.
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError>;
}
