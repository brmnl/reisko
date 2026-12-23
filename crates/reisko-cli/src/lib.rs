//! Job files of the command-line tool of the Reisko GTO Solver.
//!
//! The package `reisko-cli` builds the command `reisko`. This library holds
//! the part of it that other code can use: the [`Job`], which describes
//! what a library job solves. A job is one situation, with its ranges, pot,
//! stack, rake and betting tree, that is solved on a set of flops and
//! stored as one pack.
//!
//! [`Job::parse`] reads a job file and checks it before anything runs.
//! [`Job::to_json`] writes the job with every default filled in. The file
//! `docs/CLI.md` of the repository describes the format.
//!
//! The library is pure: it does no I/O, reads no clock and has no global
//! state. The command reads the files and prints the results.
//!
//! # Examples
//!
//! ```
//! use reisko_cli::{Job, JobError};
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
//! assert_eq!(job.threads(), 1);
//!
//! // The solve of the flop fits into the default memory limit of 1 GiB.
//! job.check_memory()?;
//!
//! // An unknown field is an error.
//! let error = Job::parse(&text.replace("pot", "pott"));
//! assert!(matches!(error, Err(JobError::Syntax(_))));
//! # Ok::<(), JobError>(())
//! ```

mod job;

pub use job::{JOB_SCHEMA, Job, JobError, MAX_JOB_BYTES, NODE_BYTES};
