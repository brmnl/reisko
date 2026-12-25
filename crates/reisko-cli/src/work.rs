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
//!
//! The file `lock` is also the mark of a work directory. The run that
//! creates a directory writes one fixed line into it. A directory is taken
//! as a work directory only if it has a regular file `lock` with that line,
//! and a run removes files only from such a directory. A run creates the
//! file only in a directory that it just made or that is empty, and it
//! writes nothing into a directory that it refuses.
//!
//! The mark is read when a run starts, and the run holds the lock file open
//! from then on. Before it writes into the directory and before it removes
//! a file from it, the run checks that the file it holds is still the file
//! `lock` of the directory. A directory that was moved away or exchanged in
//! the meantime is not written into. The files of the directory are read
//! only if they are regular files, and a part only up to the largest size
//! that a part of the job can have.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use reisko_cards::Card;
use reisko_cli::{Job, MAX_JOB_BYTES};
use reisko_store::{
    HANDS_PER_FLOP, Key, Manifest, Pack, PackInfo, PackWriter, TURN_VALUE_COLUMNS, crc32,
};
use reisko_tree::{NodeKind, Street};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::SCHEMA;
use crate::error::CliError;
use crate::packs::{UNREADABLE, quoted, unreadable};

/// The end of the name of a work directory, after the name of its pack.
pub(crate) const WORK_SUFFIX: &str = ".work";

/// The file with the state of a work directory.
const STATE_FILE: &str = "state.json";

/// The file with the job of a work directory.
const JOB_FILE: &str = "job.json";

/// The end of the name of the part of a flop.
const PART_SUFFIX: &str = ".part";

/// The end of the name of a file that is being written.
const TEMPORARY_SUFFIX: &str = ".tmp";

/// The file that a run locks for as long as it uses a work directory.
pub(crate) const LOCK_FILE: &str = "lock";

/// The name under which the pack and its report are written inside the
/// work directory, before the number of the process and the ending.
const OUTPUT_NAME: &str = "output";

/// The text of the file `lock` of a work directory. No file of a user has
/// this text under this name by chance, so a directory with it is one that
/// a run made.
const MARK: &str = "reisko work directory\n";

/// How often a lock that another run holds is tried, and the pause between
/// two tries: about a quarter of a second in all. A run that only looks at
/// a directory holds its lock for a moment.
const LOCK_TRIES: u32 = 10;
const LOCK_PAUSE: Duration = Duration::from_millis(25);

/// How often `generate` looks at a directory that changes under it.
const CREATE_TRIES: u32 = 3;

/// The reason for a work directory that another run holds.
const IN_USE: &str = "the work directory is in use by another run";

/// The reason for a path that is not a work directory.
pub(crate) const FOREIGN: &str = "the path exists and is not a work directory of this version; \
                                 give another directory with --work";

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

/// Returns the version of the solver, which a pack and a work directory
/// record: the version of the tool, and behind it the revision of the
/// results of the postflop solver, such as `0.1.0+results.1`.
///
/// Two builds with the same version of the solver solve a flop to the same
/// numbers. The revision is part of it because a change of the solver that
/// alters its results can come without a new version of the tool, and a
/// pack or a work directory of the solver before must not pass for one of
/// this solver.
pub(crate) fn solver_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        format!(
            "{}+results.{}",
            env!("CARGO_PKG_VERSION"),
            reisko_postflop::RESULTS_REVISION
        )
    })
}

/// Writes a flop as a job file does, such as `2cKdAh`.
pub(crate) fn flop_name(flop: [Card; 3]) -> String {
    let [first, second, third] = flop;
    format!("{first}{second}{third}")
}

/// Returns a path as a message shows it.
pub(crate) fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// Returns `true` if anything has a path: a file, a directory or a link,
/// also a link that leads nowhere. A link is not followed, so an entry that
/// would be replaced is seen whatever it is.
pub(crate) fn present(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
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
    /// Returns the error, which names the path that could not be written:
    /// the temporary file, or the file that it was to be renamed to.
    fn into_error(self, temporary: &Path, path: &Path) -> CliError {
        match self {
            WriteFailure::Exists => CliError::Exists(shown(path)),
            WriteFailure::Write(source) => CliError::Write {
                path: shown(temporary),
                source,
            },
            WriteFailure::Rename(source) => CliError::Write {
                path: shown(path),
                source,
            },
        }
    }
}

/// Creates a file that this process owns by its name and that did not
/// exist before. A file of the name is what an earlier process with the
/// same number left behind. That process cannot be alive, so the name is
/// removed first. A link of the name is removed and not followed, and the
/// file is created only if nothing has the name then.
pub(crate) fn create_own(path: &Path) -> io::Result<File> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    File::options().write(true).create_new(true).open(path)
}

