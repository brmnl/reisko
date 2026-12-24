//! The commands `split` and `merge`: divide a job into parts that run on
//! their own, and put the packs of the parts together.
//!
//! A part is a job file: the job with some of its flops. It runs with
//! `generate` like every job and gives a pack. `merge` takes the job and
//! the packs of its parts. It checks that every pack is of that job, that
//! no flop is in two packs and that no flop of the job is missing, and
//! writes the pack of the job. That pack is the same, byte for byte, as the
//! pack of one run of the job with the same date.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use reisko_cards::Card;
use reisko_cli::Job;
use reisko_store::{Pack, PackInfo, PackWriter};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::{MergeArgs, SplitArgs};
use crate::error::CliError;
use crate::generate::{FlopReport, Report, check_output, report_path, write_outputs};
use crate::input;
use crate::packs::{
    UNREADABLE, by_flop, flop_cards, flop_decisions, job_of, leaves, quoted, read_report, rejected,
    report_problems, unreadable,
};
use crate::work::{check_job_file, flop_name, present, shown, write_file};

/// The result of `split` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct SplitOutput {
    schema: u32,
    kind: &'static str,
    job: String,
    flops: usize,
    parts: Vec<PartFile>,
}

/// The job file of one part.
#[derive(Debug, Serialize)]
struct PartFile {
    file: String,
    flops: usize,
}

/// The result of `merge` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct MergeOutput {
    schema: u32,
    kind: &'static str,
    job: String,
    pack: String,
    /// `None` if a part has no report.
    report: Option<String>,
    pack_bytes: u64,
    parts: usize,
    flops: usize,
    solver_version: String,
    generated: String,
    exploitability_share: Shares,
    /// The flops above the target of the job, in the order of the job.
    missed: Vec<String>,
}

/// The exploitability of the flops as a share of the pot.
#[derive(Debug, Serialize)]
struct Shares {
    target: f64,
    worst: f64,
    mean: f64,
}

