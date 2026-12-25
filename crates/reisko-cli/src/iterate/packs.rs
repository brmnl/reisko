//! The packs of a round: which pack is in place, which work directory is
//! that of its job, and how a line is finished after a run that stopped.
//!
//! Nothing here trusts a path. A pack is used only if it is the complete
//! pack of the job of its line, and a work directory only if it holds that
//! job. Anything else at such a path stops the run with a message that
//! names it, and is neither used nor removed.
//!
//! A pack that is in place is never solved again and never replaced. The
//! work directory next to it is finished only if it is what a killed run
//! of the pack left: see [`finish`].

use std::fs;
use std::path::{Path, PathBuf};

use reisko_cards::Card;
use reisko_cli::{FlopLine, Iteration, Job, MAX_JOB_BYTES};
use reisko_store::Pack;
use serde_json::Value;

use super::dir::IterationDir;
use super::{RoundFile, job_of, line_name, log, solvable_job};
use crate::cli::{GenerateArgs, IterateArgs, OutputArgs, ResumeArgs, RunArgs};
use crate::error::CliError;
use crate::generate::{self, Unfinished, report_path};
use crate::work::{
    FOREIGN, LOCK_FILE, WORK_SUFFIX, blocks_per_flop, part_limit, present, read_file,
    remove_bare_work, shown, solver_version, temporary_of,
};

/// The files of a work directory of `generate` that say which job it has.
const STATE_FILE: &str = "state.json";
const JOB_FILE: &str = "job.json";

/// Returns a job as its pack states it, without the one setting that does
/// not change a block: the memory limit of a flop. An iteration may be
/// given another memory limit between two runs.
fn job_identity(job: &Value) -> Value {
    let mut job = job.clone();
    if let Some(solve) = job.get_mut("solve").and_then(Value::as_object_mut) {
        solve.remove("memory_limit");
    }
    job
}

/// Returns `Ok(true)` if a file is the complete pack of a job, `Ok(false)`
/// if nothing has its path, and the reason if something else is there.
///
/// The pack is read in full and checked like every pack: its structure,
/// the checksums of its blocks and the content hashes. It must state the
/// job, this version of the solver and every flop with all of its blocks.
/// A pack that `reisko merge` put together from parts passes like one that
/// this command generated. The date of the pack and the memory limit of
/// its job are not compared.
pub(super) fn pack_in_place(job: &Job, path: &Path) -> Result<bool, String> {
    if !present(path) {
        return Ok(false);
    }
    let flops = job.flops();
    let count = u64::try_from(flops.len()).unwrap_or(u64::MAX);
    let regular = fs::symlink_metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)
        .ok_or("it is not a regular file")?;
    if regular.len() > part_limit(job).saturating_mul(count) {
        return Err(String::from("it is larger than the pack of the job can be"));
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let pack = Pack::parse(&bytes).map_err(|error| error.to_string())?;
    let info = pack.manifest().info();
    if job_identity(info.settings()) != job_identity(&job.to_value()) {
        return Err(String::from("it is the pack of another job"));
    }
    if info.solver_version() != solver_version() {
        return Err(String::from("it comes from another version of the solver"));
    }
    let complete = pack.entries().len() == flops.len() * blocks_per_flop(job)
        && crate::packs::unreadable(pack.entries()).is_none()
        && flops
            .iter()
            .all(|flop| info.exploitability(flop.map(Card::id)).is_some());
    if complete {
        Ok(true)
    } else {
        Err(String::from("it does not hold every flop of the job"))
    }
}

/// What is at the path of the work directory of a pack.
#[derive(Debug, PartialEq, Eq)]
enum Work {
    /// Nothing.
    Absent,
    /// A directory with nothing, or with nothing but a lock file: what a
    /// run leaves that was stopped at the very start or at the very end of
    /// its work.
    Bare,
    /// A directory without a state: a run stopped before its first flop,
    /// or while it removed the directory. It holds the job of the line or
    /// no job.
    Unstarted,
    /// The work directory of the job, with its state.
    Started,
}

/// The reason for a directory that is not a work directory of a pack.
const NOT_A_WORK_DIRECTORY: &str = "the directory is not the work directory of a pack";

/// The paths of the pack of a line and what belongs to it.
struct Places<'a> {
    round: u32,
    line: &'a FlopLine,
    pack: PathBuf,
    work: PathBuf,
}

