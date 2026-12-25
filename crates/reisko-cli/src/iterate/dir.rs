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
//!   It states the checksums of the two solutions of the round and, as its
//!   last field, its own checksum.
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
//! What a run removes:
//!
//! - The temporary files of a run that was killed: a regular file whose
//!   name is one of the names above, or that of a pack or of its report,
//!   with the number of a process and `.tmp` at its end. They are removed
//!   when a run starts, while it holds the lock. A link, a pipe or a
//!   directory of such a name stays at that point.
//! - Whatever has the temporary name of a file at the moment at which the
//!   run writes that file: its name, the number of the process of this run
//!   and `.tmp`. A file, a link or a pipe of that name is removed, and a
//!   link is not followed. A directory of that name stays, and the write
//!   fails.
//! - The work directory of a pack, by the code of `generate`, when the pack
//!   and its report are written. Next to a pack that is in place, an empty
//!   directory at that path and one with nothing but its lock file with
//!   the mark are removed too.
//!
//! Nothing else is removed: the packs, the jobs and the files of every
//! round stay. In a directory with a started iteration, an entry that is
//! not one of these files is not read, replaced or removed.
//!
//! The lock keeps the runs of this command apart, so a temporary file that
//! a run finds at its start is not one of a run of this command that is
//! alive. A command that writes into the directory without the lock is not
//! covered. `reisko merge --out` to the path of a pack writes under such a
//! name first, and a run that starts in that moment removes its file: the
//! merge then fails and writes no pack.
//!
//! The job of a line and the solutions of a round are written by renaming
//! a temporary file. A file of that name is replaced, also one that the
//! command did not write, and a link of that name is replaced and not
//! followed.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use reisko_cli::{Iteration, MAX_ITERATION_BYTES};
use reisko_store::crc32;
use serde::{Deserialize, Serialize};

use crate::SCHEMA;
use crate::error::CliError;
use crate::packs::quoted;
use crate::work::{
    FOREIGN, LOCK_FILE, check_job_file, lock_directory, read_file, shown, solver_version,
    still_ours, temporary_of, write_in,
};

/// The file with the iteration of a directory.
const INPUT_FILE: &str = "iteration.json";

/// The file with the state of a directory.
const STATE_FILE: &str = "state.json";

/// The largest state file in bytes that is read.
const MAX_STATE_BYTES: u64 = 4_096;

