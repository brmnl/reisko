//! The commands `generate` and `resume`: solve the flops of a job and write
//! a pack.
//!
//! The flops are solved one after another, each with all threads. A
//! finished flop is checked and saved at once as a part in the work
//! directory. When every flop has a part, the parts are put together to the
//! pack. A run that stops, or that is stopped, goes on from the parts.
//!
//! This module reads the clock to say how long a flop took and how long the
//! rest may take. The pack does not depend on it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reisko_cards::Card;
use reisko_cli::Job;
use reisko_job::{FlopError, SolvedFlop};
use reisko_store::{Key, Pack};
use serde::{Deserialize, Serialize};

use crate::SCHEMA;
use crate::cli::{GenerateArgs, ResumeArgs, RunArgs};
use crate::date;
use crate::error::CliError;
use crate::input;
use crate::packs::{read_report, report_problems};
use crate::work::{
    Opened, Outcome, Part, WORK_SUFFIX, WorkDir, blocks_per_flop, create_own, flop_name, pack_of,
    part_limit, present, read_file, resume_command, shown, solver_version, temporary_path,
    write_output,
};

/// The end of the name of the report of a pack, after the name of the pack.
const REPORT_SUFFIX: &str = ".report.json";

/// The blocks of a flop with their keys.
type Blocks = Vec<(Key, Vec<u8>)>;

/// The result of `generate` and `resume` as it is written to standard
/// output.
#[derive(Debug, Serialize)]
pub(crate) struct GenerateOutput {
    schema: u32,
    kind: &'static str,
    job: String,
    /// `false` if flops are left to solve.
    complete: bool,
    /// `None` when the work directory was removed.
    work: Option<String>,
    /// `None` while the job is not complete.
    pack: Option<String>,
    report: Option<String>,
    pack_bytes: Option<u64>,
    threads: usize,
    flops: FlopCounts,
    /// `None` while no flop is solved.
    exploitability_share: Option<Shares>,
}

impl GenerateOutput {
    /// Returns `true` if the pack is written.
    pub(crate) const fn is_complete(&self) -> bool {
        self.complete
    }

    /// Returns the number of flops that this run solved.
    pub(crate) const fn solved_in_this_run(&self) -> usize {
        self.flops.solved_in_this_run
    }
}

/// The flops of a job and how far they are.
#[derive(Debug, Serialize)]
struct FlopCounts {
    count: usize,
    solved: usize,
    solved_in_this_run: usize,
    missed_target: usize,
    missed: Vec<String>,
}

/// The exploitability of the solved flops as a share of the pot.
#[derive(Debug, Serialize)]
struct Shares {
    target: f64,
    worst: f64,
    mean: f64,
}

/// The report of a pack: what the solve of every flop reached. It is
/// written next to the pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Report {
    pub(crate) schema: u32,
    pub(crate) kind: String,
    pub(crate) job: String,
    pub(crate) generated: String,
    pub(crate) solver_version: String,
    pub(crate) target: f64,
    pub(crate) max_iterations: u64,
    pub(crate) flops: Vec<FlopReport>,
}

/// What the solve of one flop reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FlopReport {
    pub(crate) flop: String,
    pub(crate) iterations: u64,
    pub(crate) exploitability_share: f64,
    pub(crate) converged: bool,
}

/// Starts a job: checks it, creates its work directory and runs it.
pub(crate) fn generate(args: &GenerateArgs) -> Result<GenerateOutput, CliError> {
    let job = input::job(&args.job)?;
    job.check_memory().map_err(|source| CliError::Job {
        path: shown(&args.job),
        source,
    })?;
    let work = args.work.clone().unwrap_or_else(|| {
        let mut name = args.out.as_os_str().to_owned();
        name.push(WORK_SUFFIX);
        PathBuf::from(name)
    });
    // The name of the job file is checked first, with its own message and
    // before any file is created.
    let date = args.date.clone().unwrap_or_else(date::today);
    let job_file = input::file_name(&args.job);
    crate::work::check_job_file(&job_file).map_err(|reason| CliError::Work {
        path: job_file.escape_debug().to_string(),
        reason: format!("{reason}; rename the job file"),
    })?;
    crate::work::check_statement(&job, &args.job, &date)?;
    check_places(&work, &args.out)?;
    check_output(&args.out, args.run.overwrite)?;
    let work = WorkDir::create(&work, job, &job_file, &date, &args.out)?;
    run(&work, &args.out, &args.run)
}