/// Writes bytes to a temporary file and renames it to a path when all bytes
/// are on the disk. Without `replace`, a file at the path is not replaced.
/// The temporary file is removed if anything fails. The temporary name is
/// one of this process: see [`create_own`].
fn write_through(
    temporary: &Path,
    path: &Path,
    bytes: &[u8],
    replace: bool,
) -> Result<(), WriteFailure> {
    let mut file = create_own(temporary).map_err(WriteFailure::Write)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.map_err(WriteFailure::Write).and_then(|()| {
        if !replace && present(path) {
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
    let temporary = temporary_path(path);
    write_through(&temporary, path, bytes, true)
        .map_err(|failure| failure.into_error(&temporary, path))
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
    if let Some(work) = work {
        let staged = temporary_path(&work.join(OUTPUT_NAME));
        match write_through(&staged, path, bytes, replace) {
            Err(WriteFailure::Rename(error)) if crosses_devices(&error) => {}
            other => return other.map_err(|failure| failure.into_error(&staged, path)),
        }
    }
    let temporary = temporary_path(path);
    write_through(&temporary, path, bytes, replace)
        .map_err(|failure| failure.into_error(&temporary, path))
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

/// Opens a file for reading, and for writing if `write` is set, if it is a
/// regular file. A link is not followed: the entry of the name is looked at
/// first, and the file that was opened is then checked to be a regular
/// file and the one that the name still stands for.
///
/// The look and the opening are two steps. If the entry is exchanged
/// between them, the opening follows what is there then. Nothing is
/// written through it, because the checks after the opening fail. A pipe
/// that is put there in that moment makes the opening wait for a writer:
/// the standard library has no opening that does not wait.
fn open_regular(path: &Path, write: bool) -> io::Result<File> {
    let irregular = || io::Error::new(io::ErrorKind::InvalidInput, "it is not a regular file");
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(irregular());
    }
    let file = File::options().read(true).write(write).open(path)?;
    if !file.metadata()?.is_file() || !same_file(&file, path) {
        return Err(irregular());
    }
    Ok(file)
}

/// Reads the start of an open lock file: as many bytes as the mark has,
/// and one more.
fn read_mark(file: &mut File) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    let limit = u64::try_from(MARK.len()).unwrap_or(u64::MAX) + 1;
    file.seek(SeekFrom::Start(0))?;
    file.take(limit).read_to_end(&mut text)?;
    Ok(text)
}

/// Returns `true` for a directory that holds nothing but an empty lock
/// file: a regular file `lock` without a byte. A run that ended between
/// creating the lock file and writing the mark leaves it. `generate` takes
/// it like an empty directory.
fn unfinished(directory: &Path, names: &[String]) -> bool {
    names == [LOCK_FILE]
        && open_regular(&directory.join(LOCK_FILE), false)
            .and_then(|mut file| read_mark(&mut file))
            .is_ok_and(|text| text.is_empty())
}

/// Takes the lock of a directory that holds nothing but a file `lock`, if
/// the file is empty or has the mark. The lock is taken first, so a run
/// that is writing the mark at this moment keeps the directory. An empty
/// file then gets the mark: see [`unfinished`]. Returns `None` for any
/// other file.
///
/// Another run can have taken the directory while this one waited for the
/// lock. The file has the mark then, and the directory can hold a job. So
/// the caller looks at the directory again with the lock held.
fn finish_lock(directory: &Path) -> Result<Option<File>, CliError> {
    let path = directory.join(LOCK_FILE);
    let Ok(file) = open_regular(&path, true) else {
        return Ok(None);
    };
    let mut file = take(directory, file)?;
    let failed = |source: io::Error| CliError::Write {
        path: shown(&path),
        source,
    };
    let text = read_mark(&mut file).map_err(failed)?;
    if text == MARK.as_bytes() {
        return Ok(Some(file));
    }
    if !text.is_empty() {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.write_all(MARK.as_bytes()))
        .and_then(|()| file.sync_all())
        .map_err(failed)?;
    Ok(Some(file))
}

/// Looks at the lock file of a directory that exists, and opens it if it
/// is a regular file with the mark of a work directory. Returns `None` for
/// a directory without such a file. Nothing is created, a link is not
/// followed, and a file that is not regular is not opened: see
/// [`open_regular`].
///
/// A run that creates a directory at this moment may not have written all
/// of the mark yet. A file with the start of the mark is read again for a
/// moment before it counts as a file without the mark.
fn marked_lock(directory: &Path) -> Option<File> {
    let path = directory.join(LOCK_FILE);
    for _ in 0..LOCK_TRIES {
        // A lock can be taken on a file that is open for reading.
        let mut file = open_regular(&path, true)
            .or_else(|_| open_regular(&path, false))
            .ok()?;
        let text = read_mark(&mut file).ok()?;
        if text == MARK.as_bytes() {
            return Some(file);
        }
        if !MARK.as_bytes().starts_with(&text) {
            return None;
        }
        std::thread::sleep(LOCK_PAUSE);
    }
    None
}

/// Returns `true` if an open file is the file that a path names now.
#[cfg(unix)]
fn same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (file.metadata(), fs::symlink_metadata(path)) {
        (Ok(open), Ok(named)) => open.dev() == named.dev() && open.ino() == named.ino(),
        _ => false,
    }
}

/// Returns `true` if a path still names a regular file. Where a file has
/// no number to compare, this is what can be checked.
#[cfg(not(unix))]
fn same_file(_file: &File, path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|named| named.is_file())
}

/// Writes the warning for a file system without locks. If standard error
/// is closed, the run goes on without the warning.
fn warn_unlocked(directory: &Path) {
    let _ = writeln!(
        io::stderr().lock(),
        "warning: {}: the work directory cannot be locked on this file system; make sure that \
         only one run uses it",
        shown(directory)
    );
}

/// Takes the lock on the open lock file of a work directory, or says that
/// another run holds it. The lock is held until the file is closed.
///
/// A run that only looks at a directory holds its lock for a moment. So a
/// lock that is held is tried again for about a quarter of a second before
/// the directory counts as in use.
///
/// A run that finishes removes the lock file while it holds the lock. The
/// lock is then free on a file that the directory does not have any more.
/// That is not the lock of the directory, and the error says so.
///
/// On a file system without locks the run goes on without one, after a
/// warning on standard error: the user then has to keep runs apart.
fn take(directory: &Path, file: File) -> Result<File, CliError> {
    let refused = |reason: String| CliError::Work {
        path: shown(directory),
        reason,
    };
    for attempt in 0..LOCK_TRIES {
        match locking(file.try_lock()) {
            Locking::Held => {
                if same_file(&file, &directory.join(LOCK_FILE)) {
                    return Ok(file);
                }
                return Err(refused(String::from(
                    "another run removed the work directory while this run waited for it",
                )));
            }
            Locking::InUse => {
                if attempt + 1 < LOCK_TRIES {
                    std::thread::sleep(LOCK_PAUSE);
                }
            }
            Locking::Unsupported => {
                warn_unlocked(directory);
                return Ok(file);
            }
            Locking::Failed(error) => {
                return Err(refused(format!(
                    "the work directory cannot be locked: {error}"
                )));
            }
        }
    }
    Err(refused(String::from(IN_USE)))
}

