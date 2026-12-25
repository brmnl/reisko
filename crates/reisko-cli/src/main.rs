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
//! - `reisko solve preflop` solves the round before the flop for two to nine
//!   players. It prints text, or JSON with `--json`.
//!
//! The command `estimate` reads a job file and predicts the memory, the
//! storage and the time of the job on this machine. The command `generate`
//! solves the flops of a job and writes a pack, and `resume` goes on with a
//! job that was stopped. `split` divides a job into parts, and `merge` puts
//! the packs of the parts together. The commands `verify`, `inspect`,
//! `coverage` and `diff` check and show packs. The commands `evaluate`,
//! `range`, `report` and `sample` are the study functions on a pack.
//! `coverage` and `diff` check and show packs, and `bench` measures speed
//! and memory on this machine. The command `iterate` solves preflop and the
//! flops of its lines in turn, with packs in a directory between the
//! rounds.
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

mod bench;
mod cli;
mod coverage;
mod date;
mod diff;
mod error;
mod estimate;
mod flops;
mod generate;
mod input;
mod inspect;
mod iterate;
mod line;
mod output;
mod packs;
mod parse;
mod postflop;
mod preflop;
mod pushfold;
mod split;
mod study;
mod verify;
mod work;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command, Spot, ViewArgs};
use crate::error::CliError;

/// The version of the shape of the JSON that the commands write. It is the
/// field `schema` of every result.
pub(crate) const SCHEMA: u32 = 1;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return output::usage(&error),
    };
    if let Command::Sample(args) = &cli.command
        && let Err(error) = args.check()
    {
        return output::usage(&error);
    }
    match run(&cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => output::failure(&error),
    }
}

/// Writes a result as text, or as JSON if that was asked for.
fn show<T: serde::Serialize>(
    view: &ViewArgs,
    result: &T,
    text: impl FnOnce() -> String,
) -> Result<(), CliError> {
    if view.json || view.pretty {
        output::json(result, view.pretty)
    } else {
        output::text(&text())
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
        Command::Iterate(args) => {
            let result = iterate::iterate(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Split(args) => output::json(&split::split(args)?, args.output.pretty),
        Command::Merge(args) => output::json(&split::merge(args)?, args.output.pretty),
        Command::Bench(args) => {
            let result = bench::bench(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Verify(args) => {
            // The result of `verify` is written also for a pack that fails
            // a check. It says what is wrong.
            let result = verify::verify(args)?;
            show(&args.view, &result, || result.text())?;
            result.failure().map_or(Ok(()), Err)
        }
        Command::Inspect(args) => {
            let result = inspect::inspect(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Coverage(args) => {
            let result = coverage::coverage(args)?;
            show(&args.view, &result, || result.text(args.list))
        }
        Command::Diff(args) => {
            let result = diff::diff(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Evaluate(args) => {
            let result = study::evaluate::evaluate(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Range(args) => {
            let result = study::range::range(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Report(args) => {
            let result = study::report::report(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Sample(args) => {
            let result = study::sample::sample(args)?;
            show(&args.view, &result, || result.text())
        }
        Command::Solve { spot } => match spot {
            Spot::Pushfold(args) => output::json(&pushfold::solve(args)?, args.output.pretty),
            Spot::Postflop(args) => {
                let result = postflop::solve(args)?;
                // A solve that its iteration limit ended says so in its
                // result, and here in words. The status stays 0.
                if let Some(text) = result.limit_text() {
                    output::warning(&text);
                }
                output::json(&result, args.output.pretty)
            }
            Spot::Preflop(args) => {
                let result = preflop::solve(args)?;
                show(&args.view, &result, || result.text())
            }
        },
    }
}
