//! The command `verify`: check a pack and recompute a sample of it.
//!
//! The checks, in this order:
//!
//! 1. Structure: the header, the index, the checksum of every block, the
//!    manifest and the content hashes, as `reisko_store::Pack::parse`
//!    checks them.
//! 2. Manifest: its settings are a job, and it is the job of this pack.
//! 3. Blocks: every flop has the blocks of the decisions of the flop of
//!    the betting tree of the job, in the shape and the precision that the
//!    job says, and every block decodes.
//! 4. Report: if a report lies next to the pack, it agrees with the
//!    manifest.
//! 5. Target: no flop is above the target exploitability of the job, unless
//!    that is allowed.
//! 6. Accuracy: a seeded sample of the flops is solved again from the job.
//!    The solver is deterministic, so the solve gives the numbers that were
//!    stored. The stored numbers must be within the error of the
//!    quantization of them, and the exploitability and the iterations must
//!    be those that the manifest and the report state.
//!
//! The job comes from the manifest of the pack, so it does not decide how
//! long this command runs or how much memory its stored values take: a job
//! that allows more iterations than `--max-iterations`, or a flop whose
//! stored values need more than `--memory-limit`, is a problem, and no flop
//! is solved again.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};

use reisko_cards::Card;
use reisko_cli::Job;
use reisko_job::{DecisionTable, TurnValueTable};
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, Pack, TURN_VALUE_COLUMNS, ValueBlock, hands,
};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::VerifyArgs;
use crate::error::CliError;
use crate::flops::sample;
use crate::generate::{Report, report_path, solve, threads};
use crate::packs::{
    UNREADABLE, by_flop, flop_cards, flop_decisions, job_of, line, percent, quoted, read_report,
    report_problems,
};
use crate::work::{flop_name, shown, solver_version};

/// The largest number of problems that a result lists.
const MAX_PROBLEMS: usize = 50;

/// The result of `verify` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct VerifyOutput {
    schema: u32,
    kind: &'static str,
    pack: String,
    /// `true` if no check found a problem.
    pub(crate) valid: bool,
    /// The number of problems. The list holds the first of them.
    problem_count: usize,
    problems: Vec<Problem>,
    /// `None` if the pack cannot be read as a pack.
    structure: Option<Structure>,
    /// `None` if the pack has no report, or if the checks stopped before.
    report: Option<String>,
    /// `None` if the checks stopped before.
    target: Option<Shares>,
    /// `None` if no flop was solved again.
    accuracy: Option<Accuracy>,
}

/// One thing that is wrong with a pack.
#[derive(Debug, Clone, Serialize)]
struct Problem {
    /// The check that found it: `structure`, `manifest`, `blocks`,
    /// `report`, `target` or `accuracy`.
    check: &'static str,
    flop: Option<String>,
    node: Option<u32>,
    reason: String,
}

/// What the pack is.
#[derive(Debug, Serialize)]
struct Structure {
    bytes: usize,
    format_version: u32,
    solver_version: String,
    generated: String,
    job: Option<String>,
    flops: usize,
    blocks: usize,
}

/// The exploitability of the flops against the target of the job.
#[derive(Debug, Serialize)]
struct Shares {
    target: f64,
    worst: f64,
    mean: f64,
    missed: Vec<String>,
}

/// The flops that were solved again.
#[derive(Debug, Serialize)]
struct Accuracy {
    seed: u64,
    sampled: usize,
    of: usize,
    threads: usize,
    flops: Vec<FlopAccuracy>,
}

/// What the new solve of one flop gave against what is stored.
#[derive(Debug, Serialize)]
struct FlopAccuracy {
    flop: String,
    iterations: u64,
    exploitability_share: f64,
    /// The largest difference between a stored frequency and the solved
    /// one, and the error that the quantization allows.
    largest_frequency_difference: f64,
    frequency_bound: f64,
    /// The largest difference between a stored value and the solved one in
    /// chips, and the largest error that the quantization allows for a
    /// block of this flop.
    largest_value_difference: f64,
    value_bound: f64,
    accurate: bool,
}

/// Collects the problems of a pack.
#[derive(Debug, Default)]
struct Problems {
    count: usize,
    first: Vec<Problem>,
}

