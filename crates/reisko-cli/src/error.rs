//! The error of a command.

use std::io;

use reisko_cli::JobError;
use reisko_postflop::PostflopError;
use reisko_pushfold::{HeadsUpError, MultiwayError};
use reisko_tree::TreeError;

/// The reason why a command failed after its command line was read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    /// A push/fold game of two players is invalid.
    #[error("{0}")]
    HeadsUp(#[from] HeadsUpError),
    /// A push/fold game of three or more players is invalid.
    #[error("{0}")]
    Multiway(#[from] MultiwayError),
    /// An option of the sample of deals was given for a game of two
    /// players, which is solved without a sample.
    #[error(
        "{0} applies to three or more players; a game of two players is solved without a sample"
    )]
    SampleOption(&'static str),
    /// An option of the solver for three or more players was given for a
    /// preflop tree of two players.
    #[error("{0} applies to three or more players; the solver for two players does not use it")]
    MultiwayOption(&'static str),
    /// A preflop table or tree is invalid, or its solve cannot run.
    #[error("{0}")]
    Preflop(#[from] reisko_preflop::PreflopError),
    /// The line of a preflop decision does not lead to a decision.
    #[error("{0}")]
    PreflopLine(String),
    /// The betting tree cannot be built.
    #[error("the betting tree is invalid: {0}")]
    Tree(#[from] TreeError),
    /// The betting tree alone is larger than the memory limit.
    #[error(
        "the betting tree has {nodes} nodes and needs about {needed} bytes, above the memory \
         limit of {limit} bytes; raise --memory-limit or use fewer sizes or raises"
    )]
    TreeMemory {
        /// The number of nodes of the tree.
        nodes: usize,
        /// The estimated number of bytes of the tree.
        needed: u64,
        /// The limit in bytes.
        limit: u64,
    },
    /// The subgame cannot be set up from the board and the ranges.
    #[error("{0}")]
    Subgame(#[from] PostflopError),
    /// The solve needs more memory than the limit.
    #[error(
        "the solve needs {needed} bytes, above the memory limit of {limit} bytes; raise \
         --memory-limit or use fewer sizes, fewer raises or narrower ranges"
    )]
    SolveMemory {
        /// The number of bytes the solve would allocate.
        needed: u64,
        /// The limit in bytes.
        limit: u64,
    },
    /// A file could not be read.
    #[error("{path}: {source}")]
    Read {
        /// The path as it was given.
        path: String,
        /// The error of the operating system.
        source: io::Error,
    },
    /// A job file is not valid.
    #[error("{path}: {source}")]
    Job {
        /// The path as it was given.
        path: String,
        /// What is wrong with the job.
        source: JobError,
    },
    /// An iteration file is not valid.
    #[error("{path}: {source}")]
    Iteration {
        /// The path as it was given.
        path: String,
        /// What is wrong with the iteration.
        source: reisko_cli::IterationError,
    },
    /// The size of a pack could not be computed, or the pack format does
    /// not take the data.
    #[error("the pack cannot be laid out: {0}")]
    Store(String),
    /// A file could not be written.
    #[error("{path}: {source}")]
    Write {
        /// The path of the file.
        path: String,
        /// The error of the operating system.
        source: io::Error,
    },
    /// A work directory cannot be used.
    #[error("{path}: {reason}")]
    Work {
        /// The path of the work directory or of a file in it.
        path: String,
        /// Why it cannot be used.
        reason: String,
    },
    /// A pack cannot be used, or it failed a check.
    #[error("{path}: {reason}")]
    Pack {
        /// The path of the pack.
        path: String,
        /// Why it is rejected.
        reason: String,
    },
    /// The pack exists and may not be replaced.
    #[error("{0} exists already; give --overwrite to replace it")]
    Exists(String),
    /// A flop missed the target in a strict run.
    #[error(
        "the flop {flop} reached {reached} of the pot, above the target of {target}; no pack \
         is written with --strict, and the parts stay in {work}"
    )]
    Strict {
        /// The flop.
        flop: String,
        /// The exploitability that was reached, as a percentage.
        reached: String,
        /// The target, as a percentage.
        target: String,
        /// The path of the work directory.
        work: String,
    },
    /// The solution of a flop cannot be stored.
    #[error("the flop {flop} cannot be stored: {reason}")]
    Flop {
        /// The flop.
        flop: String,
        /// Why its solution is not stored.
        reason: String,
    },
    /// The result could not be written to standard output.
    #[error("cannot write the result: {0}")]
    Output(#[source] io::Error),
}
