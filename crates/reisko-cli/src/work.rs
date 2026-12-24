//! The work directory of a job that is being generated.
//!
//! A work directory holds what a run needs to go on after it stopped, on
//! this machine or on another:
//!
//! - `job.json`: the job with every default filled in.
//! - `state.json`: the name of the job file, the date of the generation and
//!   the version of the solver.
//! - one file `<flop>.part` for every flop that is finished.
//!
//! A part is a pack with the blocks of one flop. Its manifest holds what
//! the solve of the flop reached. So a part is checked like a pack: a part
//! with a damaged byte does not parse.
//!
//! Every file is written under a temporary name and renamed when it is
//! complete, so a run that is stopped leaves no half-written part. A
//! temporary name ends with the number of the process and `.tmp`. The pack
//! and its report are written inside the work directory first, so that what
//! a killed run leaves behind is in the work directory and goes with it.
//!
//! The file `lock` keeps two runs apart: a run holds a lock on it for as
//! long as it lives. The operating system drops the lock when the process
//! ends, so a run that is killed leaves no lock behind.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use reisko_cards::Card;
use reisko_cli::{Job, MAX_JOB_BYTES};
use reisko_store::{Key, Pack, PackInfo, PackWriter, crc32};
use reisko_tree::{NodeKind, Street};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::SCHEMA;
use crate::error::CliError;
use crate::packs::{UNREADABLE, quoted, unreadable};

/// The file with the state of a work directory.
const STATE_FILE: &str = "state.json";

/// The file with the job of a work directory.
const JOB_FILE: &str = "job.json";

/// The end of the name of the part of a flop.
const PART_SUFFIX: &str = ".part";

/// The end of the name of a file that is being written.
const TEMPORARY_SUFFIX: &str = ".tmp";

/// The file that a run locks for as long as it uses a work directory.
const LOCK_FILE: &str = "lock";

/// The name under which the pack and its report are written inside the
/// work directory, before the number of the process and the ending.
const OUTPUT_NAME: &str = "output";

/// The reason for a work directory that another run holds.
const IN_USE: &str = "the work directory is in use by another run";

/// The largest state file in bytes that is read.
const MAX_STATE_BYTES: u64 = 4_096;

/// The longest name of a job file that a work directory and a manifest
/// record, in bytes. File systems count the bytes of a name, and most of
/// them take 255. A job file is written under a temporary name first, which
/// is longer by a period, the number of the process and `.tmp`: up to 15
/// bytes. The limit leaves room for that.
pub(crate) const MAX_JOB_FILE_BYTES: usize = 230;

/// Checks the name of a job file before it goes into a state file and into
/// the manifest of a pack, which records it as a text of the origin of the
/// data. The name is that of a file and not a path: 1 to 230 bytes, none of
/// them of a control character or a path separator.
pub(crate) fn check_job_file(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_JOB_FILE_BYTES
        && !name
            .chars()
            .any(|letter| letter.is_control() || std::path::is_separator(letter));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "the name of the job file must have 1 to {MAX_JOB_FILE_BYTES} bytes and no control \
             character or path separator"
        ))
    }
}

/// The version of the solver, which a pack and a work directory record.
pub(crate) const SOLVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Writes a flop as a job file does, such as `2cKdAh`.
pub(crate) fn flop_name(flop: [Card; 3]) -> String {
    let [first, second, third] = flop;
    format!("{first}{second}{third}")
}

/// Returns a path as a message shows it.
pub(crate) fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// Returns the name under which this process writes a file before it
/// renames it: the name of the file with the number of the process. Two
/// runs never write the same temporary file, and no run replaces a file of
/// another name.
pub(crate) fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}{TEMPORARY_SUFFIX}", std::process::id()));
    PathBuf::from(name)
}

/// Why a file could not be written.
#[derive(Debug)]
enum WriteFailure {
    /// The file exists and may not be replaced.
    Exists,
    /// The temporary file could not be written.
    Write(io::Error),
    /// The temporary file could not be renamed to the file.
    Rename(io::Error),
}

impl WriteFailure {
    fn into_error(self, path: &Path) -> CliError {
        match self {
            WriteFailure::Exists => CliError::Exists(shown(path)),
            WriteFailure::Write(source) | WriteFailure::Rename(source) => CliError::Write {
                path: shown(path),
                source,
            },
        }
    }
}