/// Returns `true` if a path has the state file of an iteration. Nothing
/// is opened or changed. Without the lock this is a first look only:
/// [`IterationDir::open`] decides what the directory holds.
pub(crate) fn is_started(path: &Path) -> bool {
    crate::work::present(&path.join(STATE_FILE))
}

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
        // A path that goes up from a directory that does not exist is
        // refused before anything is created.
        crate::generate::resolved(path)?;
        let (lock, names) = lock_directory(path)?;
        let full = iteration.to_json();
        // The checksum covers what the results depend on, so a round file
        // stays valid when a limit changes that changes no result.
        let crc = crc32(iteration.identity().as_bytes());
        if names.iter().any(|name| name == STATE_FILE) {
            let (state, held) = load(path, iteration)?;
            if date.is_some_and(|date| date != state.date) {
                return Err(refused(format!(
                    "the iteration was started with the date {}; leave out --date or give that \
                     date",
                    state.date
                )));
            }
            // The directory is one of this command: what a killed run
            // left under a temporary name goes.
            remove_dead_temporaries(path, &lock, &names)?;
            if held != full {
                // The iteration differs in a limit that changes no result.
                write_in(path, &lock, INPUT_FILE, full.as_bytes())?;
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
        remove_dead_temporaries(path, &lock, &names)?;
        let state = State {
            schema: SCHEMA,
            kind: String::from("iterate"),
            input_file: input_file.to_owned(),
            date: date.map_or_else(crate::date::today, str::to_owned),
            solver_version: solver_version().to_owned(),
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
fn load(path: &Path, iteration: &Iteration) -> Result<(State, String), CliError> {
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
    if state.solver_version != solver_version() {
        return Err(refused(format!(
            "the directory was written by version {} and this is version {}; an iteration is \
             finished with the version that started it",
            quoted(&state.solver_version),
            solver_version()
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
    // The limit of the nodes of the preflop tree and the memory limit of a
    // flop may change between two runs: they change no result.
    if !held.same_results(iteration) {
        return Err(refused(format!(
            "the directory holds another iteration, {}, or this one with other settings; only \
             preflop.max_nodes and postflop.solve.memory_limit may change between two runs; give \
             another directory with --work",
            held.name()
        )));
    }
    Ok((state, held.to_json()))
}

/// Returns `true` for the name of a file that a run of `iterate` writes
/// into its directory, or that `generate` writes next to a pack of it: the
/// iteration, the state, and for a round its file, its two solutions, and
/// the job, the pack and the report of a line.
fn is_own_name(name: &str) -> bool {
    if name == INPUT_FILE || name == STATE_FILE {
        return true;
    }
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let Some((round, rest)) = name
        .strip_prefix("round-")
        .and_then(|rest| rest.split_once('.'))
    else {
        return false;
    };
    if round.len() != 3 || !digits(round) {
        return false;
    }
    if ["json", "mean.json", "preflop.json"].contains(&rest) {
        return true;
    }
    rest.strip_prefix("line-")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(node, ending)| {
            digits(node) && ["json", "pack", "pack.report.json"].contains(&ending)
        })
}

/// Returns `true` for the name under which a process writes one of the
/// files of [`is_own_name`] before it renames it: that name with the number
/// of the process and `.tmp`.
fn is_own_temporary(name: &str) -> bool {
    name.strip_suffix(".tmp")
        .and_then(|rest| rest.rsplit_once('.'))
        .is_some_and(|(base, number)| {
            !number.is_empty()
                && number.bytes().all(|byte| byte.is_ascii_digit())
                && is_own_name(base)
        })
}

/// Removes the temporary files that a run left behind when it was killed.
///
/// The run holds the lock of the directory, so no other run of this
/// command is alive that could be writing one of them. A command that
/// writes into the directory without the lock, such as `reisko merge` with
/// the path of a pack, loses its temporary file here and then fails. A
/// file is removed only if its name is a temporary name of this command
/// and it is a regular file: a link, a pipe or a directory of such a name
/// stays. Before every removal the run checks that the directory is still
/// the one that it locked.
fn remove_dead_temporaries(path: &Path, lock: &File, names: &[String]) -> Result<(), CliError> {
    for name in names.iter().filter(|name| is_own_temporary(name)) {
        let file = path.join(name);
        // The entry itself is looked at, so a link is not followed.
        if !fs::symlink_metadata(&file).is_ok_and(|found| found.is_file()) {
            continue;
        }
        still_ours(path, lock)?;
        fs::remove_file(&file).map_err(|source| CliError::Write {
            path: shown(&file),
            source,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_an_iteration_are_known_by_name() {
        for name in [
            "iteration.json",
            "state.json",
            "round-001.json",
            "round-012.mean.json",
            "round-999.preflop.json",
            "round-001.line-4.json",
            "round-001.line-123.pack",
            "round-001.line-4.pack.report.json",
        ] {
            assert!(is_own_name(name), "{name}");
            assert!(is_own_temporary(&format!("{name}.4711.tmp")), "{name}");
            assert!(!is_own_temporary(name), "{name}");
        }
        for name in [
            "notes.txt",
            "lock",
            "round-1.json",
            "round-0001.json",
            "round-00a.json",
            "round-001.txt",
            "round-001.line-.json",
            "round-001.line-x.pack",
            "round-001.line-4.pack.work",
            "round-001.line-4.part",
            "iteration.json.bak",
        ] {
            assert!(!is_own_name(name), "{name}");
            assert!(!is_own_temporary(&format!("{name}.4711.tmp")), "{name}");
        }
        // A temporary name has the number of a process.
        for name in [
            "round-001.json.tmp",
            "round-001.json..tmp",
            "round-001.json.x1.tmp",
            "round-001.json.4711",
            "notes.4711.tmp",
            ".4711.tmp",
        ] {
            assert!(!is_own_temporary(name), "{name}");
        }
    }
}
