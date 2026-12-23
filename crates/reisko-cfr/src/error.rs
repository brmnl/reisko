/// The longest piece of an information set key that a [`CfrError`] keeps.
const MAX_KEY_CHARS: usize = 48;

/// The error returned when a game cannot be built, solved or evaluated.
///
/// Variants that carry an information set key keep at most 48 characters of
/// it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CfrError {
    /// The game has more states than the limit allows.
    #[error("the game has more than {0} states")]
    TooManyNodes(usize),
    /// The game is deeper than the limit allows.
    #[error("the game is deeper than {0} moves")]
    TooDeep(usize),
    /// A terminal utility is not a finite number.
    #[error("a terminal utility is not a finite number")]
    InvalidUtility,
    /// The probabilities of a chance state are empty, negative, not finite or
    /// do not sum to one.
    #[error("the probabilities of a chance state are invalid")]
    InvalidChance,
    /// A decision state has no actions.
    #[error("the information set {0:?} has no actions")]
    NoActions(String),
    /// Two states with the same information set key differ in the player to
    /// move or in the number of actions.
    #[error("the information set {0:?} is used with different players or action counts")]
    InconsistentInfoSet(String),
    /// A player reaches the states of an information set through different
    /// actions of their own, so the game does not have perfect recall.
    #[error("the information set {0:?} breaks perfect recall")]
    ImperfectRecall(String),
    /// A discount parameter is not a valid number.
    #[error("a discount parameter is not a valid number")]
    InvalidDiscount,
    /// A strategy does not belong to the game it is used with.
    #[error("the strategy does not belong to this game")]
    StrategyMismatch,
    /// A strategy has no information set with the given key.
    #[error("the game has no information set {0:?}")]
    UnknownInfoSet(String),
    /// The probabilities given for an information set have the wrong length,
    /// are negative or not finite, or do not sum to one.
    #[error("the probabilities for the information set {0:?} are invalid")]
    InvalidProbabilities(String),
}

/// Returns a bounded copy of an information set key for an error.
pub(crate) fn clip(key: &str) -> String {
    key.chars().take(MAX_KEY_CHARS).collect()
}
