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
//! The command `estimate` reads a job file and predicts the memory, the
//! storage and the time of the job on this machine. The command `generate`
//! solves the flops of a job and writes a pack, and `resume` goes on with a
//! job that was stopped.
//!
//! The arguments, the exit status, the shape of the JSON and the format of
//! a job file are described in `docs/CLI.md` of the repository.
//! `reisko --help` and the help of each command list the arguments with
//! their defaults.
//!
//! This binary is where input and output happen. The solver crates and the
//! library of this package do no I/O. `solve` reads no clock and no file,
//! and its only randomness is the seeded sample of deals of a push/fold
//! game of three or more players. The same arguments give the same output
//! on every run. `estimate` reads the job file, and it reads the clock to
//! time a few iterations unless that is switched off. `generate` and
//! `resume` read and write files, and they read the clock for the date of
//! the generation and for the progress lines. The pack that they write
//! depends only on the job, the date and the name of the job file.

mod cli;
mod date;
mod error;
mod estimate;
mod generate;
mod input;
mod output;
mod parse;
mod postflop;
mod pushfold;
mod work;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command, Spot};
use crate::error::CliError;

/// The version of the shape of the JSON that the commands write. It is the
/// field `schema` of every result.
pub(crate) const SCHEMA: u32 = 1;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return output::usage(&error),
    };
    match run(&cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => output::failure(&error),
    }
}

/// Runs a command and writes its result.
fn run(command: &Command) -> Result<(), CliError> {
    match command {
        Command::Estimate(args) => {
            let job = input::job(&args.job)?;
            output::json(&estimate::estimate(args, &job)?, args.output.pretty)
        }
        Command::Generate(args) => output::json(&generate::generate(args)?, args.run.output.pretty),
        Command::Resume(args) => output::json(&generate::resume(args)?, args.run.output.pretty),
        Command::Solve { spot } => match spot {
            Spot::Pushfold(args) => output::json(&pushfold::solve(args)?, args.output.pretty),
            Spot::Postflop(args) => output::json(&postflop::solve(args)?, args.output.pretty),
        },
    }
}
