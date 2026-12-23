//! Tests of node locking: a fixed strategy at chosen decisions.

mod common;

use common::{Explicit, range, transfer};
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits, Player};
use reisko_eval::WeightedHand;
use reisko_postflop::{PostflopError, SolveOptions, Solver, Storage, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetSizes, BetTree, NodeId, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

/// Three kings a quarter of the time and queen high otherwise, against top
/// pair. The pot is 100 and the only bet is 50, by the player out of
/// position.
fn half_street() -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::River, 100, 100_000)
        .with_sizes_for(Street::River, OOP, BetSizes::new(&[0.5], &[]))
        .with_sizes_for(Street::River, IP, BetSizes::none())
        .with_all_in(false)
        .with_max_raises(0);
    Ok(Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &range(&[("Kc Kd", 0.25), ("Qh Jh", 0.75)]),
        &range(&[("Ah Kh", 1.0)]),
        BetTree::build(&config)?,
    )?)
}

/// Returns the node that an action of a decision node leads to.
fn child(subgame: &Subgame, node: NodeId, action: usize) -> Option<NodeId> {
    match subgame.tree().nodes().get(node)?.kind() {
        NodeKind::Decision { children, .. } => children.get(action).copied(),
        _ => None,
    }
}

#[test]
fn a_caller_who_never_folds_is_not_bluffed() {
    // Top pair is locked to call every bet. The best answer is to bet three
    // kings and to check queen high. Three kings then win 150:
    // 0.25 * 150 = 37.5. Top pair wins the pot of 100 against queen high
    // and loses 50 against three kings: 0.75 * 100 - 0.25 * 50 = 62.5.
    let subgame = half_street().unwrap();
    let facing_bet = child(&subgame, 0, 1).unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    assert!(!solver.is_locked(facing_bet, &[]));
    solver.lock_all_hands(facing_bet, &[], &[0.0, 1.0]).unwrap();
    assert!(solver.is_locked(facing_bet, &[]));
    assert!(!solver.is_locked(0, &[]));
    solver.run(600);

    // The locked decision is as it was set.
    assert_eq!(
        solver.strategy(facing_bet).unwrap().hand(0).unwrap(),
        [0.0, 1.0]
    );
    let root = solver.strategy(0).unwrap();
    assert!(root.hand(0).unwrap()[1] > 0.99);
    assert!(root.hand(1).unwrap()[1] < 0.01);
    let values = solver.values();
    assert!((values[0] - 37.5).abs() < 0.2);
    assert!((values[1] - 62.5).abs() < 0.2);
    // The locked player cannot change the locked decision, so there is
    // nothing left to gain for either player.
    let gains = solver.gains();
    assert!(gains[0] >= -1e-9 && gains[0] < 0.05);
    assert!(gains[1].abs() < 1e-9);
    assert!(solver.exploitability_share() < 0.001);
    // Without the lock, top pair would gain by folding to a bet that is
    // never a bluff: 0.75 * 100 = 75 instead of 62.5.
    assert!(solver.unlock(facing_bet, &[]));
    assert!(!solver.unlock(facing_bet, &[]));
    assert!((solver.gains()[1] - 12.5).abs() < 0.2);
}

#[test]
fn a_caller_who_always_folds_is_always_bluffed() {
    // Top pair is locked to fold to every bet. Every hand bets and wins the
    // pot of 100.
    let subgame = half_street().unwrap();
    let facing_bet = child(&subgame, 0, 1).unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.lock(facing_bet, &[], &[1.0, 0.0]).unwrap();
    solver.run(600);
    let root = solver.strategy(0).unwrap();
    assert!(root.hand(1).unwrap()[1] > 0.99);
    let values = solver.values();
    assert!((values[0] - 100.0).abs() < 0.2);
    assert!(values[1].abs() < 0.2);
    // The hand values of the locked player follow the lock too.
    assert!(solver.hand_values(IP)[0].abs() < 0.2);
}