/// Goes on with a job from its work directory.
pub(crate) fn resume(args: &ResumeArgs) -> Result<GenerateOutput, CliError> {
    let opened = WorkDir::open(&args.work)?;
    let out = match &args.out {
        Some(out) => out.clone(),
        // The work directory of `x.pack` is `x.pack.work` unless another
        // one was given.
        None => pack_of(&args.work).ok_or_else(|| CliError::Work {
            path: shown(&args.work),
            reason: format!(
                "the name does not end with {WORK_SUFFIX}; give the path of the pack with --out"
            ),
        })?,
    };
    check_places(&args.work, &out)?;
    let work = match opened {
        Opened::Work(work) => {
            // The pack of this job can be in place already: a run that was
            // killed while it removed the work directory left it so.
            let found = in_place(&work.job, &out).filter(|found| {
                found.date == work.state.date && found.job_file == work.state.job_file
            });
            if let Some(found) = found {
                return finish_in_place(&work, &out, &args.run, &found);
            }
            *work
        }
        Opened::Unstarted { lock, job, alone } => {
            // Without a state, the directory is that of a job whose pack
            // is written, or that of a job that never got to a flop.
            let found = job.and_then(|job| Some((in_place(&job, &out)?, job)));
            let Some((found, job)) = found else {
                // With nothing but its lock file, the directory does not
                // say which job it was for. A run that was stopped at the
                // very end of the removal leaves it next to its pack.
                if alone && present(&out) {
                    return Err(CliError::Work {
                        path: shown(&args.work),
                        reason: format!(
                            "the directory holds nothing but its lock file, and {} exists; a \
                             run may have written that pack and stopped while it removed the \
                             directory; check the pack with `reisko verify`, and remove the \
                             directory if the pack is complete",
                            shown(&out)
                        ),
                    });
                }
                return Err(WorkDir::start_again(&args.work));
            };
            let work = WorkDir::finished(&args.work, lock, *job, &found.job_file, &found.date);
            return finish_in_place(&work, &out, &args.run, &found);
        }
    };
    check_output(&out, args.run.overwrite)?;
    run(&work, &out, &args.run)
}

/// Why [`finish_written`] left a work directory and its pack as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unfinished {
    /// The pack has no report, and the directory does not hold a valid
    /// part of every flop of the job.
    Parts,
    /// The pack has no report, and it is not the pack that the parts of
    /// the directory give.
    OtherPack,
    /// The pack has a report, and the two are not the output of the
    /// directory: the report does not agree with the pack, or the pack
    /// states another date or another name of the job file.
    Report,
    /// The directory has no state, and the pack and its report are not the
    /// complete output of the job in it.
    NoState,
}

