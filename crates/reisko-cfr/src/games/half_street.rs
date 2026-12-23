use crate::{Game, Player, StateKind};

/// A half-street game with a closed-form solution.
///
/// The first player, the bettor, holds the best hand with probability
/// `nuts_probability` and the worst hand otherwise. The second player, the
/// caller, always holds a hand in between and does not know which hand the
/// bettor has. The pot holds `pot` chips, half from each player. The bettor
/// checks (action 0) or bets `bet` chips (action 1). Facing a bet, the caller
/// folds (action 0) or calls (action 1). After a check or a call the better
/// hand wins the pot.
///
/// The information sets are `nuts` and `air` for the bettor and `bet` for
/// the caller.
///
/// # Solution
///
/// Write `P` for the pot, `B` for the bet and `q` for the probability of the
/// best hand. If `q * B <= (1 - q) * (P + B)`, the equilibrium is:
///
/// - The bettor always bets the best hand, and bluffs with the worst hand
///   with probability `q / (1 - q) * B / (P + B)`. This makes the caller
///   indifferent between calling and folding.
/// - The caller calls with probability `P / (P + B)`. This makes the bettor
///   indifferent between bluffing and giving up with the worst hand.
/// - The value of the game for the bettor is
///   `(2 q - 1) * P / 2 + q * P * B / (P + B)`.
///
/// The game is known as the clairvoyance game, described for example in
/// B. Chen and J. Ankenman, "The Mathematics of Poker", 2006.
///
/// # Examples
///
/// ```
/// use reisko_cfr::games::HalfStreet;
/// use reisko_cfr::{Discount, GameTree, Limits, Solver};
///
/// // A bet of the size of the pot: bluff half as often as there are value
/// // bets, and call half the time.
/// let tree = GameTree::build(&HalfStreet::new(1.0, 1.0, 0.5), Limits::new())?;
/// let mut solver = Solver::new(tree, Discount::dcfr());
/// solver.run(2_000);
/// let strategy = solver.average_strategy();
/// let bluff = strategy.get("air").map(|probabilities| probabilities[1]);
/// let call = strategy.get("bet").map(|probabilities| probabilities[1]);
/// assert!(bluff.is_some_and(|bluff| (bluff - 0.5).abs() < 0.01));
/// assert!(call.is_some_and(|call| (call - 0.5).abs() < 0.01));
/// # Ok::<(), reisko_cfr::CfrError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HalfStreet {
    pot: f64,
    bet: f64,
    nuts_probability: f64,
}

impl HalfStreet {
    /// Creates the game from the pot, the bet size and the probability that
    /// the bettor holds the best hand.
    ///
    /// The values are not checked here. Building a
    /// [`GameTree`](crate::GameTree) fails for a probability outside 0 to 1
    /// and for amounts that are not finite.
    #[must_use]
    pub const fn new(pot: f64, bet: f64, nuts_probability: f64) -> HalfStreet {
        HalfStreet {
            pot,
            bet,
            nuts_probability,
        }
    }

    /// Returns the size of the pot before the bet.
    #[must_use]
    pub const fn pot(&self) -> f64 {
        self.pot
    }

    /// Returns the size of the bet.
    #[must_use]
    pub const fn bet(&self) -> f64 {
        self.bet
    }

    /// Returns the probability that the bettor holds the best hand.
    #[must_use]
    pub const fn nuts_probability(&self) -> f64 {
        self.nuts_probability
    }
}

/// A state of the half-street game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HalfStreetState {
    /// The bettor's hand is not dealt yet.
    Deal,
    /// The bettor decides. `nuts` says whether the bettor holds the best
    /// hand.
    Bettor {
        /// Whether the bettor holds the best hand.
        nuts: bool,
    },
    /// The caller faces a bet.
    Caller {
        /// Whether the bettor holds the best hand.
        nuts: bool,
    },
    /// The game is over.
    End {
        /// Whether the bettor holds the best hand.
        nuts: bool,
        /// Whether the bettor bet.
        bet: bool,
        /// Whether the caller called the bet.
        called: bool,
    },
}

impl Game for HalfStreet {
    type State = HalfStreetState;

    fn initial_state(&self) -> HalfStreetState {
        HalfStreetState::Deal
    }

    fn kind(&self, state: &HalfStreetState) -> StateKind {
        match *state {
            HalfStreetState::Deal => StateKind::Chance {
                probabilities: vec![self.nuts_probability, 1.0 - self.nuts_probability],
            },
            HalfStreetState::Bettor { nuts } => StateKind::Decision {
                player: Player::First,
                actions: 2,
                info_set: if nuts { "nuts" } else { "air" }.to_string(),
            },
            HalfStreetState::Caller { .. } => StateKind::Decision {
                player: Player::Second,
                actions: 2,
                info_set: "bet".to_string(),
            },
            HalfStreetState::End { nuts, bet, called } => {
                let half_pot = self.pot / 2.0;
                let utility = if bet && !called {
                    // The caller folds and loses their half of the pot.
                    half_pot
                } else {
                    let amount = if bet { half_pot + self.bet } else { half_pot };
                    if nuts { amount } else { -amount }
                };
                StateKind::Terminal { utility }
            }
        }
    }

    fn next_state(&self, state: &HalfStreetState, index: usize) -> HalfStreetState {
        match *state {
            HalfStreetState::Deal => HalfStreetState::Bettor { nuts: index == 0 },
            HalfStreetState::Bettor { nuts } => {
                if index == 0 {
                    HalfStreetState::End {
                        nuts,
                        bet: false,
                        called: false,
                    }
                } else {
                    HalfStreetState::Caller { nuts }
                }
            }
            HalfStreetState::Caller { nuts } => HalfStreetState::End {
                nuts,
                bet: true,
                called: index != 0,
            },
            HalfStreetState::End { .. } => *state,
        }
    }
}
