//! Property tests on random matrix games.
//!
//! A matrix game is the simplest zero-sum game: the first player picks a row,
//! the second player picks a column without seeing the row, and the first
//! player receives the entry.

use proptest::prelude::*;
use reisko_cfr::{Discount, Game, GameTree, Limits, Player, Solver, StateKind};

/// A strategy of the solver. The name `Strategy` is taken by proptest.
type Profile = reisko_cfr::Strategy;

/// A matrix game in extensive form. The state is the list of choices so far.
#[derive(Debug, Clone)]
struct MatrixGame {
    payoffs: Vec<Vec<f64>>,
}

impl MatrixGame {
    fn rows(&self) -> usize {
        self.payoffs.len()
    }

    fn columns(&self) -> usize {
        self.payoffs.first().map_or(0, Vec::len)
    }

    /// The best payoff the first player can guarantee with a pure row.
    fn maximin(&self) -> f64 {
        self.payoffs
            .iter()
            .map(|row| row.iter().copied().fold(f64::INFINITY, f64::min))
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// The lowest payoff the second player can guarantee with a pure column.
    fn minimax(&self) -> f64 {
        (0..self.columns())
            .map(|column| {
                self.payoffs
                    .iter()
                    .map(|row| row[column])
                    .fold(f64::NEG_INFINITY, f64::max)
            })
            .fold(f64::INFINITY, f64::min)
    }
}

impl Game for MatrixGame {
    type State = Vec<usize>;

    fn initial_state(&self) -> Vec<usize> {
        Vec::new()
    }

    fn kind(&self, state: &Vec<usize>) -> StateKind {
        match state[..] {
            [] => StateKind::Decision {
                player: Player::First,
                actions: self.rows(),
                info_set: "row".to_string(),
            },
            [_] => StateKind::Decision {
                player: Player::Second,
                actions: self.columns(),
                info_set: "column".to_string(),
            },
            [row, column, ..] => StateKind::Terminal {
                utility: self.payoffs[row][column],
            },
        }
    }

    fn next_state(&self, state: &Vec<usize>, index: usize) -> Vec<usize> {
        let mut next = state.clone();
        next.push(index);
        next
    }
}

fn matrix_game(max_size: usize) -> impl Strategy<Value = MatrixGame> {
    (1..=max_size, 1..=max_size)
        .prop_flat_map(|(rows, columns)| {
            proptest::collection::vec(proptest::collection::vec(-5.0..5.0f64, columns), rows)
        })
        .prop_map(|payoffs| MatrixGame { payoffs })
}

/// Weights that are scaled to probabilities for the given number of actions.
fn mixed(weights: &[f64], actions: usize) -> Vec<f64> {
    let weights = &weights[..actions];
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|weight| weight / sum).collect()
}

fn random_strategy(tree: &GameTree, game: &MatrixGame, weights: &[f64]) -> Option<Profile> {
    let mut strategy = tree.uniform_strategy();
    strategy.set("row", &mixed(weights, game.rows())).ok()?;
    strategy
        .set("column", &mixed(&weights[4..], game.columns()))
        .ok()?;
    Some(strategy)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn a_best_response_is_at_least_as_good_as_the_strategy(
        game in matrix_game(4),
        weights in proptest::collection::vec(0.01..1.0f64, 8),
    ) {
        let tree = GameTree::build(&game, Limits::new()).unwrap();
        let strategy = random_strategy(&tree, &game, &weights).unwrap();
        let value = tree.value(&strategy).unwrap();
        let first = tree.best_response_value(&strategy, Player::First).unwrap();
        let second = tree.best_response_value(&strategy, Player::Second).unwrap();
        prop_assert!(first >= value - 1e-12);
        prop_assert!(second >= -value - 1e-12);
        let exploitability = tree.exploitability(&strategy).unwrap();
        prop_assert!(exploitability >= -1e-12);
        prop_assert!((exploitability - f64::midpoint(first, second)).abs() < 1e-12);
        // A best response to a fixed strategy is a pure action, so its value
        // lies between the guarantees of pure play.
        prop_assert!(first >= game.maximin() - 1e-12);
        prop_assert!(-second <= game.minimax() + 1e-12);
    }

    #[test]
    fn strategies_sum_to_one_and_runs_are_reproducible(
        game in matrix_game(4),
        iterations in 1u64..60,
    ) {
        let tree = GameTree::build(&game, Limits::new()).unwrap();
        let mut solver = Solver::new(tree.clone(), Discount::dcfr());
        solver.run(iterations);
        let average = solver.average_strategy();
        for strategy in [&average, &solver.current_strategy()] {
            for (_, probabilities) in strategy.iter() {
                let sum: f64 = probabilities.iter().sum();
                prop_assert!((sum - 1.0).abs() < 1e-9);
                prop_assert!(probabilities.iter().all(|&p| (0.0..=1.0 + 1e-12).contains(&p)));
            }
        }
        prop_assert!(solver.exploitability() >= -1e-12);

        let mut again = Solver::new(tree, Discount::dcfr());
        again.run(iterations);
        let flat = |strategy: &Profile| -> Vec<f64> {
            strategy.iter().flat_map(|(_, p)| p.to_vec()).collect()
        };
        prop_assert_eq!(flat(&average), flat(&again.average_strategy()));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn the_solver_finds_the_value_of_the_game(game in matrix_game(4)) {
        let tree = GameTree::build(&game, Limits::new()).unwrap();
        let mut solver = Solver::new(tree, Discount::dcfr());
        solver.run(3_000);
        let exploitability = solver.exploitability();
        prop_assert!(exploitability < 0.01, "{}", exploitability);
        // The value of the game lies between the pure guarantees, and the
        // solved value is within the exploitability of it.
        let value = solver.value();
        prop_assert!(value >= game.maximin() - 0.02);
        prop_assert!(value <= game.minimax() + 0.02);
    }

    #[test]
    fn two_by_two_games_match_the_closed_form(
        a in -5.0..5.0f64, b in -5.0..5.0f64, c in -5.0..5.0f64, d in -5.0..5.0f64,
    ) {
        let game = MatrixGame { payoffs: vec![vec![a, b], vec![c, d]] };
        // With a saddle point the value is the common pure guarantee.
        // Without one, both players mix and the value is
        // (a d - b c) / (a + d - b - c).
        let expected = if game.maximin() >= game.minimax() - 1e-9 {
            game.maximin()
        } else {
            (a * d - b * c) / (a + d - b - c)
        };
        let tree = GameTree::build(&game, Limits::new()).unwrap();
        let mut solver = Solver::new(tree, Discount::dcfr());
        solver.run(5_000);
        prop_assert!(
            (solver.value() - expected).abs() < 0.01,
            "value {} but expected {}",
            solver.value(),
            expected
        );
    }
}
