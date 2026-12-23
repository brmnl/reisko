//! Tests of simplified strategies and their accuracy loss.

mod common;

use common::{Explicit, range, transfer_from};
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::{Discount, GameTree, Limits};
use reisko_eval::WeightedHand;
use reisko_postflop::{NodeStrategy, Simplification, SimplifiedStrategy, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{Action, BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;
const ALL: [Simplification; 3] = [
    Simplification::OneSize,
    Simplification::Pure,
    Simplification::OneSizeAndPure,
];

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn river_board() -> Vec<Card> {
    Card::parse_list("Ks 7d 4c 3h 2s").unwrap_or_default()
}

/// A river subgame with two bet sizes, an all-in and one raise.
fn river() -> Result<Subgame, Box<dyn std::error::Error>> {
    Ok(Subgame::new(
        &river_board(),
        &notation("KK, AQs, QJs, 98s, 65s"),
        &notation("AKo, 77, KQs, T9s"),
        BetTree::build(&TreeConfig::new(Street::River, 100, 200).with_max_raises(1))?,
    )?)
}

/// Returns every decision node of a subgame with its strategies on every
/// board: the full one and the simplified one.
fn decisions(
    solver: &Solver,
    simplified: &SimplifiedStrategy,
) -> Vec<(Vec<Action>, NodeStrategy, NodeStrategy)> {
    let subgame = solver.subgame();
    let start = subgame.tree().config().start_street();
    let mut found = Vec::new();
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { actions, .. } = tree_node.kind() else {
            continue;
        };
        let depth = tree_node.street().index() - start.index();
        for dealt in common::deals_of(subgame.board(), depth) {
            if let (Some(full), Some(simple)) = (
                solver.strategy_at(node, &dealt),
                simplified.strategy_at(node, &dealt),
            ) {
                found.push((actions.clone(), full, simple));
            }
        }
    }
    found
}

/// Checks the rules of a simplification at every decision. Returns a
/// description of the first violation.
fn check_rules(solver: &Solver, simplified: &SimplifiedStrategy) -> Result<(), String> {
    let kind = simplified.simplification();
    let one_size = matches!(
        kind,
        Simplification::OneSize | Simplification::OneSizeAndPure
    );
    let pure = matches!(kind, Simplification::Pure | Simplification::OneSizeAndPure);
    for (actions, full, simple) in decisions(solver, simplified) {
        let hands = solver.subgame().hands(full.player()).len();
        let sizes: Vec<usize> = (0..actions.len())
            .filter(|&action| actions[action].is_aggressive())
            .collect();
        // The sizes that some hand still uses.
        let mut used = Vec::new();
        for hand in 0..hands {
            let (Some(before), Some(after)) = (full.hand(hand), simple.hand(hand)) else {
                return Err("a hand has no strategy".to_owned());
            };
            let sum: f64 = after.iter().sum();
            if (sum - 1.0).abs() > 1e-6 || after.iter().any(|&p| !(0.0..=1.0 + 1e-9).contains(&p)) {
                return Err(format!("{after:?} is not a distribution"));
            }
            for &size in &sizes {
                if after[size] > 0.0 && !used.contains(&size) {
                    used.push(size);
                }
            }
            if pure {
                let ones = after.iter().filter(|&&p| (p - 1.0).abs() < 1e-12).count();
                let zeros = after.iter().filter(|&&p| p == 0.0).count();
                if ones != 1 || zeros != after.len() - 1 {
                    return Err(format!("{after:?} is not pure"));
                }
            }
            if kind == Simplification::Pure {
                // The action taken is a most likely one of the full strategy.
                let taken = after.iter().position(|&p| p > 0.5).unwrap_or(0);
                let most = before.iter().copied().fold(0.0, f64::max);
                if before[taken] < most - 1e-6 {
                    return Err(format!("{before:?} became {after:?}"));
                }
            }
            if kind == Simplification::OneSize {
                // Folds, checks and calls keep their probabilities, and the
                // sizes keep their total.
                for action in 0..actions.len() {
                    if !sizes.contains(&action) && (before[action] - after[action]).abs() > 1e-6 {
                        return Err(format!("{before:?} became {after:?}"));
                    }
                }
            }
        }
        if one_size && used.len() > 1 {
            return Err(format!("the sizes {used:?} of {actions:?} are in use"));
        }
    }
    Ok(())
}

/// Returns the exploitability of a simplified strategy as the generic
/// engine of `reisko-cfr` computes it.
fn generic_exploitability(simplified: &SimplifiedStrategy) -> Result<f64, reisko_cfr::CfrError> {
    let explicit = Explicit::new(simplified.subgame());
    let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(20_000_000))?;
    let strategy = transfer_from(
        simplified.subgame(),
        |node, dealt| simplified.strategy_at(node, dealt),
        &tree,
    );
    tree.exploitability(&strategy)
}