/// Finishes the work directory of a job whose pack is in place, for a
/// command that found the pack and checked it against the job. No flop is
/// solved, and the pack is not written.
///
/// A run that was killed at the end of a job leaves one of two things, and
/// only these are finished:
///
/// - The pack and its report are the complete output of the directory, as
///   [`in_place`] checks it. Nothing is written, and the directory is
///   removed.
/// - The pack has no report, the directory holds a valid part of every
///   flop, and the parts give the bytes of the pack. The report is written
///   from the parts, and the directory is removed.
///
/// For anything else the reason is returned, and nothing is written or
/// removed: the pack did not come from this directory.
///
/// # Errors
///
/// Returns an error for a directory that is not a work directory, that is
/// in use or that cannot be read, and if the report cannot be written.
pub(crate) fn finish_written(
    work: &Path,
    out: &Path,
    args: &RunArgs,
) -> Result<Option<Unfinished>, CliError> {
    let report = report_path(out);
    let work = match WorkDir::open(work)? {
        Opened::Work(work) => *work,
        Opened::Unstarted { lock, job, .. } => {
            let found = job.and_then(|job| Some((in_place(&job, out)?, job)));
            let Some((found, job)) = found else {
                return Ok(Some(Unfinished::NoState));
            };
            let work = WorkDir::finished(work, lock, *job, &found.job_file, &found.date);
            finish_in_place(&work, out, args, &found)?;
            return Ok(None);
        }
    };
    let found = in_place(&work.job, out)
        .filter(|found| found.date == work.state.date && found.job_file == work.state.job_file);
    if let Some(found) = found {
        finish_in_place(&work, out, args, &found)?;
        return Ok(None);
    }
    if present(&report) {
        return Ok(Some(Unfinished::Report));
    }
    let mut solved = Vec::with_capacity(work.job.flops().len());
    for flop in work.job.flops() {
        let Part::Valid(outcome) = work.part(*flop) else {
            return Ok(Some(Unfinished::Parts));
        };
        solved.push((*flop, outcome));
    }
    let pack = work.assemble()?;
    let limit = u64::try_from(pack.len()).unwrap_or(u64::MAX);
    if read_file(out, limit).ok().as_deref() != Some(pack.as_slice()) {
        return Ok(Some(Unfinished::OtherPack));
    }
    let text = report_text(&work, &solved)?;
    match work.write_output(&report, text.as_bytes(), false) {
        // A report appeared in this moment. It is not replaced.
        Err(CliError::Exists(_)) => return Ok(Some(Unfinished::Report)),
        written => written?,
    }
    let mut log = Log::new();
    log.line(&format!(
        "{}: {} is complete; wrote {}",
        work.job.name(),
        shown(out),
        shown(&report)
    ));
    clean_up(&work, args, &mut log)?;
    Ok(None)
}

/// Returns a path as the file system resolves it, also if it does not
/// exist yet: the part that exists with every link followed, and the rest
/// as it is written, with `.` taken out. A directory that a run creates is
/// a real directory, so the rest resolves as it is written.
///
/// # Errors
///
/// Returns an error for a path that goes up with `..` from a directory that
/// does not exist. Where such a path leads is known only when the directory
/// is there, and a link behind it can lead anywhere.
pub(crate) fn resolved(path: &Path) -> Result<PathBuf, CliError> {
    use std::path::Component;
    let written = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut place = PathBuf::new();
    let mut exists = true;
    for component in written.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if exists => {
                place.pop();
            }
            Component::ParentDir => {
                return Err(CliError::Work {
                    path: shown(path),
                    reason: String::from(
                        "the path goes up with `..` from a directory that does not exist; \
                         write the path without it",
                    ),
                });
            }
            Component::Normal(name) => {
                place.push(name);
                exists = exists && present(&place);
                if exists && let Ok(real) = fs::canonicalize(&place) {
                    place = real;
                }
            }
            other => place.push(other),
        }
    }
    Ok(place)
}

/// Refuses a work directory and a pack that get in the way of each other,
/// before anything is solved: a work directory at or below the path of the
/// pack or of its report, and a pack or a report inside the work directory.
/// The paths are compared as the file system resolves them.
fn check_places(work: &Path, out: &Path) -> Result<(), CliError> {
    let place = resolved(work)?;
    for (output, what) in [
        (out.to_owned(), "pack"),
        (report_path(out), "report of the pack"),
    ] {
        let output = resolved(&output)?;
        let reason = if place == output {
            format!(
                "the work directory has the path of the {what}; give another directory with \
                 --work"
            )
        } else if place.starts_with(&output) {
            format!(
                "the work directory is below the path of the {what}; give another directory \
                 with --work"
            )
        } else if output.starts_with(&place) {
            format!(
                "the path of the {what} is inside the work directory; give a path outside of \
                 it with --out"
            )
        } else {
            continue;
        };
        return Err(CliError::Work {
            path: shown(work),
            reason,
        });
    }
    Ok(())
}

