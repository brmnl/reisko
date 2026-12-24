/// The largest number of players.
pub(crate) const MAX_PLAYERS: usize = 9;

/// A reason why a preflop configuration or tree is not valid.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum PreflopError {
    /// The number of players is not from 2 to 9.
    #[error("a table has {0} players, but needs 2 to 9")]
    PlayerCount(usize),
    /// The blinds are not valid: the big blind is 0, or the small blind is
    /// larger than the big blind.
    #[error("the small blind must not be larger than the big blind, which must be positive")]
    InvalidBlinds,
    /// The straddle is not larger than the big blind, or the table has only
    /// two players.
    #[error("a straddle must be larger than the big blind and needs three or more players")]
    InvalidStraddle,
    /// The number of stacks differs from the number of players.
    #[error("there are {found} stacks for {players} players")]
    StackCount {
        /// The number of players.
        players: usize,
        /// The number of stacks given.
        found: usize,
    },
    /// The stack of a seat does not cover the ante and the largest forced
    /// bet.
    #[error("the stack of seat {0} does not cover the ante and the blinds")]
    StackTooSmall(usize),
    /// A raise size is not a finite number above 1, or a seat does not
    /// exist.
    #[error("a raise size must be a finite number above 1, for a seat of the table")]
    InvalidSizes,
    /// The chips of the table do not fit: the stacks sum to more than a
    /// 32-bit number holds.
    #[error("the stacks of the table sum to more chips than a 32-bit number holds")]
    TooManyChips,
    /// The tree has more nodes than the limit allows.
    #[error("the tree has more than {0} nodes")]
    TooManyNodes(usize),
    /// A solver for two players was given a tree with another number of
    /// players.
    #[error("the tree has {0} players, but this solver needs 2")]
    NotHeadsUp(usize),
    /// The prize equity of a tournament could not be computed.
    #[error("the tournament is not valid: {0}")]
    Icm(#[from] reisko_pushfold::IcmError),
    /// The way of valuing stacks is not known to this solver.
    #[error("this way of valuing stacks is not supported")]
    UnknownStackValue,
    /// The sample of deals is empty or too large.
    #[error("a sample needs 1 to 4,294,967,295 deals, not {0}")]
    InvalidDeals(usize),
    /// The solve needs more memory than the limit allows.
    #[error("the solve needs {needed} bytes, but the limit is {limit} bytes")]
    MemoryLimit {
        /// The bytes that the tables and the sample need.
        needed: usize,
        /// The limit in bytes.
        limit: usize,
    },
    /// A strategy that was given does not have one entry for every node of
    /// the tree: it has too few entries or too many.
    #[error("the strategy has {entries} entries, but the tree has {nodes} nodes")]
    StrategyLength {
        /// The number of entries of the strategy.
        entries: usize,
        /// The number of nodes of the tree.
        nodes: usize,
    },
    /// A strategy that was given does not fit the tree: the entry of the
    /// node with this number does not hold one frequency from 0 to 1 for
    /// every action and hand class, with a sum of one for every class. The
    /// number is that of a node of the tree.
    #[error("the strategy does not fit the tree at the node {0}")]
    InvalidStrategy(usize),
    /// The source of position values could not value a flop.
    #[error("a flop could not be valued: {0}")]
    Values(#[from] reisko_values::ValueError),
}

/// The raise sizes of one seat.
///
/// Every size is a multiple of the bet that the raise is made over. An open
/// of 2.5 over a big blind of 100 is a raise to 250, and a 3-bet of 3 over
/// that is a raise to 750. For every player who already called the bet, a
/// raise grows by [`RaiseSizes::per_caller`] times that bet.
///
/// A raise that is smaller than the rules allow is made the smallest legal
/// raise, and a raise that the stack does not cover becomes an all-in.
#[derive(Debug, Clone, PartialEq)]
pub struct RaiseSizes {
    pub(crate) open: Vec<f64>,
    pub(crate) three_bet: Vec<f64>,
    pub(crate) four_bet: Vec<f64>,
    pub(crate) per_caller: f64,
}

impl RaiseSizes {
    /// Creates raise sizes: the opens, the 3-bets and the 4-bets. After a
    /// 4-bet the only raise is an all-in.
    #[must_use]
    pub fn new(open: &[f64], three_bet: &[f64], four_bet: &[f64]) -> RaiseSizes {
        RaiseSizes {
            open: open.to_vec(),
            three_bet: three_bet.to_vec(),
            four_bet: four_bet.to_vec(),
            per_caller: 1.0,
        }
    }

    /// Sets what a raise grows by for every player who already called, as a
    /// multiple of the bet that is raised. The default is 1.
    #[must_use]
    pub const fn with_per_caller(mut self, per_caller: f64) -> RaiseSizes {
        self.per_caller = per_caller;
        self
    }

    /// Returns the open sizes.
    #[must_use]
    pub fn open(&self) -> &[f64] {
        &self.open
    }

    /// Returns the 3-bet sizes.
    #[must_use]
    pub fn three_bet(&self) -> &[f64] {
        &self.three_bet
    }

    /// Returns the 4-bet sizes.
    #[must_use]
    pub fn four_bet(&self) -> &[f64] {
        &self.four_bet
    }

    /// Returns what a raise grows by for every player who already called.
    #[must_use]
    pub const fn per_caller(&self) -> f64 {
        self.per_caller
    }

    fn is_valid(&self) -> bool {
        let sizes = self
            .open
            .iter()
            .chain(&self.three_bet)
            .chain(&self.four_bet);
        sizes
            .into_iter()
            .all(|size| size.is_finite() && *size > 1.0)
            && self.per_caller.is_finite()
            && self.per_caller >= 0.0
    }
}

/// The default is an open of 2.5, a 3-bet of 3 and a 4-bet of 2.3 times the
/// bet before, plus one bet per caller.
impl Default for RaiseSizes {
    fn default() -> RaiseSizes {
        RaiseSizes::new(&[2.5], &[3.0], &[2.3])
    }
}

/// The table and the betting rules of a preflop tree.
///
/// # Seats
///
/// Seats are numbered in the order in which the players act before the flop
/// when nobody straddles. With three or more players, seat 0 is the first
/// seat after the big blind, the last seat but one is the small blind and
/// the last seat is the big blind. With two players, seat 0 is the small
/// blind, who has the button, and seat 1 is the big blind.
///
/// # Defaults
///
/// No ante and no straddle, the default [`RaiseSizes`] for every seat,
/// limping off, all-in as an option at every decision, and at most 2
/// million nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct PreflopConfig {
    pub(crate) stacks: Vec<u32>,
    pub(crate) small_blind: u32,
    pub(crate) big_blind: u32,
    pub(crate) ante: u32,
    pub(crate) straddle: Option<u32>,
    pub(crate) sizes: Vec<RaiseSizes>,
    pub(crate) limp: bool,
    pub(crate) all_in: bool,
    pub(crate) max_nodes: usize,
}