impl Places<'_> {
    /// Returns the error for something at a path of the line that the
    /// command did not put there.
    fn foreign(&self, path: &Path, reason: &str) -> CliError {
        CliError::Work {
            path: shown(path),
            reason: format!(
                "{reason}; it does not belong to the line {} in round {}, and the command \
                 neither uses nor removes it; move it away",
                self.line.text(),
                self.round
            ),
        }
    }

    /// Returns the error for a work directory of the job of the line that
    /// is next to a pack that did not come from it. Nothing is solved, and
    /// both stay as they are.
    fn unfinished(&self, reason: Unfinished) -> CliError {
        let found = match reason {
            Unfinished::Parts => {
                "the pack has no report, and the directory does not hold every flop of the job"
            }
            Unfinished::OtherPack => {
                "the pack has no report, and it is not the pack that the flops in the directory \
                 give"
            }
            Unfinished::Report => {
                "the pack and its report are not what the directory wrote, because the date, the \
                 name of the job file or the report is another one"
            }
            Unfinished::NoState => {
                "the directory holds no state, and the pack and its report are not what a job in \
                 it wrote"
            }
        };
        let away = if present(&report_path(&self.pack)) {
            "the pack and its report"
        } else {
            "the pack"
        };
        CliError::Work {
            path: shown(&self.work),
            reason: format!(
                "the pack {} of the line {} in round {} is complete, and it is not the output of \
                 this work directory: {found}; the command solves nothing here and neither uses \
                 nor removes the directory; remove the directory to go on with the pack, or move \
                 {away} away to solve the flops from the directory",
                shown(&self.pack),
                self.line.text(),
                self.round
            ),
        }
    }

    /// Returns `true` if the file `job.json` of the work directory holds
    /// the job of the line: the comparison that a pack in place gets.
    fn holds(&self, job: &Job) -> bool {
        let limit = u64::try_from(MAX_JOB_BYTES).unwrap_or(u64::MAX);
        read_file(&self.work.join(JOB_FILE), limit)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| Job::parse(&text).ok())
            .is_some_and(|held| job_identity(&held.to_value()) == job_identity(&job.to_value()))
    }

    /// Looks at the path of the work directory. A directory with a job is
    /// taken only if it holds the job of the line, with a state or
    /// without one.
    fn work(&self, job: &Job) -> Result<Work, CliError> {
        if !present(&self.work) {
            return Ok(Work::Absent);
        }
        let is_directory = fs::symlink_metadata(&self.work).is_ok_and(|found| found.is_dir());
        if !is_directory {
            return Err(self.foreign(&self.work, "the path is not a directory"));
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.work).map_err(|source| CliError::Read {
            path: shown(&self.work),
            source,
        })? {
            let entry = entry.map_err(|source| CliError::Read {
                path: shown(&self.work),
                source,
            })?;
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
        if names.iter().all(|name| name == LOCK_FILE) {
            return Ok(Work::Bare);
        }
        let other = || {
            self.foreign(
                &self.work,
                "the directory is the work directory of another job",
            )
        };
        if names.iter().any(|name| name == STATE_FILE) {
            if !self.holds(job) {
                return Err(other());
            }
            return Ok(Work::Started);
        }
        let started = |name: &String| {
            name == LOCK_FILE
                || name == JOB_FILE
                || [JOB_FILE, STATE_FILE].contains(&temporary_of(name).unwrap_or(""))
        };
        if !names.iter().all(started) {
            return Err(self.foreign(&self.work, NOT_A_WORK_DIRECTORY));
        }
        // Without a state the directory holds no solved flop. A job in it
        // must still be the job of the line: a directory of another job is
        // not started over.
        if names.iter().any(|name| name == JOB_FILE) && !self.holds(job) {
            return Err(other());
        }
        Ok(Work::Unstarted)
    }

    /// Checks the pack against the job of the line.
    fn in_place(&self, job: &Job) -> Result<bool, CliError> {
        pack_in_place(job, &self.pack).map_err(|reason| self.foreign(&self.pack, &reason))
    }
}

/// How a run goes for one pack. A pack or a report that exists is never
/// replaced.
fn run_args(args: &IterateArgs, budget: Option<u64>) -> RunArgs {
    RunArgs {
        threads: args.threads,
        max_flops: budget,
        strict: false,
        overwrite: false,
        keep_work: false,
        output: OutputArgs { pretty: false },
    }
}