#[test]
fn a_bettor_who_always_bets_is_always_called() {
    // The player out of position is locked to bet every hand: three kings a
    // quarter of the time and a bluff otherwise. A call wins 150 against
    // the bluff and loses 50 against three kings:
    // 0.75 * 150 - 0.25 * 50 = 100, so top pair always calls. The bettor
    // wins 0.25 * 150 - 0.75 * 50 = 0.
    let subgame = half_street().unwrap();
    let facing_bet = child(&subgame, 0, 1).unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    // By action, then by hand: both hands check with 0 and bet with 1.
    solver.lock(0, &[], &[0.0, 0.0, 1.0, 1.0]).unwrap();
    let report = solver.solve(&SolveOptions::new().with_target(0.0001));
    assert!(report.converged());
    assert_eq!(solver.strategy(0).unwrap().hand(1).unwrap(), [0.0, 1.0]);
    assert!(solver.strategy(facing_bet).unwrap().hand(0).unwrap()[1] > 0.99);
    assert!(report.values()[0].abs() < 0.1);
    assert!((report.values()[1] - 100.0).abs() < 0.1);
    // A different lock for each hand: three kings always bet, queen high
    // bets half the time.
    let mut solver = Solver::new(half_street().unwrap(), Discount::dcfr());
    solver.lock(0, &[], &[0.0, 0.5, 1.0, 0.5]).unwrap();
    solver.run(50);
    let root = solver.strategy(0).unwrap();
    assert_eq!(root.hand(0).unwrap(), [0.0, 1.0]);
    assert_eq!(root.hand(1).unwrap(), [0.5, 0.5]);
}

#[test]
fn locked_solves_agree_with_the_generic_engine() {
    // A turn game with locks on the turn and on one river card, with full
    // and with compact storage.
    for storage in [Storage::Full, Storage::Compact] {
        let config = TreeConfig::new(Street::Turn, 100, 150)
            .with_sizes(&BetSizes::new(&[0.75], &[]))
            .with_max_raises(0);
        let subgame = Subgame::new(
            &cards("Ks 7d 4c 3h"),
            &range(&[
                ("Kc Kd", 1.0),
                ("6h 5h", 1.0),
                ("Ah Qh", 0.5),
                ("Td 9d", 1.0),
            ]),
            &range(&[
                ("Ad Kh", 1.0),
                ("7h 7c", 0.5),
                ("Qh Jh", 1.0),
                ("9c 8c", 1.0),
            ]),
            BetTree::build(&config).unwrap(),
        )
        .unwrap()
        .with_storage(storage);
        assert_eq!(subgame.symmetry_count(), 1);
        let nodes = subgame.tree().nodes();
        let river_node = nodes
            .iter()
            .position(|node| {
                node.street() == Street::River && matches!(node.kind(), NodeKind::Decision { .. })
            })
            .unwrap();
        let NodeKind::Decision {
            player: river_player,
            children,
            ..
        } = nodes[river_node].kind()
        else {
            panic!("a decision");
        };
        let (river_player, river_actions) = (*river_player, children.len());
        let NodeKind::Decision {
            children: root_children,
            ..
        } = nodes[0].kind()
        else {
            panic!("a decision");
        };
        let root_actions = root_children.len();

        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
        // The first player bets the turn a third of the time with every
        // hand, and the river decision is locked on one card only.
        let mut at_root = vec![0.0; root_actions];
        at_root[0] = 2.0 / 3.0;
        at_root[root_actions - 1] = 1.0 / 3.0;
        solver.lock_all_hands(0, &[], &at_root).unwrap();
        let mut on_river = vec![0.0; river_actions];
        on_river[river_actions - 1] = 1.0;
        solver
            .lock_all_hands(river_node, &cards("2s"), &on_river)
            .unwrap();
        assert!(solver.is_locked(river_node, &cards("2s")));
        assert!(!solver.is_locked(river_node, &cards("2d")));
        solver.run(40);

        // The locked decisions are as they were set, and the same decision
        // on another river card is free.
        let hands = solver.subgame().hands(OOP).len();
        for hand in 0..hands {
            let probabilities = solver.strategy(0).unwrap().hand(hand).unwrap();
            assert!((probabilities[0] - 2.0 / 3.0).abs() < 1e-4);
        }
        let locked = solver.strategy_at(river_node, &cards("2s")).unwrap();
        assert!((locked.hand(0).unwrap()[river_actions - 1] - 1.0).abs() < 1e-9);
        let free = solver.strategy_at(river_node, &cards("2d")).unwrap();
        assert!(free.hand(0).unwrap()[river_actions - 1] < 0.999);

        // The generic engine plays the same strategy in the full game. It
        // gives the same values, and the same best response to the player
        // who is not locked on the turn. For the locked player its best
        // response is free to change the locked decisions, so it is at
        // least as large.
        let pot = solver.subgame().starting_pot();
        let explicit = Explicit::new(solver.subgame());
        let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(30_000_000)).unwrap();
        let strategy = transfer(&solver, &tree);
        let values = solver.values();
        assert!((tree.value(&strategy).unwrap() + pot / 2.0 - values[0]).abs() < 1e-7);
        let best = solver.best_response_values();
        let generic = [
            tree.best_response_value(&strategy, Player::First).unwrap() + pot / 2.0,
            tree.best_response_value(&strategy, Player::Second).unwrap() + pot / 2.0,
        ];
        assert!(generic[0] >= best[0] - 1e-9);
        if river_player == OOP {
            // Only the first player is locked.
            assert!((generic[1] - best[1]).abs() < 1e-7);
        } else {
            assert!(generic[1] >= best[1] - 1e-9);
        }
        assert!(best[0] >= values[0] - 1e-9 && best[1] >= values[1] - 1e-9);
    }
}