/// Writes bytes to a temporary file and renames it to a path when all bytes
/// are on the disk. Without `replace`, a file at the path is not replaced.
/// The temporary file is removed if anything fails.
///
/// The temporary name is one of this process. A file of that name is what
/// an earlier process with the same number left behind. That process
/// cannot be alive, so the file is replaced.
fn write_through(
    temporary: &Path,
    path: &Path,
    bytes: &[u8],
    replace: bool,
) -> Result<(), WriteFailure> {
    match fs::remove_file(temporary) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(WriteFailure::Write(error)),
    }
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(temporary)
        .map_err(WriteFailure::Write)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.map_err(WriteFailure::Write).and_then(|()| {
        if !replace && path.exists() {
            return Err(WriteFailure::Exists);
        }
        fs::rename(temporary, path).map_err(WriteFailure::Rename)
    });
    if renamed.is_err() {
        // Nothing is left behind. The first error is the one to report.
        let _ = fs::remove_file(temporary);
    }
    renamed
}

/// Writes a file under a temporary name next to it and renames it when all
/// bytes are on the disk. A file of that name is replaced.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    write_through(&temporary_path(path), path, bytes, true)
        .map_err(|failure| failure.into_error(path))
}

/// Writes a pack or its report. Without `replace`, a file of that name that
/// exists when all bytes are on the disk is not replaced. The check and the
/// renaming are two steps, so a file that appears between them is replaced.
///
/// With a work directory the temporary file is written there, so that a
/// run that is killed leaves it in the work directory. A file can be
/// renamed only within one file system. If the work directory is on
/// another one, the temporary file is written next to the file instead.
pub(crate) fn write_output(
    work: Option<&Path>,
    path: &Path,
    bytes: &[u8],
    replace: bool,
) -> Result<(), CliError> {
    let staged = work.map(|work| temporary_path(&work.join(OUTPUT_NAME)));
    let written = match staged {
        Some(temporary) => match write_through(&temporary, path, bytes, replace) {
            Err(WriteFailure::Rename(error)) if crosses_devices(&error) => None,
            other => Some(other),
        },
        None => None,
    };
    written
        .unwrap_or_else(|| write_through(&temporary_path(path), path, bytes, replace))
        .map_err(|failure| failure.into_error(path))
}

/// Returns `true` for the error of a renaming from one file system to
/// another.
fn crosses_devices(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::CrossesDevices
}

/// What the attempt to lock a work directory gave.
#[derive(Debug, PartialEq, Eq)]
enum Locking {
    /// This process holds the lock.
    Held,
    /// Another run holds the lock.
    InUse,
    /// The file system has no locks.
    Unsupported,
    /// The lock failed for another reason.
    Failed(String),
}

/// Sorts the result of a lock attempt.
fn locking(result: Result<(), TryLockError>) -> Locking {
    match result {
        Ok(()) => Locking::Held,
        Err(TryLockError::WouldBlock) => Locking::InUse,
        Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => {
            Locking::Unsupported
        }
        Err(TryLockError::Error(error)) => Locking::Failed(error.to_string()),
    }
}

/// Takes the lock of a work directory for this process, or says that
/// another run holds it. The lock is held until the file is closed. The
/// lock file is created if the directory has none.
///
/// On a file system without locks the run goes on without one, after a
/// warning on standard error: the user then has to keep runs apart.
fn lock(path: &Path) -> Result<Option<File>, CliError> {
    let refused = |reason: String| CliError::Work {
        path: shown(path),
        reason,
    };
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.join(LOCK_FILE))
        .map_err(|source| CliError::Write {
            path: shown(&path.join(LOCK_FILE)),
            source,
        })?;
    match locking(file.try_lock()) {
        Locking::Held => Ok(Some(file)),
        Locking::InUse => Err(refused(String::from(IN_USE))),
        Locking::Unsupported => {
            // If standard error is closed, the run goes on without the
            // warning.
            let _ = writeln!(
                io::stderr().lock(),
                "warning: {}: the work directory cannot be locked on this file system; make \
                 sure that only one run uses it",
                shown(path)
            );
            Ok(None)
        }
        Locking::Failed(error) => Err(refused(format!(
            "the work directory cannot be locked: {error}"
        ))),
    }
}

/// Returns `true` if another run holds the lock of a directory. A
/// directory without a lock file is left as it is. The lock that this check
/// takes is dropped at once.
fn in_use(path: &Path) -> bool {
    File::options()
        .write(true)
        .open(path.join(LOCK_FILE))
        .is_ok_and(|file| locking(file.try_lock()) == Locking::InUse)
}