impl PreflopConfig {
    /// Creates a configuration for a number of players with the same stack
    /// each, in chips, and the blinds.
    ///
    /// # Errors
    ///
    /// Returns a [`PreflopError`] if the number of players is not from 2 to
    /// 9, if the blinds are not valid, or if the stack does not cover the
    /// big blind.
    pub fn new(
        players: usize,
        stack: u32,
        small_blind: u32,
        big_blind: u32,
    ) -> Result<PreflopConfig, PreflopError> {
        if !(2..=MAX_PLAYERS).contains(&players) {
            return Err(PreflopError::PlayerCount(players));
        }
        if big_blind == 0 || small_blind > big_blind {
            return Err(PreflopError::InvalidBlinds);
        }
        PreflopConfig {
            stacks: vec![stack; players],
            small_blind,
            big_blind,
            ante: 0,
            straddle: None,
            sizes: vec![RaiseSizes::default(); players],
            limp: false,
            all_in: true,
            max_nodes: 2_000_000,
        }
        .checked()
    }

    /// Checks that the chips of the table fit into a number and that every
    /// stack covers the ante and the forced bets.
    fn checked(self) -> Result<PreflopConfig, PreflopError> {
        // With all chips in one number, no pot can overflow.
        let total = self
            .stacks
            .iter()
            .try_fold(0u32, |total, stack| total.checked_add(*stack));
        if total.is_none() {
            return Err(PreflopError::TooManyChips);
        }
        // An ante and a forced bet that do not fit are more than any stack.
        let forced = self.straddle.unwrap_or(self.big_blind);
        let Some(needed) = forced.checked_add(self.ante) else {
            return Err(PreflopError::StackTooSmall(0));
        };
        match self.stacks.iter().position(|&stack| stack < needed) {
            Some(seat) => Err(PreflopError::StackTooSmall(seat)),
            None => Ok(self),
        }
    }

    /// Sets the stack of every seat, in chips.
    ///
    /// # Errors
    ///
    /// Returns a [`PreflopError`] if the number of stacks differs from the
    /// number of players or a stack does not cover the ante and the forced
    /// bets.
    pub fn with_stacks(mut self, stacks: &[u32]) -> Result<PreflopConfig, PreflopError> {
        if stacks.len() != self.stacks.len() {
            return Err(PreflopError::StackCount {
                players: self.stacks.len(),
                found: stacks.len(),
            });
        }
        self.stacks = stacks.to_vec();
        self.checked()
    }

