//! The library part of the command-line tool of the Reisko GTO Solver.
//!
//! The package `reisko-cli` builds the command `reisko`. This library
//! re-exports the [`Job`] of the `reisko-job` crate, which describes what a
//! library job solves, and holds the [`Iteration`] that the command
//! `reisko iterate` reads. The file `docs/CLI.md` of the repository
//! describes the commands and the formats of both files.
//!
//! # Examples
//!
//! ```
//! use reisko_cli::{JOB_SCHEMA, Job};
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
//! assert_eq!((JOB_SCHEMA, job.name()), (1, "example"));
//! # Ok::<(), reisko_cli::JobError>(())
//! ```

mod iteration;

pub use iteration::{FlopLine, ITERATION_SCHEMA, Iteration, IterationError, MAX_ITERATION_BYTES};
pub use reisko_job::{JOB_SCHEMA, Job, JobError, MAX_JOB_BYTES, NODE_BYTES};
