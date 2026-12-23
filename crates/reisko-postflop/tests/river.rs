//! Tests of river subgames: closed forms, errors and properties.

mod common;

use common::range;
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::{PostflopError, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{
    Action, BetSizes, BetTree, NodeKind, Position, Rake, Street, TreeConfig, TreeError,
};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn board() -> Vec<Card> {
    Card::parse_list("Ks 7d 4c 3h 2s").unwrap_or_default()
}

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

/// A tree in which only the player out of position can bet, with one size
/// and no raises: the half-street game.
fn half_street(pot: u32, bet_fraction: f64) -> Result<BetTree, TreeError> {
    BetTree::build(
        &TreeConfig::new(Street::River, pot, 100_000)
            .with_sizes_for(Street::River, OOP, BetSizes::new(&[bet_fraction], &[]))
            .with_sizes_for(Street::River, IP, BetSizes::none())
            .with_all_in(false)
            .with_max_raises(0),
    )
}

#[test]
fn the_half_street_game_matches_its_closed_form() {
    // The player out of position holds three kings with probability q and
    // queen high otherwise. The player in position holds top pair. With pot
    // P and bet B the closed form is: bluff with probability
    // q / (1 - q) * B / (P + B), call with probability P / (P + B), and the
    // bettor wins q * P + q * P * B / (P + B) of the pot on average. The
    // last value is the closed form of the half-street game of `reisko-cfr`
    // plus half the pot, because payoffs here include the starting pot.
    for (pot, fraction, nuts) in [
        (100, 1.0, 0.5),
        (100, 0.5, 0.5),
        (300, 2.0, 0.25),
        (90, 0.33, 0.4),
    ] {
        let tree = half_street(pot, fraction).unwrap();
        let subgame = Subgame::new(
            &board(),
            &range(&[("Kc Kd", nuts), ("Qh Jh", 1.0 - nuts)]),
            &range(&[("Ah Kh", 1.0)]),
            tree,
        )
        .unwrap();
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(4_000);

        let root = solver.strategy(0).unwrap();
        let Action::Bet(bet) = root.actions()[1] else {
            panic!("the second action is a bet");
        };
        let (pot, bet) = (f64::from(pot), f64::from(bet));
        let bluff = nuts / (1.0 - nuts) * bet / (pot + bet);
        let call = pot / (pot + bet);
        let value = nuts * pot + nuts * pot * bet / (pot + bet);

        let tolerance = 5e-3;
        assert!(solver.exploitability_share() < 1e-3);
        // The hands are in canonical order: three kings, then queen high.
        assert!(root.hand(0).unwrap()[1] > 1.0 - tolerance);
        assert!((root.hand(1).unwrap()[1] - bluff).abs() < tolerance);
        let (facing_bet, _) = child(&solver, 0, 1);
        let response = solver.strategy(facing_bet).unwrap();
        assert_eq!(response.actions(), [Action::Fold, Action::Call]);
        assert!((response.hand(0).unwrap()[1] - call).abs() < tolerance);
        assert!((solver.values()[0] - value).abs() < tolerance * pot);
    }
}

/// A small tree without bets.
fn check_only(street: Street) -> TreeConfig {
    TreeConfig::new(street, 100, 200)
        .with_sizes(&BetSizes::none())
        .with_all_in(false)
}

/// Returns the node that an action of a decision node leads to, and the
/// player who acts at the decision node.
fn child(solver: &Solver, node: usize, action: usize) -> (usize, Position) {
    match solver.subgame().tree().nodes()[node].kind() {
        NodeKind::Decision {
            player, children, ..
        } => (children[action], *player),
        other => panic!("expected a decision, found {other:?}"),
    }
}

#[test]
fn a_hand_that_always_wins_gets_the_pot() {
    // Three kings against a range that cannot beat them. Checking through
    // already wins the pot, so the value is at least the pot.
    let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 200)).unwrap();
    let subgame = Subgame::new(
        &board(),
        &range(&[("Kc Kd", 1.0)]),
        &range(&[("Ah Qh", 1.0), ("Qh Jh", 1.0)]),
        tree,
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(500);
    let values = solver.values();
    assert!(values[0] >= 100.0 - 1e-6);
    assert!((values[0] + values[1] - 100.0).abs() < 1e-6);
    assert_eq!(solver.hand_values(OOP).len(), 1);
    assert!((solver.hand_values(OOP)[0] - values[0]).abs() < 1e-6);
}

