//! Fixture tests for edge inputs: hands that every hand of the other
//! player blocks, a solve that is stopped and goes on, and simplified
//! strategies with locked decisions.

mod common;

use common::range;
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, Simplification, SolveOptions, Solver, Subgame};
use reisko_tree::{BetSizes, BetTree, NodeId, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

/// A river tree with one bet of half the pot of 100.
fn one_bet() -> Result<BetTree, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::River, 100, 1_000)
        .with_sizes(&BetSizes::new(&[0.5], &[]))
        .with_all_in(false)
        .with_max_raises(0);
    Ok(BetTree::build(&config)?)
}

#[test]
fn ranges_that_always_share_a_card_are_refused_with_any_weights() -> TestResult {
    // Every hand of the player in position holds the ace or the king of
    // hearts. With weights such as 0.1, 0.2 and 0.3, the sums over the
    // hands do not cancel to exactly 0 in binary.
    let board = cards("Ts 7d 4c 3h 2s");
    for weights in [
        [0.1, 0.2, 0.3],
        [0.3, 0.2, 0.1],
        [1.0, 1.0, 1.0],
        [0.7, 0.1, 0.9],
    ] {
        let other = range(&[
            ("Ah Qd", weights[0]),
            ("Ah Jd", weights[1]),
            ("Kh Qc", weights[2]),
        ]);
        let result = Subgame::new(&board, &range(&[("Ah Kh", 1.0)]), &other, one_bet()?);
        assert!(
            matches!(result, Err(PostflopError::NoCompatibleHands)),
            "{weights:?}"
        );
        let result = Subgame::new(&board, &other, &range(&[("Ah Kh", 1.0)]), one_bet()?);
        assert!(
            matches!(result, Err(PostflopError::NoCompatibleHands)),
            "{weights:?}"
        );
    }
    Ok(())
}

#[test]
fn a_hand_that_every_other_hand_blocks_has_the_value_zero() -> TestResult {
    // Ace-king of hearts shares a card with every hand of the other
    // player. The sevens share none.
    let subgame = Subgame::new(
        &cards("Ts 7d 4c 3h 2s"),
        &range(&[("Ah Kh", 1.0), ("7c 7h", 1.0)]),
        &range(&[("Ah Qd", 0.1), ("Ah Jd", 0.2), ("Kh Qc", 0.3)]),
        one_bet()?,
    )?;
    let nodes = subgame.tree().len();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    for iterations in [0, 1, 49] {
        solver.run(iterations);
        let values = solver.hand_values(OOP);
        assert!(values[0] == 0.0, "{values:?}");
        // Three sevens win at least the pot.
        assert!(
            values[1] >= 100.0 - 1e-9 && values[1] <= 1_100.0,
            "{values:?}"
        );
        for node in 0..nodes {
            for values in [
                solver.hand_values_at(node, &[], OOP),
                solver.best_response_hand_values_at(node, &[], OOP),
            ]
            .into_iter()
            .flatten()
            {
                assert!(values[0] == 0.0, "node {node}: {values:?}");
                assert!(values[1].is_finite() && values[1].abs() <= 1_100.0);
            }
            if let Some(values) = solver.action_values_at(node, &[])
                && values.player() == OOP
            {
                let of_hand = values.hand(0).ok_or("the hand has values")?;
                assert!(of_hand.iter().all(|value| *value == 0.0), "node {node}");
            }
        }
        // The other player meets the sevens only, with every hand.
        for value in solver.hand_values(IP) {
            assert!(value.is_finite() && value.abs() <= 1_100.0);
        }
    }
    Ok(())
}

