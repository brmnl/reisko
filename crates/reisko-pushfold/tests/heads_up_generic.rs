//! Compares the heads-up solver with the generic CFR engine of `reisko-cfr`.
//!
//! The generic engine walks a game tree with one state per pair of hand
//! classes and is validated on games with known solutions. The heads-up
//! solver works on two vectors of frequencies. Both must agree on the same
//! game.
//!
//! The generic game is written out from the rules, in net chips of the first
//! player, so that it is zero-sum. It uses the equity of a class pair for
//! the showdown, while the solver under test uses the three probabilities of
//! a win, a tie and a loss.

mod common;

use std::error::Error;

use common::explicit::Explicit;
use reisko_cfr::{CfrError, Discount, GameTree, Limits, Player, Solver, Strategy};
use reisko_pushfold::{
    HeadsUpGame, HeadsUpStrategy, SolveOptions, StackValue, icm, preflop_equity, preflop_tie,
};
use reisko_ranges::HandClass;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// The allowed difference between numbers that both engines compute for the
/// same strategy.
const TOLERANCE: f64 = 1e-9;

/// The stacks, the small blind, the big blind and the ante of a game.
#[derive(Clone, Copy)]
struct Setup {
    stacks: [f64; 2],
    small_blind: f64,
    big_blind: f64,
    ante: f64,
}

impl Setup {
    /// Equal stacks in big blinds, with blinds of 0.5 and 1 and no ante.
    fn depth(stack: f64) -> Setup {
        Setup {
            stacks: [stack, stack],
            small_blind: 0.5,
            big_blind: 1.0,
            ante: 0.0,
        }
    }

    fn game(self, stack_value: StackValue) -> Result<HeadsUpGame, reisko_pushfold::HeadsUpError> {
        HeadsUpGame::new(
            self.stacks,
            self.small_blind,
            self.big_blind,
            self.ante,
            stack_value,
        )
    }

    /// Writes the chip game out for the generic engine. The utility is the
    /// first player's final stack less the starting stack.
    fn chip_tree(self) -> Result<GameTree, CfrError> {
        let effective = self.stacks[0].min(self.stacks[1]);
        let explicit = Explicit::new(
            -(self.small_blind + self.ante),
            self.big_blind + self.ante,
            // A win gains the effective stack, a loss costs it and a split
            // pot changes nothing. With a split counted as half a win, the
            // mean is the effective stack times twice the equity less one.
            |hand, opponent| effective * (2.0 * preflop_equity(hand, opponent) - 1.0),
        );
        GameTree::build(&explicit, Limits::new())
    }
}

/// Loads a strategy of the heads-up solver into a strategy of the generic
/// tree.
fn transfer(strategy: &HeadsUpStrategy, tree: &GameTree) -> Result<Strategy, CfrError> {
    let mut generic = tree.uniform_strategy();
    for class in HandClass::all() {
        let all_in = strategy.all_in(class);
        generic.set(&Explicit::all_in_key(class), &[1.0 - all_in, all_in])?;
        let call = strategy.call(class);
        generic.set(&Explicit::call_key(class), &[1.0 - call, call])?;
    }
    Ok(generic)
}

/// Reads a strategy of the generic tree as a strategy of the heads-up
/// solver.
fn transfer_back(generic: &Strategy) -> TestResult<HeadsUpStrategy> {
    let aggressive = |key: String| -> TestResult<f64> {
        let probabilities = generic.get(&key).ok_or("missing information set")?;
        Ok(probabilities[common::explicit::ACT])
    };
    let mut all_in = Vec::new();
    let mut call = Vec::new();
    for class in HandClass::all() {
        all_in.push(aggressive(Explicit::all_in_key(class))?);
        call.push(aggressive(Explicit::call_key(class))?);
    }
    Ok(HeadsUpStrategy::new(&all_in, &call)?)
}

fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= TOLERANCE,
        "{what}: {actual} from the heads-up solver, {expected} from the generic engine"
    );
}

/// Checks that the generic engine gives strategies of the heads-up solver
/// the same values, best response values and exploitability as the solver
/// reports. The strategies are taken after several numbers of iterations,
/// from the first rough ones to the converged one.
fn assert_agreement(setup: Setup) -> TestResult {
    let game = setup.game(StackValue::Chips)?;
    let tree = setup.chip_tree()?;
    for iterations in [0, 1, 7, 40, 10_000] {
        let options = SolveOptions::new().with_max_iterations(iterations);
        let solution = game.solve(&options);
        let evaluation = solution.evaluation();
        let generic = transfer(solution.strategy(), &tree)?;

        // The generic utilities are net of the starting stacks.
        let [first, second] = setup.stacks;
        let values = evaluation.values();
        assert_close(values[0] - first, tree.value(&generic)?, "value");
        assert_close(values[1] - second, -tree.value(&generic)?, "value");

        let best = evaluation.best_response_values();
        assert_close(
            best[0] - first,
            tree.best_response_value(&generic, Player::First)?,
            "best response of the first player",
        );
        assert_close(
            best[1] - second,
            tree.best_response_value(&generic, Player::Second)?,
            "best response of the second player",
        );
        assert_close(
            evaluation.exploitability(),
            tree.exploitability(&generic)?,
            "exploitability",
        );
    }
    Ok(())
}