/// Refuses to replace a pack or its report that exists, unless that was
/// asked for, and to start a run whose pack or report could not be written
/// at the end: neither path is a directory, and a file with the longest
/// name that the run can write next to the pack can be created.
pub(crate) fn check_output(out: &Path, overwrite: bool) -> Result<(), CliError> {
    let refused = |reason: &str| CliError::Work {
        path: shown(out),
        reason: String::from(reason),
    };
    let report = report_path(out);
    if out.is_dir() {
        return Err(refused("the path of the pack is a directory"));
    }
    if report.is_dir() {
        return Err(CliError::Work {
            path: shown(&report),
            reason: String::from("the path of the report of the pack is a directory"),
        });
    }
    // Any entry at a path counts, also a link that leads nowhere.
    if !overwrite && let Some(existing) = [out, &report].into_iter().find(|path| present(path)) {
        return Err(CliError::Exists(shown(existing)));
    }
    let parent = out.parent().filter(|parent| !parent.as_os_str().is_empty());
    if parent.is_some_and(|parent| !parent.is_dir()) {
        return Err(refused("the directory of the pack does not exist"));
    }
    // A file is created next to the pack and removed again. Without this a
    // directory that cannot be written, or a name that is too long, would
    // be found after the solve. The name is the longest one that a run
    // writes there: the temporary name of the report. It is a name of this
    // process, so the file is created as every file of that kind: a
    // leftover or a link of the name is removed, and nothing is followed.
    let probe = temporary_path(&report);
    let created = create_own(&probe).map(drop);
    let removed = fs::remove_file(&probe);
    created.and(removed).map_err(|source| CliError::Write {
        path: shown(&probe),
        source,
    })
}

/// Writes a pack and its report, if there is one, to their paths.
///
/// Without `overwrite`, a pack or a report that appeared since the start of
/// the run is not replaced, and nothing is written. With it, the pack is
/// written first. The report of the pack that was there is replaced or
/// removed only when the new pack is in place, so a pack that could not be
/// replaced keeps its report. A report of the replaced pack never stays
/// next to the new one: it is removed also if the new report cannot be
/// written.
pub(crate) fn write_outputs(
    work: Option<&WorkDir>,
    out: &Path,
    pack: &[u8],
    report: Option<&str>,
    overwrite: bool,
) -> Result<(), CliError> {
    let report_file = report_path(out);
    if !overwrite && let Some(existing) = [out, &report_file].into_iter().find(|path| present(path))
    {
        return Err(CliError::Exists(shown(existing)));
    }
    // With a work directory, each file goes through it, and the directory
    // is checked before each of the two.
    let write = |path: &Path, bytes: &[u8]| match work {
        Some(work) => work.write_output(path, bytes, overwrite),
        None => write_output(None, path, bytes, overwrite),
    };
    write(out, pack)?;
    let written = match report {
        Some(report) => write(&report_file, report.as_bytes()),
        None => Ok(()),
    };
    if overwrite && (report.is_none() || written.is_err()) {
        match fs::remove_file(&report_file) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                // The error of the report that could not be written comes
                // first.
                written?;
                return Err(CliError::Write {
                    path: shown(&report_file),
                    source,
                });
            }
        }
    }
    written?;
    // The temporary names of this process next to the pack are not used
    // when the files come from the work directory. A file of such a name is
    // what an earlier process with the same number left behind.
    for leftover in [temporary_path(out), temporary_path(&report_file)] {
        let _ = fs::remove_file(leftover);
    }
    Ok(())
}

/// Solves the flops that have no part, and writes the pack when every flop
/// has one.
fn run(work: &WorkDir, out: &Path, args: &RunArgs) -> Result<GenerateOutput, CliError> {
    let job = &work.job;
    let flops = job.flops();
    let target = job.solve_options().target();
    let threads = threads(args.threads);
    let mut log = Log::new();

    let mut outcomes = parts(work, &mut log)?;
    let found = outcomes.iter().flatten().count();
    log.line(&format!(
        "{}: {}, {found} found in the work directory, {} to solve with {}",
        job.name(),
        plural(flops.len(), "flop"),
        flops.len() - found,
        plural(threads, "thread")
    ));
    if args.strict {
        for (flop, outcome) in flops.iter().zip(&outcomes) {
            if let Some(outcome) = outcome {
                check_strict(work, *flop, outcome)?;
            }
        }
    }
    let solved_now = solve_missing(work, args, threads, &mut outcomes, &mut log)?;

    let solved: Vec<([Card; 3], Outcome)> = flops
        .iter()
        .zip(&outcomes)
        .filter_map(|(flop, outcome)| outcome.map(|outcome| (*flop, outcome)))
        .collect();
    let missed: Vec<String> = solved
        .iter()
        .filter(|(_, outcome)| !outcome.converged)
        .map(|(flop, _)| flop_name(*flop))
        .collect();
    let mut summary = format!("{} of {} solved", solved.len(), plural(flops.len(), "flop"));
    if !missed.is_empty() {
        summary = format!(
            "{summary}; {} missed the target of {}: {}",
            missed.len(),
            percent(target),
            missed.join(", ")
        );
    }
    log.line(&summary);

    let complete = solved.len() == flops.len();
    let mut written = None;
    let mut removed = false;
    if complete {
        let bytes = write_pack(work, out, args, &solved, &mut log)?;
        written = Some(bytes);
        removed = clean_up(work, args, &mut log)?;
    } else {
        log.line(&format!(
            "the job is not complete; go on with `{}`",
            resume_command(work.path(), out)
        ));
    }
    let done = Done {
        threads,
        solved_now,
        written,
        removed,
    };
    Ok(output(work, out, &solved, &done))
}

