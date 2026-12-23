use crate::{Game, Player, StateKind};

/// The three cards of Kuhn poker, from lowest to highest.
const CARDS: [char; 3] = ['J', 'Q', 'K'];

/// The six ways to deal one card to each player: the first player's card,
/// then the second player's card, as indices into [`CARDS`].
const DEALS: [[usize; 2]; 6] = [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]];

/// Kuhn poker, a three-card poker game with a known solution.
///
/// Each player pays an ante of 1 and gets one of the cards jack, queen and
/// king. The first player checks or bets 1. After a check, the second player
/// checks or bets 1, and after that bet the first player folds or calls.
/// After a bet by the first player, the second player folds or calls. A
/// player who folds loses the ante. Otherwise the higher card wins the pot.
///
/// At every decision, action 0 is the passive one (check or fold) and action
/// 1 is the aggressive one (bet or call). An information set key is the
/// player's card, a colon and the actions so far, for example `K:` at the
/// start or `Q:cb` for the first player with a queen after a check and a bet.
///
/// The value of the game for the first player is -1/18. The game is from
/// H. W. Kuhn, "A Simplified Two-Person Poker", Contributions to the Theory
/// of Games I, 1950.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KuhnPoker;

/// A state of Kuhn poker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KuhnState {
    /// The index of the deal in [`DEALS`], or `None` before the deal.
    deal: Option<usize>,
    /// The actions so far: `c` for check, `b` for bet, `f` for fold and
    /// another `c` for call.
    history: String,
}

impl Game for KuhnPoker {
    type State = KuhnState;

    fn initial_state(&self) -> KuhnState {
        KuhnState {
            deal: None,
            history: String::new(),
        }
    }

    fn kind(&self, state: &KuhnState) -> StateKind {
        let Some(cards) = state.deal.and_then(|deal| DEALS.get(deal)) else {
            return StateKind::Chance {
                probabilities: vec![1.0 / 6.0; DEALS.len()],
            };
        };
        let showdown = |stake: f64| {
            if cards[0] > cards[1] { stake } else { -stake }
        };
        let (player, utility) = match state.history.as_str() {
            "" | "cb" => (Some(Player::First), 0.0),
            "c" | "b" => (Some(Player::Second), 0.0),
            // Both check: the pot holds the two antes.
            "cc" => (None, showdown(1.0)),
            // A bet is called: each player has put in 2.
            "cbc" | "bc" => (None, showdown(2.0)),
            // The first player folds to a bet and loses the ante.
            "cbf" => (None, -1.0),
            // The second player folds to a bet and loses the ante.
            _ => (None, 1.0),
        };
        match player {
            Some(player) => StateKind::Decision {
                player,
                actions: 2,
                info_set: format!("{}:{}", CARDS[cards[player.index()]], state.history),
            },
            None => StateKind::Terminal { utility },
        }
    }

    fn next_state(&self, state: &KuhnState, index: usize) -> KuhnState {
        if state.deal.is_none() {
            return KuhnState {
                deal: Some(index),
                history: String::new(),
            };
        }
        let facing_bet = state.history.ends_with('b');
        let action = match (facing_bet, index) {
            (false, 0) => 'c',
            (false, _) => 'b',
            (true, 0) => 'f',
            (true, _) => 'c',
        };
        let mut history = state.history.clone();
        history.push(action);
        KuhnState {
            deal: state.deal,
            history,
        }
    }
}