/// Solves the game with both engines and checks that they find the same
/// value of the game.
///
/// The value of a strategy is within twice its exploitability of the value
/// of the game, because the exploitability is the mean of two gains that are
/// not negative. So the two values differ by at most twice the sum of the two
/// exploitabilities.
fn assert_same_equilibrium(setup: Setup, generic_iterations: u64) -> TestResult {
    let game = setup.game(StackValue::Chips)?;
    let solution = game.solve(&SolveOptions::new());
    assert!(solution.converged());
    let exploitability = solution.evaluation().exploitability();

    let mut generic = Solver::new(setup.chip_tree()?, Discount::dcfr());
    generic.run(generic_iterations);
    let generic_exploitability = generic.exploitability();
    // Both are near zero, measured in big blinds. With these bounds the two
    // values of the game agree within about 0.002 big blinds.
    assert!(exploitability < 1e-5, "{exploitability}");
    assert!(generic_exploitability < 1e-3, "{generic_exploitability}");

    let value = solution.evaluation().values()[0] - setup.stacks[0];
    let difference = (value - generic.value()).abs();
    let tolerance = 2.0 * (exploitability + generic_exploitability) + TOLERANCE;
    assert!(difference <= tolerance, "{difference} is above {tolerance}");

    // The heads-up solver's best response agrees with the generic one on a
    // strategy that it did not produce itself.
    let strategy = transfer_back(&generic.average_strategy())?;
    assert_close(
        game.evaluate(&strategy).exploitability(),
        generic_exploitability,
        "exploitability of the generic solution",
    );
    Ok(())
}

#[test]
fn strategies_get_the_same_numbers_at_10_big_blinds() -> TestResult {
    assert_agreement(Setup::depth(10.0))
}

#[test]
fn strategies_get_the_same_numbers_with_unequal_stacks_and_an_ante() -> TestResult {
    assert_agreement(Setup {
        stacks: [1_800.0, 650.0],
        small_blind: 40.0,
        big_blind: 100.0,
        ante: 12.5,
    })?;
    assert_agreement(Setup {
        stacks: [3.25, 40.0],
        small_blind: 0.5,
        big_blind: 1.0,
        ante: 0.0,
    })
}

#[test]
fn both_engines_find_the_same_value_at_3_big_blinds() -> TestResult {
    assert_same_equilibrium(Setup::depth(3.0), 60)
}

#[test]
fn both_engines_find_the_same_value_at_10_big_blinds() -> TestResult {
    assert_same_equilibrium(Setup::depth(10.0), 60)
}

#[test]
fn both_engines_find_the_same_value_at_25_big_blinds() -> TestResult {
    assert_same_equilibrium(Setup::depth(25.0), 60)
}

#[test]
fn tournament_values_get_the_same_numbers_from_the_generic_engine() -> TestResult {
    // Three players with 10, 6 and 9 big blinds. The third player is not in
    // the hand. The prizes are 50, 30 and 20.
    let setup = Setup {
        stacks: [10.0, 6.0],
        ..Setup::depth(0.0)
    };
    let other = 9.0;
    let payouts = [50.0, 30.0, 20.0];
    let game = setup.game(StackValue::Icm {
        other_stacks: vec![other],
        payouts: payouts.to_vec(),
    })?;

    // The prize equity of one of the two players for the final stacks of
    // both, computed here from the rules.
    let prize = |player: usize, first: f64, second: f64| -> f64 {
        icm(&[first, second, other], &payouts).map_or(f64::NAN, |equities| equities[player])
    };
    let [first, second] = setup.stacks;
    let effective = first.min(second);
    // The game is not zero-sum. Each player's values are checked in a
    // zero-sum game of their own: the utility is the first player's prize
    // equity, or the negative of the second player's.
    for (player, sign) in [(Player::First, 1.0), (Player::Second, -1.0)] {
        let index = player.index();
        let explicit = Explicit::new(
            sign * prize(index, first - 0.5, second + 0.5),
            sign * prize(index, first + 1.0, second - 1.0),
            |hand, opponent| {
                let tie = preflop_tie(hand, opponent);
                let win = preflop_equity(hand, opponent) - tie / 2.0;
                let lose = 1.0 - win - tie;
                sign * (win * prize(index, first + effective, second - effective)
                    + tie * prize(index, first, second)
                    + lose * prize(index, first - effective, second + effective))
            },
        );
        let tree = GameTree::build(&explicit, Limits::new())?;
        for iterations in [0, 5, 10_000] {
            let solution = game.solve(&SolveOptions::new().with_max_iterations(iterations));
            let evaluation = solution.evaluation();
            let generic = transfer(solution.strategy(), &tree)?;
            assert_close(
                evaluation.values()[index],
                sign * tree.value(&generic)?,
                "value",
            );
            assert_close(
                evaluation.best_response_values()[index],
                tree.best_response_value(&generic, player)?,
                "best response",
            );
        }
    }
    Ok(())
}
