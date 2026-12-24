//! Solves the round before the flop for two players with 20 big blinds.
//!
//! A line that reaches the flop is valued by the equity model. The result
//! is an equilibrium of this model, not of the whole game.
//!
//! Run it with `cargo run -p reisko --example preflop`.

#![expect(clippy::print_stdout, reason = "the example prints its result")]

use reisko::preflop::{PreflopConfig, PreflopTree, SolveOptions, solve_heads_up};
use reisko::ranges::HandClass;
use reisko::values::{EquityModel, class_index};

/// Solves the tree and prints the first decision of the small blind.
pub(crate) fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Two players with 2,000 chips each, blinds of 50 and 100 chips, and the
    // default raise sizes.
    let config = PreflopConfig::new(2, 2_000, 50, 100)?;
    let tree = PreflopTree::build(&config)?;
    println!("nodes of the tree: {}", tree.nodes().len());

    // The equity model gives each hand its share of the pot at a showdown.
    // It knows nothing of the betting after the flop.
    let model = EquityModel::new();
    let solution = solve_heads_up(&tree, &model, &SolveOptions::new())?;

    // The exploitability is exact within the model. The leaves say how the
    // ends of the lines were valued.
    let leaves = solution.leaves();
    println!(
        "exploitability: {:.3} chips after {} iterations",
        solution.exploitability(),
        solution.iterations()
    );
    println!(
        "lines: {} exact, {} solved, {} modeled",
        leaves.exact, leaves.solved, leaves.modeled
    );

    // The first decision: node 0 is the root, where the small blind acts.
    let root = solution.decision(0).ok_or("the root is a decision")?;
    // One frequency per action for a hand class.
    println!("actions: {:?}", root.actions());
    for name in ["AA", "A5s", "T9s", "K7o", "72o"] {
        let class = class_index(name.parse::<HandClass>()?);
        let mut frequencies = Vec::new();
        for action in 0..root.actions().len() {
            frequencies.push(root.frequencies(action).ok_or("the action")?[class]);
        }
        println!("{name}: {frequencies:.3?}");
    }

    assert!(solution.converged());
    assert!(leaves.modeled > 0);
    Ok(())
}