#[test]
fn a_new_solver_plays_uniformly() {
    let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 200)).unwrap();
    let subgame = Subgame::new(&board(), &notation("AA, KQs"), &notation("QQ, JTs"), tree).unwrap();
    let solver = Solver::new(subgame, Discount::dcfr());
    assert_eq!(solver.iterations(), 0);
    let root = solver.strategy(0).unwrap();
    assert_eq!(root.player(), OOP);
    let actions = root.actions().len();
    assert!(actions >= 2);
    for index in 0..actions {
        let probabilities = root.action(index).unwrap();
        assert_eq!(probabilities.len(), solver.subgame().hands(OOP).len());
        assert!(
            probabilities
                .iter()
                .all(|&p| (p - 1.0 / 3.0).abs() < 1e-12 || actions != 3)
        );
    }
    assert!(root.action(actions).is_none());
    assert!(root.hand(10_000).is_none());
    // Terminal nodes and unknown nodes have no strategy.
    assert!(solver.strategy(usize::MAX).is_none());
    let terminal = solver
        .subgame()
        .tree()
        .nodes()
        .iter()
        .position(reisko_tree::Node::is_terminal)
        .unwrap();
    assert!(solver.strategy(terminal).is_none());
}

#[test]
fn invalid_subgames_are_rejected() {
    let river = || BetTree::build(&TreeConfig::new(Street::River, 100, 200)).unwrap();
    let hands = range(&[("Kc Kd", 1.0)]);
    let other = range(&[("Ah Qh", 1.0)]);
    let error = |board: &str, first: &[WeightedHand], second: &[WeightedHand], tree: BetTree| {
        Subgame::new(&Card::parse_list(board).unwrap(), first, second, tree).unwrap_err()
    };

    assert_eq!(
        error("Ks 7d 4c 3h", &hands, &other, river()),
        PostflopError::BoardSize {
            expected: 5,
            found: 4
        }
    );
    assert_eq!(
        error("Ks 7d 4c 3h 3h", &hands, &other, river()),
        PostflopError::DuplicateCard(Card::parse_list("3h").unwrap()[0])
    );
    // A tree that starts on the turn needs four board cards.
    let turn = BetTree::build(&TreeConfig::new(Street::Turn, 100, 200)).unwrap();
    assert_eq!(
        error("Ks 7d 4c 3h 2s", &hands, &other, turn),
        PostflopError::BoardSize {
            expected: 4,
            found: 5
        }
    );
    // A tree that starts on the flop needs three board cards.
    let flop = BetTree::build(&check_only(Street::Flop)).unwrap();
    assert_eq!(
        error("Ks 7d 4c 3h", &hands, &other, flop),
        PostflopError::BoardSize {
            expected: 3,
            found: 4
        }
    );
    let raked = BetTree::build(
        &TreeConfig::new(Street::River, 100, 200).with_rake(Rake::new(0.05, 10, false).unwrap()),
    )
    .unwrap();
    assert_eq!(
        error("Ks 7d 4c 3h 2s", &hands, &other, raked),
        PostflopError::RakeNotSupported
    );
    // Every hand of the range holds a board card.
    assert_eq!(
        error("Ks 7d 4c 3h 2s", &range(&[("Ks Qs", 1.0)]), &other, river()),
        PostflopError::EmptyRange(OOP)
    );
    assert_eq!(
        error("Ks 7d 4c 3h 2s", &hands, &[], river()),
        PostflopError::EmptyRange(IP)
    );
    // The only hands of the two players share a card.
    assert_eq!(
        error(
            "Ks 7d 4c 3h 2s",
            &range(&[("Ah Qh", 1.0)]),
            &range(&[("Ah Jh", 1.0)]),
            river()
        ),
        PostflopError::NoCompatibleHands
    );
    let ace = Card::parse_list("Ah").unwrap()[0];
    assert_eq!(
        error("Ks 7d 4c 3h 2s", &[([ace, ace], 1.0)], &other, river()),
        PostflopError::InvalidHand(OOP)
    );
    assert_eq!(
        error(
            "Ks 7d 4c 3h 2s",
            &hands,
            &range(&[("Ah Qh", -1.0)]),
            river()
        ),
        PostflopError::InvalidWeight(IP)
    );
    assert_eq!(
        error(
            "Ks 7d 4c 3h 2s",
            &range(&[("Kc Kd", 1.0), ("Kd Kc", 1.0)]),
            &other,
            river()
        ),
        PostflopError::DuplicateHand(OOP)
    );
}