/// Creates the lock file of a directory that this run just made or that is
/// empty, takes the lock and writes the mark. The file is created only if
/// nothing has its name.
///
/// The lock is taken before the mark is written, so a run that reads the
/// whole mark finds the lock held. If the mark cannot be written, the file
/// is removed again: it is of this run, and a lock file without the mark is
/// not left behind. A run that is killed between the two steps leaves an
/// empty lock file: see [`unfinished`].
fn create_lock(directory: &Path) -> io::Result<File> {
    let path = directory.join(LOCK_FILE);
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    match locking(file.try_lock()) {
        Locking::Held => {}
        Locking::Unsupported => warn_unlocked(directory),
        // Nobody else can know the file yet, so this does not happen. The
        // run that holds the lock is then the one that goes on.
        Locking::InUse => return Err(io::ErrorKind::AlreadyExists.into()),
        Locking::Failed(error) => return Err(io::Error::other(error)),
    }
    let written = file
        .write_all(MARK.as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(error) = written {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(file)
}

/// Checks that the directory at a path is still the one whose lock a run
/// holds: the open lock file is the file `lock` of the directory. A
/// directory that was moved away, removed or exchanged for another one
/// fails the check, also if the other one has a file `lock`.
///
/// The check and what follows it are two steps: an exchange in the moment
/// between them is not seen.
pub(crate) fn still_ours(directory: &Path, lock: &File) -> Result<(), CliError> {
    if same_file(lock, &directory.join(LOCK_FILE)) {
        return Ok(());
    }
    Err(CliError::Work {
        path: shown(directory),
        reason: String::from(
            "the work directory was moved or replaced while the run used it; the run stops and \
             leaves what is at the path now as it is",
        ),
    })
}

/// Writes a file of a work directory whose lock a run holds. Nothing is
/// written into a directory that is not the one of the run any more: see
/// [`still_ours`]. Every file that a run writes into its directory goes
/// through this function.
pub(crate) fn write_in(
    directory: &Path,
    lock: &File,
    name: &str,
    bytes: &[u8],
) -> Result<(), CliError> {
    still_ours(directory, lock)?;
    write_file(&directory.join(name), bytes)
}

/// Takes the lock of the directory of a command that keeps its own files
/// in it, such as `iterate`, and creates the directory if it is not there.
/// The directory is protected like a work directory of `generate`: it gets
/// the lock file with the mark, and a directory that exists is taken only
/// if it is empty or has that file. Nothing is written into any other
/// directory.
///
/// Returns the lock file with the lock held, and the names of the entries
/// of the directory at that moment. The caller decides from the names
/// whether the directory is its own.
pub(crate) fn lock_directory(path: &Path) -> Result<(File, Vec<String>), CliError> {
    let refused = |reason: &str| CliError::Work {
        path: shown(path),
        reason: String::from(reason),
    };
    let failed = |file: &Path, source: io::Error| CliError::Write {
        path: shown(file),
        source,
    };
    // Another run can create or remove the directory at any moment. Then
    // the directory is looked at again.
    for _ in 0..CREATE_TRIES {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|source| failed(parent, source))?;
        }
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(source) => return Err(failed(path, source)),
        }
        let names = match entries(path) {
            Ok(names) => names,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !present(path) => continue,
            // The path is not a directory.
            Err(_) => return Err(refused(FOREIGN)),
        };
        let found = if names.is_empty() {
            match create_lock(path) {
                Ok(file) => Some(file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => return Err(failed(&path.join(LOCK_FILE), source)),
            }
        } else if names == [LOCK_FILE] {
            finish_lock(path)?
        } else {
            marked_lock(path).map(|file| take(path, file)).transpose()?
        };
        let Some(file) = found else {
            // Another run removed the lock file in this moment.
            let listed = names.iter().any(|name| name == LOCK_FILE);
            if listed && !present(&path.join(LOCK_FILE)) {
                continue;
            }
            return Err(refused(FOREIGN));
        };
        // The run holds the lock now, so the directory does not change.
        let names = entries(path).map_err(|source| CliError::Read {
            path: shown(path),
            source,
        })?;
        return Ok((file, names));
    }
    Err(refused(IN_USE))
}

/// Removes a work directory that holds nothing, or nothing but its lock
/// file with the mark: what a run leaves that was stopped while it removed
/// the directory, after everything else was gone. Returns `false`, and
/// removes nothing, for a directory that holds anything else: also for a
/// file `lock` without the mark, and for a link of that name. An empty
/// directory has no mark and is removed whoever made it: nothing goes with
/// it.
///
/// The lock is taken first, so no other run uses the directory. The lock
/// file is removed while this run holds the lock and after the check that
/// the directory is still the one that was locked. The directory itself is
/// removed only if it is empty then. No link is followed.
pub(crate) fn remove_bare_work(path: &Path) -> Result<bool, CliError> {
    let failed = |source: io::Error| CliError::Write {
        path: shown(path),
        source,
    };
    if !fs::symlink_metadata(path).is_ok_and(|found| found.is_dir()) {
        return Ok(false);
    }
    let names = entries(path).map_err(failed)?;
    if names.is_empty() {
        fs::remove_dir(path).map_err(failed)?;
        return Ok(true);
    }
    if names != [LOCK_FILE] {
        return Ok(false);
    }
    let Some(file) = marked_lock(path) else {
        return Ok(false);
    };
    let lock = take(path, file)?;
    still_ours(path, &lock)?;
    fs::remove_file(path.join(LOCK_FILE)).map_err(failed)?;
    fs::remove_dir(path).map_err(failed)?;
    Ok(true)
}

/// Returns the path of the pack that the name of a work directory stands
/// for: the path without `.work` at its end. The name is the last part of
/// the path, also if a separator follows it, as the completion of a shell
/// writes it. Returns `None` for another name.
pub(crate) fn pack_of(work: &Path) -> Option<PathBuf> {
    work.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(WORK_SUFFIX))
        .filter(|pack| !pack.is_empty())
        .map(|pack| work.with_file_name(pack))
}

/// Returns the command that goes on with a job, for a message: `reisko
/// resume` with the work directory, and with the path of the pack if the
/// name of the work directory does not give it.
pub(crate) fn resume_command(work: &Path, out: &Path) -> String {
    if pack_of(work).as_deref() == Some(out) {
        format!("reisko resume {}", shown(work))
    } else {
        format!("reisko resume {} --out {}", shown(work), shown(out))
    }
}

