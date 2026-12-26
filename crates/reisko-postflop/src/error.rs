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
    /// The stored values of the solve would need more memory than the
    /// given limit. The working memory of a solve is not counted: see
    /// `Subgame::memory_bytes`.
    #[error("the solve needs {needed} bytes, above the limit of {limit} bytes")]
    MemoryLimit {
        /// The number of bytes that the solver would allocate for its
        /// stored values.
        needed: u64,
        /// The limit in bytes.
        limit: u64,
    },
    /// No hand of one player can be dealt together with a hand of the other,
    /// because every pair shares a card.
    #[error("the two ranges have no pair of hands without a shared card")]
    NoCompatibleHands,
    /// A hand of the range of a player has no fixed value.
    #[error("a hand of the {0} range has no fixed value")]
    MissingValue(Position),
    /// A fixed value is not a finite number.
    #[error("a fixed value of the {0} range is not finite")]
    InvalidValue(Position),
    /// The node is not a decision, or the dealt cards do not fit it.
    #[error("there is no decision at this node on this board")]
    NoSuchDecision,
    /// A strategy has the wrong length, a probability that is negative or
    /// not finite, or a hand whose probabilities do not sum to one.
    #[error("the strategy is not one probability distribution per hand")]
    InvalidStrategy,
    /// A decision cannot be locked in a subgame that uses suit symmetries.
    #[error("a decision cannot be locked while suit isomorphism is in use")]
    LockWithIsomorphism,
}
