//! Tests of the evaluation of a given heads-up strategy: against the
//! solver, whose own evaluation it must repeat, and against values worked
//! out by hand.

use reisko_preflop::{
    HeadsUpSolution, PreflopConfig, PreflopError, PreflopNodeKind, PreflopTree, RaiseSizes,
    SolveOptions, evaluate_heads_up, solve_heads_up,
};
use reisko_ranges::HandClass;
use reisko_values::EquityModel;

const CLASSES: usize = HandClass::COUNT;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Returns the strategy of a solution in the form that the evaluation
/// takes: for every node the frequencies of all actions in a row.
fn strategy_of(tree: &PreflopTree, solution: &HeadsUpSolution) -> Vec<Vec<f64>> {
    (0..tree.len())
        .map(|node| {
            let Some(decision) = solution.decision(node) else {
                return Vec::new();
            };
            (0..decision.actions().len())
                .filter_map(|action| decision.frequencies(action))
                .flatten()
                .copied()
                .collect()
        })
        .collect()
}

/// Returns a strategy in which every hand class takes one action at every
/// decision: the action with the given number, or the last one.
fn pure(tree: &PreflopTree, action: usize) -> Vec<Vec<f64>> {
    tree.nodes()
        .iter()
        .map(|node| {
            let PreflopNodeKind::Decision { actions, .. } = node.kind() else {
                return Vec::new();
            };
            let taken = action.min(actions.len() - 1);
            let mut entry = vec![0.0; actions.len() * CLASSES];
            entry[taken * CLASSES..(taken + 1) * CLASSES].fill(1.0);
            entry
        })
        .collect()
}

#[test]
fn the_strategy_of_a_solution_evaluates_to_the_solution() -> TestResult {
    // 20 big blinds with the default sizes: three lines reach the flop.
    let tree = PreflopTree::build(&PreflopConfig::new(2, 2_000, 50, 100)?)?;
    let model = EquityModel::new();
    let options = SolveOptions::new().with_target(0.0).with_max_iterations(30);
    let solved = solve_heads_up(&tree, &model, &options)?;
    let found = evaluate_heads_up(&tree, &strategy_of(&tree, &solved), &model, &options)?;
    assert_eq!(found.iterations(), 0);
    assert!(!found.converged());
    assert_eq!(found.leaves(), solved.leaves());
    assert_eq!(found.is_prize_equity(), solved.is_prize_equity());
    let close = |first: f64, second: f64| (first - second).abs() < 1e-9;
    for seat in 0..2 {
        assert!(close(found.values()[seat], solved.values()[seat]));
        assert!(close(found.gains()[seat], solved.gains()[seat]));
        assert!(solved.gains()[seat] > 0.01, "{:?}", solved.gains());
    }
    assert!(close(found.exploitability(), solved.exploitability()));
    let mut decisions = 0;
    for node in 0..tree.len() {
        let (Some(first), Some(second)) = (found.decision(node), solved.decision(node)) else {
            assert!(found.decision(node).is_none() && solved.decision(node).is_none());
            continue;
        };
        decisions += 1;
        assert_eq!(first.seat(), second.seat());
        assert_eq!(first.actions(), second.actions());
        for action in 0..first.actions().len() {
            let pairs = [
                (first.frequencies(action), second.frequencies(action)),
                (first.values(action), second.values(action)),
            ];
            for (first, second) in pairs {
                let (first, second) = (first.ok_or("numbers")?, second.ok_or("numbers")?);
                assert!(first.iter().zip(second).all(|(a, b)| close(*a, *b)));
            }
        }
    }
    assert!(decisions >= 4, "{decisions}");
    // With a target above the exploitability, the strategy is within it.
    let loose = SolveOptions::new().with_target(1_000.0);
    assert!(evaluate_heads_up(&tree, &strategy_of(&tree, &solved), &model, &loose)?.converged());
    // The solver gives the same solution again: the evaluation is a
    // function next to it.
    assert_eq!(solve_heads_up(&tree, &model, &options)?, solved);
    Ok(())
}