/// Reads a file of at most `limit` bytes.
fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, io::Error> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the file is longer than expected",
        ));
    }
    Ok(bytes)
}

/// Returns `true` for the directory of a run that stopped before it wrote
/// its state: it is empty, or it holds the file of this job, the lock file,
/// or both, and nothing else. Such a run solved no flop.
///
/// A directory with any other file is not a directory of a run, and
/// nothing in it is touched.
fn unstarted(path: &Path, job: &Job) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let same_job = || {
            let limit = u64::try_from(MAX_JOB_BYTES).unwrap_or(u64::MAX);
            read_file(&entry.path(), limit)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .and_then(|text| Job::parse(&text).ok())
                .is_some_and(|found| found == *job)
        };
        let expected = name == LOCK_FILE || (name == JOB_FILE && same_job());
        if !expected {
            return false;
        }
    }
    true
}

/// What a work directory records besides the job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    schema: u32,
    kind: String,
    /// The name of the job file without its directories, as the manifest
    /// of the pack records it.
    pub(crate) job_file: String,
    /// The date of the generation: the day of the first start.
    pub(crate) date: String,
    /// The version of the solver that wrote the parts.
    pub(crate) solver_version: String,
}

/// What the solve of a flop reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Outcome {
    /// The number of iterations that were run.
    pub(crate) iterations: u64,
    /// The exploitability as a share of the pot.
    pub(crate) share: f64,
    /// Whether the target of the job was reached.
    pub(crate) converged: bool,
}

/// The part of a flop as a work directory holds it.
#[derive(Debug)]
pub(crate) enum Part {
    /// The flop is not solved yet.
    Missing,
    /// There is a part, but it cannot be used. The text says why.
    Damaged(String),
    /// The flop is solved.
    Valid(Outcome),
}

/// A work directory that is open.
#[derive(Debug)]
pub(crate) struct WorkDir {
    path: PathBuf,
    pub(crate) state: State,
    pub(crate) job: Job,
    /// A checksum of the full job, which every part records.
    job_crc: u32,
    /// The lock of the directory. It is held while this value lives. It
    /// is `None` on a file system without locks.
    _lock: Option<File>,
}

impl WorkDir {
    /// Creates the work directory of a job that starts now.
    ///
    /// A directory that exists is not touched. If it is the work directory
    /// of this job, the error says how to go on with it. If it holds
    /// another job, the error names that job.
    ///
    /// The one exception is a directory of a run that stopped before it
    /// wrote its state: it is empty, or it holds this job, the lock file or
    /// both, and nothing else. Such a directory is used as if it were new.
    pub(crate) fn create(
        path: &Path,
        job: Job,
        job_file: &str,
        date: &str,
    ) -> Result<WorkDir, CliError> {
        let refused = |reason: String| CliError::Work {
            path: shown(path),
            reason,
        };
        // The manifest of the pack records the name of the job file.
        check_job_file(job_file).map_err(|reason| CliError::Work {
            path: job_file.escape_debug().to_string(),
            reason: format!("{reason}; rename the job file"),
        })?;
        // A directory that another run holds is in use, whatever that run
        // has written so far.
        if in_use(path) {
            return Err(refused(String::from(IN_USE)));
        }
        if path.exists() && !unstarted(path, &job) {
            let reason = match WorkDir::open(path) {
                Ok(existing) if existing.job == job => format!(
                    "this job was started before; go on with `reisko resume {}`, or remove the \
                     directory to start again",
                    shown(path)
                ),
                Ok(existing) => format!(
                    "the directory holds another job, {}; give another directory with --work, \
                     or remove it",
                    existing.job.name()
                ),
                Err(CliError::Work { reason, .. }) if reason == IN_USE => reason,
                Err(_) => String::from(
                    "the path exists and is not a work directory of this version; give another \
                     directory with --work",
                ),
            };
            return Err(refused(reason));
        }
        fs::create_dir_all(path).map_err(|source| CliError::Write {
            path: shown(path),
            source,
        })?;
        let lock = lock(path)?;
        let state = State {
            schema: SCHEMA,
            kind: String::from("work"),
            job_file: job_file.to_owned(),
            date: date.to_owned(),
            solver_version: SOLVER_VERSION.to_owned(),
        };
        let text =
            serde_json::to_string_pretty(&state).map_err(|error| refused(error.to_string()))?;
        write_file(&path.join(JOB_FILE), job.to_json().as_bytes())?;
        // The state is written last. A directory without it is not a work
        // directory yet.
        write_file(&path.join(STATE_FILE), text.as_bytes())?;
        let job_crc = crc32(job.to_json().as_bytes());
        Ok(WorkDir {
            path: path.to_owned(),
            state,
            job,
            job_crc,
            _lock: lock,
        })
    }