/// Divides the flops of a job into parts and writes a job file for each.
///
/// The flops are dealt out in turn, in the order of the job: the first flop
/// to the first part, the second to the second, and so on. With all flops
/// of a job in the order of their cards, every part gets flops of every
/// kind, so the parts take about the same time.
pub(crate) fn split(args: &SplitArgs) -> Result<SplitOutput, CliError> {
    let job = input::job(&args.job)?;
    let count = usize::try_from(args.parts).unwrap_or(usize::MAX);
    let flops = job.flops();
    if count > flops.len() {
        return Err(CliError::Job {
            path: shown(&args.job),
            source: reisko_cli::JobError::Field {
                field: String::from("flops"),
                reason: format!(
                    "the job has {} flops, which cannot be divided into {count} parts",
                    flops.len()
                ),
            },
        });
    }
    // The job file and its parts are given to `generate` and `merge`, which
    // record their names in a manifest. A name that they would refuse is
    // refused here, before anything is written.
    // A name with a control character is shown with the character escaped.
    let unnamed = |path: &Path, reason: String| CliError::Work {
        path: shown(path).escape_debug().to_string(),
        reason,
    };
    check_job_file(&input::file_name(&args.job))
        .map_err(|reason| unnamed(&args.job, format!("{reason}; rename the job file")))?;
    let stem = args.job.file_stem().map_or_else(
        || job.name().to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let width = count.to_string().len();
    let mut files = Vec::with_capacity(count);
    for part in 0..count {
        let name = format!("{stem}.part-{:0width$}-of-{count}.json", part + 1);
        let path = args.out_dir.join(&name);
        check_job_file(&name).map_err(|reason| {
            let reason = format!(
                "{reason}; the job file of a part has the name of the job file with the number \
                 of the part, so give the job file a shorter name"
            );
            unnamed(&path, reason)
        })?;
        // Any entry at the path counts, also a link that leads nowhere.
        if present(&path) && !args.overwrite {
            return Err(CliError::Exists(shown(&path)));
        }
        files.push(path);
    }
    fs::create_dir_all(&args.out_dir).map_err(|source| CliError::Write {
        path: shown(&args.out_dir),
        source,
    })?;

    let mut parts = Vec::with_capacity(count);
    for (part, path) in files.iter().enumerate() {
        let of_part: Vec<[Card; 3]> = flops.iter().skip(part).step_by(count).copied().collect();
        let job = with_flops(&job, &of_part).map_err(|source| CliError::Job {
            path: shown(&args.job),
            source,
        })?;
        let mut text = job.to_json();
        text.push('\n');
        write_file(path, text.as_bytes())?;
        parts.push(PartFile {
            file: shown(path),
            flops: of_part.len(),
        });
    }
    Ok(SplitOutput {
        schema: SCHEMA,
        kind: "split",
        job: job.name().to_owned(),
        flops: flops.len(),
        parts,
    })
}

/// Returns the same job for some of its flops: the job with every default
/// filled in and the flops replaced. It is read like a job file, so it is
/// checked in full again.
fn with_flops(job: &Job, flops: &[[Card; 3]]) -> Result<Job, reisko_cli::JobError> {
    let mut value = job.to_value();
    value["flops"] = flops.iter().map(|flop| flop_name(*flop)).collect();
    Job::parse(&value.to_string())
}

/// The pack of one part as `merge` reads it.
struct Part {
    path: PathBuf,
    bytes: Vec<u8>,
    info: PackInfo,
    /// The flops that the pack holds.
    flops: Vec<[Card; 3]>,
}

/// Reads the pack of a part and checks that it is a complete pack of a
/// part of the job.
fn read_part(path: &Path, job: &Job) -> Result<Part, CliError> {
    let refused = |reason: String| rejected(path, reason);
    let bytes = fs::read(path).map_err(|source| CliError::Read {
        path: shown(path),
        source,
    })?;
    let pack = Pack::parse(&bytes).map_err(|error| refused(error.to_string()))?;
    let info = pack.manifest().info().clone();
    let part_job = job_of(&info).map_err(refused)?;

    // The job of a part is the job with other flops, and nothing else.
    let mut expected = leaves(&job.to_value());
    let mut found = leaves(&part_job.to_value());
    expected.remove("flops");
    found.remove("flops");
    let fields: BTreeSet<&String> = expected.keys().chain(found.keys()).collect();
    if let Some(field) = fields
        .into_iter()
        .find(|field| expected.get(*field) != found.get(*field))
    {
        return Err(refused(format!(
            "the pack is of another job: the field {field} of its job differs"
        )));
    }
    let of_job: BTreeSet<[Card; 3]> = job.flops().iter().copied().collect();
    if let Some(flop) = part_job.flops().iter().find(|flop| !of_job.contains(*flop)) {
        return Err(refused(format!(
            "the pack is of another job: its job lists the flop {}, which the job does not \
             have",
            flop_name(*flop)
        )));
    }

    // A block that cannot be decoded here cannot be checked, and its bytes
    // would be stored again as if they were plain.
    if let Some(entry) = unreadable(pack.entries()) {
        return Err(refused(format!(
            "the flop with the cards {:?}, node {}: {UNREADABLE}",
            entry.key().flop(),
            entry.key().node()
        )));
    }

    // The pack holds the flops of its job, with all blocks of each.
    let stored = by_flop(pack.entries());
    let blocks = 2 * flop_decisions(job.tree()).len();
    let mut flops = Vec::with_capacity(stored.len());
    for (ids, entries) in &stored {
        let flop = flop_cards(*ids).filter(|flop| part_job.flops().contains(flop));
        let Some(flop) = flop else {
            return Err(refused(format!(
                "the pack holds the flop with the cards {ids:?}, which its job does not list"
            )));
        };
        if entries.len() != blocks || info.exploitability(*ids).is_none() {
            return Err(refused(format!(
                "the pack is not complete: the flop {} does not have its {blocks} blocks and \
                 its exploitability",
                flop_name(flop)
            )));
        }
        flops.push(flop);
    }
    if let Some(flop) = part_job.flops().iter().find(|flop| !flops.contains(flop)) {
        return Err(refused(format!(
            "the pack is not complete: it does not hold the flop {} of its job",
            flop_name(*flop)
        )));
    }
    // The manifest states the exploitability of the flops of the pack and
    // of no other flop. Another entry would replace the number of the part
    // that holds that flop.
    if let Some((ids, _)) = info
        .exploitabilities()
        .find(|(ids, _)| !stored.contains_key(ids))
    {
        return Err(refused(format!(
            "the manifest of the pack states the exploitability of the flop with the cards \
             {ids:?}, which the pack does not hold"
        )));
    }
    Ok(Part {
        path: path.to_owned(),
        bytes,
        info,
        flops,
    })
}

/// Returns the value that all parts state, or an error that names two
/// parts that state another one.
fn agreed(parts: &[Part], what: &str, value: impl Fn(&Part) -> &str) -> Result<String, CliError> {
    let Some(first) = parts.first() else {
        return Err(CliError::Store(String::from("no part was given")));
    };
    for part in parts {
        if value(part) != value(first) {
            return Err(rejected(
                &part.path,
                format!(
                    "the pack states the {what} {}, and {} states {}",
                    quoted(value(part)),
                    shown(&first.path),
                    quoted(value(first))
                ),
            ));
        }
    }
    Ok(value(first).to_owned())
}

/// Checks that no flop is in two parts and that every flop of the job is
/// in one.
fn check_flops(parts: &[Part], job: &Job, job_file: &Path) -> Result<(), CliError> {
    // No flop in two parts, and no flop of the job in none.
    let mut owner: BTreeMap<[Card; 3], &Part> = BTreeMap::new();
    for part in parts {
        for flop in &part.flops {
            if let Some(other) = owner.insert(*flop, part) {
                return Err(rejected(
                    &part.path,
                    format!(
                        "the flop {} is also in {}; a flop can be in one part only",
                        flop_name(*flop),
                        shown(&other.path)
                    ),
                ));
            }
        }
    }
    let missing: Vec<String> = job
        .flops()
        .iter()
        .filter(|flop| !owner.contains_key(*flop))
        .map(|flop| flop_name(*flop))
        .collect();
    if !missing.is_empty() {
        let listed: Vec<&str> = missing.iter().take(10).map(String::as_str).collect();
        let more = if missing.len() > listed.len() {
            ", ..."
        } else {
            ""
        };
        return Err(CliError::Job {
            path: shown(job_file),
            source: reisko_cli::JobError::Field {
                field: String::from("flops"),
                reason: format!(
                    "{} of the {} flops of the job are in no part: {}{more}",
                    missing.len(),
                    job.flops().len(),
                    listed.join(", ")
                ),
            },
        });
    }
    Ok(())
}

/// Puts the packs of the parts of a job together to the pack of the job.
pub(crate) fn merge(args: &MergeArgs) -> Result<MergeOutput, CliError> {
    let job = input::job(&args.job)?;
    // The manifest of the pack records the name of the job file.
    check_job_file(&input::file_name(&args.job)).map_err(|reason| CliError::Work {
        path: shown(&args.job).escape_debug().to_string(),
        reason: format!("{reason}; rename the job file"),
    })?;
    check_output(&args.out, args.overwrite)?;
    let mut parts = Vec::with_capacity(args.parts.len());
    for path in &args.parts {
        parts.push(read_part(path, &job)?);
    }

    check_flops(&parts, &job, &args.job)?;

    // The parts were solved by one version of the solver, and they state
    // one date, unless a date is given.
    let version = agreed(&parts, "solver version", |part| part.info.solver_version())?;
    let date = match &args.date {
        Some(date) => date.clone(),
        None => {
            agreed(&parts, "date", |part| part.info.generated()).map_err(|error| match error {
                CliError::Pack { path, reason } => CliError::Pack {
                    path,
                    reason: format!("{reason}; give the date of the pack with --date"),
                },
                other => other,
            })?
        }
    };

    let store = |error: &dyn std::fmt::Display| CliError::Store(error.to_string());
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new(&version, &date)
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), &input::file_name(&args.job));
    for part in &parts {
        let pack = Pack::parse(&part.bytes).map_err(|error| store(&error))?;
        for (key, block) in pack.blocks() {
            writer
                .add(key, block.to_vec())
                .map_err(|error| store(&error))?;
        }
        for (flop, share) in part.info.exploitabilities() {
            info = info.with_exploitability(flop, share);
        }
    }
    let bytes = writer.finish(&info).map_err(|error| store(&error))?;
    // The pack is read back before it is written to a file.
    Pack::parse(&bytes).map_err(|error| store(&error))?;
    // The reports are checked before anything is written.
    let report = merged_report(&parts, &job, &date, &version)?;
    // A report of the pack that is replaced does not stay next to the new
    // pack, also if the parts have no reports.
    let report_text = report.as_ref().map(Report::text).transpose()?;
    write_outputs(
        None,
        &args.out,
        &bytes,
        report_text.as_deref(),
        args.overwrite,
    )?;
    let report_file = report.as_ref().map(|_| shown(&report_path(&args.out)));

    let target = job.solve_options().target();
    let shares: Vec<([Card; 3], f64)> = job
        .flops()
        .iter()
        .filter_map(|flop| Some((*flop, info.exploitability(flop.map(Card::id))?)))
        .collect();
    let count = f64::from(u32::try_from(shares.len()).unwrap_or(u32::MAX));
    Ok(MergeOutput {
        schema: SCHEMA,
        kind: "merge",
        job: job.name().to_owned(),
        pack: shown(&args.out),
        report: report_file,
        pack_bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        parts: parts.len(),
        flops: shares.len(),
        solver_version: version,
        generated: date,
        exploitability_share: Shares {
            target,
            worst: shares.iter().map(|(_, share)| *share).fold(0.0, f64::max),
            mean: shares.iter().map(|(_, share)| *share).sum::<f64>() / count,
        },
        missed: shares
            .iter()
            .filter(|(_, share)| *share > target)
            .map(|(flop, _)| flop_name(*flop))
            .collect(),
    })
}