#[test]
fn a_hand_that_every_other_hand_blocks_learns_nothing() -> TestResult {
    // Ace-king of hearts shares a card with every hand of the other
    // player, whose weights do not add up to round numbers. Every value of
    // the hand in an iteration is exactly 0, so its regrets stay 0 and it
    // plays every action equally often to the end. If rounding were left
    // of the sums of the other player's reach, the hand would follow it:
    // regrets are compared with each other, however small they are.
    let other = range(&[
        ("Ah Qd", 0.1),
        ("Ah Jd", 0.2),
        ("Kh Qc", 0.3),
        ("Ah 9d", 0.7),
        ("Kh 9c", 0.9),
        ("Ah 8d", 0.35),
        ("Kh 8c", 0.55),
        ("Ah 6d", 0.15),
        ("Kh 6c", 0.45),
        ("Ah 5d", 0.65),
        ("Kh 5c", 0.85),
    ]);
    let config = TreeConfig::new(Street::River, 100, 1_000)
        .with_sizes(&BetSizes::new(&[0.5, 1.0], &[1.0]))
        .with_max_raises(1);
    let subgame = Subgame::new(
        &cards("Ts 7d 4c 3h 2s"),
        &range(&[("Ah Kh", 1.0), ("7c 7h", 0.6), ("Qs Js", 0.8)]),
        &other,
        BetTree::build(&config)?,
    )?;
    let nodes = subgame.tree().len();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(200);
    let mut learned = 0;
    for node in 0..nodes {
        let Some(strategy) = solver.strategy(node) else {
            continue;
        };
        let NodeKind::Decision { player, .. } = solver.subgame().tree().nodes()[node].kind() else {
            continue;
        };
        if *player != OOP {
            continue;
        }
        let of_hand = strategy.hand(0).ok_or("the hand has a strategy")?;
        let uniform = 1.0 / f64::from(u32::try_from(of_hand.len())?);
        for probability in &of_hand {
            assert!(
                (probability - uniform).abs() < 1e-6,
                "node {node}: {of_hand:?}"
            );
        }
        // The other hands of the player do learn.
        let sevens = strategy.hand(1).ok_or("the hand has a strategy")?;
        learned += usize::from(sevens.iter().any(|share| *share > 0.9));
    }
    assert!(learned > 0);
    Ok(())
}

#[test]
fn a_hand_that_fits_one_hand_of_a_tiny_weight_keeps_its_value() -> TestResult {
    // Ace-king of hearts shares a card with the heavy hand of the other
    // player and none with the sevens, however small their weight is.
    let board = cards("Ts 7d 4c 3h 2s");
    for weight in [1e-3, 1e-11, 1e-13, 1e-20, 1e-200] {
        let other = range(&[("Ah Qd", 1.0), ("7c 7h", weight)]);
        // Alone, the hand is a range with a deal.
        let alone = Subgame::new(&board, &range(&[("Ah Kh", 1.0)]), &other, one_bet()?);
        assert!(alone.is_ok(), "{weight}");
        // Next to another hand, it is valued against the sevens: it loses
        // the showdown and a bet that is called, and wins the pot when a
        // bet makes them fold. Without the count of the hands one by one,
        // a weight below a part in a trillion gave the value 0.
        let subgame = Subgame::new(
            &board,
            &range(&[("Ah Kh", 1.0), ("Kc Kd", 1.0)]),
            &other,
            one_bet()?,
        )?;
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(30);
        let values = solver.hand_values(OOP);
        assert!(
            values[0] > -51.0 && values[0] < 101.0 && values[0].abs() > 1e-6,
            "{weight}: {values:?}"
        );
        // With a weight this small the other hand meets the ace-queen
        // almost always. The value of ace-king does not depend on it.
        let again = solver.hand_values_at(0, &[], OOP).ok_or("the root")?;
        assert!((again[0] - values[0]).abs() < 1e-6, "{weight}");
    }
    Ok(())
}

#[test]
fn a_showdown_against_one_hand_of_a_tiny_weight_is_exact() -> TestResult {
    // No bets: every hand is worth its share of the pot of 100 at the
    // showdown. Ace-king of hearts can only meet nine-eight, which it
    // beats, so it is worth the pot, however rare nine-eight is.
    let config = TreeConfig::new(Street::River, 100, 1_000)
        .with_sizes(&BetSizes::none())
        .with_all_in(false);
    for weight in [1.0, 1e-9, 1e-11, 1e-13, 1e-15, 3e-16, 1e-16, 1e-30, 1e-200] {
        let subgame = Subgame::new(
            &cards("Ts 7d 4c 3h 2s"),
            &range(&[("Ah Kh", 1.0), ("Qc Qs", 1.0)]),
            &range(&[("Ah Qd", 1.0), ("9c 8c", weight)]),
            BetTree::build(&config)?,
        )?;
        let solver = Solver::new(subgame, Discount::dcfr());
        let values = solver.hand_values(OOP);
        assert!((values[0] - 100.0).abs() < 1e-9, "{weight}: {values:?}");
        let again = solver.hand_values_at(0, &[], OOP).ok_or("the root")?;
        assert!((again[0] - 100.0).abs() < 1e-9, "{weight}: {again:?}");
        // The queens beat both hands of the other player.
        assert!((values[1] - 100.0).abs() < 1e-9, "{weight}: {values:?}");
    }
    Ok(())
}