#[test]
fn a_strategy_that_always_folds_has_its_values_by_hand() -> TestResult {
    // Ten big blinds, all-in or fold. The small blind folds every hand,
    // and the big blind would fold every hand to an all-in.
    let config =
        PreflopConfig::new(2, 1_000, 50, 100)?.with_sizes(&RaiseSizes::new(&[], &[], &[]))?;
    let tree = PreflopTree::build(&config)?;
    let folds = pure(&tree, 0);
    let options = SolveOptions::new();
    let found = evaluate_heads_up(&tree, &folds, &EquityModel::new(), &options)?;
    // The small blind loses its blind in every hand.
    assert!(
        (found.values()[0] + 50.0).abs() < 1e-9,
        "{:?}",
        found.values()
    );
    assert!((found.values()[1] - 50.0).abs() < 1e-9);
    // Its best response moves all-in with every hand and wins the big
    // blind: 100 chips in place of a loss of 50. The big blind cannot do
    // better than to win the small blind in every hand.
    assert!(
        (found.gains()[0] - 150.0).abs() < 1e-9,
        "{:?}",
        found.gains()
    );
    assert!(found.gains()[1].abs() < 1e-9);
    assert!((found.exploitability() - 75.0).abs() < 1e-9);
    assert!(!found.converged());

    // Both seats always take their last action: an all-in and a call with
    // every hand. Nobody wins on average, and each seat gains by folding
    // its worst hands.
    let calls = evaluate_heads_up(
        &tree,
        &pure(&tree, usize::MAX),
        &EquityModel::new(),
        &options,
    )?;
    assert!(calls.values()[0].abs() < 1e-6 && calls.values()[1].abs() < 1e-6);
    assert!(calls.gains()[0] > 1.0 && calls.gains()[1] > 1.0);
    Ok(())
}

#[test]
fn a_strategy_that_does_not_fit_the_tree_is_refused() -> TestResult {
    let tree = PreflopTree::build(&PreflopConfig::new(2, 2_000, 50, 100)?)?;
    let model = EquityModel::new();
    let options = SolveOptions::new();
    let valid = pure(&tree, 0);
    assert!(evaluate_heads_up(&tree, &valid, &model, &options).is_ok());
    let refused = |strategy: &[Vec<f64>], node: usize| {
        assert_eq!(
            evaluate_heads_up(&tree, strategy, &model, &options),
            Err(PreflopError::InvalidStrategy(node))
        );
    };
    // One entry too few, one too many and none: the error states both
    // numbers, and names no node.
    let mut long = valid.clone();
    long.push(Vec::new());
    for strategy in [&valid[..valid.len() - 1], &long[..], &[]] {
        let error = evaluate_heads_up(&tree, strategy, &model, &options);
        let expected = PreflopError::StrategyLength {
            entries: strategy.len(),
            nodes: tree.len(),
        };
        assert_eq!(error, Err(expected));
    }
    let message = evaluate_heads_up(&tree, &long, &model, &options)
        .err()
        .ok_or("an error")?
        .to_string();
    let nodes = tree.len();
    assert_eq!(
        message,
        format!(
            "the strategy has {} entries, but the tree has {nodes} nodes",
            nodes + 1
        )
    );
    // The root: frequencies that do not sum to one, one below 0, one that
    // is not a number, and an entry of the wrong length.
    for change in [0.5, -0.1, f64::NAN] {
        let mut strategy = valid.clone();
        strategy[0][3] = change;
        refused(&strategy, 0);
    }
    // Frequencies of a class that sum to one and are not from 0 to 1: 1.5
    // with one action and -0.5 with another. The class takes the first
    // action in the valid strategy.
    let PreflopNodeKind::Decision { actions, .. } = tree.nodes()[0].kind() else {
        return Err("the root is a decision".into());
    };
    assert!(actions.len() >= 2);
    let mut strategy = valid.clone();
    assert_eq!((strategy[0][3], strategy[0][CLASSES + 3]), (1.0, 0.0));
    strategy[0][3] = 1.5;
    strategy[0][CLASSES + 3] = -0.5;
    let sum: f64 = strategy[0].iter().skip(3).step_by(CLASSES).sum();
    assert!((sum - 1.0).abs() < 1e-12, "{sum}");
    refused(&strategy, 0);
    let mut strategy = valid.clone();
    strategy[0].pop();
    refused(&strategy, 0);
    // A sum within a millionth of one is taken as one.
    let mut strategy = valid.clone();
    strategy[0][3] = 1.0 - 1e-7;
    assert!(evaluate_heads_up(&tree, &strategy, &model, &options).is_ok());
    // An entry for a node that is not a decision.
    let end = tree
        .nodes()
        .iter()
        .position(|node| !matches!(node.kind(), PreflopNodeKind::Decision { .. }))
        .ok_or("a node that ends a line")?;
    let mut strategy = valid.clone();
    strategy[end] = vec![1.0; CLASSES];
    refused(&strategy, end);
    // Three players.
    let multiway = PreflopTree::build(&PreflopConfig::new(3, 2_000, 50, 100)?)?;
    assert_eq!(
        evaluate_heads_up(&multiway, &[], &model, &options),
        Err(PreflopError::NotHeadsUp(3))
    );
    Ok(())
}
