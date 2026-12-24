use crate::config::{MAX_PLAYERS, PreflopConfig, PreflopError};

/// The number of a seat. See [`PreflopConfig`] for the order of the seats.
pub type Seat = usize;

/// An action before the flop. Amounts are in chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreflopAction {
    /// Give up the hand.
    Fold,
    /// Pass without a bet to face. Only a player who posted the largest
    /// forced bet can do this before the flop.
    Check,
    /// Match the bet to face, or put in the rest of the stack if it is
    /// smaller. Calling a forced bet before anyone raised is a limp.
    Call,
    /// Raise so that the player's bet totals the given number of chips.
    Raise(u32),
    /// Raise with all remaining chips, so that the player's bet totals the
    /// given number.
    AllIn(u32),
}

impl PreflopAction {
    /// Returns `true` for a raise or an all-in.
    #[must_use]
    pub const fn is_raise(self) -> bool {
        matches!(self, PreflopAction::Raise(_) | PreflopAction::AllIn(_))
    }
}

/// What happens at a node of a preflop tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreflopNodeKind {
    /// A player acts.
    Decision {
        /// The seat that acts.
        seat: Seat,
        /// The actions: a fold if there is a bet to face, then a check or a
        /// call, then the raises from the smallest to the largest.
        actions: Vec<PreflopAction>,
        /// The node that each action leads to.
        children: Vec<usize>,
    },
    /// All players but one have folded. The winner takes the pot.
    Fold {
        /// The seat that wins.
        winner: Seat,
    },
    /// Two or more players are left and at most one of them has chips
    /// behind. The board is dealt without further betting.
    Showdown,
    /// The betting is closed and two or more players with chips behind go
    /// to the flop.
    Flop,
}

/// A node of a preflop tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflopNode {
    kind: PreflopNodeKind,
    bets: Vec<u32>,
    pot: u32,
    folded: u16,
    all_in: u16,
}

impl PreflopNode {
    /// Returns what happens at the node.
    #[must_use]
    pub const fn kind(&self) -> &PreflopNodeKind {
        &self.kind
    }

    /// Returns the chips that each seat has bet: blinds, straddle, calls and
    /// raises. Antes are not part of a bet.
    #[must_use]
    pub fn bets(&self) -> &[u32] {
        &self.bets
    }

    /// Returns the pot: all bets and all antes.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns `true` if the seat has folded.
    #[must_use]
    pub const fn is_folded(&self, seat: Seat) -> bool {
        seat < MAX_PLAYERS && self.folded >> seat & 1 == 1
    }

    /// Returns `true` if the seat is all-in.
    #[must_use]
    pub const fn is_all_in(&self, seat: Seat) -> bool {
        seat < MAX_PLAYERS && self.all_in >> seat & 1 == 1
    }

    /// Returns the number of players who have not folded.
    #[must_use]
    pub fn players_left(&self) -> usize {
        self.bets.len() - self.folded.count_ones() as usize
    }
}

/// The betting tree of the round before the flop.
///
/// # Rules
///
/// - The blinds, the straddle and the antes are posted. The first seat
///   after the largest forced bet acts first, and play goes on in the order
///   of the seats.
/// - A player facing a bet folds, calls or raises. A player who posted the
///   largest forced bet and faces no raise checks or raises.
/// - A full raise is at least as large as the full raise before it. The
///   first raise is at least to twice the largest forced bet.
/// - An all-in that raises by less than that is allowed. It is not a full
///   raise.
/// - A player who has acted may raise again only if the bet has grown by at
///   least the last full raise since that action. One all-in below a full
///   raise therefore does not reopen the betting for a player who already
///   acted, and several such all-ins do once they add up to a full raise.
/// - The sizes of a raise follow the number of full raises so far: the
///   opens, then the 3-bets, then the 4-bets, then only the all-in. The
///   bet that is raised is the bet to match, also after an all-in below a
///   full raise. The callers that a size counts are the other players who
///   called or went all-in for less than a full raise since the last full
///   raise, each once. A caller who folded later still counts: the size
///   follows the chips in the pot.
/// - Calling the largest forced bet before anyone has raised is a limp. A
///   player who has no raise may always call.
/// - A line ends when all players but one have folded, when at most one of
///   the players who are left has chips behind, or when every player with
///   chips has acted and matched the bet. See [`PreflopNodeKind`].
///
/// The nodes are in depth-first order, the root first, and every child
/// comes after its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct PreflopTree {
    config: PreflopConfig,
    nodes: Vec<PreflopNode>,
}