#[test]
fn invalid_locks_are_rejected() {
    let subgame = half_street().unwrap();
    let facing_bet = child(&subgame, 0, 1).unwrap();
    let fold = child(&subgame, facing_bet, 0).unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());

    // Not a decision, no such node, and a board that does not fit.
    for (node, dealt) in [(fold, Vec::new()), (10_000, Vec::new()), (0, cards("9d"))] {
        assert_eq!(
            solver.lock_all_hands(node, &dealt, &[0.5, 0.5]),
            Err(PostflopError::NoSuchDecision)
        );
        assert_eq!(
            solver.lock(node, &dealt, &[0.5, 0.5]),
            Err(PostflopError::NoSuchDecision)
        );
        assert!(!solver.is_locked(node, &dealt));
        assert!(!solver.unlock(node, &dealt));
    }
    // The root has two actions and two hands: four probabilities.
    for strategy in [
        vec![0.5, 0.5],
        vec![0.5, 0.5, 0.5, 0.5, 0.0],
        vec![0.5, 0.5, 0.5, 0.6],
        vec![1.5, 0.5, -0.5, 0.5],
        vec![f64::NAN, 0.5, 0.5, 0.5],
        vec![0.0, 0.0, 0.0, 0.0],
    ] {
        assert_eq!(
            solver.lock(0, &[], &strategy),
            Err(PostflopError::InvalidStrategy)
        );
    }
    assert_eq!(
        solver.lock_all_hands(0, &[], &[0.3, 0.3]),
        Err(PostflopError::InvalidStrategy)
    );
    assert!(!solver.is_locked(0, &[]));
    for error in [
        PostflopError::NoSuchDecision,
        PostflopError::InvalidStrategy,
        PostflopError::LockWithIsomorphism,
    ] {
        assert!(error.to_string().len() > 10);
    }
}

#[test]
fn a_lock_needs_a_subgame_without_suit_symmetries() {
    // Four spades on the board and ranges that treat all suits alike: one
    // solved river card stands for three.
    let game = || {
        let config = TreeConfig::new(Street::Turn, 100, 150)
            .with_sizes(&BetSizes::new(&[0.75], &[]))
            .with_max_raises(0);
        Subgame::new(
            &cards("Ks 7s 4s 2s"),
            &notation("QQ, AJs, 98s"),
            &notation("TT, AQs"),
            BetTree::build(&config).unwrap(),
        )
        .unwrap()
    };
    assert!(game().symmetry_count() > 1);
    let mut solver = Solver::new(game(), Discount::dcfr());
    let actions = solver.strategy(0).unwrap().actions().len();
    let mut check = vec![0.0; actions];
    check[0] = 1.0;
    assert_eq!(
        solver.lock_all_hands(0, &[], &check),
        Err(PostflopError::LockWithIsomorphism)
    );
    // Without isomorphism the same lock is accepted.
    let mut solver = Solver::new(game().with_isomorphism(false), Discount::dcfr());
    solver.lock_all_hands(0, &[], &check).unwrap();
    solver.run(5);
    assert!((solver.strategy(0).unwrap().hand(0).unwrap()[0] - 1.0).abs() < 1e-9);
}