impl Problems {
    fn add(
        &mut self,
        check: &'static str,
        flop: Option<[Card; 3]>,
        node: Option<u32>,
        reason: String,
    ) {
        self.count += 1;
        if self.first.len() < MAX_PROBLEMS {
            self.first.push(Problem {
                check,
                flop: flop.map(flop_name),
                node,
                reason,
            });
        }
    }
}

/// Checks a pack. The result says what is wrong, if anything is.
pub(crate) fn verify(args: &VerifyArgs) -> Result<VerifyOutput, CliError> {
    let bytes = fs::read(&args.pack).map_err(|source| CliError::Read {
        path: shown(&args.pack),
        source,
    })?;
    let mut problems = Problems::default();
    let mut output = VerifyOutput {
        schema: SCHEMA,
        kind: "verify",
        pack: shown(&args.pack),
        valid: false,
        problem_count: 0,
        problems: Vec::new(),
        structure: None,
        report: None,
        target: None,
        accuracy: None,
    };
    match Pack::parse(&bytes) {
        Err(error) => problems.add("structure", None, None, error.to_string()),
        Ok(pack) => {
            let info = pack.manifest().info();
            let job = job_of(info);
            output.structure = Some(Structure {
                bytes: bytes.len(),
                format_version: pack.manifest().format_version(),
                solver_version: info.solver_version().to_owned(),
                generated: info.generated().to_owned(),
                job: job.as_ref().ok().map(|job| job.name().to_owned()),
                flops: by_flop(pack.entries()).len(),
                blocks: pack.entries().len(),
            });
            match job {
                Err(reason) => problems.add("manifest", None, None, reason),
                Ok(job) => check(args, &pack, &job, &mut output, &mut problems),
            }
        }
    }
    output.valid = problems.count == 0;
    output.problem_count = problems.count;
    output.problems = problems.first;
    Ok(output)
}

/// Runs the checks that need the job of the pack.
fn check(
    args: &VerifyArgs,
    pack: &Pack<'_>,
    job: &Job,
    output: &mut VerifyOutput,
    problems: &mut Problems,
) {
    let sound = check_blocks(pack, job, problems);
    let info = pack.manifest().info();
    let target = job.solve_options().target();

    // The exploitability that the manifest states for every flop.
    let mut shares = Vec::new();
    for flop in &sound {
        if let Some(share) = info.exploitability(flop.map(Card::id)) {
            shares.push((*flop, share));
        } else {
            let reason = String::from("the manifest has no exploitability for the flop");
            problems.add("manifest", Some(*flop), None, reason);
        }
    }
    let stated = info.exploitabilities().count();
    if stated != by_flop(pack.entries()).len() {
        let reason = format!(
            "the manifest states the exploitability of {stated} flops, and the pack holds {}",
            by_flop(pack.entries()).len()
        );
        problems.add("manifest", None, None, reason);
    }

    let report = match read_report(&args.pack) {
        Ok(report) => report,
        Err(reason) => {
            problems.add("report", None, None, reason);
            None
        }
    };
    if let Some(report) = &report {
        output.report = Some(shown(&report_path(&args.pack)));
        for (flop, reason) in report_problems(report, job, info, &shares) {
            problems.add("report", flop, None, reason);
        }
    }

    let missed: Vec<[Card; 3]> = shares
        .iter()
        .filter(|(_, share)| *share > target)
        .map(|(flop, _)| *flop)
        .collect();
    if !args.allow_missed {
        for flop in &missed {
            let share = info.exploitability(flop.map(Card::id)).unwrap_or(0.0);
            let reason = format!(
                "the flop reached {} of the pot, above the target of {}",
                percent(share),
                percent(target)
            );
            problems.add("target", Some(*flop), None, reason);
        }
    }
    if !shares.is_empty() {
        let flops = f64::from(u32::try_from(shares.len()).unwrap_or(u32::MAX));
        output.target = Some(Shares {
            target,
            worst: shares.iter().map(|(_, share)| *share).fold(0.0, f64::max),
            mean: shares.iter().map(|(_, share)| *share).sum::<f64>() / flops,
            missed: missed.iter().map(|flop| flop_name(*flop)).collect(),
        });
    }

    let count = if args.all {
        sound.len()
    } else {
        usize::try_from(args.sample).unwrap_or(usize::MAX)
    };
    if count > 0 && !sound.is_empty() {
        output.accuracy = check_accuracy(args, pack, job, &sound, count, report.as_ref(), problems);
    }
}

