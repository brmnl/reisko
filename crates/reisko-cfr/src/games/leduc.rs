use crate::{Game, Player, StateKind};

/// The rank characters of the six cards, in the order of their identifiers.
/// Cards 0 and 1 are the jacks, 2 and 3 the queens, 4 and 5 the kings.
const CARD_NAMES: [&str; 6] = ["Ja", "Jb", "Qa", "Qb", "Ka", "Kb"];

/// The number of cards in the deck.
const DECK: usize = 6;

/// The size of a bet or raise in the first and in the second round.
const BET_SIZES: [f64; 2] = [2.0, 4.0];

/// Leduc hold'em, a small poker game with two betting rounds.
///
/// The deck has six cards: two jacks, two queens and two kings. Each player
/// pays an ante of 1 and gets one private card. After the first betting
/// round one public card is dealt, and a second betting round follows. A bet
/// or raise is 2 in the first round and 4 in the second, and each round
/// allows one bet and one raise. The first player acts first in both rounds.
/// At showdown a player whose card pairs the public card wins. Otherwise the
/// higher card wins, and equal ranks split the pot.
///
/// Without a bet to face, action 0 is check and action 1 is bet. Facing a
/// bet, action 0 is fold, action 1 is call and action 2, where allowed, is
/// raise.
///
/// An information set key is the player's card, then the public card in the
/// second round, a colon and the actions of the rounds: `c` for check or
/// call, `b` for bet, `r` for raise and `f` for fold, with a slash between
/// the rounds. For example `Ka:b` is the second player with a king facing a
/// bet, and `KaQb:cbc/` is the first player to act in the second round.
///
/// The game has 936 information sets: 6 cards times 6 betting situations in
/// the first round, and 30 pairs of private and public card times 5 ways the
/// first round can end times 6 betting situations in the second round.
///
/// The game is from F. Southey, M. Bowling, B. Larson, C. Piccione, N. Burch,
/// D. Billings and C. Rayner, "Bayes' Bluff: Opponent Modelling in Poker",
/// Proceedings of the 21st Conference on Uncertainty in Artificial
/// Intelligence (UAI), 2005, pages 550-558.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LeducHoldem;

/// A state of Leduc hold'em.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeducState {
    /// The private cards of the first and the second player.
    private: Option<[usize; 2]>,
    /// The public card.
    public: Option<usize>,
    /// The actions of the first and of the second round.
    rounds: [String; 2],
}

/// Where a betting round stands.
enum Betting {
    /// A player decides among this many actions.
    Decision { player: Player, actions: usize },
    /// The round ended without a fold.
    Closed,
    /// The given player folded.
    Folded(Player),
}

/// Returns where a betting round stands after the given actions.
fn betting(history: &str) -> Betting {
    match history {
        "" | "br" => Betting::Decision {
            player: Player::First,
            actions: 2,
        },
        "c" | "cbr" => Betting::Decision {
            player: Player::Second,
            actions: 2,
        },
        "b" => Betting::Decision {
            player: Player::Second,
            actions: 3,
        },
        "cb" => Betting::Decision {
            player: Player::First,
            actions: 3,
        },
        "bf" | "cbrf" => Betting::Folded(Player::Second),
        "cbf" | "brf" => Betting::Folded(Player::First),
        _ => Betting::Closed,
    }
}

/// Returns what each player has put into the pot in one round.
fn round_chips(history: &str, bet: f64) -> [f64; 2] {
    let mut chips = [0.0, 0.0];
    for (index, action) in history.chars().enumerate() {
        let actor = index % 2;
        match action {
            'b' => chips[actor] = bet,
            'r' => chips[actor] = 2.0 * bet,
            // A check adds nothing, and a call matches the other player.
            'c' => chips[actor] = chips[1 - actor],
            _ => {}
        }
    }
    chips
}

impl LeducState {
    /// Returns what each player has put into the pot, including the ante.
    fn chips(&self) -> [f64; 2] {
        let first = round_chips(&self.rounds[0], BET_SIZES[0]);
        let second = round_chips(&self.rounds[1], BET_SIZES[1]);
        [1.0 + first[0] + second[0], 1.0 + first[1] + second[1]]
    }

    /// Returns the index of the round being played.
    fn round(&self) -> usize {
        usize::from(self.public.is_some())
    }
}

/// Returns the cards that are not dealt yet.
fn remaining(private: [usize; 2]) -> impl Iterator<Item = usize> {
    (0..DECK).filter(move |card| !private.contains(card))
}

impl Game for LeducHoldem {
    type State = LeducState;

    fn initial_state(&self) -> LeducState {
        LeducState {
            private: None,
            public: None,
            rounds: [String::new(), String::new()],
        }
    }

    fn kind(&self, state: &LeducState) -> StateKind {
        let Some(private) = state.private else {
            // 30 ordered pairs of different cards.
            return StateKind::Chance {
                probabilities: vec![1.0 / 30.0; DECK * (DECK - 1)],
            };
        };
        let round = state.round();
        let chips = state.chips();
        match betting(&state.rounds[round]) {
            Betting::Folded(Player::First) => StateKind::Terminal { utility: -chips[0] },
            Betting::Folded(Player::Second) => StateKind::Terminal { utility: chips[1] },
            Betting::Decision { player, actions } => {
                let card = CARD_NAMES[private[player.index()]];
                let info_set = match state.public {
                    None => format!("{card}:{}", state.rounds[0]),
                    Some(public) => format!(
                        "{card}{}:{}/{}",
                        CARD_NAMES[public], state.rounds[0], state.rounds[1]
                    ),
                };
                StateKind::Decision {
                    player,
                    actions,
                    info_set,
                }
            }
            Betting::Closed => match state.public {
                None => StateKind::Chance {
                    probabilities: vec![0.25; DECK - 2],
                },
                Some(public) => {
                    let ranks = [private[0] / 2, private[1] / 2];
                    let pairs = [ranks[0] == public / 2, ranks[1] == public / 2];
                    let utility = if ranks[0] == ranks[1] {
                        0.0
                    } else if pairs[0] || (!pairs[1] && ranks[0] > ranks[1]) {
                        chips[1]
                    } else {
                        -chips[0]
                    };
                    StateKind::Terminal { utility }
                }
            },
        }
    }

    fn next_state(&self, state: &LeducState, index: usize) -> LeducState {
        let mut next = state.clone();
        let Some(private) = state.private else {
            // Outcome `index` gives the first player card `index / 5` and the
            // second player one of the five other cards.
            let first = index / (DECK - 1);
            let second = (0..DECK)
                .filter(|&card| card != first)
                .nth(index % (DECK - 1))
                .unwrap_or(0);
            next.private = Some([first, second]);
            return next;
        };
        let round = state.round();
        match betting(&state.rounds[round]) {
            Betting::Decision { actions, .. } => {
                let facing_bet = actions == 3 || state.rounds[round].ends_with('r');
                let action = match (facing_bet, index) {
                    (false, 0) | (true, 1) => 'c',
                    (false, _) => 'b',
                    (true, 0) => 'f',
                    (true, _) => 'r',
                };
                next.rounds[round].push(action);
            }
            Betting::Closed => next.public = remaining(private).nth(index),
            Betting::Folded(_) => {}
        }
        next
    }
}