/// Returns the report of the merged pack from the reports of the parts, in
/// the order of the flops of the job. Returns `None` if a part has no
/// report.
///
/// The report of a part must agree with the manifest of the part, as
/// `verify` checks it for a pack. Otherwise the merged report would state
/// what no solve reached.
fn merged_report(
    parts: &[Part],
    job: &Job,
    date: &str,
    version: &str,
) -> Result<Option<Report>, CliError> {
    let mut reported: BTreeMap<String, FlopReport> = BTreeMap::new();
    for part in parts {
        let report = read_report(&part.path).map_err(|reason| rejected(&part.path, reason))?;
        let Some(report) = report else {
            return Ok(None);
        };
        let shares: Vec<([Card; 3], f64)> = part
            .flops
            .iter()
            .filter_map(|flop| Some((*flop, part.info.exploitability(flop.map(Card::id))?)))
            .collect();
        if let Some((flop, reason)) = report_problems(&report, job, &part.info, &shares)
            .into_iter()
            .next()
        {
            let place = flop.map_or_else(String::new, |flop| format!("flop {}: ", flop_name(flop)));
            let reason = format!("the report of the pack does not agree with it: {place}{reason}");
            return Err(rejected(&part.path, reason));
        }
        for flop in &part.flops {
            let name = flop_name(*flop);
            let Some(found) = report.flops.iter().find(|listed| listed.flop == name) else {
                let reason = format!("the report of the pack does not list the flop {name}");
                return Err(rejected(&part.path, reason));
            };
            reported.insert(name, found.clone());
        }
    }
    let flops = job
        .flops()
        .iter()
        .filter_map(|flop| reported.remove(&flop_name(*flop)))
        .collect();
    Ok(Some(Report::new(job, date, version, flops)))
}
