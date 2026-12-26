//! Library jobs of the Reisko GTO Solver.
//!
//! A [`Job`] describes what a library job solves: one situation, with its
//! ranges, pot, stack, rake and betting tree, that is solved on a set of
//! flops and stored as one pack. The manifest of a pack holds its job, so a
//! reader of the pack can build the same tree again and find a decision by
//! its line of actions.
//!
//! [`Job::parse`] reads a job file and checks it before anything runs.
//! [`Job::to_json`] writes the job with every default filled in. The file
//! `docs/CLI.md` of the repository describes the format.
//!
//! [`Job::solve_flop`] solves one flop of the job and returns a
//! [`SolvedFlop`]: a [`DecisionTable`] for every decision of the flop, what
//! the solve reached, and the same numbers as the blocks of a pack with
//! their keys. A writer of packs adds the blocks of every flop of the job.
//!
//! A job can ask for the values that a safe re-solve of the turn needs,
//! with its setting `pack.turn_values`. The solved flop then also has a
//! [`TurnValueTable`] for every line of the flop that leads to the turn,
//! and one more block for each. See [`Job::turn_values`]. The setting is
//! off by default, because these values make a pack many times larger.
//!
//! The crate is pure: it does no I/O, reads no clock and has no global
//! state. The command-line tool reads the files and prints the results.
//!
//! # Examples
//!
//! ```
//! use reisko_job::{Job, JobError};
//!
//! let text = r#"{
//!     "schema": 1,
//!     "name": "example",
//!     "ranges": { "out_of_position": "QQ+, AKs", "in_position": "JJ-88, AQs" },
//!     "pot": 100,
//!     "stack": 200,
//!     "flops": ["Ks 7d 4c"],
//!     "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
//! }"#;
//! let job = Job::parse(text)?;
//!
//! // The flop is held in its canonical form, and the defaults are filled in.
//! assert!(job.to_json().contains("\"4c7dKh\""));
//! assert_eq!(job.memory_limit(), 1 << 30);
//!
//! // The stored values of the solve of the flop fit into the default
//! // memory limit of 1 GiB.
//! job.check_memory()?;
//!
//! // An unknown field is an error.
//! let error = Job::parse(&text.replace("pot", "pott"));
//! assert!(matches!(error, Err(JobError::Syntax(_))));
//! # Ok::<(), JobError>(())
//! ```

mod flop;
mod job;

pub use flop::{DecisionTable, FlopError, SolvedFlop, TurnValueTable};
pub use job::{JOB_SCHEMA, Job, JobError, MAX_JOB_BYTES, NODE_BYTES};
