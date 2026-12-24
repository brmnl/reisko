//! Solves a river subgame and prints its exploitability.
//!
//! Run it with `cargo run -p reisko --example river`.

#![expect(clippy::print_stdout, reason = "the example prints its result")]

use reisko::cards::Card;
use reisko::cfr::Discount;
use reisko::postflop::{SolveOptions, Solver, Subgame};
use reisko::ranges::HandRange;
use reisko::tree::{BetSizes, BetTree, Position, Street, TreeConfig};

/// Solves the subgame and prints the first decision.
pub(crate) fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The board and a range for each player. The player out of position
    // acts first.
    let board = Card::parse_list("Ks 7d 4c 3h 2s")?;
    let out_of_position: HandRange = "KK, 77, AK, KQ, QJs, 65s".parse()?;
    let in_position: HandRange = "AA, 44, AK, KJ, JTs, A5s".parse()?;

    // A pot of 100 chips with 200 chips behind. The sizes are fractions of
    // the pot: a bet of a third of the pot or of the pot, and a raise of the
    // pot. A bet is raised at most once. An all-in is always possible.
    let config = TreeConfig::new(Street::River, 100, 200)
        .with_sizes(&BetSizes::new(&[0.33, 1.0], &[1.0]))
        .with_max_raises(1);
    let tree = BetTree::build(&config)?;

    // The subgame removes the hands that share a card with the board.
    let hands = |range: &HandRange| range.iter().collect::<Vec<_>>();
    let subgame = Subgame::new(&board, &hands(&out_of_position), &hands(&in_position), tree)?;
    println!("memory of the solve: {} bytes", subgame.memory_bytes());

    // Solve to 0.1 percent of the pot or stop after 2,000 iterations.
    let mut solver = Solver::new(subgame, Discount::dcfr());
    let options = SolveOptions::new()
        .with_target(0.001)
        .with_max_iterations(2_000);
    let report = solver.solve(&options);

    // The exploitability is what a best response gains on average against
    // the strategy. It is computed exactly.
    println!(
        "exploitability: {:.3} chips, {:.3} percent of the pot, after {} iterations",
        report.exploitability(),
        100.0 * report.exploitability_share(),
        report.iterations()
    );
    let [first, second] = report.values();
    println!("values: {first:.2} and {second:.2} chips of the pot");

    // The strategy of the first decision: node 0 is the root of the tree.
    let strategy = solver.strategy(0).ok_or("the root is a decision")?;
    let actions: Vec<String> = strategy.actions().iter().map(ToString::to_string).collect();
    println!("actions: {}", actions.join(", "));
    // The strategy has one row per hand of the player, in the order of the
    // subgame. A hand is written with its higher card first.
    let hands = solver.subgame().hands(Position::OutOfPosition);
    for name in ["Kh Kd", "7h 7c", "Ah Kd", "Kh Qd", "Qh Jh", "6h 5h"] {
        let cards = Card::parse_list(name)?;
        let index = hands
            .iter()
            .position(|hand| hand[..] == cards[..])
            .ok_or("the hand is in the range")?;
        let frequencies = strategy.hand(index).ok_or("the hand has a strategy")?;
        println!("{name}: {frequencies:.3?}");
    }

    assert!(report.converged());
    assert!(report.exploitability_share() <= 0.001);
    Ok(())
}
