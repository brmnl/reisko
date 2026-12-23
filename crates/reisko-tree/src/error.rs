/// The error returned when a betting tree cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TreeError {
    /// The starting pot is 0. Bet sizes are fractions of the pot, so the pot
    /// must hold at least one chip.
    #[error("the starting pot must be at least 1 chip")]
    EmptyPot,
    /// The pot and the stacks together exceed the largest chip count.
    #[error("the pot and the stacks exceed the largest supported chip count")]
    ChipOverflow,
    /// A bet or raise size is not a positive finite number, or is larger
    /// than 100 times the pot.
    #[error("a bet or raise size must be a positive number of at most 100 pots")]
    InvalidSize,
    /// The all-in threshold is not a number above 0 and at most 1.
    #[error("the all-in threshold must be above 0 and at most 1")]
    InvalidThreshold,
    /// The minimum bet is 0.
    #[error("the minimum bet must be at least 1 chip")]
    InvalidMinimumBet,
    /// The rake rate is not a number from 0 to 1.
    #[error("the rake rate must be from 0 to 1")]
    InvalidRake,
    /// The tree would have more nodes than the configured limit.
    #[error("the tree has more than {0} nodes")]
    TooManyNodes(usize),
    /// A solve of the tree would need more memory than the configured limit.
    #[error("a solve needs about {needed} bytes, above the limit of {limit} bytes")]
    MemoryLimit {
        /// The estimated number of bytes.
        needed: u64,
        /// The configured limit in bytes.
        limit: u64,
    },
}