    /// Sets the ante that every player posts, in chips. An ante is not part
    /// of a player's bet.
    ///
    /// # Errors
    ///
    /// Returns [`PreflopError::StackTooSmall`] if a stack does not cover the
    /// ante and the forced bets.
    pub fn with_ante(mut self, ante: u32) -> Result<PreflopConfig, PreflopError> {
        self.ante = ante;
        self.checked()
    }

    /// Sets a straddle: seat 0 posts this many chips before the cards are
    /// dealt and acts last before the flop. `None` means no straddle.
    ///
    /// # Errors
    ///
    /// Returns [`PreflopError::InvalidStraddle`] if the straddle is not
    /// larger than the big blind or the table has two players, and
    /// [`PreflopError::StackTooSmall`] if a stack does not cover it.
    pub fn with_straddle(mut self, straddle: Option<u32>) -> Result<PreflopConfig, PreflopError> {
        if let Some(chips) = straddle
            && (chips <= self.big_blind || self.stacks.len() < 3)
        {
            return Err(PreflopError::InvalidStraddle);
        }
        self.straddle = straddle;
        self.checked()
    }

    /// Sets the raise sizes of every seat.
    ///
    /// # Errors
    ///
    /// Returns [`PreflopError::InvalidSizes`] if a size is not a finite
    /// number above 1.
    pub fn with_sizes(mut self, sizes: &RaiseSizes) -> Result<PreflopConfig, PreflopError> {
        if !sizes.is_valid() {
            return Err(PreflopError::InvalidSizes);
        }
        self.sizes = vec![sizes.clone(); self.stacks.len()];
        Ok(self)
    }

    /// Sets the raise sizes of one seat.
    ///
    /// # Errors
    ///
    /// Returns [`PreflopError::InvalidSizes`] if a size is not a finite
    /// number above 1 or the table has no such seat.
    pub fn with_sizes_for(
        mut self,
        seat: usize,
        sizes: RaiseSizes,
    ) -> Result<PreflopConfig, PreflopError> {
        let Some(slot) = self.sizes.get_mut(seat) else {
            return Err(PreflopError::InvalidSizes);
        };
        if !sizes.is_valid() {
            return Err(PreflopError::InvalidSizes);
        }
        *slot = sizes;
        Ok(self)
    }

    /// Sets whether a player may call the big blind or the straddle before
    /// anyone has raised. Without limping, such a player folds or raises.
    #[must_use]
    pub const fn with_limp(mut self, limp: bool) -> PreflopConfig {
        self.limp = limp;
        self
    }

    /// Sets whether an all-in is offered at every decision, next to the
    /// sized raises. A sized raise that the stack does not cover is an
    /// all-in in any case.
    #[must_use]
    pub const fn with_all_in(mut self, all_in: bool) -> PreflopConfig {
        self.all_in = all_in;
        self
    }

    /// Sets the largest number of nodes that a tree may have.
    #[must_use]
    pub const fn with_max_nodes(mut self, max_nodes: usize) -> PreflopConfig {
        self.max_nodes = max_nodes;
        self
    }

    /// Returns the number of players.
    #[must_use]
    pub fn players(&self) -> usize {
        self.stacks.len()
    }

    /// Returns the stack of every seat before anything is posted.
    #[must_use]
    pub fn stacks(&self) -> &[u32] {
        &self.stacks
    }

    /// Returns the small blind.
    #[must_use]
    pub const fn small_blind(&self) -> u32 {
        self.small_blind
    }

    /// Returns the big blind.
    #[must_use]
    pub const fn big_blind(&self) -> u32 {
        self.big_blind
    }

    /// Returns the ante of every player.
    #[must_use]
    pub const fn ante(&self) -> u32 {
        self.ante
    }

    /// Returns the straddle, if any.
    #[must_use]
    pub const fn straddle(&self) -> Option<u32> {
        self.straddle
    }

    /// Returns the raise sizes of a seat, or `None` if the table has no
    /// such seat.
    #[must_use]
    pub fn sizes(&self, seat: usize) -> Option<&RaiseSizes> {
        self.sizes.get(seat)
    }

    /// Returns `true` if limping is allowed.
    #[must_use]
    pub const fn limp(&self) -> bool {
        self.limp
    }

    /// Returns `true` if an all-in is offered at every decision.
    #[must_use]
    pub const fn all_in(&self) -> bool {
        self.all_in
    }

    /// Returns the largest number of nodes.
    #[must_use]
    pub const fn max_nodes(&self) -> usize {
        self.max_nodes
    }
}
