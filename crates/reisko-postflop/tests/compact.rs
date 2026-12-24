//! Tests of the compact storage: 16 bits per stored number.

mod common;

use common::{Explicit, range, transfer};
use reisko_cards::Card;
use reisko_cfr::{CfrError, Discount, GameTree, Limits};
use reisko_eval::WeightedHand;
use reisko_postflop::{
    NodeStrategy, PostflopError, Simplification, SolveOptions, Solver, Storage, Subgame,
};
use reisko_ranges::HandRange;
use reisko_tree::{Action, BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

/// A river subgame with the default tree and a few hand classes.
fn river() -> Result<Subgame, Box<dyn std::error::Error>> {
    Ok(Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &notation("KK, AQs, QJs, 98s, 65s"),
        &notation("AKo, 77, KQs, T9s"),
        BetTree::build(&TreeConfig::new(Street::River, 100, 200).with_max_raises(1))?,
    )?)
}

/// A turn subgame on four spades, where equivalent river cards are solved
/// once.
fn turn() -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::Turn, 100, 150)
        .with_sizes(&BetSizes::new(&[0.75], &[1.0]))
        .with_max_raises(1);
    Ok(Subgame::new(
        &cards("Ks 7s 4s 2s"),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs"),
        BetTree::build(&config)?,
    )?)
}

/// Checks that the generic engine gives the solver's strategy the same
/// value and the same exploitability as the solver itself.
fn assert_agreement(solver: &Solver) -> Result<(), CfrError> {
    let pot = solver.subgame().starting_pot();
    let explicit = Explicit::new(solver.subgame());
    let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(30_000_000))?;
    let strategy = transfer(solver, &tree);
    let generic_value = tree.value(&strategy)? + pot / 2.0;
    assert!((generic_value - solver.values()[0]).abs() < 1e-7);
    let generic_exploitability = tree.exploitability(&strategy)?;
    assert!((generic_exploitability - solver.exploitability()).abs() < 1e-7);
    Ok(())
}

/// Returns the strategy of every decision node on the starting street.
fn strategies(solver: &Solver) -> Vec<Option<NodeStrategy>> {
    (0..solver.subgame().tree().len())
        .map(|node| solver.strategy(node))
        .collect()
}

#[test]
fn compact_storage_needs_about_half_the_memory() {
    for game in [river().unwrap(), turn().unwrap()] {
        assert_eq!(game.storage(), Storage::Full);
        let full = game.memory_bytes();
        let compact = game.clone().with_storage(Storage::Compact);
        assert_eq!(compact.storage(), Storage::Compact);
        // Full storage takes 8 bytes per action, hand and board. Compact
        // storage takes 4, plus 2 bytes per hand and board of a decision
        // for the weight of the hand.
        let start = game.tree().config().start_street();
        let hands: usize = game
            .tree()
            .nodes()
            .iter()
            .map(|node| match node.kind() {
                NodeKind::Decision { player, .. } => {
                    let depth = node.street().index() - start.index();
                    game.hands(*player).len() * game.board_count(depth)
                }
                _ => 0,
            })
            .sum();
        assert!(hands > 0);
        assert_eq!(
            compact.memory_bytes(),
            full / 2 + 2 * u64::try_from(hands).unwrap()
        );
        assert!(compact.memory_bytes() * 3 < full * 2);
        // The limit counts the mode.
        let limit = compact.memory_bytes();
        assert!(Solver::with_memory_limit(compact, Discount::dcfr(), limit).is_ok());
        let refused = Solver::with_memory_limit(game, Discount::dcfr(), limit);
        assert_eq!(
            refused.map(|_| ()).unwrap_err(),
            PostflopError::MemoryLimit {
                needed: full,
                limit
            }
        );
    }
}

#[test]
fn the_half_street_game_matches_its_closed_form_with_compact_storage() {
    // Three kings with probability 0.4 and queen high otherwise against top
    // pair, a pot of 100 and a bet of 50: queen high bluffs with probability
    // q / (1 - q) * B / (P + B) = 2/9, and top pair calls with probability
    // P / (P + B) = 2/3.
    let config = TreeConfig::new(Street::River, 100, 100_000)
        .with_sizes_for(Street::River, OOP, BetSizes::new(&[0.5], &[]))
        .with_sizes_for(Street::River, IP, BetSizes::none())
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &range(&[("Kc Kd", 0.4), ("Qh Jh", 0.6)]),
        &range(&[("Ah Kh", 1.0)]),
        BetTree::build(&config).unwrap(),
    )
    .unwrap()
    .with_storage(Storage::Compact);
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(4_000);
    let share = solver.exploitability_share();
    assert!(share < 1e-3, "{share}");
    let root = solver.strategy(0).unwrap();
    assert_eq!(root.actions(), [Action::Check, Action::Bet(50)]);
    assert!(root.hand(0).unwrap()[1] > 0.99);
    assert!((root.hand(1).unwrap()[1] - 2.0 / 9.0).abs() < 0.01);
    let NodeKind::Decision { children, .. } = solver.subgame().tree().nodes()[0].kind() else {
        panic!("the root is a decision");
    };
    let call = solver.strategy(children[1]).unwrap().hand(0).unwrap()[1];
    assert!((call - 2.0 / 3.0).abs() < 0.01);
}

