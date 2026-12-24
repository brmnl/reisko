//! The directory of an iteration.
//!
//! The directory holds what a run needs to go on after it stopped:
//!
//! - `lock`: the lock file with the mark of a work directory.
//! - `iteration.json`: the iteration with every default filled in.
//! - `state.json`: the name of the iteration file, the date of the first
//!   start and the version of the solver.
//! - `round-NNN.json`: what the round with the number `NNN` found, with the
//!   ranges at every flop and the ranges of the jobs that follow from them.
//! - `round-NNN.preflop.json`: the preflop solution of the round, as
//!   `reisko solve preflop --json` writes it.
//! - `round-NNN.line-K.json`: the job that solves the flops of the line
//!   that ends at the node `K`, for the ranges of the round.
//! - `round-NNN.line-K.pack` with its report: the pack of that job. While
//!   it is generated, its work directory is next to it.
//!
//! The directory is protected like the work directory of `generate`. A run
//! holds the lock for as long as it lives. It writes only into a directory
//! with the mark, checks before every write that the directory is still
//! the one that it locked, and writes every file under a temporary name
//! first. The packs are written by the code of `generate`, with its own
//! work directory and its own checks.
//!
//! A run removes nothing from the directory: the packs of every round stay.

use std::fs::File;
use std::path::{Path, PathBuf};

use reisko_cli::{Iteration, MAX_ITERATION_BYTES};
use reisko_store::crc32;
use serde::{Deserialize, Serialize};

use crate::SCHEMA;
use crate::error::CliError;
use crate::packs::quoted;
use crate::work::{
    FOREIGN, LOCK_FILE, SOLVER_VERSION, check_job_file, lock_directory, read_file, shown,
    still_ours, temporary_of, write_in,
};

/// The file with the iteration of a directory.
const INPUT_FILE: &str = "iteration.json";

/// The file with the state of a directory.
const STATE_FILE: &str = "state.json";

/// The largest state file in bytes that is read.
const MAX_STATE_BYTES: u64 = 4_096;

/// What the directory records besides the iteration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    schema: u32,
    kind: String,
    /// The name of the iteration file without its directories.
    input_file: String,
    /// The date of the generation of the packs: the day of the first
    /// start.
    pub(crate) date: String,
    /// The version of the solver that started the iteration.
    solver_version: String,
}

/// The directory of an iteration that is open.
#[derive(Debug)]
pub(crate) struct IterationDir {
    path: PathBuf,
    pub(crate) state: State,
    /// A checksum of the full iteration, which every round file records.
    crc: u32,
    /// The lock file of the directory, open. The lock is held while this
    /// value lives, except on a file system without locks.
    lock: File,
}

impl IterationDir {
    /// Opens the directory of an iteration, or creates it.
    ///
    /// A directory that is new, empty or without a state gets the
    /// iteration and the state. A directory with a state is taken only if
    /// it holds this iteration, from this version of the solver. `date` is
    /// the date of a first start. A later start must give none or the same
    /// one.
    pub(crate) fn open(
        path: &Path,
        iteration: &Iteration,
        input_file: &str,
        date: Option<&str>,
    ) -> Result<IterationDir, CliError> {
        let refused = |reason: String| CliError::Work {
            path: shown(path),
            reason,
        };
        check_job_file(input_file).map_err(|reason| CliError::Work {
            path: input_file.escape_debug().to_string(),
            reason: format!("{reason}; rename the iteration file"),
        })?;
        let (lock, names) = lock_directory(path)?;
        let full = iteration.to_json();
        let crc = crc32(full.as_bytes());
        if names.iter().any(|name| name == STATE_FILE) {
            let state = load(path, iteration)?;
            if date.is_some_and(|date| date != state.date) {
                return Err(refused(format!(
                    "the iteration was started with the date {}; leave out --date or give that \
                     date",
                    state.date
                )));
            }
            return Ok(IterationDir {
                path: path.to_owned(),
                state,
                crc,
                lock,
            });
        }
        // Without a state, the directory is that of a run that stopped
        // right after its start. It holds no round.
        let started = |name: &String| {
            name == LOCK_FILE
                || name == INPUT_FILE
                || [INPUT_FILE, STATE_FILE].contains(&temporary_of(name).unwrap_or(""))
        };
        if !names.iter().all(started) {
            return Err(refused(String::from(FOREIGN)));
        }
        let state = State {
            schema: SCHEMA,
            kind: String::from("iterate"),
            input_file: input_file.to_owned(),
            date: date.map_or_else(crate::date::today, str::to_owned),
            solver_version: SOLVER_VERSION.to_owned(),
        };
        let text =
            serde_json::to_string_pretty(&state).map_err(|error| refused(error.to_string()))?;
        write_in(path, &lock, INPUT_FILE, full.as_bytes())?;
        // The state is written last. A directory without it holds no
        // iteration yet.
        write_in(path, &lock, STATE_FILE, text.as_bytes())?;
        Ok(IterationDir {
            path: path.to_owned(),
            state,
            crc,
            lock,
        })
    }