/// Returns the node that an action of a decision node leads to.
fn child(subgame: &Subgame, node: NodeId, action: usize) -> Option<NodeId> {
    match subgame.tree().nodes().get(node)?.kind() {
        NodeKind::Decision { children, .. } => children.get(action).copied(),
        _ => None,
    }
}

#[test]
fn a_simplified_strategy_keeps_a_locked_decision() -> TestResult {
    // Three kings a quarter of the time and queen high otherwise bet 50
    // into 100 against top pair, which is known to fold 40 percent.
    let config = TreeConfig::new(Street::River, 100, 100_000)
        .with_sizes_for(Street::River, OOP, BetSizes::new(&[0.5], &[]))
        .with_sizes_for(Street::River, IP, BetSizes::none())
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &range(&[("Kc Kd", 0.25), ("Qh Jh", 0.75)]),
        &range(&[("Ah Kh", 1.0)]),
        BetTree::build(&config)?,
    )?;
    let facing_bet = child(&subgame, 0, 1).ok_or("the bet leads to a decision")?;
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.lock_all_hands(facing_bet, &[], &[0.4, 0.6])?;
    solver.run(300);
    let locked = solver.strategy_at(facing_bet, &[]);
    let exploitability = solver.exploitability();
    for simplification in [Simplification::Pure, Simplification::OneSize] {
        let simple = solver.simplify(simplification);
        assert_eq!(
            simple.strategy_at(facing_bet, &[]),
            locked,
            "{simplification:?}"
        );
        // The other player's best answer to the lock is pure already, so
        // nothing is lost.
        assert!(simple.accuracy_loss() < 1e-3, "{}", simple.accuracy_loss());
        assert!((simple.full_exploitability() - exploitability).abs() < 1e-12);
    }
    // Without the lock the same decision is made pure.
    assert!(solver.unlock(facing_bet, &[]));
    let simple = solver.simplify(Simplification::Pure);
    let strategy = simple.strategy_at(facing_bet, &[]).ok_or("a decision")?;
    let of_hand = strategy.hand(0).ok_or("the hand has a strategy")?;
    assert!(
        of_hand
            .iter()
            .all(|probability| probability.abs() < 1e-12 || (probability - 1.0).abs() < 1e-12)
    );
    Ok(())
}

/// The game of the examples: three hands each on a river.
fn small() -> Result<Subgame, Box<dyn std::error::Error>> {
    Ok(Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &range(&[("Kc Kd", 1.0), ("Ah Qh", 1.0), ("Qh Jh", 1.0)]),
        &range(&[("Ad Kh", 1.0), ("7h 7c", 1.0), ("9h 8h", 1.0)]),
        BetTree::build(&TreeConfig::new(Street::River, 100, 200))?,
    )?)
}

#[test]
fn a_solve_that_was_stopped_anywhere_goes_on_to_the_same_result() -> TestResult {
    // A target that the solve meets at iteration 11, between two checks:
    // the straight solve does not look there and goes on to 20.
    let mut probe = Solver::new(small()?, Discount::dcfr());
    probe.run(11);
    let at_eleven = probe.exploitability_share();
    let mut before = Solver::new(small()?, Discount::dcfr());
    before.run(10);
    assert!(before.exploitability_share() > at_eleven);

    for (case, target) in [at_eleven, 0.01, 0.0].into_iter().enumerate() {
        let options = SolveOptions::new()
            .with_target(target)
            .with_max_iterations(45);
        let mut straight = Solver::new(small()?, Discount::dcfr());
        let expected = straight.solve(&options);
        if case == 0 {
            assert_eq!(expected.iterations(), 20);
        }
        for stop_at in 0..=expected.iterations() + 3 {
            let mut solver = Solver::new(small()?, Discount::dcfr());
            let first = solver.solve_until(&options, |iterations| iterations >= stop_at);
            assert!(first.iterations() <= expected.iterations(), "{stop_at}");
            let report = solver.solve(&options);
            assert_eq!(report, expected, "target {target}, stopped at {stop_at}");
            for node in 0..solver.subgame().tree().len() {
                assert_eq!(solver.strategy(node), straight.strategy(node));
            }
        }
    }
    Ok(())
}
