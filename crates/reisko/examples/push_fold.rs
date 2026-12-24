//! Solves the push/fold game of two players with 10 big blinds each.
//!
//! The small blind moves all-in or folds, and the big blind calls or folds.
//!
//! Run it with `cargo run -p reisko --example push_fold`.

#![expect(clippy::print_stdout, reason = "the example prints its result")]

use reisko::pushfold::{HeadsUpGame, SolveOptions, StackValue};
use reisko::ranges::HandClass;

/// Solves the game and prints the ranges, the values and the exploitability.
pub(crate) fn main() -> Result<(), Box<dyn std::error::Error>> {
    // All numbers are in big blinds: the two stacks, the small blind, the
    // big blind and the ante. The players play for chips.
    let game = HeadsUpGame::new([10.0, 10.0], 0.5, 1.0, 0.0, StackValue::Chips)?;
    let solution = game.solve(&SolveOptions::new());
    let strategy = solution.strategy();

    // The ranges in range notation. A weight after a colon is a frequency.
    println!("all-in: {}", strategy.all_in_range());
    println!("call:   {}", strategy.call_range());

    // One of the 169 hand classes.
    let hand: HandClass = "K7o".parse()?;
    println!(
        "{hand}: all-in {:.3}, call {:.3}",
        strategy.all_in(hand),
        strategy.call(hand)
    );

    // The values are the average stacks after the hand. The exploitability
    // is what a player could gain on average by playing a best response:
    // the mean of the gains of the two players.
    let evaluation = solution.evaluation();
    let [small_blind, big_blind] = evaluation.values();
    println!("stacks after the hand: {small_blind:.4} and {big_blind:.4} big blinds");
    println!(
        "exploitability: {:.1e} big blinds after {} iterations",
        evaluation.exploitability(),
        solution.iterations()
    );

    // The default target is a millionth of the blinds.
    assert!(solution.converged());
    assert!(evaluation.exploitability() <= 1e-6 * game.pot_value());
    Ok(())
}