    /// Returns the path of the directory.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the path of a file of the directory.
    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Returns the checksum of the full iteration.
    pub(crate) const fn crc(&self) -> u32 {
        self.crc
    }

    /// Checks that the directory at the path is still the one that this
    /// run locked.
    pub(crate) fn check(&self) -> Result<(), CliError> {
        still_ours(&self.path, &self.lock)
    }

    /// Writes a file of the directory under a temporary name and renames
    /// it when all bytes are on the disk. The directory is checked first.
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> Result<(), CliError> {
        write_in(&self.path, &self.lock, name, bytes)
    }

    /// Reads a regular file of the directory of at most `limit` bytes, or
    /// returns `None` if the directory has no entry of the name.
    pub(crate) fn read(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, CliError> {
        let path = self.file(name);
        if !crate::work::present(&path) {
            return Ok(None);
        }
        read_file(&path, limit)
            .map(Some)
            .map_err(|source| CliError::Read {
                path: shown(&path),
                source,
            })
    }
}

/// Reads the state and the iteration of a directory whose lock is held,
/// and checks that it holds the given iteration.
fn load(path: &Path, iteration: &Iteration) -> Result<State, CliError> {
    let refused = |reason: String| CliError::Work {
        path: shown(path),
        reason,
    };
    let read = |name: &str, limit: u64| -> Result<String, CliError> {
        let file = path.join(name);
        let bytes = read_file(&file, limit).map_err(|source| CliError::Read {
            path: shown(&file),
            source,
        })?;
        String::from_utf8(bytes).map_err(|_| refused(format!("{name} is not text")))
    };
    let state: State =
        serde_json::from_str(&read(STATE_FILE, MAX_STATE_BYTES)?).map_err(|error| {
            let error = quoted(&error.to_string());
            refused(format!(
                "{STATE_FILE} is not the state of an iteration: {error}"
            ))
        })?;
    if state.schema != SCHEMA || state.kind != "iterate" {
        return Err(refused(format!(
            "{STATE_FILE} is not the state of an iteration"
        )));
    }
    if state.solver_version != SOLVER_VERSION {
        return Err(refused(format!(
            "the directory was written by version {} and this is version {SOLVER_VERSION}; an \
             iteration is finished with the version that started it",
            quoted(&state.solver_version)
        )));
    }
    crate::date::parse(&state.date)
        .map_err(|_| refused(format!("{STATE_FILE} has no valid date")))?;
    let limit = u64::try_from(MAX_ITERATION_BYTES).unwrap_or(u64::MAX);
    let held =
        Iteration::parse(&read(INPUT_FILE, limit)?).map_err(|source| CliError::Iteration {
            path: shown(&path.join(INPUT_FILE)),
            source,
        })?;
    if held != *iteration {
        return Err(refused(format!(
            "the directory holds another iteration, {}, or this one with other settings; give \
             another directory with --work",
            held.name()
        )));
    }
    Ok(state)
}