/// Returns the names of the entries of a directory, in the order of their
/// names.
fn entries(directory: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// Returns the name of the file that a temporary name belongs to: the name
/// without the number of a process and the ending. An earlier version
/// wrote no number.
pub(crate) fn temporary_of(name: &str) -> Option<&str> {
    let rest = name.strip_suffix(TEMPORARY_SUFFIX)?;
    let numbered = rest.rsplit_once('.').filter(|(_, number)| {
        !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
    });
    Some(numbered.map_or(rest, |(base, _)| base))
}

/// Returns `true` if the entries of a directory with the mark are those of
/// a run that stopped before it wrote its state, or of a run that stopped
/// while it removed the directory: the lock file, the job, and temporary
/// files of the job and the state. Such a directory holds no solved flop,
/// and `generate` starts over in it.
fn unstarted(names: &[String]) -> bool {
    names.iter().all(|name| {
        let started = [JOB_FILE, STATE_FILE].contains(&temporary_of(name).unwrap_or(""));
        name == LOCK_FILE || name == JOB_FILE || started
    })
}

/// Reads a regular file of at most `limit` bytes. A link, a pipe or any
/// other kind of file is refused and not read: see [`open_regular`].
pub(crate) fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, io::Error> {
    let mut bytes = Vec::new();
    open_regular(path, false)?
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

/// Returns `true` for the name of a file that a run of a job writes into
/// its work directory: the job, the state, the lock, the part of a flop of
/// the job, the temporary files of the job, the state and the parts, and
/// the temporary file of the pack and its report.
fn is_ours(job: &Job, name: &str) -> bool {
    let known = |name: &str| {
        let part = |flop: &[Card; 3]| name == format!("{}{PART_SUFFIX}", flop_name(*flop));
        name == STATE_FILE || name == JOB_FILE || job.flops().iter().any(part)
    };
    if name == LOCK_FILE || known(name) {
        return true;
    }
    // The pack and its report are written under one name with the number
    // of the process. That name has no form without a number.
    let numbered = name.strip_suffix(TEMPORARY_SUFFIX) != temporary_of(name);
    temporary_of(name).is_some_and(|base| known(base) || (numbered && base == OUTPUT_NAME))
}

/// Returns the files of a job among the entries of its work directory, in
/// the order in which they are removed: the parts and the temporary files
/// first, then the state, then the job, and the lock file last.
fn removal_order<'a>(job: &Job, names: &'a [String]) -> Vec<&'a String> {
    let rank = |name: &str| match name {
        LOCK_FILE => 3,
        JOB_FILE => 2,
        STATE_FILE => 1,
        _ => 0,
    };
    let mut ours: Vec<&String> = names.iter().filter(|name| is_ours(job, name)).collect();
    ours.sort_by_key(|name| rank(name));
    ours
}

/// Returns the number of blocks of one flop of a job: two for every
/// decision of the flop.
pub(crate) fn blocks_per_flop(job: &Job) -> usize {
    let decisions = job.tree().nodes().iter().filter(|node| {
        node.street() == Street::Flop && matches!(node.kind(), NodeKind::Decision { .. })
    });
    2 * decisions.count() + turn_value_blocks(job)
}

/// Returns the number of blocks with the values at the start of the turn
/// that a flop of a job has: one for every line of the flop that leads to
/// the turn, or none if the job does not ask for these values.
pub(crate) fn turn_value_blocks(job: &Job) -> usize {
    if job.turn_values() {
        job.turn_nodes().len()
    } else {
        0
    }
}

/// Returns the largest part of a flop of a job in bytes that is read. The
/// blocks of a flop hold two numbers of at most two bytes for every action
/// of every decision of the flop, for each of the 1,176 hands. The limit is
/// twice that, for the index and the headers of the blocks, and one
/// mebibyte for the manifest. No part that a run writes comes near it.
pub(crate) fn part_limit(job: &Job) -> u64 {
    let actions: usize = job
        .tree()
        .nodes()
        .iter()
        .filter(|node| node.street() == Street::Flop)
        .map(|node| match node.kind() {
            NodeKind::Decision { actions, .. } => actions.len(),
            _ => 0,
        })
        .sum();
    // A block with the values at the start of the turn holds 98 numbers of
    // at most two bytes for each hand. The limit is twice that too.
    let columns = turn_value_blocks(job).saturating_mul(TURN_VALUE_COLUMNS / 2);
    let numbers = actions
        .saturating_add(columns)
        .saturating_mul(HANDS_PER_FLOP);
    u64::try_from(numbers)
        .unwrap_or(u64::MAX)
        .saturating_mul(8)
        .saturating_add(1 << 20)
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
    /// A directory has the name of the part. A part cannot take its place,
    /// so the flop cannot be saved.
    Blocked,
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
    /// The lock file of the directory, open. The lock is held while this
    /// value lives, except on a file system without locks.
    lock: File,
}

/// What `resume` finds at the path of a work directory.
#[derive(Debug)]
pub(crate) enum Opened {
    /// A work directory with its state.
    Work(Box<WorkDir>),
    /// A directory with the mark and without a state, in which `generate`
    /// starts over: see [`unstarted`].
    Unstarted {
        /// The lock file, with the lock held.
        lock: File,
        /// The job, if the file `job.json` of the directory can be read.
        job: Option<Box<Job>>,
        /// Whether the directory holds nothing but its lock file.
        alone: bool,
    },
}

/// Returns what a pack of a job states about its origin.
fn statement(job: &Job, job_file: &str, date: &str) -> PackInfo {
    PackInfo::new(solver_version(), date)
        .with_license(job.license())
        .with_origin(job.generated_by(), job_file)
}

/// Checks that the manifest of the pack of a job can be written, before
/// anything is solved: the date, and the texts of the origin, which
/// include the name of the job file.
pub(crate) fn check_statement(job: &Job, job_file: &Path, date: &str) -> Result<(), CliError> {
    let zeros = "0".repeat(64);
    let name = crate::input::file_name(job_file);
    Manifest::new(statement(job, &name, date), &zeros, &zeros)
        .map(|_| ())
        .map_err(|error| CliError::Work {
            path: shown(job_file),
            reason: error.to_string(),
        })
}

