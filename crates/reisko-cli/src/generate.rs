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
use reisko_store::Key;
use serde::{Deserialize, Serialize};

use crate::SCHEMA;
use crate::cli::{GenerateArgs, ResumeArgs, RunArgs};
use crate::date;
use crate::error::CliError;
use crate::input;
use crate::work::{
    Outcome, Part, SOLVER_VERSION, WorkDir, create_own, flop_name, shown, temporary_path,
    write_output,
};

/// The end of the name of a work directory, after the name of its pack.
const WORK_SUFFIX: &str = ".work";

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
    // A work directory at the path of the pack or of its report would be
    // found when the pack is written, after the solve.
    for (output, what) in [
        (&args.out, "pack"),
        (&report_path(&args.out), "report of the pack"),
    ] {
        if same_path(&work, output) {
            return Err(CliError::Work {
                path: shown(&work),
                reason: format!(
                    "the work directory has the path of the {what}; give another directory with \
                     --work"
                ),
            });
        }
    }
    check_output(&args.out, args.run.overwrite)?;
    let date = args.date.clone().unwrap_or_else(date::today);
    // The name of the job file is checked with its own message first.
    let job_file = input::file_name(&args.job);
    crate::work::check_job_file(&job_file).map_err(|reason| CliError::Work {
        path: job_file.escape_debug().to_string(),
        reason: format!("{reason}; rename the job file"),
    })?;
    crate::work::check_statement(&job, &args.job, &date)?;
    let work = WorkDir::create(&work, job, &input::file_name(&args.job), &date)?;
    run(&work, &args.out, &args.run)
}

/// Goes on with a job from its work directory.
pub(crate) fn resume(args: &ResumeArgs) -> Result<GenerateOutput, CliError> {
    let work = WorkDir::open(&args.work)?;
    let out = match &args.out {
        Some(out) => out.clone(),
        // The work directory of `x.pack` is `x.pack.work` unless another
        // one was given. The name is the last part of the path, also if a
        // separator follows it, as the completion of a shell writes it.
        None => args
            .work
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(WORK_SUFFIX))
            .filter(|pack| !pack.is_empty())
            .map(|pack| args.work.with_file_name(pack))
            .ok_or_else(|| CliError::Work {
                path: shown(&args.work),
                reason: format!(
                    "the name does not end with {WORK_SUFFIX}; give the path of the pack with \
                     --out"
                ),
            })?,
    };
    check_output(&out, args.run.overwrite)?;
    run(&work, &out, &args.run)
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
    if !overwrite && let Some(existing) = [out, &report].into_iter().find(|path| path.exists()) {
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

/// Returns `true` if two paths name the same place. The paths are compared
/// as they are written, from the current directory, and as the file system
/// resolves them if both exist.
fn same_path(first: &Path, second: &Path) -> bool {
    let written = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    if written(first) == written(second) {
        return true;
    }
    match (fs::canonicalize(first), fs::canonicalize(second)) {
        (Ok(first), Ok(second)) => first == second,
        _ => false,
    }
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
    work: Option<&Path>,
    out: &Path,
    pack: &[u8],
    report: Option<&str>,
    overwrite: bool,
) -> Result<(), CliError> {
    let report_file = report_path(out);
    if !overwrite && let Some(existing) = [out, &report_file].into_iter().find(|path| path.exists())
    {
        return Err(CliError::Exists(shown(existing)));
    }
    write_output(work, out, pack, overwrite)?;
    let written = match report {
        Some(report) => write_output(work, &report_file, report.as_bytes(), overwrite),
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

    let mut outcomes = parts(work, &mut log);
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
    let mut kept = Some(shown(work.path()));
    if complete {
        let (bytes, removed) = finish(work, out, args, &solved, &mut log)?;
        written = Some((bytes, report_path(out)));
        if removed {
            kept = None;
        }
    } else {
        log.line(&format!(
            "the job is not complete; go on with `reisko resume {}`",
            shown(work.path())
        ));
    }

    let shares = (!solved.is_empty()).then(|| Shares {
        target,
        worst: solved
            .iter()
            .map(|(_, done)| done.share)
            .fold(0.0, f64::max),
        mean: solved.iter().map(|(_, done)| done.share).sum::<f64>() / count(solved.len()),
    });
    Ok(GenerateOutput {
        schema: SCHEMA,
        kind: "generate",
        job: job.name().to_owned(),
        complete,
        work: kept,
        pack: written.as_ref().map(|_| shown(out)),
        report: written.as_ref().map(|(_, report)| shown(report)),
        pack_bytes: written.as_ref().map(|(bytes, _)| *bytes),
        threads,
        flops: FlopCounts {
            count: flops.len(),
            solved: solved.len(),
            solved_in_this_run: solved_now,
            missed_target: missed.len(),
            missed,
        },
        exploitability_share: shares,
    })
}

/// Writes the pack and the report of a job whose flops are all solved, and
/// removes the work directory unless it is to be kept. Returns the number
/// of bytes of the pack, and whether the work directory was removed.
fn finish(
    work: &WorkDir,
    out: &Path,
    args: &RunArgs,
    solved: &[([Card; 3], Outcome)],
    log: &mut Log,
) -> Result<(u64, bool), CliError> {
    let pack = work.assemble()?;
    let report_text = report_text(work, solved)?;
    write_outputs(
        Some(work.path()),
        out,
        &pack,
        Some(&report_text),
        args.overwrite,
    )?;
    log.line(&format!(
        "wrote {} with {} bytes and {}",
        shown(out),
        pack.len(),
        shown(&report_path(out))
    ));
    let bytes = u64::try_from(pack.len()).unwrap_or(u64::MAX);
    if args.keep_work {
        return Ok((bytes, false));
    }
    // The pack is in place, so the run has done its work. A work directory
    // that cannot be removed is said and named.
    let removed = work.remove();
    if let Err(reason) = &removed {
        log.line(&format!(
            "warning: {}: the work directory is left behind: {reason}",
            shown(work.path())
        ));
    }
    Ok((bytes, removed.is_ok()))
}

/// Returns what the work directory holds for every flop of the job, in the
/// order of the job. A part that cannot be used is reported and counts as
/// missing.
fn parts(work: &WorkDir, log: &mut Log) -> Vec<Option<Outcome>> {
    let mut outcomes = Vec::with_capacity(work.job.flops().len());
    for flop in work.job.flops() {
        outcomes.push(match work.part(*flop) {
            Part::Valid(outcome) => Some(outcome),
            Part::Missing => None,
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
    outcomes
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
    Report::new(&work.job, &work.state.date, SOLVER_VERSION, flops).text()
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