/// What a run did, for its result.
struct Done {
    threads: usize,
    /// The number of flops that this run solved.
    solved_now: usize,
    /// The number of bytes of the pack, if the job is complete.
    written: Option<u64>,
    /// Whether the work directory was removed.
    removed: bool,
}

/// Returns the result of a run.
fn output(
    work: &WorkDir,
    out: &Path,
    solved: &[([Card; 3], Outcome)],
    done: &Done,
) -> GenerateOutput {
    let job = &work.job;
    let target = job.solve_options().target();
    let missed: Vec<String> = solved
        .iter()
        .filter(|(_, outcome)| !outcome.converged)
        .map(|(flop, _)| flop_name(*flop))
        .collect();
    let shares = (!solved.is_empty()).then(|| Shares {
        target,
        worst: solved
            .iter()
            .map(|(_, done)| done.share)
            .fold(0.0, f64::max),
        mean: solved.iter().map(|(_, done)| done.share).sum::<f64>() / count(solved.len()),
    });
    GenerateOutput {
        schema: SCHEMA,
        kind: "generate",
        job: job.name().to_owned(),
        complete: done.written.is_some(),
        work: (!done.removed).then(|| shown(work.path())),
        pack: done.written.map(|_| shown(out)),
        report: done.written.map(|_| shown(&report_path(out))),
        pack_bytes: done.written,
        threads: done.threads,
        flops: FlopCounts {
            count: job.flops().len(),
            solved: solved.len(),
            solved_in_this_run: done.solved_now,
            missed_target: missed.len(),
            missed,
        },
        exploitability_share: shares,
    }
}

/// The complete output of a job that is in place: see [`in_place`].
struct InPlace {
    /// The number of bytes of the pack.
    bytes: u64,
    /// The date and the name of the job file that the pack states.
    date: String,
    job_file: String,
    /// What the flops reached, in the order of the job, as the report
    /// says.
    solved: Vec<([Card; 3], Outcome)>,
}

/// Looks at the pack and the report at a path, and returns what they hold
/// if they are the complete output of a job: the pack is valid, it states
/// the job, this version of the solver and all flops with all blocks, and
/// the report next to it agrees with it. A run that was killed after it
/// wrote both left them so.
///
/// The pack is read once and nothing is solved. Anything that does not fit
/// gives `None`, and the files are then treated as any pack at the path.
fn in_place(job: &Job, out: &Path) -> Option<InPlace> {
    let regular = |path: &Path| {
        fs::symlink_metadata(path)
            .ok()
            .filter(fs::Metadata::is_file)
    };
    let flops = job.flops();
    let limit = part_limit(job).saturating_mul(u64::try_from(flops.len()).ok()?);
    if regular(out)?.len() > limit {
        return None;
    }
    regular(&report_path(out))?;
    let bytes = fs::read(out).ok()?;
    let pack = Pack::parse(&bytes).ok()?;
    let info = pack.manifest().info();
    let same_job = info.settings() == &job.to_value()
        && info.solver_version() == solver_version()
        && info.license() == job.license()
        && info.generated_by() == job.generated_by();
    let complete = pack.entries().len() == flops.len() * blocks_per_flop(job)
        && crate::packs::unreadable(pack.entries()).is_none();
    if !same_job || !complete {
        return None;
    }
    let mut shares = Vec::with_capacity(flops.len());
    for flop in flops {
        shares.push((*flop, info.exploitability(flop.map(Card::id))?));
    }
    let report = read_report(out).ok()??;
    if !report_problems(&report, job, info, &shares).is_empty() {
        return None;
    }
    let mut solved = Vec::with_capacity(flops.len());
    for (flop, share) in shares {
        let name = flop_name(flop);
        let reported = report.flops.iter().find(|reported| reported.flop == name)?;
        solved.push((
            flop,
            Outcome {
                iterations: reported.iterations,
                share,
                converged: reported.converged,
            },
        ));
    }
    Some(InPlace {
        bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        date: info.generated().to_owned(),
        job_file: info.job().to_owned(),
        solved,
    })
}