#[test]
fn board_cards_are_removed_from_the_ranges() {
    let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 200)).unwrap();
    let subgame = Subgame::new(&board(), &notation("random"), &notation("KK, AKs"), tree).unwrap();
    // 47 cards are left for the hands.
    assert_eq!(subgame.hands(OOP).len(), 47 * 46 / 2);
    // Three kings are left for pairs of kings, and three suits for ace-king.
    assert_eq!(subgame.hands(IP).len(), 3 + 3);
    for position in Position::ALL {
        for hand in subgame.hands(position) {
            assert!(hand.iter().all(|card| !board().contains(card)));
            assert!(hand[0] > hand[1]);
        }
        assert!(
            subgame
                .hands(position)
                .windows(2)
                .all(|pair| pair[0] > pair[1])
        );
        assert_eq!(
            subgame.hands(position).len(),
            subgame.weights(position).len()
        );
    }
    assert_eq!(subgame.board(), board());
    assert!((subgame.starting_pot() - 100.0).abs() < 1e-12);
}

#[test]
fn full_ranges_converge() {
    let tree = BetTree::build(&TreeConfig::new(Street::River, 1_000, 2_000).with_max_raises(1));
    let subgame = Subgame::new(
        &board(),
        &notation("random"),
        &notation("random"),
        tree.unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    let start = solver.exploitability_share();
    solver.run(60);
    let share = solver.exploitability_share();
    assert!(share < start / 10.0, "{share} after {start}");
    assert!(share < 0.02, "{share}");
    // The same ranges on both sides: the player in position does at least
    // as well as the player out of position.
    let values = solver.values();
    assert!((values[0] + values[1] - 1_000.0).abs() < 1e-3);
    assert!(values[1] > values[0] - 2.0 * solver.exploitability());
}

fn small_range() -> impl Strategy<Value = Vec<WeightedHand>> {
    proptest::sample::subsequence(
        vec![
            "AA", "KK", "QQ", "77", "AKs", "AQo", "QJs", "98s", "65s", "A5s", "KQo", "T9o",
        ],
        1..=5,
    )
    .prop_map(|classes| notation(&classes.join(", ")))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn strategies_sum_to_one_and_runs_are_reproducible(
        out_of_position in small_range(),
        in_position in small_range(),
        iterations in 1u64..30,
    ) {
        let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 300).with_max_raises(1)).unwrap();
        let Ok(subgame) = Subgame::new(&board(), &out_of_position, &in_position, tree) else {
            return Ok(());
        };
        let mut solver = Solver::new(subgame.clone(), Discount::dcfr());
        solver.run(iterations);
        let mut again = Solver::new(subgame, Discount::dcfr());
        again.run(iterations);

        for node in 0..solver.subgame().tree().len() {
            let Some(strategy) = solver.strategy(node) else { continue; };
            let repeated = again.strategy(node);
            prop_assert_eq!(Some(&strategy), repeated.as_ref());
            for hand in 0..solver.subgame().hands(strategy.player()).len() {
                let probabilities = strategy.hand(hand).unwrap();
                let sum: f64 = probabilities.iter().sum();
                prop_assert!((sum - 1.0).abs() < 1e-9);
                prop_assert!(probabilities.iter().all(|&p| (0.0..=1.0 + 1e-12).contains(&p)));
            }
        }
        prop_assert!(solver.exploitability() >= -1e-6);
        let values = solver.values();
        prop_assert!((values[0] + values[1] - 100.0).abs() < 1e-6);
        let best = solver.best_response_values();
        prop_assert!(best[0] >= values[0] - 1e-6 && best[1] >= values[1] - 1e-6);
    }

    #[test]
    fn exploitability_falls_over_many_iterations(
        out_of_position in small_range(),
        in_position in small_range(),
    ) {
        let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 300).with_max_raises(1)).unwrap();
        let Ok(subgame) = Subgame::new(&board(), &out_of_position, &in_position, tree) else {
            return Ok(());
        };
        let mut solver = Solver::new(subgame, Discount::dcfr());
        let start = solver.exploitability();
        solver.run(400);
        let end = solver.exploitability();
        prop_assert!(end <= start + 1e-9);
        prop_assert!(end < 1.0, "{} chips of a pot of 100 after 400 iterations", end);
    }
}