impl PreflopTree {
    /// Builds the tree of a configuration.
    ///
    /// # Errors
    ///
    /// Returns [`PreflopError::TooManyNodes`] if the tree has more nodes
    /// than the configuration allows.
    pub fn build(config: &PreflopConfig) -> Result<PreflopTree, PreflopError> {
        let players = config.players();
        let mut state = State {
            bets: [0; MAX_PLAYERS],
            folded: 0,
            all_in: 0,
            had_turn: 0,
            acted_at: [0; MAX_PLAYERS],
            current: 0,
            last_raise: 0,
            raises: 0,
            callers: 0,
        };
        state.bets[players - 2] = config.small_blind;
        state.bets[players - 1] = config.big_blind;
        let mut first = 0;
        if let Some(straddle) = config.straddle {
            state.bets[0] = straddle;
            first = 1;
        }
        state.current = state.bets[..players].iter().copied().max().unwrap_or(0);
        state.last_raise = state.current;
        for seat in 0..players {
            if config.stacks[seat] <= config.ante.saturating_add(state.bets[seat]) {
                state.all_in |= 1 << seat;
            }
        }
        let mut builder = Builder {
            config,
            nodes: Vec::new(),
        };
        // The scan for the next player starts behind the seat before the
        // first one.
        let before = (first + players - 1) % players;
        builder.expand(&state, before)?;
        Ok(PreflopTree {
            config: config.clone(),
            nodes: builder.nodes,
        })
    }

    /// Returns the configuration that the tree was built from.
    #[must_use]
    pub const fn config(&self) -> &PreflopConfig {
        &self.config
    }

    /// Returns all nodes. The root is the first node.
    #[must_use]
    pub fn nodes(&self) -> &[PreflopNode] {
        &self.nodes
    }

    /// Returns the node with the given number, or `None` if there is none.
    #[must_use]
    pub fn node(&self, id: usize) -> Option<&PreflopNode> {
        self.nodes.get(id)
    }

    /// Returns the number of nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if the tree has no nodes. A built tree always has a
    /// root.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// The betting while the tree is expanded.
#[derive(Debug, Clone, Copy)]
struct State {
    /// The chips each seat has bet.
    bets: [u32; MAX_PLAYERS],
    folded: u16,
    all_in: u16,
    /// The seats that have acted at least once.
    had_turn: u16,
    /// The bet to match when each seat acted last.
    acted_at: [u32; MAX_PLAYERS],
    /// The bet to match.
    current: u32,
    /// The size of the last full raise, which is the smallest next raise.
    last_raise: u32,
    /// The number of full raises so far.
    raises: u8,
    /// The players who called or went all-in for less than a full raise
    /// since the last full raise, one bit per seat. A player counts once,
    /// however often the betting came back to that seat.
    callers: u16,
}

impl State {
    const fn is_out(&self, seat: Seat) -> bool {
        (self.folded | self.all_in) >> seat & 1 == 1
    }
}

struct Builder<'a> {
    config: &'a PreflopConfig,
    nodes: Vec<PreflopNode>,
}