    /// Opens the work directory of a job that was started before.
    pub(crate) fn open(path: &Path) -> Result<WorkDir, CliError> {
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
        // A directory without a state file is not locked: it may not be a
        // work directory, and then nothing is written into it.
        if path.is_dir() && !path.join(STATE_FILE).exists() {
            return Err(refused(format!(
                "the directory has no {STATE_FILE}, so no flop of a job was solved in it; if a \
                 run stopped right after its start, start the job again with `reisko generate`, \
                 which uses the directory"
            )));
        }
        // For a path that does not exist, this read fails and names the
        // file.
        let state_text = read(STATE_FILE, MAX_STATE_BYTES)?;
        let lock = lock(path)?;
        let state: State = serde_json::from_str(&state_text).map_err(|error| {
            let error = quoted(&error.to_string());
            refused(format!("{STATE_FILE} cannot be read: {error}"))
        })?;
        if state.schema != SCHEMA || state.kind != "work" {
            return Err(refused(format!(
                "{STATE_FILE} is not the state of a work directory"
            )));
        }
        if state.solver_version != SOLVER_VERSION {
            return Err(refused(format!(
                "the directory was written by version {} and this is version {SOLVER_VERSION}; \
                 a job is finished with the version that started it",
                quoted(&state.solver_version)
            )));
        }
        crate::date::parse(&state.date)
            .map_err(|_| refused(format!("{STATE_FILE} has no valid date")))?;
        check_job_file(&state.job_file)
            .map_err(|reason| refused(format!("{STATE_FILE} names no valid job file: {reason}")))?;
        let limit = u64::try_from(MAX_JOB_BYTES).unwrap_or(u64::MAX);
        let job = Job::parse(&read(JOB_FILE, limit)?).map_err(|source| CliError::Job {
            path: shown(&path.join(JOB_FILE)),
            source,
        })?;
        let job_crc = crc32(job.to_json().as_bytes());
        Ok(WorkDir {
            path: path.to_owned(),
            state,
            job,
            job_crc,
            _lock: lock,
        })
    }

    /// Returns the path of the directory.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the path of the part of a flop.
    fn part_path(&self, flop: [Card; 3]) -> PathBuf {
        self.path.join(format!("{}{PART_SUFFIX}", flop_name(flop)))
    }

    /// Returns the statement of a pack or a part of this job. The settings
    /// are still to add.
    fn info(&self) -> PackInfo {
        PackInfo::new(SOLVER_VERSION, &self.state.date)
            .with_license(self.job.license())
            .with_origin(self.job.generated_by(), &self.state.job_file)
    }

    /// Returns the number of blocks of one flop: two for every decision of
    /// the flop.
    fn blocks_per_flop(&self) -> usize {
        let decisions = self.job.tree().nodes().iter().filter(|node| {
            node.street() == Street::Flop && matches!(node.kind(), NodeKind::Decision { .. })
        });
        2 * decisions.count()
    }

    /// Looks at the part of a flop.
    pub(crate) fn part(&self, flop: [Card; 3]) -> Part {
        let path = self.part_path(flop);
        if !path.exists() {
            return Part::Missing;
        }
        // A part is a little larger than the blocks of its flop.
        match read_file(&path, u64::MAX - 1) {
            Ok(bytes) => match self.check_part(flop, &bytes) {
                Ok(outcome) => Part::Valid(outcome),
                Err(reason) => Part::Damaged(reason),
            },
            Err(error) => Part::Damaged(error.to_string()),
        }
    }

