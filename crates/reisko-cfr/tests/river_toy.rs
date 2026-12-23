//! A river toy game built from real cards and the hand evaluator.
//!
//! It is the half-street game with actual hands: on a fixed board the bettor
//! holds one of several hands, and the caller holds one fixed hand. The
//! winner of a showdown comes from the hand evaluator. With one hand that
//! beats the caller and one that loses to it, the solution must match the
//! closed form of the half-street game.

use reisko_cards::Card;
use reisko_cfr::{CfrError, Discount, Game, GameTree, Limits, Player, Solver, StateKind};
use reisko_eval::{EvaluateError, evaluate};

/// The river game. The state is the list of choices so far: the index of the
/// bettor's hand, the bettor's action and the caller's action.
struct RiverToy {
    board: Vec<Card>,
    /// The bettor's possible hands with their probabilities.
    bettor: Vec<([Card; 2], f64)>,
    caller: [Card; 2],
    pot: f64,
    bet: f64,
}

impl RiverToy {
    /// Returns the bettor's result of a showdown for the given amount: the
    /// amount if the bettor wins, its negative if the caller wins, 0 for a
    /// split.
    fn showdown(&self, hand: [Card; 2], amount: f64) -> Result<f64, EvaluateError> {
        let with_board = |hole: [Card; 2]| {
            let mut cards = self.board.clone();
            cards.extend_from_slice(&hole);
            evaluate(&cards)
        };
        let bettor = with_board(hand)?;
        let caller = with_board(self.caller)?;
        Ok(match bettor.cmp(&caller) {
            std::cmp::Ordering::Greater => amount,
            std::cmp::Ordering::Less => -amount,
            std::cmp::Ordering::Equal => 0.0,
        })
    }
}

impl Game for RiverToy {
    type State = Vec<usize>;

    fn initial_state(&self) -> Vec<usize> {
        Vec::new()
    }

    fn kind(&self, state: &Vec<usize>) -> StateKind {
        let half_pot = self.pot / 2.0;
        // An invalid hand gives a utility that the tree builder rejects.
        let showdown = |hand: usize, amount: f64| StateKind::Terminal {
            utility: self
                .showdown(self.bettor[hand].0, amount)
                .unwrap_or(f64::NAN),
        };
        match state[..] {
            [] => StateKind::Chance {
                probabilities: self.bettor.iter().map(|&(_, weight)| weight).collect(),
            },
            [hand] => StateKind::Decision {
                player: Player::First,
                actions: 2,
                info_set: format!("{}{}", self.bettor[hand].0[0], self.bettor[hand].0[1]),
            },
            // The bettor checks.
            [hand, 0] => showdown(hand, half_pot),
            [_, _] => StateKind::Decision {
                player: Player::Second,
                actions: 2,
                info_set: "bet".to_string(),
            },
            // The caller folds.
            [_, _, 0] => StateKind::Terminal { utility: half_pot },
            [hand, ..] => showdown(hand, half_pot + self.bet),
        }
    }

    fn next_state(&self, state: &Vec<usize>, index: usize) -> Vec<usize> {
        let mut next = state.clone();
        next.push(index);
        next
    }
}

fn hand(codes: &str) -> [Card; 2] {
    let cards = Card::parse_list(codes).unwrap_or_default();
    [cards[0], cards[1]]
}

fn solve(game: &RiverToy) -> Result<Solver, CfrError> {
    let tree = GameTree::build(game, Limits::new())?;
    let mut solver = Solver::new(tree, Discount::dcfr());
    solver.run(5_000);
    Ok(solver)
}

/// The probability of betting or calling at an information set.
fn aggressive(solver: &Solver, info_set: &str) -> f64 {
    solver
        .average_strategy()
        .get(info_set)
        .and_then(|probabilities| probabilities.get(1).copied())
        .unwrap_or(f64::NAN)
}

#[test]
fn a_set_or_a_missed_draw_against_top_pair() {
    // On Ks 7d 4c 3h 2s the caller holds top pair with an ace. The bettor
    // holds three kings, which wins, or queen high, which loses.
    for (pot, bet, nuts) in [(1.0, 1.0, 0.5), (10.0, 5.0, 0.5), (4.0, 8.0, 0.25)] {
        let game = RiverToy {
            board: Card::parse_list("Ks 7d 4c 3h 2s").unwrap(),
            bettor: vec![(hand("Kc Kd"), nuts), (hand("Qh Jh"), 1.0 - nuts)],
            caller: hand("Ah Kh"),
            pot,
            bet,
        };
        let solver = solve(&game).unwrap();

        // The closed form of the half-street game.
        let bluff = nuts / (1.0 - nuts) * bet / (pot + bet);
        let call = pot / (pot + bet);
        let value = (2.0 * nuts - 1.0) * pot / 2.0 + nuts * pot * bet / (pot + bet);

        let tolerance = 5e-3;
        assert!(solver.exploitability() < 1e-3 * pot);
        assert!(aggressive(&solver, "KcKd") > 1.0 - tolerance);
        assert!((aggressive(&solver, "QhJh") - bluff).abs() < tolerance);
        assert!((aggressive(&solver, "bet") - call).abs() < tolerance);
        assert!((solver.value() - value).abs() < tolerance * pot);
    }
}

#[test]
fn a_hand_that_ties_never_gains_from_betting() {
    // The board is a straight flush, so every hand plays the board and the
    // pot is split. Betting cannot win more than checking.
    let game = RiverToy {
        board: Card::parse_list("9s 8s 7s 6s 5s").unwrap(),
        bettor: vec![(hand("Ac Ad"), 0.5), (hand("2c 3d"), 0.5)],
        caller: hand("Kh Kd"),
        pot: 2.0,
        bet: 2.0,
    };
    let solver = solve(&game).unwrap();
    assert!(solver.value().abs() < 1e-2);
    assert!(solver.exploitability() < 1e-2);
}

#[test]
fn a_duplicate_card_is_rejected() {
    let game = RiverToy {
        board: Card::parse_list("Ks 7d 4c 3h 2s").unwrap(),
        bettor: vec![(hand("Ks Kd"), 1.0)],
        caller: hand("Ah Kh"),
        pot: 1.0,
        bet: 1.0,
    };
    assert_eq!(
        GameTree::build(&game, Limits::new()).map(|_| ()),
        Err(CfrError::InvalidUtility)
    );
}