impl Builder<'_> {
    /// Returns the chips a seat has behind.
    fn behind(&self, state: &State, seat: Seat) -> u32 {
        self.config.stacks[seat]
            .saturating_sub(self.config.ante)
            .saturating_sub(state.bets[seat])
    }

    /// Returns the next seat that has to act after a seat, or `None` if the
    /// betting is closed.
    fn next_to_act(&self, state: &State, after: Seat) -> Option<Seat> {
        let players = self.config.players();
        let with_chips = (0..players).filter(|&seat| !state.is_out(seat)).count();
        (1..=players)
            .map(|step| (after + step) % players)
            .find(|&seat| {
                if state.is_out(seat) {
                    return false;
                }
                // A player faces a bet, or has not acted yet and can still
                // be answered by another player with chips.
                state.bets[seat] < state.current
                    || (state.had_turn >> seat & 1 == 0 && with_chips >= 2)
            })
    }

    /// Adds the node of a state and everything below it. `after` is the
    /// seat that acted last. Returns the number of the node.
    fn expand(&mut self, state: &State, after: Seat) -> Result<usize, PreflopError> {
        let players = self.config.players();
        if self.nodes.len() >= self.config.max_nodes {
            return Err(PreflopError::TooManyNodes(self.config.max_nodes));
        }
        let id = self.nodes.len();
        let bets = state.bets[..players].to_vec();
        let antes = self
            .config
            .ante
            .saturating_mul(u32::try_from(players).unwrap_or(0));
        let pot = bets.iter().fold(antes, |pot, bet| pot.saturating_add(*bet));
        let node = |kind| PreflopNode {
            kind,
            bets: bets.clone(),
            pot,
            folded: state.folded,
            all_in: state.all_in,
        };

        let left: Vec<Seat> = (0..players)
            .filter(|seat| state.folded >> seat & 1 == 0)
            .collect();
        if let [winner] = left[..] {
            self.nodes.push(node(PreflopNodeKind::Fold { winner }));
            return Ok(id);
        }
        let Some(seat) = self.next_to_act(state, after) else {
            let with_chips = left.iter().filter(|&&seat| !state.is_out(seat)).count();
            self.nodes.push(node(if with_chips >= 2 {
                PreflopNodeKind::Flop
            } else {
                PreflopNodeKind::Showdown
            }));
            return Ok(id);
        };

        let actions = self.actions(state, seat);
        self.nodes.push(node(PreflopNodeKind::Decision {
            seat,
            actions: actions.clone(),
            children: Vec::new(),
        }));
        let mut children = Vec::with_capacity(actions.len());
        for &action in &actions {
            let next = self.apply(state, seat, action);
            children.push(self.expand(&next, seat)?);
        }
        if let PreflopNodeKind::Decision { children: slot, .. } = &mut self.nodes[id].kind {
            *slot = children;
        }
        Ok(id)
    }

    /// Returns the actions of a seat, in the documented order.
    fn actions(&self, state: &State, seat: Seat) -> Vec<PreflopAction> {
        let players = self.config.players();
        let to_call = state.current - state.bets[seat];
        let behind = self.behind(state, seat);
        let all = state.bets[seat].saturating_add(behind);
        // A raise needs chips beyond a call and another player with chips
        // who can answer. A seat that has acted also needs a bet that has
        // grown by a full raise since then.
        let answer = (0..players).any(|other| other != seat && !state.is_out(other));
        let reopened = state.had_turn >> seat & 1 == 0
            || state.current - state.acted_at[seat] >= state.last_raise;
        let mut raises = Vec::new();
        if reopened && behind > to_call && answer {
            let sizes = &self.config.sizes[seat];
            let multiples: &[f64] = match state.raises {
                0 => &sizes.open,
                1 => &sizes.three_bet,
                2 => &sizes.four_bet,
                _ => &[],
            };
            let smallest = state.current.saturating_add(state.last_raise);
            let mut totals: Vec<u32> = multiples
                .iter()
                .map(|multiple| {
                    // The other players who put chips in: the seat does not
                    // count its own call. A caller who folded since still
                    // counts, because the chips of the call are in the pot.
                    let callers = (state.callers & !(1 << seat)).count_ones();
                    let factor = multiple + sizes.per_caller * f64::from(callers);
                    to_chips(f64::from(state.current) * factor).max(smallest)
                })
                .filter(|&total| total < all)
                .collect();
            // A sized raise that the stack does not cover is an all-in,
            // and after a 4-bet the all-in is the only raise. Sizes that
            // give the same chips are one raise.
            let covered = totals.len() == multiples.len();
            totals.sort_unstable();
            totals.dedup();
            raises.extend(totals.iter().map(|&total| PreflopAction::Raise(total)));
            if self.config.all_in || !covered || state.raises >= 3 {
                raises.push(PreflopAction::AllIn(all));
            }
        }
        let mut actions = Vec::new();
        if to_call == 0 {
            actions.push(PreflopAction::Check);
        } else {
            actions.push(PreflopAction::Fold);
            // Calling the largest forced bet before any raise is a limp. A
            // player who has no raise may always call.
            let forced = self.config.straddle.unwrap_or(self.config.big_blind);
            if state.current > forced || self.config.limp || raises.is_empty() {
                actions.push(PreflopAction::Call);
            }
        }
        actions.extend(raises);
        actions
    }

    /// Returns the state after an action of a seat.
    fn apply(&self, state: &State, seat: Seat, action: PreflopAction) -> State {
        let bit = 1 << seat;
        let mut next = *state;
        next.had_turn |= bit;
        match action {
            PreflopAction::Fold => next.folded |= bit,
            PreflopAction::Check => {}
            PreflopAction::Call => {
                let behind = self.behind(state, seat);
                let paid = (state.current - state.bets[seat]).min(behind);
                next.bets[seat] += paid;
                if paid == behind {
                    next.all_in |= bit;
                }
                next.callers |= bit;
            }
            PreflopAction::Raise(total) | PreflopAction::AllIn(total) => {
                let raise = total - state.current;
                next.bets[seat] = total;
                next.current = total;
                if matches!(action, PreflopAction::AllIn(_)) {
                    next.all_in |= bit;
                }
                if raise >= state.last_raise {
                    // A full raise: the next raise is sized one level up.
                    next.last_raise = raise;
                    next.raises = next.raises.saturating_add(1);
                    next.callers = 0;
                } else {
                    // An all-in for less: one more player in the pot.
                    next.callers |= bit;
                }
            }
        }
        next.acted_at[seat] = next.current;
        next
    }
}

/// Rounds a chip amount to whole chips. Values outside the range of `u32`
/// are clamped, and a value that is not a number becomes 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to the range of the integer before the cast"
)]
fn to_chips(amount: f64) -> u32 {
    if amount.is_nan() {
        return 0;
    }
    amount.round().clamp(0.0, f64::from(u32::MAX)) as u32
}