/// Finishes a job whose pack and report are in place: nothing is solved or
/// written, and the work directory is removed unless it is to be kept.
fn finish_in_place(
    work: &WorkDir,
    out: &Path,
    args: &RunArgs,
    found: &InPlace,
) -> Result<GenerateOutput, CliError> {
    let mut log = Log::new();
    log.line(&format!(
        "{}: {} and its report are complete; nothing is solved or written",
        work.job.name(),
        shown(out)
    ));
    if args.strict
        && let Some((flop, outcome)) = found.solved.iter().find(|(_, outcome)| !outcome.converged)
    {
        // The pack is written already, so the message of a strict run
        // that writes none does not fit.
        return Err(CliError::Work {
            path: shown(out),
            reason: format!(
                "the pack is complete, and its flop {} reached {} of the pot, above the target \
                 of {}; with --strict the work directory {} is kept",
                flop_name(*flop),
                percent(outcome.share),
                percent(work.job.solve_options().target()),
                shown(work.path())
            ),
        });
    }
    let removed = clean_up(work, args, &mut log)?;
    let done = Done {
        threads: threads(args.threads),
        solved_now: 0,
        written: Some(found.bytes),
        removed,
    };
    Ok(output(work, out, &found.solved, &done))
}

/// Removes the work directory of a job whose pack is in place, unless it
/// is to be kept. Returns whether the directory was removed. A directory
/// that cannot be removed is a warning that names what is in the way: the
/// run has done its work.
///
/// # Errors
///
/// Returns an error if the directory is not the one of this run any more.
fn clean_up(work: &WorkDir, args: &RunArgs, log: &mut Log) -> Result<bool, CliError> {
    if args.keep_work {
        return Ok(false);
    }
    let left = work.remove()?;
    if let Some(reason) = &left {
        log.line(&format!(
            "warning: {}: the work directory is left behind: {reason}",
            shown(work.path())
        ));
    }
    Ok(left.is_none())
}

/// Writes the pack and the report of a job whose flops are all solved.
/// Returns the number of bytes of the pack.
fn write_pack(
    work: &WorkDir,
    out: &Path,
    args: &RunArgs,
    solved: &[([Card; 3], Outcome)],
    log: &mut Log,
) -> Result<u64, CliError> {
    let pack = work.assemble()?;
    let report_text = report_text(work, solved)?;
    // The pack and the report are written inside the work directory first.
    write_outputs(Some(work), out, &pack, Some(&report_text), args.overwrite)?;
    log.line(&format!(
        "wrote {} with {} bytes and {}",
        shown(out),
        pack.len(),
        shown(&report_path(out))
    ));
    Ok(u64::try_from(pack.len()).unwrap_or(u64::MAX))
}

/// Returns what the work directory holds for every flop of the job, in the
/// order of the job. A part that cannot be used is reported and counts as
/// missing.
///
/// # Errors
///
/// Returns an error for a directory with the name of a part. The part of
/// the flop could not be written, so nothing is solved.
fn parts(work: &WorkDir, log: &mut Log) -> Result<Vec<Option<Outcome>>, CliError> {
    let mut outcomes = Vec::with_capacity(work.job.flops().len());
    for flop in work.job.flops() {
        outcomes.push(match work.part(*flop) {
            Part::Valid(outcome) => Some(outcome),
            Part::Missing => None,
            Part::Blocked => {
                return Err(CliError::Work {
                    path: shown(&work.part_path(*flop)),
                    reason: format!(
                        "a directory has the name of the part of the flop {}, so the part \
                         cannot be written; remove the directory",
                        flop_name(*flop)
                    ),
                });
            }
            Part::Damaged(reason) => {
                log.line(&format!(
                    "{}: the part in the work directory cannot be used ({reason}); the flop is \
                     solved again",
                    flop_name(*flop)
                ));
                None
            }
        });
    }
    Ok(outcomes)
}