/// Finishes a line whose pack is in place. No flop is solved here, and the
/// pack is not written: it was checked against the job and is taken as it
/// is, wherever it came from.
///
/// What is next to the pack is finished only if it is what a run of this
/// pack left that was killed at its end:
///
/// - An empty directory, or one with nothing but its lock file with the
///   mark, is removed.
/// - Next to a pack without a report, a work directory of the job whose
///   parts give the bytes of the pack gets the report written and is
///   removed.
/// - Next to a pack with its report, a work directory of the job that
///   wrote the two is removed, with its state or without it.
///
/// Any other work directory of the job stops the run and stays, with the
/// pack: a directory with some of the flops next to a pack that was put
/// together elsewhere, or one of another date. The message says how to go
/// on.
fn finish(places: &Places<'_>, work: &Work, args: &IterateArgs) -> Result<(), CliError> {
    match work {
        Work::Absent => Ok(()),
        Work::Bare => {
            if remove_bare_work(&places.work)? {
                Ok(())
            } else {
                Err(places.foreign(&places.work, NOT_A_WORK_DIRECTORY))
            }
        }
        Work::Unstarted | Work::Started => {
            let run = run_args(args, None);
            match generate::finish_written(&places.work, &places.pack, &run)? {
                None => Ok(()),
                Some(reason) => Err(places.unfinished(reason)),
            }
        }
    }
}

/// Returns whether a generation left the pack of a line, from what it says
/// itself and from what is at the path. A generation that is not complete
/// wrote no pack. One that says that it is complete is not taken at its
/// word: what it wrote is checked like a pack that was found, and must be
/// the complete pack of the job of the line.
fn written(places: &Places<'_>, job: &Job, complete: bool) -> Result<bool, CliError> {
    if !complete {
        return Ok(false);
    }
    if places.in_place(job)? {
        Ok(true)
    } else {
        Err(places.foreign(&places.pack, "the pack was not written"))
    }
}

/// Makes sure that every line that a round plans to solve has its pack. A
/// pack that is in place is taken and its line is finished: see
/// [`finish`]. Any other pack is generated, or its generation is resumed,
/// and then checked against its job. Returns `false` if the limit of the
/// flops of this run stopped the generation, or if the run only writes the
/// jobs and a pack is missing.
pub(super) fn ensure_packs(
    dir: &IterationDir,
    iteration: &Iteration,
    prior: &RoundFile,
    args: &IterateArgs,
    budget: &mut Option<u64>,
) -> Result<bool, CliError> {
    let round = prior.round.number;
    let mut missing = false;
    for (line, plan) in iteration.lines().iter().zip(&prior.plans) {
        let Some(plan) = plan else {
            continue;
        };
        let job = solvable_job(iteration, round, line, plan)?;
        let pack = dir.file(&line_name(round, line, "pack"));
        let mut work = pack.clone().into_os_string();
        work.push(WORK_SUFFIX);
        let places = Places {
            round,
            line,
            work: PathBuf::from(work),
            pack,
        };
        let found = places.work(&job)?;
        dir.check()?;
        if places.in_place(&job)? {
            finish(&places, &found, args)?;
            continue;
        }
        let report = report_path(&places.pack);
        if present(&report) {
            return Err(places.foreign(&report, "the path of the report of a pack is taken"));
        }
        if *budget == Some(0) {
            return Ok(false);
        }
        // The job file is written again if it is not the job of the plan.
        let job_name = line_name(round, line, "json");
        let text = job.to_json();
        let limit = u64::try_from(MAX_JOB_BYTES).unwrap_or(u64::MAX);
        if dir.read(&job_name, limit).ok().flatten().as_deref() != Some(text.as_bytes()) {
            dir.write(&job_name, text.as_bytes())?;
        }
        if args.jobs_only {
            log(&format!(
                "round {round}: the line {} needs the pack {} of the job {}",
                line.text(),
                shown(&places.pack),
                shown(&dir.file(&job_name))
            ));
            missing = true;
            continue;
        }
        log(&format!(
            "round {round}: solving the flops of the line {}",
            line.text()
        ));
        let run = run_args(args, *budget);
        let output = if found == Work::Started {
            generate::resume(&ResumeArgs {
                work: places.work.clone(),
                out: Some(places.pack.clone()),
                run,
            })
        } else {
            generate::generate(&GenerateArgs {
                job: dir.file(&job_name),
                out: places.pack.clone(),
                work: Some(places.work.clone()),
                date: Some(dir.state.date.clone()),
                run,
            })
        };
        // A directory that `generate` does not take is named as this
        // command names it, without the options of that command.
        let output = output.map_err(|error| match error {
            CliError::Work { reason, .. } if reason == FOREIGN => {
                places.foreign(&places.work, NOT_A_WORK_DIRECTORY)
            }
            other => other,
        })?;
        if let Some(left) = budget.as_mut() {
            let solved = u64::try_from(output.solved_in_this_run()).unwrap_or(u64::MAX);
            *left = left.saturating_sub(solved);
        }
        if !written(&places, &job, output.is_complete())? {
            return Ok(false);
        }
    }
    Ok(!missing)
}

