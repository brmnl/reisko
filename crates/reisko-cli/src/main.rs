//! Command-line tool of the Reisko GTO Solver.
//!
//! The binary is named `reisko`. Its command `solve` solves a single spot
//! and prints the result as JSON:
//!
//! - `reisko solve pushfold` solves an all-in or fold game before the flop
//!   for two to nine players, with chip values or with prize equity under
//!   the Independent Chip Model.
//! - `reisko solve postflop` solves a heads-up subgame that starts on the
//!   flop, the turn or the river.
//!
//! The arguments, the exit status and the shape of the JSON are described
//! in `docs/CLI.md` of the repository. `reisko --help` and the help of each
//! command list the arguments with their defaults.
//!
//! This crate is where input and output happen. The solver crates do no
//! I/O. The command reads no clock and no file, and its only randomness is
//! the seeded sample of deals of a push/fold game of three or more players.
//! The same arguments give the same output on every run.

mod cli;
mod error;
mod output;
mod parse;
mod postflop;
mod pushfold;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command, Spot};

/// The version of the shape of the JSON that `solve` writes. It is the
/// field `schema` of every result.
pub(crate) const SCHEMA: u32 = 1;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return output::usage(&error),
    };
    let done =
        match &cli.command {
            Command::Solve { spot } => match spot {
                Spot::Pushfold(args) => pushfold::solve(args)
                    .and_then(|result| output::json(&result, args.output.pretty)),
                Spot::Postflop(args) => postflop::solve(args)
                    .and_then(|result| output::json(&result, args.output.pretty)),
            },
        };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => output::failure(&error),
    }
}