/// Fails if a flop missed the target of the job. Only a strict run asks.
fn check_strict(work: &WorkDir, flop: [Card; 3], outcome: &Outcome) -> Result<(), CliError> {
    if outcome.converged {
        return Ok(());
    }
    Err(CliError::Strict {
        flop: flop_name(flop),
        reached: percent(outcome.share),
        target: percent(work.job.solve_options().target()),
        work: shown(work.path()),
    })
}

/// Solves the flops without an outcome in the order of the job, saves each
/// as a part and writes a line of progress. Stops after `--max-flops`
/// flops. Returns the number of flops that were solved.
fn solve_missing(
    work: &WorkDir,
    args: &RunArgs,
    threads: usize,
    outcomes: &mut [Option<Outcome>],
    log: &mut Log,
) -> Result<usize, CliError> {
    let job = &work.job;
    let target = job.solve_options().target();
    let found = outcomes.iter().flatten().count();
    let to_solve = outcomes.len() - found;
    let limit = args.max_flops.map_or(usize::MAX, |limit| {
        usize::try_from(limit).unwrap_or(usize::MAX)
    });
    let started = Instant::now();
    let mut solved_now = 0_usize;
    for (index, flop) in job.flops().iter().enumerate() {
        if outcomes[index].is_some() {
            continue;
        }
        if solved_now == limit {
            break;
        }
        let start = Instant::now();
        let (blocks, outcome) = solve_flop(job, *flop, threads)?;
        work.save_part(*flop, blocks, outcome)?;
        outcomes[index] = Some(outcome);
        solved_now += 1;

        let worst = outcomes
            .iter()
            .flatten()
            .map(|done| done.share)
            .fold(0.0, f64::max);
        // The rest is assumed to take the mean time of the flops of this
        // run.
        let per_flop = started.elapsed().as_secs_f64() / count(solved_now);
        let rest = Duration::try_from_secs_f64(per_flop * count(to_solve - solved_now));
        let missed = if outcome.converged {
            String::new()
        } else {
            format!(", above the target of {}", percent(target))
        };
        log.line(&format!(
            "[{}/{}] {}: {} of the pot after {} in {}{missed}; worst so far {}; about {} left",
            found + solved_now,
            outcomes.len(),
            flop_name(*flop),
            percent(outcome.share),
            plural(
                usize::try_from(outcome.iterations).unwrap_or(usize::MAX),
                "iteration"
            ),
            duration(start.elapsed()),
            percent(worst),
            duration(rest.unwrap_or(Duration::MAX)),
        ));
        if args.strict {
            check_strict(work, *flop, &outcome)?;
        }
    }
    Ok(solved_now)
}

/// Returns the number of threads of a run: the number that was given, or
/// the number of cores of the machine.
pub(crate) fn threads(given: Option<u32>) -> usize {
    match given {
        Some(threads) => usize::try_from(threads).unwrap_or(usize::MAX),
        None => std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
    }
}

/// Returns the path of the report of a pack.
pub(crate) fn report_path(pack: &Path) -> PathBuf {
    let mut name = pack.as_os_str().to_owned();
    name.push(REPORT_SUFFIX);
    PathBuf::from(name)
}

/// Writes the report of a pack as indented JSON. It holds no times, so a
/// job that was stopped and resumed gives the same report.
fn report_text(work: &WorkDir, solved: &[([Card; 3], Outcome)]) -> Result<String, CliError> {
    let flops = solved
        .iter()
        .map(|(flop, outcome)| FlopReport {
            flop: flop_name(*flop),
            iterations: outcome.iterations,
            exploitability_share: outcome.share,
            converged: outcome.converged,
        })
        .collect();
    Report::new(&work.job, &work.state.date, solver_version(), flops).text()
}

