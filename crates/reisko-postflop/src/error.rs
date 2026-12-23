use reisko_cards::Card;
use reisko_tree::Position;

/// The error returned when a subgame cannot be set up for solving.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PostflopError {
    /// The board does not have the number of cards of the street on which
    /// the betting tree starts.
    #[error("the board has {found} cards, but the tree needs {expected}")]
    BoardSize {
        /// The number of board cards the tree needs.
        expected: usize,
        /// The number of board cards given.
        found: usize,
    },
    /// A card occurs more than once on the board.
    #[error("duplicate card on the board: {0}")]
    DuplicateCard(Card),
    /// The betting tree starts on a street this solver does not support yet.
    #[error("subgames that start on the {0} are not supported yet")]
    UnsupportedStreet(reisko_tree::Street),
    /// The betting tree has rake, which this solver does not support yet.
    #[error("betting trees with rake are not supported yet")]
    RakeNotSupported,
    /// A hand of a player's range has the same card twice.
    #[error("the {0} range has a hand with the same card twice")]
    InvalidHand(Position),
    /// A weight of a player's range is negative or not a finite number.
    #[error("the {0} range has a weight that is negative or not finite")]
    InvalidWeight(Position),
    /// A hand occurs more than once in a player's range.
    #[error("the {0} range has the same hand more than once")]
    DuplicateHand(Position),
    /// A player has no hands left after removing the board cards.
    #[error("the {0} range has no hands left after removing the board cards")]
    EmptyRange(Position),
    /// The solver would need more memory than the given limit.
    #[error("the solve needs {needed} bytes, above the limit of {limit} bytes")]
    MemoryLimit {
        /// The number of bytes the solver would allocate.
        needed: u64,
        /// The limit in bytes.
        limit: u64,
    },
    /// No hand of one player can be dealt together with a hand of the other,
    /// because every pair shares a card.
    #[error("the two ranges have no pair of hands without a shared card")]
    NoCompatibleHands,
}