#[test]
fn compact_solves_agree_with_the_generic_engine() {
    // The solver reports the value and the exploitability of the strategy
    // it holds. That must be exact, whatever the rounding of the stored
    // numbers did to the strategy.
    for (game, iterations) in [(river().unwrap(), 60), (turn().unwrap(), 25)] {
        let mut solver =
            Solver::new(game.with_storage(Storage::Compact), Discount::dcfr()).with_threads(2);
        solver.run(iterations);
        assert_agreement(&solver).unwrap();
    }
    let flop = Subgame::new(
        &cards("Ks 7d 4c"),
        &range(&[("Kc Kd", 1.0), ("6h 5h", 1.0), ("Ah Qh", 0.5)]),
        &range(&[("Ad Kh", 1.0), ("7h 7c", 0.5), ("Qh Jh", 1.0)]),
        BetTree::build(&TreeConfig::new(Street::Flop, 100, 60).with_sizes(&BetSizes::none()))
            .unwrap(),
    )
    .unwrap()
    .with_storage(Storage::Compact);
    let mut solver = Solver::new(flop, Discount::dcfr()).with_threads(3);
    solver.run(6);
    assert_agreement(&solver).unwrap();
}

#[test]
fn compact_solves_reach_the_same_accuracy() {
    // A river subgame with every hand in both ranges, solved to 0.3 percent
    // and to 0.05 percent of the pot. The compact solve reaches both
    // targets, with at most 1.5 times the iterations of the full solve.
    let game = || {
        Subgame::new(
            &cards("Ks 7d 4c 3h 2s"),
            &notation("random"),
            &notation("random"),
            BetTree::build(&TreeConfig::new(Street::River, 1_000, 2_000).with_max_raises(1))
                .unwrap(),
        )
        .unwrap()
    };
    for target in [0.003, 0.0005] {
        let options = SolveOptions::new()
            .with_target(target)
            .with_max_iterations(4_000);
        let full = Solver::new(game(), Discount::dcfr()).solve(&options);
        let compact =
            Solver::new(game().with_storage(Storage::Compact), Discount::dcfr()).solve(&options);
        assert!(full.converged() && compact.converged(), "target {target}");
        assert!(
            compact.iterations() * 2 <= full.iterations() * 3,
            "target {target}: {} compact, {} full",
            compact.iterations(),
            full.iterations()
        );
        // Both are near the same equilibrium value.
        let bound = 2.0 * (full.exploitability() + compact.exploitability());
        assert!((full.values()[0] - compact.values()[0]).abs() <= bound);
    }
}

#[test]
fn compact_solves_are_reproducible_for_every_number_of_threads() {
    let solve = |threads: usize| {
        let mut solver = Solver::new(
            turn().unwrap().with_storage(Storage::Compact),
            Discount::dcfr(),
        )
        .with_threads(threads);
        solver.run(15);
        (
            strategies(&solver),
            solver.values(),
            solver.best_response_values(),
        )
    };
    let expected = solve(1);
    assert_eq!(solve(1), expected);
    assert_eq!(solve(2), expected);
    assert_eq!(solve(5), expected);
    // Running in steps gives the same result as running at once.
    let mut stepped = Solver::new(
        turn().unwrap().with_storage(Storage::Compact),
        Discount::dcfr(),
    );
    stepped.run(7);
    stepped.run(8);
    assert_eq!(strategies(&stepped), expected.0);
}

