//! Property tests of the preflop betting tree and the solvers on random
//! tables.

use proptest::prelude::*;
use reisko_preflop::{
    MultiwayOptions, PreflopAction, PreflopConfig, PreflopError, PreflopNodeKind, PreflopTree,
    RaiseSizes, SolveOptions, solve_heads_up, solve_multiway,
};
use reisko_ranges::HandClass;
use reisko_values::EquityModel;

fn sizes() -> impl Strategy<Value = RaiseSizes> {
    let list = |pool: Vec<f64>| proptest::sample::subsequence(pool, 0..=2);
    (
        list(vec![2.0, 2.5, 3.0]),
        list(vec![2.5, 3.0, 4.0]),
        list(vec![2.2, 2.5]),
        proptest::sample::select(vec![0.0, 0.5, 1.0]),
    )
        .prop_map(|(open, three_bet, four_bet, per_caller)| {
            RaiseSizes::new(&open, &three_bet, &four_bet).with_per_caller(per_caller)
        })
}

/// A random table that passes validation, or `None`.
fn config() -> impl Strategy<Value = Option<PreflopConfig>> {
    (2usize..=5).prop_flat_map(|players| {
        (
            proptest::collection::vec(
                proptest::sample::select(vec![150u32, 399, 400, 1_000, 2_500, 10_000]),
                players,
            ),
            proptest::sample::select(vec![(50u32, 100u32), (100, 100), (0, 100), (25, 50)]),
            proptest::sample::select(vec![0u32, 5, 12]),
            proptest::option::of(proptest::sample::select(vec![150u32, 200, 300])),
            sizes(),
            sizes(),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(
                move |(
                    stacks,
                    (small, big),
                    ante,
                    straddle,
                    all_sizes,
                    first_sizes,
                    limp,
                    all_in,
                )| {
                    PreflopConfig::new(players, 10_000, small, big)
                        .and_then(|config| config.with_ante(ante))
                        .and_then(|config| {
                            // A straddle needs three players and more than
                            // the big blind.
                            let straddle = straddle.filter(|&chips| players >= 3 && chips > big);
                            config.with_straddle(straddle)
                        })
                        .and_then(|config| config.with_stacks(&stacks))
                        .and_then(|config| config.with_sizes(&all_sizes))
                        .and_then(|config| config.with_sizes_for(0, first_sizes))
                        .map(|config| {
                            config
                                .with_limp(limp)
                                .with_all_in(all_in)
                                .with_max_nodes(200_000)
                        })
                        .ok()
                },
            )
    })
}

/// What a walk of the tree carries along a line: the bet to match, the
/// size of the last full raise, and for every seat that has acted the bet
/// to match at its last action.
#[derive(Clone, Copy)]
struct Betting {
    current: u32,
    last_raise: u32,
    acted_at: [Option<u32>; 9],
}

/// Checks who may raise at a decision. A seat that has acted may raise
/// again exactly when the bet has grown by a full raise since then.
/// `could` says whether the seat has chips beyond a call and another seat
/// with chips can answer.
fn check_reopening(
    all_in: bool,
    betting: &Betting,
    seat: usize,
    actions: &[PreflopAction],
    could: bool,
) -> Result<(), TestCaseError> {
    let reopened =
        betting.acted_at[seat].is_none_or(|at| betting.current - at >= betting.last_raise);
    let raises = actions.iter().any(|action| action.is_raise());
    prop_assert!(!raises || reopened, "a raise without reopened betting");
    // With the all-in option, a seat for which the betting is open has a
    // raise.
    if all_in && reopened && could {
        prop_assert!(raises, "no raise although the betting is open");
    }
    Ok(())
}

/// Checks the chips of a node: nobody has bet more than the stack allows,
/// and the pot is the sum of the bets and the antes.
fn check_chips(tree: &PreflopTree, id: usize) -> Result<(), TestCaseError> {
    let config = tree.config();
    let players = config.players();
    let node = &tree.nodes()[id];
    let count = u32::try_from(players).map_err(|_| TestCaseError::fail("too many players"))?;
    let mut pot = config.ante() * count;
    for seat in 0..players {
        let bet = node.bets()[seat];
        pot += bet;
        prop_assert!(bet + config.ante() <= config.stacks()[seat]);
        if node.is_all_in(seat) {
            prop_assert_eq!(bet + config.ante(), config.stacks()[seat]);
        }
    }
    prop_assert_eq!(node.pot(), pot);
    Ok(())
}

/// Checks a node and everything below it. Counts the visits of every node.
fn check(
    tree: &PreflopTree,
    id: usize,
    betting: Betting,
    visits: &mut [u32],
) -> Result<(), TestCaseError> {
    let config = tree.config();
    let players = config.players();
    let node = &tree.nodes()[id];
    visits[id] += 1;

    check_chips(tree, id)?;
    let left: Vec<usize> = (0..players).filter(|&seat| !node.is_folded(seat)).collect();
    prop_assert_eq!(left.len(), node.players_left());
    let with_chips: Vec<usize> = left
        .iter()
        .copied()
        .filter(|&seat| !node.is_all_in(seat))
        .collect();
    let largest = left
        .iter()
        .map(|&seat| node.bets()[seat])
        .max()
        .unwrap_or(0);

    match node.kind() {
        PreflopNodeKind::Fold { winner } => {
            prop_assert_eq!(&left, &vec![*winner]);
        }
        PreflopNodeKind::Showdown => {
            prop_assert!(left.len() >= 2 && with_chips.len() <= 1);
            // The player with chips has matched every all-in.
            for &seat in &with_chips {
                prop_assert_eq!(node.bets()[seat], largest);
            }
        }
        PreflopNodeKind::Flop => {
            prop_assert!(with_chips.len() >= 2);
            // Every player with chips has matched the bet.
            for &seat in &with_chips {
                prop_assert_eq!(node.bets()[seat], largest);
            }
        }
        PreflopNodeKind::Decision {
            seat,
            actions,
            children,
        } => {
            prop_assert!(left.len() >= 2);
            prop_assert!(!node.is_folded(*seat) && !node.is_all_in(*seat));
            prop_assert!(!actions.is_empty());
            prop_assert_eq!(actions.len(), children.len());
            let bet = node.bets()[*seat];
            let all = config.stacks()[*seat] - config.ante();
            let to_call = betting.current - bet;
            // The order of the actions, and what each of them needs.
            let rank = |action: &PreflopAction| match action {
                PreflopAction::Fold => (0, 0),
                PreflopAction::Check | PreflopAction::Call => (1, 0),
                PreflopAction::Raise(total) => (2, *total),
                PreflopAction::AllIn(total) => (3, *total),
            };
            prop_assert!(
                actions
                    .windows(2)
                    .all(|pair| rank(&pair[0]) < rank(&pair[1]))
            );
            let answer = with_chips.iter().any(|other| other != seat);
            check_reopening(
                config.all_in(),
                &betting,
                *seat,
                actions,
                all > betting.current && answer,
            )?;
            for (action, &child) in actions.iter().zip(children) {
                // Children come after their parent.
                prop_assert!(child > id);
                let mut next = betting;
                match *action {
                    PreflopAction::Fold | PreflopAction::Call => prop_assert!(to_call > 0),
                    PreflopAction::Check => prop_assert_eq!(to_call, 0),
                    PreflopAction::Raise(total) => {
                        // A sized raise is a full raise and leaves chips.
                        prop_assert!(total >= betting.current + betting.last_raise);
                        prop_assert!(total < all);
                    }
                    PreflopAction::AllIn(total) => {
                        prop_assert_eq!(total, all);
                        prop_assert!(total > betting.current);
                    }
                }
                if let PreflopAction::Raise(total) | PreflopAction::AllIn(total) = *action {
                    let raise = total - betting.current;
                    if raise >= betting.last_raise {
                        next.last_raise = raise;
                    }
                    next.current = total;
                    prop_assert_eq!(tree.nodes()[child].bets()[*seat], total);
                }
                next.acted_at[*seat] = Some(next.current);
                check(tree, child, next, visits)?;
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn every_line_follows_the_rules(config in config()) {
        let Some(config) = config else { return Ok(()); };
        let tree = match PreflopTree::build(&config) {
            Ok(tree) => tree,
            Err(PreflopError::TooManyNodes(_)) => return Ok(()),
            Err(error) => return Err(TestCaseError::fail(error.to_string())),
        };
        // The forced bets at the root.
        let root = &tree.nodes()[0];
        let players = config.players();
        prop_assert_eq!(root.bets()[players - 1], config.big_blind());
        let forced = config.straddle().unwrap_or(config.big_blind());
        let betting = Betting {
            current: forced,
            last_raise: forced,
            acted_at: [None; 9],
        };
        let mut visits = vec![0; tree.len()];
        check(&tree, 0, betting, &mut visits)?;
        // Every node is on exactly one line.
        prop_assert!(visits.iter().all(|&count| count == 1));
        // Trees of some size are part of the test.
        prop_assume!(tree.len() > 3);
        // The same table gives the same tree.
        prop_assert_eq!(PreflopTree::build(&config).unwrap(), tree);
    }
}

/// A random table of two players and a model of the flops.
fn heads_up() -> impl Strategy<Value = Option<(PreflopConfig, f64, f64)>> {
    (
        proptest::collection::vec(
            proptest::sample::select(vec![150u32, 400, 1_000, 2_500, 10_000]),
            2,
        ),
        proptest::sample::select(vec![0u32, 10]),
        sizes(),
        any::<bool>(),
        any::<bool>(),
        proptest::sample::select(vec![0.0, 0.1]),
        proptest::sample::select(vec![0.0, 0.05]),
    )
        .prop_map(|(stacks, ante, sizes, limp, all_in, edge, rake)| {
            PreflopConfig::new(2, 10_000, 50, 100)
                .and_then(|config| config.with_ante(ante))
                .and_then(|config| config.with_stacks(&stacks))
                .and_then(|config| config.with_sizes(&sizes))
                .map(|config| (config.with_limp(limp).with_all_in(all_in), edge, rake))
                .ok()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn a_solution_is_a_strategy_with_consistent_values(
        table in heads_up(),
        count in 0u64..25,
    ) {
        let Some((config, edge, rake)) = table else { return Ok(()); };
        let fail = |error: &dyn std::fmt::Display| TestCaseError::fail(error.to_string());
        let tree = PreflopTree::build(&config).map_err(|error| fail(&error))?;
        let model = EquityModel::new()
            .with_position_edge(edge)
            .and_then(|model| model.with_rake(rake, 300.0))
            .map_err(|error| fail(&error))?;
        let options = SolveOptions::new().with_target(0.0).with_max_iterations(count);
        let solution = solve_heads_up(&tree, &model, &options).map_err(|error| fail(&error))?;
        // A table without a real decision is solved before the first
        // iteration.
        prop_assert!(solution.converged() || solution.iterations() == count);

        // Strategies sum to one for every hand class.
        for node in 0..tree.len() {
            let Some(decision) = solution.decision(node) else { continue; };
            for hand in 0..HandClass::COUNT {
                let mut total = 0.0;
                for action in 0..decision.actions().len() {
                    let frequency = decision.frequencies(action).map_or(f64::NAN, |list| list[hand]);
                    prop_assert!((0.0..=1.0).contains(&frequency));
                    total += frequency;
                    let value = decision.values(action).map_or(f64::NAN, |list| list[hand]);
                    prop_assert!(value.is_finite());
                }
                prop_assert!((total - 1.0).abs() < 1e-9);
            }
        }
        // Chips are conserved: without rake the values sum to zero, and
        // with rake the players lose what is taken from the flops.
        let total = solution.values()[0] + solution.values()[1];
        if rake == 0.0 {
            prop_assert!(total.abs() < 1e-9, "{}", total);
        } else {
            prop_assert!(total < 1e-9, "{}", total);
        }
        // A best response never does worse than the strategy.
        prop_assert!(solution.gains().iter().all(|gain| *gain > -1e-9));
        // The same input gives the same output.
        let again = solve_heads_up(&tree, &model, &options).map_err(|error| fail(&error))?;
        prop_assert_eq!(again, solution);
    }
}

/// A random table of three or four players.
fn multiway() -> impl Strategy<Value = Option<PreflopConfig>> {
    (3usize..=4).prop_flat_map(|players| {
        (
            proptest::collection::vec(
                proptest::sample::select(vec![150u32, 400, 1_000, 2_500, 10_000]),
                players,
            ),
            proptest::sample::select(vec![0u32, 10]),
            sizes(),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(move |(stacks, ante, sizes, limp, all_in)| {
                PreflopConfig::new(players, 10_000, 50, 100)
                    .and_then(|config| config.with_ante(ante))
                    .and_then(|config| config.with_stacks(&stacks))
                    .and_then(|config| config.with_sizes(&sizes))
                    .map(|config| {
                        config
                            .with_limp(limp)
                            .with_all_in(all_in)
                            .with_max_nodes(3_000)
                    })
                    .ok()
            })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn a_multiway_solution_is_a_strategy_with_consistent_values(
        table in multiway(),
        count in 0u64..8,
        seed in 0u64..1_000,
        rake in proptest::sample::select(vec![0.0, 0.05]),
    ) {
        let Some(config) = table else { return Ok(()); };
        let fail = |error: &dyn std::fmt::Display| TestCaseError::fail(error.to_string());
        let tree = match PreflopTree::build(&config) {
            Ok(tree) => tree,
            Err(PreflopError::TooManyNodes(_)) => return Ok(()),
            Err(error) => return Err(fail(&error)),
        };
        let model = EquityModel::new().with_rake(rake, 300.0).map_err(|error| fail(&error))?;
        let options = MultiwayOptions::new()
            .with_deals(120)
            .with_seed(seed)
            .with_target(0.0)
            .with_max_iterations(count);
        let solution = solve_multiway(&tree, &model, &options).map_err(|error| fail(&error))?;
        prop_assert!(solution.converged() || solution.iterations() == count);
        prop_assert_eq!(solution.values().len(), config.players());

        // Strategies sum to one, and no action is taken less than once in
        // a thousand times.
        for node in 0..tree.len() {
            let Some(decision) = solution.decision(node) else { continue; };
            for hand in 0..HandClass::COUNT {
                let mut total = 0.0;
                for action in 0..decision.actions().len() {
                    let frequency = decision.frequencies(action).map_or(f64::NAN, |list| list[hand]);
                    prop_assert!(frequency == 0.0 || (0.001..=1.0).contains(&frequency));
                    total += frequency;
                    let value = decision.values(action).map_or(f64::NAN, |list| list[hand]);
                    prop_assert!(value.is_finite());
                }
                prop_assert!((total - 1.0).abs() < 1e-9);
            }
        }
        // A best strategy of a seat never does worse than its strategy.
        prop_assert!(solution.gains().iter().all(|gain| *gain >= 0.0));
        prop_assert!(solution.values().iter().all(|value| value.is_finite()));
        // A tree without flops conserves the chips in every deal.
        let flops = tree.nodes().iter().any(|node| matches!(node.kind(), PreflopNodeKind::Flop));
        if !flops {
            prop_assert!(solution.values().iter().sum::<f64>().abs() < 1e-9);
        }
        // The same input gives the same output.
        let again = solve_multiway(&tree, &model, &options).map_err(|error| fail(&error))?;
        prop_assert_eq!(again, solution);
    }
}