    /// Checks the bytes of a part: that they are a pack, that the pack is
    /// of this job and this flop, and that it has all blocks of the flop.
    fn check_part(&self, flop: [Card; 3], bytes: &[u8]) -> Result<Outcome, String> {
        let pack = Pack::parse(bytes).map_err(|error| error.to_string())?;
        let info = pack.manifest().info();
        let settings = info.settings();
        let ids = flop.map(Card::id);
        if settings["kind"] != json!("part") || settings["flop"] != json!(flop_name(flop)) {
            return Err(String::from("it is not the part of this flop"));
        }
        if settings["job_crc"] != json!(self.job_crc) {
            return Err(String::from("it is the part of another job"));
        }
        // A part of another run of the job is not a part of this one: the
        // pack states one version of the solver and one date.
        if info.solver_version() != SOLVER_VERSION || info.generated() != self.state.date {
            return Err(String::from(
                "it is the part of another run: its solver version or its date is another one",
            ));
        }
        if unreadable(pack.entries()).is_some() {
            return Err(format!("it holds a block of another form: {UNREADABLE}"));
        }
        let complete = pack.entries().len() == self.blocks_per_flop()
            && pack.entries().iter().all(|entry| entry.key().flop() == ids);
        if !complete {
            return Err(String::from("it does not have the blocks of this flop"));
        }
        let outcome = (
            settings["iterations"].as_u64(),
            info.exploitability(ids),
            settings["converged"].as_bool(),
        );
        let (Some(iterations), Some(share), Some(converged)) = outcome else {
            return Err(String::from("it does not say what the solve reached"));
        };
        Ok(Outcome {
            iterations,
            share,
            converged,
        })
    }

    /// Writes the part of a flop from its blocks and what its solve
    /// reached.
    pub(crate) fn save_part(
        &self,
        flop: [Card; 3],
        blocks: Vec<(Key, Vec<u8>)>,
        outcome: Outcome,
    ) -> Result<(), CliError> {
        let store = |error: &dyn std::fmt::Display| CliError::Store(error.to_string());
        let mut writer = PackWriter::new();
        for (key, block) in blocks {
            writer.add(key, block).map_err(|error| store(&error))?;
        }
        let settings = json!({
            "kind": "part",
            "job": self.job.name(),
            "job_crc": self.job_crc,
            "flop": flop_name(flop),
            "iterations": outcome.iterations,
            "converged": outcome.converged,
        });
        let info = self
            .info()
            .with_settings(settings)
            .with_exploitability(flop.map(Card::id), outcome.share);
        let bytes = writer.finish(&info).map_err(|error| store(&error))?;
        write_file(&self.part_path(flop), &bytes)
    }

    /// Puts the parts of all flops together and returns the bytes of the
    /// pack. Every flop of the job must have a valid part.
    ///
    /// The pack depends only on the job, the date and the name of the job
    /// file of the work directory, and on the blocks of the parts. It does
    /// not depend on the order or the number of the runs that wrote them.
    pub(crate) fn assemble(&self) -> Result<Vec<u8>, CliError> {
        let store = |error: &dyn std::fmt::Display| CliError::Store(error.to_string());
        let mut writer = PackWriter::new();
        let mut info = self.info().with_settings(self.job.to_value());
        for flop in self.job.flops() {
            let path = self.part_path(*flop);
            let bytes = read_file(&path, u64::MAX - 1).map_err(|source| CliError::Read {
                path: shown(&path),
                source,
            })?;
            let outcome = self
                .check_part(*flop, &bytes)
                .map_err(|reason| CliError::Work {
                    path: shown(&path),
                    reason,
                })?;
            let part = Pack::parse(&bytes).map_err(|error| store(&error))?;
            for (key, block) in part.blocks() {
                writer
                    .add(key, block.to_vec())
                    .map_err(|error| store(&error))?;
            }
            info = info.with_exploitability(flop.map(Card::id), outcome.share);
        }
        let bytes = writer.finish(&info).map_err(|error| store(&error))?;
        // The pack is read back before it is written to a file.
        Pack::parse(&bytes).map_err(|error| store(&error))?;
        Ok(bytes)
    }

    /// Returns `true` for the name of a file that a run of this job writes
    /// into its work directory: the job, the state, the lock, the part of
    /// a flop of the job, and the temporary files of these and of the pack.
    fn is_ours(&self, name: &str) -> bool {
        let known = |name: &str| {
            let part = |flop: &[Card; 3]| name == format!("{}{PART_SUFFIX}", flop_name(*flop));
            name == STATE_FILE || name == JOB_FILE || self.job.flops().iter().any(part)
        };
        if name == LOCK_FILE || known(name) {
            return true;
        }
        // A temporary file: the name of a file, the number of a process and
        // the ending. An earlier version wrote no number.
        let Some(rest) = name.strip_suffix(TEMPORARY_SUFFIX) else {
            return false;
        };
        let numbered = rest.rsplit_once('.').filter(|(_, number)| {
            !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
        });
        known(rest) || numbered.is_some_and(|(base, _)| known(base) || base == OUTPUT_NAME)
    }