#[test]
fn the_other_features_work_with_compact_storage() {
    let mut solver = Solver::new(
        river().unwrap().with_storage(Storage::Compact),
        Discount::dcfr(),
    );
    let report = solver.solve(&SolveOptions::new());
    assert!(report.converged());

    // Simplified strategies.
    let pure = solver.simplify(Simplification::Pure);
    let root = pure.strategy(0).unwrap();
    for hand in 0..solver.subgame().hands(OOP).len() {
        let probabilities = root.hand(hand).unwrap();
        assert!((probabilities.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(
            probabilities
                .iter()
                .all(|p| p.abs() < 1e-9 || (p - 1.0).abs() < 1e-9)
        );
    }
    assert!(
        (pure.accuracy_loss() - (pure.exploitability() - solver.exploitability())).abs() < 1e-9
    );

    // Action values fit the hand values.
    let values = solver.action_values(0).unwrap();
    let strategy = solver.strategy(0).unwrap();
    for (hand, hand_value) in solver.hand_values(OOP).iter().enumerate() {
        let weighted: f64 = values
            .hand(hand)
            .unwrap()
            .iter()
            .zip(strategy.hand(hand).unwrap())
            .map(|(value, probability)| value * probability)
            .sum();
        assert!((weighted - hand_value).abs() < 1e-9);
    }

    // A safe re-solve: the choice between the fixed value and playing is
    // stored in the same mode.
    let fixed: Vec<WeightedHand> = solver
        .subgame()
        .hands(IP)
        .iter()
        .zip(solver.best_response_hand_values_at(0, &[], IP).unwrap())
        .map(|(&hand, value)| (hand, value))
        .collect();
    let game = river()
        .unwrap()
        .with_storage(Storage::Compact)
        .with_fixed_values(IP, &fixed)
        .unwrap();
    let full = game.clone().with_storage(Storage::Full).memory_bytes();
    assert!(game.memory_bytes() * 2 > full && game.memory_bytes() * 3 < full * 2);
    let mut re_solved = Solver::new(game, Discount::dcfr());
    let report = re_solved.solve(&SolveOptions::new().with_target(0.001));
    assert!(report.converged());
}

/// A river subgame with every hand in both ranges, each with the given
/// weight, and two bet sizes.
fn weighted(
    first: f64,
    second: f64,
    storage: Storage,
) -> Result<Solver, Box<dyn std::error::Error>> {
    let with = |weight: f64| -> Vec<WeightedHand> {
        notation("random")
            .into_iter()
            .map(|(hand, _)| (hand, weight))
            .collect()
    };
    let config = TreeConfig::new(Street::River, 100, 200)
        .with_sizes(&BetSizes::new(&[0.5, 1.0], &[1.0]))
        .with_max_raises(1);
    let subgame = Subgame::new(
        &cards("Ks 7d 4c 3h 2s"),
        &with(first),
        &with(second),
        BetTree::build(&config)?,
    )?
    .with_storage(storage);
    Ok(Solver::new(subgame, Discount::dcfr()))
}

#[test]
fn a_solve_does_not_depend_on_the_scale_of_the_ranges() -> Result<(), Box<dyn std::error::Error>> {
    let iterations = 60;
    for storage in [Storage::Compact, Storage::Full] {
        let mut plain = weighted(1.0, 1.0, storage)?;
        plain.run(iterations);
        let expected = strategies(&plain);
        let exploitability = plain.exploitability_share();
        // A solve of 60 iterations is within one percent of the pot. With
        // stored numbers outside the range of compact storage it would be
        // above ten percent.
        assert!(exploitability < 0.01, "{storage:?}: {exploitability}");

        // A power of two changes no bit of a strategy or a value, however
        // small or large, and for one range or both.
        let small = (0.5_f64).powi(40);
        let large = (2.0_f64).powi(30);
        for (first, second) in [(small, small), (large, large), (small, 1.0), (1.0, large)] {
            let mut scaled = weighted(first, second, storage)?;
            scaled.run(iterations);
            assert_eq!(
                strategies(&scaled),
                expected,
                "{storage:?} {first} {second}"
            );
            assert_eq!(scaled.values(), plain.values());
            assert_eq!(scaled.hand_values(OOP), plain.hand_values(OOP));
            assert_eq!(
                scaled.exploitability_share().to_bits(),
                exploitability.to_bits()
            );
            // The reach is in the scale of the range that was given.
            for (position, factor) in [(OOP, first), (IP, second)] {
                assert_eq!(
                    scaled.subgame().weights(position)[0].to_bits(),
                    factor.to_bits()
                );
                let reach = scaled.reach_at(0, &[], position).ok_or("the reach")?;
                let of_plain = plain.reach_at(0, &[], position).ok_or("the reach")?;
                for (scaled, plain) in reach.iter().zip(&of_plain) {
                    assert_eq!(scaled.to_bits(), (plain * factor).to_bits());
                }
            }
        }

        // The smallest weights that a number can hold are scaled in two
        // steps, and the values are those of weights of 1.
        for weight in [5e-309, 1e-320] {
            let mut scaled = weighted(weight, 1.0, storage)?;
            scaled.run(iterations);
            let found = scaled.exploitability_share();
            assert!(
                found < 2.0 * exploitability + 1e-4,
                "{storage:?} {weight}: {found}"
            );
            assert!((scaled.values()[0] - plain.values()[0]).abs() < 1.0);
            let reach = scaled.reach_at(0, &[], OOP).ok_or("the reach")?;
            assert!(reach.iter().all(|reach| reach.is_finite() && *reach > 0.0));
        }

        // Another factor rounds the weights differently, so bits may
        // differ. The solve is as accurate as with weights of 1.
        for (first, second) in [
            (1e-9, 1e-9),
            (1e-11, 1e-11),
            (1e-9, 1.0),
            (100.0, 100.0),
            (3e6, 1e-6),
        ] {
            let mut scaled = weighted(first, second, storage)?;
            scaled.run(iterations);
            let found = scaled.exploitability_share();
            assert!(
                found < 2.0 * exploitability + 1e-4,
                "{storage:?} {first} {second}: {found} against {exploitability}"
            );
            let value = scaled.values()[0];
            assert!((value - plain.values()[0]).abs() < 1.0, "{value}");
        }
    }
    Ok(())
}