/// Checks that every pack whose values a round used is in place: the pack
/// of every line that the round before planned to solve. A finished run
/// names these packs, so it answers only if they are there.
pub(super) fn check_packs(
    dir: &IterationDir,
    iteration: &Iteration,
    prior: &RoundFile,
) -> Result<(), CliError> {
    let round = prior.round.number;
    for (line, plan) in iteration.lines().iter().zip(&prior.plans) {
        let Some(plan) = plan else {
            continue;
        };
        // The job says which pack belongs to the line. Nothing is solved,
        // so its memory is not checked.
        let job = job_of(iteration, round, line, plan)?;
        let pack = dir.file(&line_name(round, line, "pack"));
        let found = pack_in_place(&job, &pack).map_err(|reason| CliError::Pack {
            path: shown(&pack),
            reason: format!("{reason}; the result of the iteration names this pack"),
        })?;
        if !found {
            return Err(CliError::Pack {
                path: shown(&pack),
                reason: String::from(
                    "the pack is missing, and the result of the iteration names it; the same \
                     command solves it again after the file of the last round is moved away",
                ),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_memory_limit_is_no_part_of_the_identity_of_a_job() {
        let job = json!({ "name": "a", "solve": { "target": 0.01, "memory_limit": 5 } });
        let other = json!({ "name": "a", "solve": { "target": 0.01, "memory_limit": 9 } });
        assert_eq!(job_identity(&job), job_identity(&other));
        let rake = json!({ "name": "a", "solve": { "target": 0.02, "memory_limit": 5 } });
        assert_ne!(job_identity(&job), job_identity(&rake));
        assert_eq!(
            job_identity(&json!({ "name": "a" })),
            json!({ "name": "a" })
        );
    }

    #[test]
    fn what_a_generation_wrote_is_checked_like_a_pack_that_was_found() {
        let iteration = Iteration::parse(
            r#"{
                "schema": 1,
                "name": "twenty-blinds",
                "preflop": { "stacks": [2000, 2000] },
                "flops": ["Ks 7d 4c"],
                "lines": ["raise:250,call"],
                "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
            }"#,
        )
        .unwrap();
        let line = &iteration.lines()[0];
        let job = iteration
            .job(1, line, ["AA", "KK"], iteration.flops())
            .unwrap();
        // A directory of this test below the directory `target` of the
        // workspace, where the other tests of the crate keep their files.
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("reisko-iterate-written-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let places = Places {
            round: 1,
            line,
            pack: directory.join("x.pack"),
            work: directory.join("x.pack.work"),
        };

        // A generation that stopped before its last flop wrote no pack.
        assert!(!written(&places, &job, false).unwrap());
        // A generation that says that it is complete and left no pack.
        let error = written(&places, &job, true).unwrap_err().to_string();
        assert!(error.contains("the pack was not written"), "{error}");
        assert!(error.contains("x.pack: "), "{error}");
        // A generation that left something else at the path of the pack:
        // the run stops, and the file stays.
        fs::write(&places.pack, b"not a pack").unwrap();
        let error = written(&places, &job, true).unwrap_err().to_string();
        assert!(
            error.contains("the line raise:250,call in round 1")
                && error.contains("neither uses nor removes it"),
            "{error}"
        );
        assert_eq!(fs::read(&places.pack).unwrap(), b"not a pack");
        fs::remove_dir_all(&directory).unwrap();
    }
}