#[test]
fn pure_actions_have_a_hand_calculated_loss() {
    // The player out of position holds three kings a quarter of the time
    // and queen high otherwise. The player in position holds top pair. The
    // pot is 100 and the only bet is 50.
    //
    // At equilibrium queen high bluffs with probability
    // q / (1 - q) * B / (P + B) = 1/3 * 1/3 = 1/9, and top pair calls with
    // probability P / (P + B) = 2/3. With pure actions queen high always
    // checks and top pair always calls.
    //
    // Under these pure strategies three kings bet, are called and win 150:
    // 0.25 * 150 = 37.5 for the player out of position. Top pair wins the
    // pot of 100 against queen high and loses 50 against three kings:
    // 0.75 * 100 - 0.25 * 50 = 62.5.
    //
    // The player out of position cannot do better: a bluff is always
    // called. The player in position does better by folding to the bet,
    // which is never a bluff: 0.75 * 100 = 75, a gain of 12.5. So the
    // exploitability is 12.5 / 2 = 6.25 chips.
    let config = TreeConfig::new(Street::River, 100, 100_000)
        .with_sizes_for(Street::River, OOP, BetSizes::new(&[0.5], &[]))
        .with_sizes_for(Street::River, IP, BetSizes::none())
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = Subgame::new(
        &river_board(),
        &range(&[("Kc Kd", 0.25), ("Qh Jh", 0.75)]),
        &range(&[("Ah Kh", 1.0)]),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(2_000);
    let full = solver.exploitability();
    assert!(full < 0.05);

    let pure = solver.simplify(Simplification::Pure);
    assert_eq!(pure.simplification(), Simplification::Pure);
    // The hands are in canonical order: three kings, then queen high.
    let root = pure.strategy(0).unwrap();
    assert_eq!(root.actions().len(), 2);
    assert_eq!(root.hand(0).unwrap(), [0.0, 1.0]);
    assert_eq!(root.hand(1).unwrap(), [1.0, 0.0]);

    let values = pure.values();
    assert!((values[0] - 37.5).abs() < 1e-9);
    assert!((values[1] - 62.5).abs() < 1e-9);
    let best = pure.best_response_values();
    assert!((best[0] - 37.5).abs() < 1e-9);
    assert!((best[1] - 75.0).abs() < 1e-9);
    assert!(pure.gains()[0].abs() < 1e-9);
    assert!((pure.gains()[1] - 12.5).abs() < 1e-9);
    assert!((pure.exploitability() - 6.25).abs() < 1e-9);
    assert!((pure.exploitability_share() - 0.0625).abs() < 1e-11);
    assert!((pure.full_exploitability() - full).abs() < 1e-12);
    assert!((pure.accuracy_loss() - (6.25 - full)).abs() < 1e-9);
    assert!((pure.accuracy_loss_share() - (6.25 - full) / 100.0).abs() < 1e-11);

    // There is one size, so keeping one size changes nothing.
    let one_size = solver.simplify(Simplification::OneSize);
    assert_eq!(one_size.strategy(0), solver.strategy(0));
    assert!(one_size.accuracy_loss().abs() < 1e-9);
    // The solver is unchanged and can go on.
    assert!((solver.exploitability() - full).abs() < 1e-12);
    solver.run(10);
    assert_eq!(solver.iterations(), 2_010);
}

#[test]
fn one_size_moves_the_other_sizes_to_the_size_used_most() {
    // Two bet sizes for the player out of position, none for the other.
    let config = TreeConfig::new(Street::River, 100, 1_000)
        .with_sizes_for(Street::River, OOP, BetSizes::new(&[0.5, 1.5], &[]))
        .with_sizes_for(Street::River, IP, BetSizes::none())
        .with_all_in(false)
        .with_max_raises(0);
    let subgame = Subgame::new(
        &river_board(),
        &notation("KK, AQs, QJs, 98s, 65s"),
        &notation("AKo, 77, KQs, T9s"),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    // After a few iterations the average strategy still uses both sizes.
    solver.run(20);
    let full = solver.strategy(0).unwrap();
    assert_eq!(
        full.actions(),
        [Action::Check, Action::Bet(50), Action::Bet(150)]
    );
    // The full strategy uses both sizes.
    let hands = solver.subgame().hands(OOP).len();
    let weights = solver.subgame().weights(OOP);
    let usage = |strategy: &NodeStrategy, action: usize| -> f64 {
        (0..hands)
            .map(|hand| weights[hand] * strategy.hand(hand).unwrap()[action])
            .sum()
    };
    assert!(usage(&full, 1) > 0.01 && usage(&full, 2) > 0.01);
    // At the root every hand reaches the decision, so the size used most
    // is the one with the larger share of the range.
    let (kept, dropped) = if usage(&full, 1) >= usage(&full, 2) {
        (1, 2)
    } else {
        (2, 1)
    };

    let simplified = solver.simplify(Simplification::OneSize);
    let root = simplified.strategy(0).unwrap();
    for hand in 0..hands {
        let (before, after) = (full.hand(hand).unwrap(), root.hand(hand).unwrap());
        assert!((after[0] - before[0]).abs() < 1e-6);
        assert!((after[kept] - (before[1] + before[2])).abs() < 1e-6);
        assert!(after[dropped].abs() < 1e-12);
    }
    check_rules(&solver, &simplified).unwrap();
    // The loss is what the exact best responses say.
    let loss = simplified.exploitability() - solver.exploitability();
    assert!((simplified.accuracy_loss() - loss).abs() < 1e-9);
    assert!(simplified.exploitability() >= -1e-9);
}

#[test]
fn every_simplification_follows_its_rules() {
    let mut solver = Solver::new(river().unwrap(), Discount::dcfr());
    for iterations in [0, 1, 200] {
        solver.run(iterations);
        let full = solver.exploitability();
        for kind in ALL {
            let simplified = solver.simplify(kind);
            check_rules(&solver, &simplified).unwrap();
            // Without rake the values sum to the pot.
            let values = simplified.values();
            assert!((values[0] + values[1] - 100.0).abs() < 1e-6);
            assert!(simplified.gains()[0] >= -1e-9 && simplified.gains()[1] >= -1e-9);
            assert!(
                (simplified.accuracy_loss() - (simplified.exploitability() - full)).abs() < 1e-9
            );
            // The generic engine finds the same exploitability for the
            // simplified strategy.
            let generic = generic_exploitability(&simplified).unwrap();
            assert!(
                (generic - simplified.exploitability()).abs() < 1e-7,
                "{kind:?}: {generic} from the generic engine, {} reported",
                simplified.exploitability()
            );
        }
    }
    // Near the equilibrium a simplification costs accuracy.
    assert!(solver.exploitability_share() < 0.003);
    for kind in ALL {
        assert!(solver.simplify(kind).accuracy_loss() > 0.0, "{kind:?}");
    }
    // Simplifying twice in the same way gives the same result.
    let once = solver.simplify(Simplification::OneSizeAndPure);
    let twice = solver.simplify(Simplification::OneSizeAndPure);
    assert_eq!(once.strategy(0), twice.strategy(0));
    assert_eq!(once.values(), twice.values());
}

#[test]
fn simplified_strategies_cover_every_board() {
    // A turn subgame on a board of four spades, where the solver solves
    // equivalent river cards once.
    let config = TreeConfig::new(Street::Turn, 100, 300)
        .with_sizes(&BetSizes::new(&[0.5, 1.0], &[]))
        .with_max_raises(0);
    let subgame = Subgame::new(
        &Card::parse_list("Ks 7s 4s 2s").unwrap(),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs"),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    assert_eq!(subgame.symmetry_count(), 6);
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
    solver.run(40);
    for kind in ALL {
        let simplified = solver.simplify(kind);
        check_rules(&solver, &simplified).unwrap();
        let generic = generic_exploitability(&simplified).unwrap();
        assert!(
            (generic - simplified.exploitability()).abs() < 1e-7,
            "{kind:?}: {generic} from the generic engine, {} reported",
            simplified.exploitability()
        );
    }
}

fn small_range() -> impl Strategy<Value = Vec<WeightedHand>> {
    proptest::sample::subsequence(
        vec![
            "AA", "KK", "QQ", "77", "AKs", "AQo", "QJs", "98s", "65s", "A5s", "KQo", "T9o",
        ],
        1..=4,
    )
    .prop_map(|classes| notation(&classes.join(", ")))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn simplifications_follow_their_rules_in_random_games(
        first in small_range(),
        second in small_range(),
        stack in proptest::sample::select(vec![40u32, 150, 1_000]),
        bets in proptest::sample::subsequence(vec![0.33, 0.75, 1.5], 0..=3),
        max_raises in 0u8..=2,
        iterations in 0u64..60,
    ) {
        let config = TreeConfig::new(Street::River, 100, stack)
            .with_sizes(&BetSizes::new(&bets, &[0.5, 1.0]))
            .with_max_raises(max_raises);
        let tree = BetTree::build(&config).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let Ok(subgame) = Subgame::new(&river_board(), &first, &second, tree) else {
            // The ranges share all their cards.
            return Ok(());
        };
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(iterations);
        let full = solver.exploitability();
        for kind in ALL {
            let simplified = solver.simplify(kind);
            check_rules(&solver, &simplified).map_err(TestCaseError::fail)?;
            let values = simplified.values();
            prop_assert!((values[0] + values[1] - 100.0).abs() < 1e-6);
            prop_assert!(simplified.exploitability() >= -1e-9);
            prop_assert!((simplified.full_exploitability() - full).abs() < 1e-12);
            prop_assert!(
                (simplified.accuracy_loss() - (simplified.exploitability() - full)).abs() < 1e-9
            );
        }
    }
}