impl Report {
    /// Returns the report of a pack of a job from what its flops reached,
    /// in the order of the job.
    pub(crate) fn new(job: &Job, date: &str, version: &str, flops: Vec<FlopReport>) -> Report {
        let options = job.solve_options();
        Report {
            schema: SCHEMA,
            kind: String::from("report"),
            job: job.name().to_owned(),
            generated: date.to_owned(),
            solver_version: version.to_owned(),
            target: options.target(),
            max_iterations: options.max_iterations(),
            flops,
        }
    }

    /// Writes the report as indented JSON with a line break at the end.
    pub(crate) fn text(&self) -> Result<String, CliError> {
        let mut text = serde_json::to_string_pretty(self)
            .map_err(|error| CliError::Store(error.to_string()))?;
        text.push('\n');
        Ok(text)
    }
}

/// Solves one flop and returns its blocks and what the solve reached.
fn solve_flop(job: &Job, flop: [Card; 3], threads: usize) -> Result<(Blocks, Outcome), CliError> {
    let solved = solve(job, flop, threads)?;
    let blocks = solved.blocks().map_err(|error| flop_error(flop, &error))?;
    let outcome = Outcome {
        iterations: solved.iterations(),
        share: solved.exploitability_share(),
        converged: solved.converged(),
    };
    Ok((blocks, outcome))
}

/// Solves one flop as a job says and returns the strategy of every decision
/// of the flop and what the solve reached.
///
/// The same job and flop give the same numbers on every machine and with
/// every number of threads.
pub(crate) fn solve(job: &Job, flop: [Card; 3], threads: usize) -> Result<SolvedFlop, CliError> {
    job.solve_flop(flop, threads)
        .map_err(|error| flop_error(flop, &error))
}

/// Returns the error of a flop that cannot be solved or stored.
fn flop_error(flop: [Card; 3], error: &FlopError) -> CliError {
    match error {
        FlopError::Solver(error) => CliError::Subgame(error.clone()),
        other => CliError::Flop {
            flop: flop_name(flop),
            reason: other.to_string(),
        },
    }
}

/// Writes lines of progress to standard error.
struct Log {
    stderr: io::Stderr,
}

impl Log {
    fn new() -> Log {
        Log {
            stderr: io::stderr(),
        }
    }

    /// Writes one line. If standard error is closed, the run goes on
    /// without progress lines.
    fn line(&mut self, text: &str) {
        let _ = writeln!(self.stderr.lock(), "{text}");
    }
}

/// Returns a count as a floating-point number. Counts of this command are
/// far below the 2^32 from which the conversion would be capped.
fn count(number: usize) -> f64 {
    f64::from(u32::try_from(number).unwrap_or(u32::MAX))
}

/// Returns a count with its noun, such as `1 flop` or `3 flops`.
fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Writes a share as a percentage with three decimals, such as
/// `0.284 percent`.
fn percent(share: f64) -> String {
    format!("{:.3} percent", share * 100.0)
}

/// Writes a time span in seconds, minutes or hours.
fn duration(span: Duration) -> String {
    let seconds = span.as_secs_f64();
    if seconds < 120.0 {
        format!("{seconds:.1} s")
    } else if seconds < 7_200.0 {
        format!("{:.0} min", seconds / 60.0)
    } else {
        format!("{:.1} h", seconds / 3_600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_for_people() {
        assert_eq!(percent(0.002_84), "0.284 percent");
        assert_eq!(percent(0.0), "0.000 percent");
        assert_eq!(plural(1, "flop"), "1 flop");
        assert_eq!(plural(0, "flop"), "0 flops");
        assert_eq!(plural(1_755, "flop"), "1755 flops");
        assert_eq!(duration(Duration::from_millis(1_240)), "1.2 s");
        assert_eq!(duration(Duration::from_secs(119)), "119.0 s");
        assert_eq!(duration(Duration::from_secs(600)), "10 min");
        assert_eq!(duration(Duration::from_secs(7_200)), "2.0 h");
        assert_eq!(duration(Duration::from_hours(25)), "25.0 h");
    }

    #[test]
    fn the_report_is_named_after_the_pack() {
        assert_eq!(
            report_path(Path::new("packs/button.pack")),
            PathBuf::from("packs/button.pack.report.json")
        );
    }
}