/// Checks a block of values of a flop: the pack holds it, it has the
/// given number of values for each of the hands of a flop and the
/// precision of the job, and it decodes. Returns what is wrong.
fn check_value_block(
    pack: &Pack<'_>,
    job: &Job,
    (ids, node, kind): ([u8; 3], u32, BlockKind),
    columns: usize,
) -> Result<(), String> {
    let bytes = Key::new(ids, node, kind)
        .ok()
        .and_then(|key| pack.block(&key))
        .ok_or_else(|| String::from("the block is missing"))?;
    let block = ValueBlock::parse(bytes).map_err(|error| error.to_string())?;
    let shaped = block.columns() == columns
        && block.hands() == HANDS_PER_FLOP
        && block.precision() == job.value_precision();
    if !shaped {
        return Err(String::from("the block does not have the shape of the job"));
    }
    block
        .decode()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Checks that every value of a block of values at the start of the turn
/// is one that a hand can have: finite and from 0 to the pot and both
/// stacks of the job, with one step of the precision over that range as
/// the tolerance. A live solve makes the same check when it reads the
/// values. Returns what is wrong.
fn check_turn_values(pack: &Pack<'_>, job: &Job, ids: [u8; 3], node: u32) -> Result<(), String> {
    let config = job.tree().config();
    let limit = f64::from(config.starting_pot()) + 2.0 * f64::from(config.effective_stack());
    let tolerance = 2.0 * job.value_precision().value_error() * limit;
    let values = Key::new(ids, node, BlockKind::TURN_VALUES)
        .ok()
        .and_then(|key| pack.block(&key))
        .and_then(|bytes| ValueBlock::parse(bytes).ok()?.decode().ok())
        .ok_or_else(|| String::from("the block is missing"))?;
    let outside = values.iter().find(|value| {
        !(value.is_finite() && **value >= -tolerance && **value <= limit + tolerance)
    });
    match outside {
        Some(value) => Err(format!(
            "the block holds the value {value}, and a value is from 0 to {limit} chips"
        )),
        None => Ok(()),
    }
}

/// Says that a flop does not have the number of blocks of the job:
/// two for every decision, and one for every line to the turn if the job
/// asks for the values at the start of the turn.
fn wrong_block_count(job: &Job, found: usize, decisions: usize, turn_nodes: usize) -> String {
    let values = if job.turn_values() {
        format!(", and {turn_nodes} lines to the turn with one block of values each")
    } else {
        String::from("; the job asks for no values at the start of the turn")
    };
    format!(
        "the flop has {found} blocks, and the betting tree of the job has {decisions} decisions \
         on the flop with two blocks each{values}"
    )
}

/// Checks that the pack holds the blocks that the job asks for, and
/// returns the flops whose blocks are all sound, in the order of their
/// cards.
fn check_blocks(pack: &Pack<'_>, job: &Job, problems: &mut Problems) -> Vec<[Card; 3]> {
    let decisions = flop_decisions(job.tree());
    // The nodes of the blocks with the values at the start of the turn, if
    // the job asks for them.
    let turn_nodes: Vec<u32> = if job.turn_values() {
        job.turn_nodes()
            .into_iter()
            .map(|node| u32::try_from(node).unwrap_or(u32::MAX))
            .collect()
    } else {
        Vec::new()
    };
    let of_job: BTreeSet<[Card; 3]> = job.flops().iter().copied().collect();
    let stored = by_flop(pack.entries());
    let mut sound = Vec::new();
    for (ids, entries) in &stored {
        let Some(flop) = flop_cards(*ids).filter(|flop| of_job.contains(flop)) else {
            let reason = format!("the flop with the cards {ids:?} is not a flop of the job");
            problems.add("blocks", None, None, reason);
            continue;
        };
        let before = problems.count;
        if entries.len() != 2 * decisions.len() + turn_nodes.len() {
            let reason = wrong_block_count(job, entries.len(), decisions.len(), turn_nodes.len());
            problems.add("blocks", Some(flop), None, reason);
        }
        for node in &turn_nodes {
            let place = (*ids, *node, BlockKind::TURN_VALUES);
            let stored = check_value_block(pack, job, place, TURN_VALUE_COLUMNS)
                .and_then(|()| check_turn_values(pack, job, *ids, *node));
            if let Err(reason) = stored {
                let reason = format!("values at the start of the turn: {reason}");
                problems.add("blocks", Some(flop), Some(*node), reason);
            }
        }
        // The pack parser checks the bytes of a block and not its encoding.
        // A reader skips a block in an encoding that it does not know.
        for entry in entries.iter().filter(|entry| !entry.encoding().is_known()) {
            let node = Some(entry.key().node());
            problems.add("blocks", Some(flop), node, String::from(UNREADABLE));
        }
        for decision in &decisions {
            let node = u32::try_from(decision.node).unwrap_or(u32::MAX);
            let actions = decision.actions.len();
            let block = |kind| {
                Key::new(*ids, node, kind)
                    .ok()
                    .and_then(|key| pack.block(&key))
                    .ok_or_else(|| String::from("the block is missing"))
            };
            let frequencies = block(BlockKind::FREQUENCIES).and_then(|bytes| {
                let block = FrequencyBlock::parse(bytes).map_err(|error| error.to_string())?;
                let shaped = block.actions() == actions
                    && block.hands() == HANDS_PER_FLOP
                    && block.precision() == job.frequency_precision();
                if !shaped {
                    return Err(String::from("the block does not have the shape of the job"));
                }
                block
                    .decode()
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            });
            if let Err(reason) = frequencies {
                problems.add(
                    "blocks",
                    Some(flop),
                    Some(node),
                    format!("frequencies: {reason}"),
                );
            }
            let values = check_value_block(pack, job, (*ids, node, BlockKind::VALUES), actions);
            if let Err(reason) = values {
                problems.add(
                    "blocks",
                    Some(flop),
                    Some(node),
                    format!("values: {reason}"),
                );
            }
        }
        if problems.count == before {
            sound.push(flop);
        }
    }
    let missing: Vec<String> = job
        .flops()
        .iter()
        .filter(|flop| !stored.contains_key(&flop.map(Card::id)))
        .map(|flop| flop_name(*flop))
        .collect();
    if !missing.is_empty() {
        problems.add("blocks", None, None, missing_flops(&missing, job));
    }
    sound
}

/// Names the flops of a job that a pack does not hold, the first ten of
/// them by name.
fn missing_flops(missing: &[String], job: &Job) -> String {
    let shown: Vec<&str> = missing.iter().take(10).map(String::as_str).collect();
    let more = if missing.len() > shown.len() {
        ", ..."
    } else {
        ""
    };
    format!(
        "{} of the {} flops of the job are missing: {}{more}",
        missing.len(),
        job.flops().len(),
        shown.join(", ")
    )
}

/// Solves a sample of the flops again and compares the stored numbers with
/// the solved ones.
fn check_accuracy(
    args: &VerifyArgs,
    pack: &Pack<'_>,
    job: &Job,
    sound: &[[Card; 3]],
    count: usize,
    report: Option<&Report>,
    problems: &mut Problems,
) -> Option<Accuracy> {
    let info = pack.manifest().info();
    if info.solver_version() != solver_version() {
        let reason = format!(
            "the pack was written by version {} and this is version {}, which may solve to \
             other numbers; check the pack with the version that wrote it, or give --sample 0 \
             to leave this check out",
            quoted(info.solver_version()),
            solver_version()
        );
        problems.add("accuracy", None, None, reason);
        return None;
    }
    let threads = threads(args.threads);
    let sampled = sample(sound, count, args.seed);
    if !within_limits(args, job, &sampled, problems) {
        return None;
    }
    let mut flops = Vec::with_capacity(sampled.len());
    for (index, flop) in sampled.iter().enumerate() {
        // A solve can take long. This says that the command is at work.
        let _ = writeln!(
            io::stderr().lock(),
            "[{}/{}] {}: solving the flop again",
            index + 1,
            sampled.len(),
            flop_name(*flop)
        );
        let solved = match solve(job, *flop, threads) {
            Ok(solved) => solved,
            Err(error) => {
                problems.add("accuracy", Some(*flop), None, error.to_string());
                continue;
            }
        };
        let before = problems.count;
        let stated = info.exploitability(flop.map(Card::id));
        if stated.map(f64::to_bits) != Some(solved.exploitability_share().to_bits()) {
            let reason = format!(
                "the manifest states an exploitability of {} of the pot, and the solve reaches \
                 {}",
                stated.map_or_else(|| String::from("nothing"), percent),
                percent(solved.exploitability_share())
            );
            problems.add("accuracy", Some(*flop), None, reason);
        }
        let name = flop_name(*flop);
        let reported = report.and_then(|report| report.flops.iter().find(|flop| flop.flop == name));
        if let Some(reported) = reported
            && (reported.iterations != solved.iterations()
                || reported.converged != solved.converged())
        {
            let reason = format!(
                "the report states {} iterations, and the solve takes {}",
                reported.iterations,
                solved.iterations()
            );
            problems.add("accuracy", Some(*flop), None, reason);
        }
        let mut accuracy = FlopAccuracy {
            flop: name,
            iterations: solved.iterations(),
            exploitability_share: solved.exploitability_share(),
            largest_frequency_difference: 0.0,
            frequency_bound: 0.0,
            largest_value_difference: 0.0,
            value_bound: 0.0,
            accurate: false,
        };
        for table in solved.tables() {
            compare(pack, job, *flop, table, &mut accuracy, problems);
        }
        for table in solved.turn_values() {
            compare_turn_values(pack, job, *flop, table, &mut accuracy, problems);
        }
        accuracy.accurate = problems.count == before;
        flops.push(accuracy);
    }
    Some(Accuracy {
        seed: args.seed,
        sampled: sampled.len(),
        of: sound.len(),
        threads,
        flops,
    })
}

/// Checks that solving the sampled flops again stays within the limits of
/// this command. The job comes from the manifest of the pack, so its own
/// limits do not count here. Returns `false`, with the problems added, if a
/// limit would be passed. Nothing is solved then.
fn within_limits(
    args: &VerifyArgs,
    job: &Job,
    sampled: &[[Card; 3]],
    problems: &mut Problems,
) -> bool {
    let before = problems.count;
    let iterations = job.solve_options().max_iterations();
    if iterations > args.max_iterations {
        let reason = format!(
            "the job of the pack allows {iterations} iterations for a flop, above the limit of \
             {}; give a higher limit with --max-iterations to solve its flops again, or --sample \
             0 to leave this check out",
            args.max_iterations
        );
        problems.add("accuracy", None, None, reason);
    }
    // The memory check of `generate`, with the limit of this command: the
    // bound of a flop first, and its exact number only if the bound is
    // above the limit.
    for flop in sampled {
        if job.memory_bound(*flop) <= args.memory_limit {
            continue;
        }
        let reason = match job.subgame(*flop) {
            Ok(subgame) if subgame.memory_bytes() <= args.memory_limit => continue,
            Ok(subgame) => format!(
                "the solve of the flop needs {} bytes, above the limit of {} bytes; give a \
                 higher limit with --memory-limit to solve it again, or --sample 0 to leave \
                 this check out",
                subgame.memory_bytes(),
                args.memory_limit
            ),
            Err(error) => error.to_string(),
        };
        problems.add("accuracy", Some(*flop), None, reason);
    }
    problems.count == before
}

/// Compares the stored blocks of one decision with the solved numbers.
fn compare(
    pack: &Pack<'_>,
    job: &Job,
    flop: [Card; 3],
    table: &DecisionTable,
    accuracy: &mut FlopAccuracy,
    problems: &mut Problems,
) {
    let ids = flop.map(Card::id);
    let stored = |kind| {
        Key::new(ids, table.node(), kind)
            .ok()
            .and_then(|key| pack.block(&key))
    };
    let frequencies = stored(BlockKind::FREQUENCIES)
        .and_then(|bytes| FrequencyBlock::parse(bytes).ok())
        .and_then(|block| block.decode().ok());
    let values = stored(BlockKind::VALUES)
        .and_then(|bytes| ValueBlock::parse(bytes).ok())
        .and_then(|block| block.decode().ok());
    // The blocks were checked before, so they are there and decode.
    let (Some(frequencies), Some(values)) = (frequencies, values) else {
        let reason = String::from("the blocks of the decision cannot be read");
        problems.add("accuracy", Some(flop), Some(table.node()), reason);
        return;
    };

    // A frequency is within a part of a step of the frequency that was
    // encoded. A value is within half a step of the range of its block.
    let actions = table.actions().len();
    let frequency_bound = job.frequency_precision().frequency_error(actions) + 1e-12;
    let low = table.values().iter().copied().fold(f64::INFINITY, f64::min);
    let high = table
        .values()
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let value_bound = job.value_precision().value_error() * (high - low) + 1e-9;
    accuracy.frequency_bound = accuracy.frequency_bound.max(frequency_bound);
    accuracy.value_bound = accuracy.value_bound.max(value_bound);

    let kinds = [
        (
            "frequency",
            &frequencies,
            table.frequencies(),
            frequency_bound,
        ),
        ("value", &values, table.values(), value_bound),
    ];
    for (name, stored, solved, bound) in kinds {
        let mut largest = (0.0_f64, 0_usize);
        for (place, (stored, solved)) in stored.iter().zip(solved.iter()).enumerate() {
            let difference = (stored - solved).abs();
            if difference > largest.0 || difference.is_nan() {
                largest = (difference, place);
            }
        }
        let different = stored.len() != solved.len();
        if name == "frequency" {
            accuracy.largest_frequency_difference =
                accuracy.largest_frequency_difference.max(largest.0);
        } else {
            accuracy.largest_value_difference = accuracy.largest_value_difference.max(largest.0);
        }
        if different || largest.0.is_nan() || largest.0 > bound {
            let (hand, action) = (largest.1 / actions, largest.1 % actions);
            let cards = hands(ids)
                .and_then(|hands| hands.get(hand).copied())
                .and_then(|[first, second]| Some((Card::from_id(first)?, Card::from_id(second)?)));
            let hand = cards.map_or_else(String::new, |(first, second)| format!("{first}{second}"));
            let reason = format!(
                "the stored {name} of the hand {hand} for the action {action} is {}, and the \
                 solve gives {}; the difference of {} is above the error of {bound} that the \
                 quantization allows",
                stored.get(largest.1).copied().unwrap_or(f64::NAN),
                solved.get(largest.1).copied().unwrap_or(f64::NAN),
                largest.0
            );
            problems.add("accuracy", Some(flop), Some(table.node()), reason);
        }
    }
}

/// Compares the stored values at the start of the turn after one line of
/// the flop with the solved numbers. A value is within half a step of the
/// range of its block.
fn compare_turn_values(
    pack: &Pack<'_>,
    job: &Job,
    flop: [Card; 3],
    table: &TurnValueTable,
    accuracy: &mut FlopAccuracy,
    problems: &mut Problems,
) {
    let ids = flop.map(Card::id);
    let stored = Key::new(ids, table.node(), BlockKind::TURN_VALUES)
        .ok()
        .and_then(|key| pack.block(&key))
        .and_then(|bytes| ValueBlock::parse(bytes).ok())
        .and_then(|block| block.decode().ok());
    let Some(stored) = stored else {
        let reason = String::from("the values at the start of the turn cannot be read");
        problems.add("accuracy", Some(flop), Some(table.node()), reason);
        return;
    };
    let solved = table.values();
    let low = solved.iter().copied().fold(f64::INFINITY, f64::min);
    let high = solved.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let bound = job.value_precision().value_error() * (high - low) + 1e-9;
    accuracy.value_bound = accuracy.value_bound.max(bound);
    let mut largest = (0.0_f64, 0_usize);
    for (place, (stored, solved)) in stored.iter().zip(solved).enumerate() {
        let difference = (stored - solved).abs();
        if difference > largest.0 || difference.is_nan() {
            largest = (difference, place);
        }
    }
    accuracy.largest_value_difference = accuracy.largest_value_difference.max(largest.0);
    if stored.len() != solved.len() || largest.0.is_nan() || largest.0 > bound {
        let (hand, column) = (
            largest.1 / TURN_VALUE_COLUMNS,
            largest.1 % TURN_VALUE_COLUMNS,
        );
        let cards = hands(ids)
            .and_then(|hands| hands.get(hand).copied())
            .and_then(|[first, second]| Some((Card::from_id(first)?, Card::from_id(second)?)));
        let hand = cards.map_or_else(String::new, |(first, second)| format!("{first}{second}"));
        let reason = format!(
            "the stored value at the start of the turn of the hand {hand} in the column \
             {column} is {}, and the solve gives {}; the difference of {} is above the error \
             of {bound} that the quantization allows",
            stored.get(largest.1).copied().unwrap_or(f64::NAN),
            solved.get(largest.1).copied().unwrap_or(f64::NAN),
            largest.0
        );
        problems.add("accuracy", Some(flop), Some(table.node()), reason);
    }
}

impl VerifyOutput {
    /// Returns the error of a pack that failed a check: the number of
    /// problems and the first of them.
    pub(crate) fn failure(&self) -> Option<CliError> {
        let first = self.problems.first()?;
        let place = match (&first.flop, first.node) {
            (Some(flop), Some(node)) => format!("flop {flop}, node {node}: "),
            (Some(flop), None) => format!("flop {flop}: "),
            _ => String::new(),
        };
        let more = match self.problem_count {
            1 => String::new(),
            count => format!(" ({count} problems in all)"),
        };
        Some(CliError::Pack {
            path: self.pack.clone(),
            reason: format!("the pack is not valid: {place}{}{more}", first.reason),
        })
    }

    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("pack: {}", self.pack));
        match &self.structure {
            None => line(&mut text, format_args!("structure: not a valid pack")),
            Some(structure) => {
                line(
                    &mut text,
                    format_args!(
                        "structure: {} bytes, format {}, {} blocks of {} flops; solver {}, \
                         generated {}",
                        structure.bytes,
                        structure.format_version,
                        structure.blocks,
                        structure.flops,
                        structure.solver_version,
                        structure.generated
                    ),
                );
                let job = structure.job.as_deref().unwrap_or("not readable");
                line(&mut text, format_args!("job: {job}"));
            }
        }
        match &self.report {
            Some(report) => line(&mut text, format_args!("report: {report}")),
            None => line(&mut text, format_args!("report: none")),
        }
        if let Some(target) = &self.target {
            line(
                &mut text,
                format_args!(
                    "target: {} of the pot; worst flop {}, mean {}; {} above the target",
                    percent(target.target),
                    percent(target.worst),
                    percent(target.mean),
                    target.missed.len()
                ),
            );
        }
        match &self.accuracy {
            None => line(
                &mut text,
                format_args!("accuracy: no flop was solved again"),
            ),
            Some(accuracy) => {
                line(
                    &mut text,
                    format_args!(
                        "accuracy: {} of {} flops solved again, picked with the seed {}",
                        accuracy.sampled, accuracy.of, accuracy.seed
                    ),
                );
                for flop in &accuracy.flops {
                    line(
                        &mut text,
                        format_args!(
                            "  {}: {} after {} iterations; largest difference of a frequency \
                             {:.6} (allowed {:.6}), of a value {:.6} chips (allowed {:.6}): {}",
                            flop.flop,
                            percent(flop.exploitability_share),
                            flop.iterations,
                            flop.largest_frequency_difference,
                            flop.frequency_bound,
                            flop.largest_value_difference,
                            flop.value_bound,
                            if flop.accurate {
                                "as stored"
                            } else {
                                "not as stored"
                            }
                        ),
                    );
                }
            }
        }
        if self.valid {
            line(&mut text, format_args!("result: valid"));
        } else {
            line(
                &mut text,
                format_args!("result: not valid, {} problems", self.problem_count),
            );
            for problem in &self.problems {
                let place = match (&problem.flop, problem.node) {
                    (Some(flop), Some(node)) => format!(" flop {flop}, node {node}:"),
                    (Some(flop), None) => format!(" flop {flop}:"),
                    _ => String::new(),
                };
                line(
                    &mut text,
                    format_args!("  {}:{place} {}", problem.check, problem.reason),
                );
            }
        }
        text
    }
}