impl WorkDir {
    /// Creates the work directory of a job that starts now.
    ///
    /// A directory that exists is not touched. If it is the work directory
    /// of this job, the error says how to go on with it. If it holds
    /// another job, the error names that job.
    ///
    /// There are two exceptions. An empty directory is used as if it were
    /// new. A directory with the mark of a work directory and without a
    /// state is that of a run that stopped right after its start or while
    /// it removed the directory: it holds no solved flop, and the job
    /// starts over in it. See [`unstarted`]. A directory with nothing but
    /// a lock file without all of its mark is taken like an empty one: see
    /// [`unfinished`].
    ///
    /// `out` is the path of the pack. A message that says how to go on
    /// names it if the name of the directory does not give it.
    pub(crate) fn create(
        path: &Path,
        job: Job,
        job_file: &str,
        date: &str,
        out: &Path,
    ) -> Result<WorkDir, CliError> {
        let refused = |reason: String| CliError::Work {
            path: shown(path),
            reason,
        };
        let failed = |file: &Path, source: io::Error| CliError::Write {
            path: shown(file),
            source,
        };
        // The manifest of the pack records the name of the job file.
        check_job_file(job_file).map_err(|reason| CliError::Work {
            path: job_file.escape_debug().to_string(),
            reason: format!("{reason}; rename the job file"),
        })?;
        let mut lock = None;
        // Another run can create or remove the directory at any moment.
        // Then the directory is looked at again.
        for _ in 0..CREATE_TRIES {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                fs::create_dir_all(parent).map_err(|source| failed(parent, source))?;
            }
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(source) => return Err(failed(path, source)),
            }
            let names = match entries(path) {
                Ok(names) => names,
                // Another run removed the directory in this moment.
                Err(error) if error.kind() == io::ErrorKind::NotFound && !present(path) => {
                    continue;
                }
                // The path is not a directory. It can be a link that leads
                // nowhere.
                Err(_) => return Err(refused(String::from(FOREIGN))),
            };
            if names.is_empty() {
                match create_lock(path) {
                    Ok(file) => {
                        lock = Some(file);
                        break;
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(source) => return Err(failed(&path.join(LOCK_FILE), source)),
                }
            }
            // Nothing is written into a directory without the mark. A lock
            // file that is alone can be empty: a run that was killed while
            // it created the directory left it so.
            let found = if names == [LOCK_FILE] {
                finish_lock(path)?
            } else {
                marked_lock(path).map(|file| take(path, file)).transpose()?
            };
            let Some(file) = found else {
                // Another run removed the lock file that was there, or
                // the directory, in this moment.
                let listed = names.iter().any(|name| name == LOCK_FILE);
                if listed && !present(&path.join(LOCK_FILE)) {
                    continue;
                }
                return Err(refused(String::from(FOREIGN)));
            };
            // The run holds the lock now, so the directory does not change.
            // It is looked at again: another run can have started a job in
            // it while this one waited for the lock.
            let names = entries(path).map_err(|source| failed(path, source))?;
            if names.iter().any(|name| name == STATE_FILE) {
                let reason = match WorkDir::load(path, file) {
                    Ok(existing) if existing.job == job => format!(
                        "this job was started before; go on with `{}`, or remove the directory \
                         to start again",
                        resume_command(path, out)
                    ),
                    Ok(existing) => format!(
                        "the directory holds another job, {}; give another directory with \
                         --work, or remove it",
                        existing.job.name()
                    ),
                    Err(_) => String::from(FOREIGN),
                };
                return Err(refused(reason));
            }
            if !unstarted(&names) {
                return Err(refused(String::from(FOREIGN)));
            }
            lock = Some(file);
            break;
        }
        let Some(lock) = lock else {
            return Err(refused(String::from(IN_USE)));
        };
        let state = State {
            schema: SCHEMA,
            kind: String::from("work"),
            job_file: job_file.to_owned(),
            date: date.to_owned(),
            solver_version: solver_version().to_owned(),
        };
        let text =
            serde_json::to_string_pretty(&state).map_err(|error| refused(error.to_string()))?;
        write_in(path, &lock, JOB_FILE, job.to_json().as_bytes())?;
        // The state is written last. A directory without it is not a work
        // directory yet.
        write_in(path, &lock, STATE_FILE, text.as_bytes())?;
        let job_crc = crc32(job.to_json().as_bytes());
        Ok(WorkDir {
            path: path.to_owned(),
            state,
            job,
            job_crc,
            lock,
        })
    }

    /// Returns the work directory of a job whose pack is written, from a
    /// directory without a state: see [`Opened::Unstarted`]. The date and
    /// the name of the job file are those that the pack states.
    pub(crate) fn finished(
        path: &Path,
        lock: File,
        job: Job,
        job_file: &str,
        date: &str,
    ) -> WorkDir {
        let job_crc = crc32(job.to_json().as_bytes());
        WorkDir {
            path: path.to_owned(),
            state: State {
                schema: SCHEMA,
                kind: String::from("work"),
                job_file: job_file.to_owned(),
                date: date.to_owned(),
                solver_version: solver_version().to_owned(),
            },
            job,
            job_crc,
            lock,
        }
    }

    /// Opens the work directory of a job that was started before. Nothing
    /// is written into a directory that is not one.
    ///
    /// A directory with the mark and without a state is returned as it is:
    /// see [`Opened::Unstarted`].
    ///
    /// # Errors
    ///
    /// Returns [`WorkDir::start_again`] for an empty directory and for one
    /// with nothing but a lock file without all of its mark, and another
    /// error for a directory that is not a work directory or is in use.
    pub(crate) fn open(path: &Path) -> Result<Opened, CliError> {
        let refused = |reason: String| CliError::Work {
            path: shown(path),
            reason,
        };
        let names = entries(path).map_err(|source| CliError::Read {
            path: shown(&path.join(STATE_FILE)),
            source,
        })?;
        if names.is_empty() || unfinished(path, &names) {
            return Err(WorkDir::start_again(path));
        }
        let Some(file) = marked_lock(path) else {
            return Err(refused(format!(
                "the directory is not a work directory of this version: it has no file \
                 `{LOCK_FILE}` with the mark of one"
            )));
        };
        let lock = take(path, file)?;
        // The run holds the lock now, so the directory does not change.
        let names = entries(path).map_err(|source| CliError::Read {
            path: shown(path),
            source,
        })?;
        if names.iter().any(|name| name == STATE_FILE) {
            return WorkDir::load(path, lock).map(|work| Opened::Work(Box::new(work)));
        }
        if !unstarted(&names) {
            return Err(refused(format!(
                "the directory has no {STATE_FILE}; it cannot be finished, and it holds files \
                 that `reisko generate` does not replace"
            )));
        }
        let limit = u64::try_from(MAX_JOB_BYTES).unwrap_or(u64::MAX);
        let job = read_file(&path.join(JOB_FILE), limit)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| Job::parse(&text).ok());
        Ok(Opened::Unstarted {
            lock,
            job: job.map(Box::new),
            alone: names == [LOCK_FILE],
        })
    }

    /// Returns the error for a directory in which no job can go on, and in
    /// which `generate` starts the job over: an empty directory, or one
    /// with the mark and without a state.
    pub(crate) fn start_again(path: &Path) -> CliError {
        CliError::Work {
            path: shown(path),
            reason: format!(
                "the directory has no {STATE_FILE} and holds no solved flop; start the job \
                 again with `reisko generate`, which uses the directory"
            ),
        }
    }

    /// Reads the state and the job of a work directory whose lock is held.
    fn load(path: &Path, lock: File) -> Result<WorkDir, CliError> {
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
        let state_text = read(STATE_FILE, MAX_STATE_BYTES)?;
        let state: State = serde_json::from_str(&state_text).map_err(|error| {
            let error = quoted(&error.to_string());
            refused(format!("{STATE_FILE} cannot be read: {error}"))
        })?;
        if state.schema != SCHEMA || state.kind != "work" {
            return Err(refused(format!(
                "{STATE_FILE} is not the state of a work directory"
            )));
        }
        if state.solver_version != solver_version() {
            return Err(refused(format!(
                "the directory was written by version {} and this is version {}; a job is \
                 finished with the version that started it",
                quoted(&state.solver_version),
                solver_version()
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
            lock,
        })
    }

    /// Checks that the directory at the path is still the one that this
    /// run locked: see [`still_ours`]. A run checks this before it writes
    /// into the directory and before it removes anything from it.
    pub(crate) fn check(&self) -> Result<(), CliError> {
        still_ours(&self.path, &self.lock)
    }

    /// Writes the pack or its report through a temporary file in this
    /// directory: see [`write_output`]. The directory is checked first, for
    /// each of the two files on its own, before the temporary file is
    /// created and before a leftover of its name is removed.
    pub(crate) fn write_output(
        &self,
        path: &Path,
        bytes: &[u8],
        replace: bool,
    ) -> Result<(), CliError> {
        self.check()?;
        write_output(Some(&self.path), path, bytes, replace)
    }

    /// Returns the path of the directory.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the path of the part of a flop.
    pub(crate) fn part_path(&self, flop: [Card; 3]) -> PathBuf {
        self.path.join(format!("{}{PART_SUFFIX}", flop_name(flop)))
    }

    /// Returns the statement of a pack or a part of this job. The settings
    /// are still to add.
    fn info(&self) -> PackInfo {
        statement(&self.job, &self.state.job_file, &self.state.date)
    }

    /// Looks at the part of a flop. A part that is not a regular file, or
    /// that is larger than a part of the job can be, is not read and counts
    /// as damaged, so its flop is solved again. A directory of the name is
    /// reported as it is: the part of the flop could not replace it.
    pub(crate) fn part(&self, flop: [Card; 3]) -> Part {
        let path = self.part_path(flop);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Part::Missing,
            Ok(found) if found.is_dir() => return Part::Blocked,
            _ => {}
        }
        match read_file(&path, part_limit(&self.job)) {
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
        if info.solver_version() != solver_version() || info.generated() != self.state.date {
            return Err(String::from(
                "it is the part of another run: its solver version or its date is another one",
            ));
        }
        if unreadable(pack.entries()).is_some() {
            return Err(format!("it holds a block of another form: {UNREADABLE}"));
        }
        let complete = pack.entries().len() == blocks_per_flop(&self.job)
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
        let name = format!("{}{PART_SUFFIX}", flop_name(flop));
        write_in(&self.path, &self.lock, &name, &bytes)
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
            let limit = part_limit(&self.job);
            let bytes = read_file(&path, limit).map_err(|source| CliError::Read {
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

    /// Removes the files that the runs of this job wrote into the work
    /// directory, and the directory itself if nothing else is in it. The
    /// directory has the mark of a work directory, or it would not be open.
    ///
    /// The parts and the temporary files go first, then the state and the
    /// job, and the lock file last, while this run still holds the lock. A
    /// run that is killed on the way leaves a directory that `resume` can
    /// finish, or one that `generate` starts over in. No other run takes
    /// the directory while it is removed.
    ///
    /// Before every file and before the directory, the run checks that the
    /// directory is still the one that it locked: see [`WorkDir::check`].
    ///
    /// Returns `None` if the directory is removed. Returns what is in the
    /// way as a sentence if the directory is still there: a file of the
    /// run that cannot be removed, at which the removal stops, an entry
    /// that no run wrote, which stays, or the reason for which the empty
    /// directory cannot be removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory is not the one of this run any
    /// more. Nothing is removed from what is at the path then.
    pub(crate) fn remove(&self) -> Result<Option<String>, CliError> {
        let Ok(names) = entries(&self.path) else {
            self.check()?;
            return Ok(Some(String::from("the directory cannot be read")));
        };
        for name in removal_order(&self.job, &names) {
            self.check()?;
            if let Err(error) = fs::remove_file(self.path.join(name)) {
                return Ok(Some(format!("{name} cannot be removed: {error}")));
            }
        }
        // The lock file is gone now, so the directory cannot be checked
        // again. Only an empty directory is removed.
        let Err(error) = fs::remove_dir(&self.path) else {
            return Ok(None);
        };
        Ok(Some(
            match names.iter().find(|name| !is_ours(&self.job, name)) {
                Some(name) => format!("{name} is not a file of the run"),
                None => format!("the directory is empty and cannot be removed: {error}"),
            },
        ))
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
            assert!(is_ours(&job, name), "{name}");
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
            assert!(!is_ours(&job, name), "{name}");
        }
    }

    #[test]
    fn a_directory_without_a_state_is_known_by_its_names() {
        let names = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        // What a run leaves that was killed right after its start, or
        // while it removed the directory.
        for started in [
            &[][..],
            &["lock"],
            &["job.json", "lock"],
            &["job.json.4711.tmp", "lock"],
            &["job.json", "lock", "state.json.4711.tmp"],
            &["job.json", "job.json.tmp", "lock", "state.json.tmp"],
        ] {
            assert!(unstarted(&names(started)), "{started:?}");
        }
        for other in [
            &["lock", "notes.txt"][..],
            &["job.json", "lock", "state.json"],
            &["3c8d8h.part", "job.json", "lock"],
            &["lock", "output.4711.tmp"],
            &["lock", "notes.4711.tmp"],
        ] {
            assert!(!unstarted(&names(other)), "{other:?}");
        }
        assert_eq!(temporary_of("job.json.4711.tmp"), Some("job.json"));
        assert_eq!(temporary_of("job.json.tmp"), Some("job.json"));
        assert_eq!(temporary_of("output.4711.tmp"), Some("output"));
        assert_eq!(temporary_of("job.json"), None);
        // The mark is one line of text.
        assert_eq!(MARK, "reisko work directory\n");
    }

    #[test]
    fn the_lock_file_is_removed_last() {
        let job = Job::parse(include_str!("../tests/data/jobs/tiny.json")).unwrap();
        let names: Vec<String> = [
            "2c9cTc.part",
            "3c8d8h.part.4711.tmp",
            "job.json",
            "lock",
            "notes.txt",
            "output.4711.tmp",
            "state.json",
            "state.json.4711.tmp",
        ]
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
        assert_eq!(
            removal_order(&job, &names),
            [
                "2c9cTc.part",
                "3c8d8h.part.4711.tmp",
                "output.4711.tmp",
                "state.json.4711.tmp",
                "state.json",
                "job.json",
                "lock",
            ]
        );
    }
}

#[cfg(test)]
mod directory_tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A directory of a test. It is removed when the value is dropped, so
    /// also if the test fails.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Returns a new directory for a test, under a name that no other call
    /// has. It is below the directory `target` of the workspace, where the
    /// other tests of the crate keep their files.
    fn scratch(name: &str) -> Scratch {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("reisko-work-{}-{number}-{name}", std::process::id());
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&parent).unwrap();
        let path = parent.join(name);
        fs::create_dir(&path).unwrap();
        Scratch(path)
    }

    fn tiny() -> Job {
        Job::parse(include_str!("../tests/data/jobs/tiny.json")).unwrap()
    }

    /// Starts the tiny job in a work directory below a directory.
    fn started(directory: &Path) -> WorkDir {
        let work = directory.join("x.pack.work");
        let out = directory.join("x.pack");
        WorkDir::create(&work, tiny(), "tiny.json", "2026-12-23", &out).unwrap()
    }

    /// Puts another directory at the path of a work directory, with files
    /// of a user under names that a run writes. Returns their names.
    fn exchange(work: &WorkDir, directory: &Path) -> Vec<String> {
        fs::rename(work.path(), directory.join("moved-away")).unwrap();
        fs::create_dir(work.path()).unwrap();
        for name in ["job.json", "state.json", "lock", "4c7dKh.part"] {
            fs::write(work.path().join(name), "not the mark\n").unwrap();
        }
        entries(work.path()).unwrap()
    }

    fn untouched(work: &WorkDir, names: &[String]) {
        assert_eq!(entries(work.path()).unwrap(), names);
        for name in names {
            let text = fs::read_to_string(work.path().join(name)).unwrap();
            assert_eq!(text, "not the mark\n", "{name}");
        }
    }

    #[test]
    fn a_run_writes_nothing_into_a_directory_that_was_exchanged() {
        let directory = scratch("exchanged-write");
        let work = started(&directory);
        work.check().unwrap();
        let names = exchange(&work, &directory);

        let moved = "the work directory was moved or replaced while the run used it";
        let error = work.check().unwrap_err().to_string();
        assert!(error.contains(moved), "{error}");
        let flop = work.job.flops()[0];
        let outcome = Outcome {
            iterations: 1,
            share: 0.0,
            converged: true,
        };
        let error = work.save_part(flop, Vec::new(), outcome).unwrap_err();
        assert!(error.to_string().contains(moved), "{error}");
        untouched(&work, &names);
    }

    #[test]
    fn every_write_into_the_directory_is_checked_on_its_own() {
        let directory = scratch("exchanged-files");
        let work = started(&directory);
        // The pack goes through the directory while it is the one of the
        // run.
        let pack = directory.join("x.pack");
        work.write_output(&pack, b"a pack", true).unwrap();
        assert_eq!(fs::read(&pack).unwrap(), b"a pack");
        let mut names = exchange(&work, &directory);
        // A file of a user has the name under which this process would
        // write the report before it renames it.
        let staging = format!("output.{}.tmp", std::process::id());
        fs::write(work.path().join(&staging), "not the mark\n").unwrap();
        names.push(staging);
        names.sort();

        let moved = "the work directory was moved or replaced while the run used it";
        let report = directory.join("x.pack.report.json");
        let error = work.write_output(&report, b"a report", true).unwrap_err();
        assert!(error.to_string().contains(moved), "{error}");
        assert!(!report.exists());
        // The job and the state are written through the same check.
        for name in [JOB_FILE, STATE_FILE, "4c7dKh.part"] {
            let error = write_in(work.path(), &work.lock, name, b"new").unwrap_err();
            assert!(error.to_string().contains(moved), "{name}: {error}");
        }
        untouched(&work, &names);
    }

    #[test]
    fn a_file_is_the_same_file_only_under_its_own_name() {
        let directory = scratch("same-file");
        let (first, second) = (directory.join("first"), directory.join("second"));
        fs::write(&first, "text").unwrap();
        fs::write(&second, "text").unwrap();
        let open = File::open(&first).unwrap();
        assert!(same_file(&open, &first));
        assert!(!same_file(&open, &directory.join("missing")));
        // On Unix the file is known by its number. Elsewhere only the kind
        // of the entry is seen.
        #[cfg(unix)]
        {
            assert!(!same_file(&open, &second));
            // A hard link is the same file under another name: this is
            // what the check cannot tell apart.
            let link = directory.join("link");
            fs::hard_link(&first, &link).unwrap();
            assert!(same_file(&open, &link));
        }
        assert!(open_regular(&first, false).is_ok());
        assert!(open_regular(&directory, false).is_err());
    }

    #[test]
    fn a_run_removes_nothing_from_a_directory_that_was_exchanged() {
        let directory = scratch("exchanged-removal");
        let work = started(&directory);
        let names = exchange(&work, &directory);

        let error = work.remove().unwrap_err().to_string();
        let moved = "the work directory was moved or replaced while the run used it";
        assert!(error.contains(moved), "{error}");
        untouched(&work, &names);
        // The directory of the run is as it was, where it was moved to.
        let moved_away = entries(&directory.join("moved-away")).unwrap();
        assert_eq!(moved_away, ["job.json", "lock", "state.json"]);
    }

    #[test]
    fn a_work_directory_is_removed_with_the_files_of_its_job() {
        let directory = scratch("removal");
        let work = started(&directory);
        assert_eq!(work.remove().unwrap(), None);
        assert!(!work.path().exists());

        // An entry that no run wrote stays, and is named.
        let work = started(&directory);
        fs::write(work.path().join("notes.txt"), "kept").unwrap();
        let left = work.remove().unwrap();
        assert_eq!(left.as_deref(), Some("notes.txt is not a file of the run"));
        assert_eq!(entries(work.path()).unwrap(), ["notes.txt"]);
    }

    #[test]
    fn a_file_that_is_not_regular_is_not_read() {
        let directory = scratch("kinds");
        let file = directory.join("file");
        fs::write(&file, "text").unwrap();
        assert_eq!(read_file(&file, 4).unwrap(), b"text");
        // A file above the limit is not read to its end.
        let error = read_file(&file, 3).unwrap_err();
        assert_eq!(error.to_string(), "the file is longer than expected");
        // A directory, and on Unix a link to a file.
        let error = read_file(&directory, 4).unwrap_err();
        assert_eq!(error.to_string(), "it is not a regular file");
        #[cfg(unix)]
        {
            let link = directory.join("link");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            let error = read_file(&link, 4).unwrap_err();
            assert_eq!(error.to_string(), "it is not a regular file");
            assert!(present(&link));
            let nowhere = directory.join("nowhere");
            std::os::unix::fs::symlink(directory.join("missing"), &nowhere).unwrap();
            // A link that leads nowhere is an entry all the same.
            assert!(present(&nowhere) && !nowhere.exists());
        }
        assert!(!present(&directory.join("missing")));
    }

    #[test]
    fn a_part_has_a_largest_size() {
        let job = tiny();
        // The tiny job has four decisions of two actions on the flop.
        assert_eq!(blocks_per_flop(&job), 8);
        assert_eq!(part_limit(&job), 8 * 1_176 * 8 + (1 << 20));
        // With the values at the start of the turn, a flop has one more
        // block for each of its three lines to the turn, with 98 numbers
        // for a hand. The limit is twice their bytes again.
        let text = include_str!("../tests/data/jobs/tiny.json");
        let valued = text.replace(
            "\"value_bits\": 16 }",
            "\"value_bits\": 16, \"turn_values\": true }",
        );
        let valued = Job::parse(&valued).unwrap();
        assert!(valued.turn_values());
        assert_eq!(turn_value_blocks(&job), 0);
        assert_eq!(turn_value_blocks(&valued), 3);
        assert_eq!(blocks_per_flop(&valued), 11);
        assert_eq!(part_limit(&valued), (8 + 3 * 49) * 1_176 * 8 + (1 << 20));
    }

    #[test]
    fn the_hint_names_the_pack_if_the_name_of_the_directory_does_not() {
        let named = Path::new("packs/x.pack.work");
        assert_eq!(pack_of(named), Some(PathBuf::from("packs/x.pack")));
        assert_eq!(pack_of(Path::new("packs/mywork")), None);
        assert_eq!(pack_of(Path::new(".work")), None);
        assert_eq!(
            resume_command(named, Path::new("packs/x.pack")),
            "reisko resume packs/x.pack.work"
        );
        assert_eq!(
            resume_command(named, Path::new("other.pack")),
            "reisko resume packs/x.pack.work --out other.pack"
        );
        assert_eq!(
            resume_command(Path::new("mywork"), Path::new("x.pack")),
            "reisko resume mywork --out x.pack"
        );
    }

    #[test]
    fn an_empty_lock_file_is_taken_like_an_empty_directory() {
        let directory = scratch("empty-lock");
        let work = directory.join("x.pack.work");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("lock"), "").unwrap();
        assert!(unfinished(&work, &entries(&work).unwrap()));
        let lock = finish_lock(&work).unwrap().unwrap();
        assert_eq!(fs::read_to_string(work.join("lock")).unwrap(), MARK);
        drop(lock);
        // A lock file that is alone and has the mark is taken too. The
        // caller then looks at the directory again.
        assert!(finish_lock(&work).unwrap().is_some());
        // A lock file with other bytes, or next to another file, is not.
        assert!(!unfinished(&work, &entries(&work).unwrap()));
        fs::write(work.join("lock"), "reisko").unwrap();
        assert!(!unfinished(&work, &entries(&work).unwrap()));
        assert!(finish_lock(&work).unwrap().is_none());
        assert_eq!(fs::read_to_string(work.join("lock")).unwrap(), "reisko");
        fs::write(work.join("lock"), "").unwrap();
        fs::write(work.join("notes.txt"), "kept").unwrap();
        assert!(!unfinished(&work, &entries(&work).unwrap()));
    }

    #[test]
    fn only_an_empty_directory_or_one_with_its_marked_lock_is_removed_as_bare() {
        let directory = scratch("bare");
        let work = directory.join("x.pack.work");
        let fresh = || {
            let _ = fs::remove_dir_all(&work);
            fs::create_dir(&work).unwrap();
        };

        // What a killed run leaves at the very end: nothing, or the lock
        // file with the mark.
        fresh();
        assert!(remove_bare_work(&work).unwrap());
        assert!(!present(&work));
        fresh();
        fs::write(work.join(LOCK_FILE), MARK).unwrap();
        assert!(remove_bare_work(&work).unwrap());
        assert!(!present(&work));
        // Nothing at the path, and a file there.
        assert!(!remove_bare_work(&work).unwrap());
        fs::write(&work, "a file").unwrap();
        assert!(!remove_bare_work(&work).unwrap());
        assert_eq!(fs::read_to_string(&work).unwrap(), "a file");
        fs::remove_file(&work).unwrap();

        // A lone file `lock` of a user: other text, no text, the mark with
        // more text behind it. Each stays, with its directory.
        for text in ["hello", "", "reisko work directory\nand more\n"] {
            fresh();
            fs::write(work.join(LOCK_FILE), text).unwrap();
            assert!(!remove_bare_work(&work).unwrap(), "{text:?}");
            assert_eq!(fs::read_to_string(work.join(LOCK_FILE)).unwrap(), text);
        }

        // The marked lock next to another file.
        fresh();
        fs::write(work.join(LOCK_FILE), MARK).unwrap();
        fs::write(work.join("notes.txt"), "kept").unwrap();
        assert!(!remove_bare_work(&work).unwrap());
        assert_eq!(entries(&work).unwrap(), [LOCK_FILE, "notes.txt"]);

        // A lock held by another run: the directory is in use and stays.
        fresh();
        fs::write(work.join(LOCK_FILE), MARK).unwrap();
        let held = File::open(work.join(LOCK_FILE)).unwrap();
        held.try_lock().unwrap();
        let error = remove_bare_work(&work).unwrap_err().to_string();
        assert!(error.contains(IN_USE), "{error}");
        assert_eq!(fs::read_to_string(work.join(LOCK_FILE)).unwrap(), MARK);
        drop(held);
        assert!(remove_bare_work(&work).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_named_lock_is_not_the_lock_of_a_bare_directory() {
        let directory = scratch("bare-link");
        let work = directory.join("x.pack.work");
        fs::create_dir(&work).unwrap();
        // A marked lock file outside the directory, and a link to it.
        let outside = directory.join("outside");
        fs::write(&outside, MARK).unwrap();
        std::os::unix::fs::symlink(&outside, work.join(LOCK_FILE)).unwrap();
        assert!(!remove_bare_work(&work).unwrap());
        let link = fs::symlink_metadata(work.join(LOCK_FILE)).unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&outside).unwrap(), MARK);
        // A link that leads nowhere stays too.
        fs::remove_file(&outside).unwrap();
        assert!(!remove_bare_work(&work).unwrap());
        assert!(present(&work.join(LOCK_FILE)));
    }
}