    /// Removes the files that the runs of this job wrote into the work
    /// directory, and the directory itself if nothing else is in it. A file
    /// that no run wrote stays, with the directory.
    pub(crate) fn remove(&self) -> Result<(), CliError> {
        let failed = |source| CliError::Write {
            path: shown(&self.path),
            source,
        };
        for entry in fs::read_dir(&self.path).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            if self.is_ours(&entry.file_name().to_string_lossy()) {
                fs::remove_file(entry.path()).map_err(failed)?;
            }
        }
        // A directory that is not empty stays. That is not an error.
        let _ = fs::remove_dir(&self.path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_job_file_is_the_name_of_a_file() {
        for name in [
            "tiny.json",
            "button-vs-big-blind.json",
            "a_b.part-1-of-4.json",
            "x",
            // Names that the rule of an earlier version refused.
            ".json",
            "a job.json",
            "tin\u{e9}.json",
            &"x".repeat(65),
            &"x".repeat(230),
            // The limit counts bytes: this letter has two.
            &"\u{e9}".repeat(115),
        ] {
            assert_eq!(check_job_file(name), Ok(()), "{name}");
        }
        for name in [
            "",
            "jobs/tiny.json",
            "tiny\n.json",
            "tiny\t.json",
            "tiny\u{7f}.json",
            &"x".repeat(231),
            &"x".repeat(255),
            &format!("x{}", "\u{e9}".repeat(115)),
        ] {
            assert!(check_job_file(name).is_err(), "{name:?}");
        }
        // A name of the limit and its temporary name fit into a file name
        // of 255 bytes, with the largest number of a process.
        let temporary = format!("{}.{}.tmp", "x".repeat(MAX_JOB_FILE_BYTES), u32::MAX);
        assert_eq!(temporary.len(), 245);
        // Every name that the earlier rule accepted is still accepted: 1 to
        // 64 letters, digits, hyphens, underscores and periods.
        let earlier = "ABCxyz019-_.";
        for letter in earlier.chars() {
            let name = format!("a{}", letter.to_string().repeat(63));
            assert_eq!(check_job_file(&name), Ok(()), "{name}");
        }
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn a_temporary_file_has_the_number_of_its_process() {
        let path = temporary_path(Path::new("packs/tiny.pack"));
        let expected = format!("packs/tiny.pack.{}.tmp", std::process::id());
        assert_eq!(path, PathBuf::from(expected));
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn the_result_of_a_lock_attempt_is_sorted() {
        assert_eq!(locking(Ok(())), Locking::Held);
        assert_eq!(locking(Err(TryLockError::WouldBlock)), Locking::InUse);
        // A file system without locks: the run goes on with a warning.
        let unsupported = io::Error::from(io::ErrorKind::Unsupported);
        assert_eq!(
            locking(Err(TryLockError::Error(unsupported))),
            Locking::Unsupported
        );
        // Any other error stops the run.
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::Other] {
            let failed = locking(Err(TryLockError::Error(io::Error::from(kind))));
            assert!(matches!(failed, Locking::Failed(_)), "{failed:?}");
        }
        assert!(crosses_devices(&io::Error::from(
            io::ErrorKind::CrossesDevices
        )));
        assert!(!crosses_devices(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
    }

    #[test]
    fn the_files_of_a_work_directory_are_known_by_name() {
        let job = Job::parse(include_str!("../tests/data/jobs/tiny.json")).unwrap();
        let work = WorkDir {
            path: PathBuf::from("tiny.pack.work"),
            state: State {
                schema: SCHEMA,
                kind: String::from("work"),
                job_file: String::from("tiny.json"),
                date: String::from("2026-12-23"),
                solver_version: SOLVER_VERSION.to_owned(),
            },
            job_crc: crc32(job.to_json().as_bytes()),
            job,
            _lock: None,
        };
        for name in [
            "job.json",
            "state.json",
            "lock",
            "4c7dKh.part",
            "3c8d8h.part",
            // Temporary files, with the number of a process or without.
            "job.json.4711.tmp",
            "state.json.tmp",
            "2c9cTc.part.1.tmp",
            "2c9cTc.part.tmp",
            "output.4711.tmp",
        ] {
            assert!(work.is_ours(name), "{name}");
        }
        for name in [
            "notes.txt",
            "notes.tmp",
            "notes.4711.tmp",
            // The part of a flop that is not a flop of the job.
            "AsKsQs.part",
            "AsKsQs.part.4711.tmp",
            "output.tmp",
            "output.x.tmp",
            "job.json.4711",
            "lock.tmp",
            ".tmp",
        ] {
            assert!(!work.is_ours(name), "{name}");
        }
    }
}
