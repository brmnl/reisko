//! The command `iterate`: solve preflop and the flops in turn, and hand out
//! the mean of the preflop strategies of all rounds.
//!
//! A round solves the preflop tree of two players. The first round values
//! the lines that reach the flop with the model. Every later round values
//! a line with the pack that the round before solved for it. The ranges of
//! the jobs are those of the mean of the preflop strategies of all rounds
//! so far, and that mean strategy is the result. Every round states what
//! each seat gains with a best response against it, within the values of
//! the round. The rounds stop when that exploitability is at most the
//! target, when the sampling error of the flops hides the rest, at the
//! round limit, or when no line is solved for another round.
//!
//! Everything is kept in the directory of the iteration: see [`dir`]. A
//! run that was stopped goes on from what the directory holds, and a run
//! that is finished answers from it without solving. A round file states
//! the checksums of its two solutions and its own checksum, so a file that
//! is not what its round wrote is refused.
//!
//! The result depends only on the iteration file. It does not depend on
//! the number of threads, on the number of runs or on the date.

mod dir;
mod packs;
mod ranges;

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write as _};
use std::path::Path;

use reisko_cards::Card;
use reisko_cli::{FlopLine, Iteration, Job, MAX_ITERATION_BYTES};
use reisko_ranges::HandRange;
use reisko_reader::PackReader;
use reisko_store::crc32;
use reisko_study::{ClassValues, FlopSample, Library};
use reisko_tree::Position;
use serde::{Deserialize, Serialize};

use self::dir::IterationDir;
use self::ranges::{Change, Coins, Entry, LineValues, Reach};
use crate::SCHEMA;
use crate::cli::{IterateArgs, PreflopArgs, ViewArgs};
use crate::error::CliError;
use crate::packs::quoted;
use crate::preflop::{self, RaiseList};
use crate::work::shown;

/// Returns the largest file of a round in bytes that is read and written:
/// the round file, and each of its two solutions.
///
/// A round file holds 338 numbers for every node of the preflop tree, and
/// two ranges in range notation and a few numbers for every line that
/// reaches the flop. A solution holds 338 numbers for every action of the
/// tree, and there are fewer actions than nodes. A number has at most 25
/// bytes with its separator, and a range at most 65,536. The limit follows
/// from the tree, so a file that a run writes is one that a later run
/// reads.
fn round_limit(iteration: &Iteration) -> u64 {
    limit_for(iteration.tree().len(), iteration.lines().len())
}

/// Returns the limit of [`round_limit`] for a number of nodes and a number
/// of lines that reach the flop: one mebibyte, 10,816 bytes for a node and
/// 150,000 bytes for a line.
fn limit_for(nodes: usize, lines: usize) -> u64 {
    let count = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
    (1 << 20) + count(nodes).saturating_mul(338 * 32) + count(lines).saturating_mul(150_000)
}

/// What the preflop solve of a round reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PreflopView {
    iterations: u64,
    converged: bool,
    /// The exploitability of the preflop strategy within the values of
    /// the round, in big blinds.
    exploitability: f64,
}

/// The sampling error of the values of a line, in big blinds: the standard
/// error of the value of a hand class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorView {
    /// The largest error of a class of either player. `None` if no error
    /// can be stated: the sample has one flop.
    largest: Option<f64>,
    /// The mean over the classes, each with its share of the deals, and
    /// over the two players.
    mean: Option<f64>,
    /// The hand classes of the player out of position and of the player in
    /// position that have a value and no stated error: the sample shows
    /// no spread for them. They have hands on fewer than two flops of the
    /// sample, or the same value on every flop.
    without_error: [Vec<String>; 2],
    /// Whether the sample has fewer flops than a standard error needs to
    /// be of the right size. The stated errors are then too small.
    small_sample: bool,
}

/// A line that reaches the flop, as a round valued it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LineView {
    node: usize,
    line: String,
    pot: u32,
    stack: u32,
    /// The share of all deals in which both seats take the line.
    reach: f64,
    /// `solved`, `partly_solved` or `modeled`.
    values: String,
    /// Why the line is modeled. `None` for a line with a pack.
    reason: Option<String>,
    /// The file of the pack whose values the round used.
    pack: Option<String>,
    /// The number of flops of that pack.
    flops: usize,
    sampling_error: Option<ErrorView>,
    /// The share of the hands of the range of the player out of position
    /// and of the player in position that the pack has no value for.
    modeled_share: [f64; 2],
    /// What the next round does with the line: `solve`, or the reason why
    /// it stays modeled. `None` in the round at which the rounds stop.
    next: Option<String>,
}

/// One round as the result shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Round {
    #[serde(rename = "round")]
    number: u32,
    /// The preflop solve of the round.
    preflop: PreflopView,
    /// The exploitability of the mean of the preflop strategies of all
    /// rounds so far, within the values of the round, in big blinds: the
    /// mean of the two gains.
    exploitability: f64,
    /// What the small blind and the big blind gain with a best response
    /// against that mean strategy, in big blinds.
    gains: [f64; 2],
    /// How far the ranges of the mean strategy are from those of the round
    /// before, which the flops of the round were solved for.
    change: Option<Change>,
    /// How far the ranges of the preflop solution of the round are from
    /// the ranges that its flops were solved for.
    distance: Option<Change>,
    /// How far the exploitability moves when every value of a pack is
    /// moved by its standard error, in big blinds.
    sampling: Option<f64>,
    /// Why the rounds stop here: `target`, `sampling_error`, `round_limit`
    /// or `no_lines`.
    stopped: Option<String>,
    lines: Vec<LineView>,
}

/// The ranges of the job of a line, in range notation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    out_of_position: String,
    in_position: String,
}

/// A round as the directory holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoundFile {
    schema: u32,
    kind: String,
    iteration_crc: u32,
    round: Round,
    /// For every node of the preflop tree, how often each hand class of
    /// each seat takes the actions that lead to it, as the mean over the
    /// preflop solutions of the rounds so far. These are the ranges of the
    /// mean strategy, and at the flops the ranges of the jobs.
    mean_reach: Vec<Reach>,
    /// For every line, the ranges of the job that solves it for the next
    /// round, if it is solved.
    plans: Vec<Option<Plan>>,
    /// The checksums of the two solutions of the round as they were
    /// written: the solution of the round and the mean strategy.
    solutions: [u32; 2],
    /// The checksum of the round file itself: of every byte of the file
    /// before this field, which is the last one. See [`sealed`].
    checksum: u32,
}

/// The flops of an iteration.
#[derive(Debug, Serialize)]
struct FlopsView {
    count: usize,
    population: usize,
    /// `all`, `sample` or `list`.
    chosen: &'static str,
    seed: Option<u64>,
}

/// The result of `iterate` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct IterateOutput {
    schema: u32,
    kind: &'static str,
    name: String,
    work: String,
    /// `false` if the run stopped before the rounds did.
    complete: bool,
    stopped: Option<String>,
    /// The target of the exploitability of the mean strategy, in big
    /// blinds.
    target: f64,
    round_limit: u32,
    flops: FlopsView,
    rounds: Vec<Round>,
    /// The file with the mean of the preflop strategies of all rounds, as
    /// the last round evaluated it.
    strategy: Option<String>,
    /// How far the ranges of that strategy are from the ranges that the
    /// flops of the last round were solved for: the change of the last
    /// round.
    remaining_change: Option<Change>,
}

/// Returns the name of the round file, of the preflop solution, of the job
/// of a line or of its pack.
fn round_name(round: u32, rest: &str) -> String {
    format!("round-{round:03}.{rest}")
}

fn line_name(round: u32, line: &FlopLine, ending: &str) -> String {
    round_name(round, &format!("line-{}.{ending}", line.node()))
}

/// Writes a line of progress to standard error. If standard error is
/// closed, the run goes on without it.
fn log(text: &str) {
    let _ = writeln!(io::stderr().lock(), "{text}");
}

/// Reads and checks an iteration file. At most one byte more than the
/// largest iteration file is read.
fn read_iteration(path: &Path) -> Result<Iteration, CliError> {
    let failed = |source| CliError::Read {
        path: shown(path),
        source,
    };
    let limit = u64::try_from(MAX_ITERATION_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut text = String::new();
    File::open(path)
        .map_err(failed)?
        .take(limit)
        .read_to_string(&mut text)
        .map_err(failed)?;
    Iteration::parse(&text).map_err(|source| CliError::Iteration {
        path: shown(path),
        source,
    })
}

/// Runs an iteration, or goes on with one.
pub(crate) fn iterate(args: &IterateArgs) -> Result<IterateOutput, CliError> {
    let iteration = read_iteration(&args.input)?;
    // Before a directory is created: the memory of the largest job that a
    // round can ask for. A directory with a started iteration is read
    // first, because a run that is finished solves nothing and answers
    // with any memory limit. The check then runs before the first round
    // that is not in the directory.
    let mut memory_checked = !dir::is_started(&args.work);
    if memory_checked {
        check_memory(&iteration, &args.input)?;
    }
    let input_file = crate::input::file_name(&args.input);
    let dir = IterationDir::open(&args.work, &iteration, &input_file, args.date.as_deref())?;
    let mut budget = args.max_flops;
    let mut rounds: Vec<RoundFile> = Vec::new();
    loop {
        let number = u32::try_from(rounds.len() + 1).unwrap_or(u32::MAX);
        let round = if let Some(round) = load_round(&dir, &iteration, number)? {
            // A finished run names the packs of its last round, so it
            // answers only if they are in place.
            if let (Some(prior), true) = (rounds.last(), round.round.stopped.is_some()) {
                packs::check_packs(&dir, &iteration, prior)?;
            }
            round
        } else {
            // Something is solved from here on.
            if !memory_checked {
                check_memory(&iteration, &args.input)?;
                memory_checked = true;
            }
            let prior = rounds.last();
            let stored = match prior {
                Some(prior) => {
                    if !packs::ensure_packs(&dir, &iteration, prior, args, &mut budget)? {
                        log(&format!(
                            "the iteration is not complete; go on with the same command on {}",
                            shown(dir.path())
                        ));
                        break;
                    }
                    read_packs(&dir, &iteration, prior)?
                }
                None => vec![None; iteration.lines().len()],
            };
            let mut round = solve_round(&dir, &iteration, number, prior, &stored)?;
            save_round(&dir, &iteration, &mut round)?;
            round
        };
        let stop = round.round.stopped.is_some();
        rounds.push(round);
        if stop {
            break;
        }
    }
    let last = rounds.last().map(|file| &file.round);
    let stopped = last.and_then(|round| round.stopped.clone());
    Ok(IterateOutput {
        schema: SCHEMA,
        kind: "iterate",
        name: iteration.name().to_owned(),
        work: shown(dir.path()),
        complete: stopped.is_some(),
        strategy: last.map(|round| shown(&dir.file(&round_name(round.number, "mean.json")))),
        remaining_change: last.and_then(|round| round.change),
        stopped,
        target: iteration.target(),
        round_limit: iteration.rounds(),
        flops: FlopsView {
            count: iteration.flops().len(),
            population: iteration.population(),
            chosen: match (iteration.flops_are_listed(), iteration.flops().len()) {
                (true, _) => "list",
                (false, 1_755) => "all",
                _ => "sample",
            },
            seed: (!iteration.flops_are_listed() && iteration.flops().len() < 1_755)
                .then(|| iteration.seed()),
        },
        rounds: rounds.into_iter().map(|file| file.round).collect(),
    })
}

/// What every refusal of a round file ends with: what the command does
/// not do, and how to go on. A round is solved from the round before it
/// and its packs, so it can be solved again whatever its file holds.
const ROUND_HINT: &str = "the command does not replace it, and it solves the round again after \
                          the file is moved away";

/// Returns the error of a round file that is refused: what is wrong with
/// it, and the hint of [`ROUND_HINT`].
fn refused_round(dir: &IterationDir, name: &str, wrong: &str) -> CliError {
    CliError::Work {
        path: shown(&dir.file(name)),
        reason: format!("{wrong}; {ROUND_HINT}"),
    }
}

/// Returns the error of a round file that cannot be read as the round
/// file of this iteration.
fn bad_round(dir: &IterationDir, name: &str, reason: &str) -> CliError {
    let wrong = format!("the file is not the round file of this iteration: {reason}");
    refused_round(dir, name, &wrong)
}

/// Reads the file of a round, or returns `None` if the round is not solved
/// yet. A file that does not fit the iteration is an error.
fn load_round(
    dir: &IterationDir,
    iteration: &Iteration,
    number: u32,
) -> Result<Option<RoundFile>, CliError> {
    let name = round_name(number, "json");
    let Some(bytes) = dir.read(&name, round_limit(iteration))? else {
        return Ok(None);
    };
    let file: RoundFile = serde_json::from_slice(&bytes)
        .map_err(|error| bad_round(dir, &name, &quoted(&error.to_string())))?;
    // The file is the one that its round wrote, byte for byte.
    if !is_sealed(&bytes, file.checksum) {
        let wrong = "the file is not what its round wrote: its bytes do not have the checksum \
                     that it states";
        return Err(refused_round(dir, &name, wrong));
    }
    let lines = iteration.lines();
    let weights = |range: &Vec<f64>| {
        range.len() == ranges::CLASSES && range.iter().all(|weight| (0.0..=1.0).contains(weight))
    };
    let fitting = file.schema == SCHEMA
        && file.kind == "round"
        && file.iteration_crc == dir.crc()
        && file.round.number == number
        && file.round.lines.len() == lines.len()
        && file.plans.len() == lines.len()
        && file.mean_reach.len() == iteration.tree().len()
        && file.mean_reach.iter().flatten().all(weights)
        && file
            .round
            .lines
            .iter()
            .zip(lines)
            .all(|(view, line)| view.node == line.node());
    if !fitting {
        return Err(bad_round(dir, &name, "it holds another round"));
    }
    // The solutions of the round are the files that the round wrote.
    for (ending, written) in ["preflop.json", "mean.json"].iter().zip(file.solutions) {
        let solution = round_name(number, ending);
        let found = dir
            .read(&solution, round_limit(iteration))?
            .map(|bytes| crc32(&bytes));
        if found != Some(written) {
            return Err(CliError::Work {
                path: shown(&dir.file(&solution)),
                reason: format!(
                    "the file is missing or is not the file that round {number} wrote; the same \
                     command writes it again after {name} is moved away"
                ),
            });
        }
    }
    Ok(Some(file))
}

/// Returns the end of a round file with a checksum: its last field, the
/// end of the object and the end of the line.
fn seal(checksum: u32) -> String {
    format!(",\"checksum\":{checksum}}}\n")
}

/// Returns the text of a round file and sets the checksum of the round to
/// the one that the text states.
///
/// The file is the round as one line of JSON. Its last field is the
/// CRC-32 of every byte of the file before that field, from the opening
/// brace to the end of the field before it. [`is_sealed`] finds a changed
/// number, an added space and a byte more or less at the end. It is no
/// protection against an edit that also writes a new checksum.
fn sealed(round: &mut RoundFile) -> Result<String, CliError> {
    round.checksum = 0;
    let text = serde_json::to_string(round).map_err(|error| CliError::Store(error.to_string()))?;
    // The checksum is the last field of the round file.
    let Some(body) = text.strip_suffix(seal(0).trim_end()) else {
        return Err(CliError::Store(String::from(
            "a round file does not end with its checksum",
        )));
    };
    round.checksum = crc32(body.as_bytes());
    Ok(format!("{body}{}", seal(round.checksum)))
}

/// Returns `true` if the bytes of a round file are what [`sealed`] writes
/// for the checksum that the file states: they end with that checksum as
/// the last field, and it is the checksum of the bytes before it.
fn is_sealed(bytes: &[u8], checksum: u32) -> bool {
    bytes
        .strip_suffix(seal(checksum).as_bytes())
        .is_some_and(|body| crc32(body) == checksum)
}

/// Writes the file of a round and sets the checksum of the round.
fn save_round(
    dir: &IterationDir,
    iteration: &Iteration,
    round: &mut RoundFile,
) -> Result<(), CliError> {
    let text = sealed(round)?;
    write_bounded(
        dir,
        iteration,
        &round_name(round.round.number, "json"),
        &text,
    )
}

/// Writes a file of a round if it is within the limit with which a later
/// run reads it.
fn write_bounded(
    dir: &IterationDir,
    iteration: &Iteration,
    name: &str,
    text: &str,
) -> Result<(), CliError> {
    let limit = round_limit(iteration);
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > limit {
        return Err(CliError::Work {
            path: shown(&dir.file(name)),
            reason: format!("the file would have more than the {limit} bytes of its limit"),
        });
    }
    dir.write(name, text.as_bytes())
}

/// Checks, before anything is solved, that the largest job that a round
/// can ask for is within its memory limit: the job of every line that can
/// be solved, with every hand class in both ranges. The ranges of a line
/// grow from round to round at most to that. A run that solves nothing
/// does not ask: see [`iterate`].
fn check_memory(iteration: &Iteration, input: &Path) -> Result<(), CliError> {
    for line in iteration.lines() {
        if !(line.is_listed() && line.is_alone()) {
            continue;
        }
        let job = iteration.job(1, line, ["any", "any"], iteration.flops());
        let checked = job.and_then(|job| job.check_memory());
        if let Err(error) = checked {
            return Err(CliError::Work {
                path: shown(input),
                reason: format!(
                    "the line {} cannot be solved with every hand class in its ranges: {error}; \
                     raise postflop.solve.memory_limit, which may change between two runs, use a \
                     smaller tree in postflop.tree, or take the line out of the lines",
                    line.text()
                ),
            });
        }
    }
    Ok(())
}

/// Returns the error of a job of a line that cannot be set up.
fn job_error(round: u32, line: &FlopLine, reason: &str) -> CliError {
    CliError::PreflopLine(format!(
        "the job of the line {} in round {round} cannot be set up: {reason}",
        line.text()
    ))
}

/// Returns the job of a line for the ranges of a plan, on the flops of the
/// iteration that the ranges can be dealt on.
///
/// The memory of the job is not checked here. A job that is solved comes
/// from [`solvable_job`]. A job that only says which pack belongs to a
/// line needs no memory, so a run that is finished answers with any memory
/// limit.
fn job_of(
    iteration: &Iteration,
    round: u32,
    line: &FlopLine,
    plan: &Plan,
) -> Result<Job, CliError> {
    let failed = |reason: String| job_error(round, line, &reason);
    let range = |text: &str| {
        text.parse::<HandRange>()
            .map_err(|error| failed(error.to_string()))
    };
    let ranges = [range(&plan.out_of_position)?, range(&plan.in_position)?];
    let flops: Vec<[Card; 3]> = iteration
        .flops()
        .iter()
        .copied()
        .filter(|flop| ranges::fits(&ranges, *flop))
        .collect();
    let job = iteration
        .job(
            round,
            line,
            [&plan.out_of_position, &plan.in_position],
            &flops,
        )
        .map_err(|error| failed(error.to_string()))?;
    Ok(job)
}

/// Returns the job of [`job_of`] if it is within its memory limit: a job
/// that a run solves, or plans to solve.
fn solvable_job(
    iteration: &Iteration,
    round: u32,
    line: &FlopLine,
    plan: &Plan,
) -> Result<Job, CliError> {
    let job = job_of(iteration, round, line, plan)?;
    job.check_memory()
        .map_err(|error| job_error(round, line, &error.to_string()))?;
    Ok(job)
}

/// Reads the class values of the packs of a round, for every line with a
/// plan.
fn read_packs(
    dir: &IterationDir,
    iteration: &Iteration,
    prior: &RoundFile,
) -> Result<Vec<Option<ClassValues>>, CliError> {
    let sample = FlopSample::new(iteration.flops().len(), iteration.population());
    let mut stored = Vec::with_capacity(prior.plans.len());
    for (line, plan) in iteration.lines().iter().zip(&prior.plans) {
        let (Some(_), Some(sample)) = (plan, sample) else {
            stored.push(None);
            continue;
        };
        let path = dir.file(&line_name(prior.round.number, line, "pack"));
        let rejected = |reason: String| CliError::Pack {
            path: shown(&path),
            reason,
        };
        let reader = PackReader::open(&path).map_err(|error| rejected(error.to_string()))?;
        let library = Library::new(reader).map_err(|error| rejected(error.to_string()))?;
        let values = library
            .class_values(sample)
            .map_err(|error| rejected(error.to_string()))?;
        stored.push(Some(values));
    }
    Ok(stored)
}

/// Returns the arguments of `solve preflop` for the tree of an iteration.
///
/// The limit of the nodes is the number of nodes of the tree, and not
/// `preflop.max_nodes` of the iteration file. That limit may change between
/// two runs, and the solutions state the limit of their arguments: with the
/// number of nodes, a solution does not depend on it.
fn preflop_args(iteration: &Iteration) -> PreflopArgs {
    let config = iteration.tree().config();
    let sizes = config.sizes(0);
    let list = |sizes: Option<&[f64]>| RaiseList(sizes.map_or_else(Vec::new, <[f64]>::to_vec));
    let (position_edge, rake, rake_cap) = iteration.model();
    let (target, max_iterations) = iteration.preflop_limits();
    PreflopArgs {
        players: None,
        stack: None,
        stacks: Some(config.stacks().to_vec()),
        small_blind: config.small_blind(),
        big_blind: config.big_blind(),
        ante: config.ante(),
        straddle: None,
        limp: config.limp(),
        open_sizes: list(sizes.map(reisko_preflop::RaiseSizes::open)),
        three_bet_sizes: list(sizes.map(reisko_preflop::RaiseSizes::three_bet)),
        four_bet_sizes: list(sizes.map(reisko_preflop::RaiseSizes::four_bet)),
        per_caller: sizes.map_or(1.0, reisko_preflop::RaiseSizes::per_caller),
        no_all_in: !config.all_in(),
        max_nodes: u32::try_from(iteration.tree().len()).unwrap_or(u32::MAX),
        payouts: None,
        other_stacks: Vec::new(),
        position_edge,
        rake,
        rake_cap,
        target: Some(target),
        max_iterations: Some(max_iterations),
        deals: None,
        seed: None,
        threads: None,
        memory_limit: None,
        line: None,
        view: ViewArgs {
            json: true,
            pretty: false,
        },
    }
}

/// Decides what the next round does with a line: the ranges of its job, or
/// the reason why it stays modeled.
fn plan(
    iteration: &Iteration,
    number: u32,
    line: &FlopLine,
    reach: &Reach,
    kept: Option<&Plan>,
) -> Result<Result<Plan, &'static str>, CliError> {
    if !line.is_listed() {
        return Ok(Err("not_listed"));
    }
    if !line.is_alone() {
        return Ok(Err("same_pot_and_stack"));
    }
    // A line that was solved once stays solved, so that its values do not
    // jump between a pack and the model from round to round.
    if kept.is_none() && ranges::share_of_deals(reach) < iteration.min_reach() {
        return Ok(Err("reach_below_minimum"));
    }
    let held = |text: &String| text.parse::<HandRange>().ok();
    // The big blind, seat 1, is out of position after the flop.
    let weights = [
        (&reach[1], kept.and_then(|kept| held(&kept.out_of_position))),
        (&reach[0], kept.and_then(|kept| held(&kept.in_position))),
    ]
    .map(|(reach, kept)| ranges::job_weights(reach, iteration.min_weight(), kept.as_ref()));
    let [first, second] = weights.map(|weights| ranges::range_of(&weights));
    if first.is_empty() || second.is_empty() {
        return Ok(Err("no_hands"));
    }
    let plan = Plan {
        out_of_position: first.to_string(),
        in_position: second.to_string(),
    };
    let both = [first, second];
    if !iteration
        .flops()
        .iter()
        .any(|flop| ranges::fits(&both, *flop))
    {
        return Ok(Err("no_flops"));
    }
    // The job is set up once here, so that a plan is one that can run.
    solvable_job(iteration, number, line, &plan)?;
    Ok(Ok(plan))
}

/// Returns how far the exploitability of a strategy moves when every value
/// of a pack is moved by its standard error, in chips: the strategy is
/// evaluated once more with such values. It shows what the sample of flops
/// leaves open in the measure. Returns `None` if a pack has no sampling
/// error that can be relied on: it holds every flop, its sample has fewer
/// than ten flops, or a class of it has no stated error.
fn sampling_move(
    iteration: &Iteration,
    number: u32,
    stored: &[Option<ClassValues>],
    entries: &[Option<Entry>],
    strategy: &[Vec<f64>],
    exploitability: f64,
) -> Result<Option<f64>, CliError> {
    // The move is stated, and can stop the rounds, only if every pack
    // states an error that can be relied on.
    let packs: Vec<&ClassValues> = stored.iter().flatten().collect();
    if packs.is_empty() || !packs.iter().all(|classes| errors_are_stated(classes)) {
        return Ok(None);
    }
    let args = preflop_args(iteration);
    let model = preflop::model(&args)?;
    let mut coins = Coins(iteration.seed() ^ u64::from(number));
    let moved: Vec<Entry> = entries
        .iter()
        .zip(stored)
        .filter_map(|(entry, classes)| Some(entry.as_ref()?.moved(classes.as_ref()?, &mut coins)))
        .collect();
    let source = LineValues {
        entries: &moved,
        model: &model,
    };
    let (other, _) = preflop::solve_with(&args, &source, Some(strategy))?;
    Ok(Some(
        (other.reached().exploitability - exploitability).abs(),
    ))
}

/// How a round valued a line.
struct Valued<'a> {
    /// The class values of the pack of the line, if it has one.
    classes: Option<&'a ClassValues>,
    entry: Option<&'a Entry>,
    /// The file of that pack.
    pack: Option<String>,
    /// Why the line is modeled.
    reason: Option<String>,
}

/// Returns a line as the result shows it, for the ranges that the mean
/// strategy of the round brings to it.
fn line_view(
    iteration: &Iteration,
    line: &FlopLine,
    reach: &Reach,
    valued: &Valued<'_>,
) -> LineView {
    let big_blind = f64::from(iteration.tree().config().big_blind());
    let (classes, entry) = (valued.classes, valued.entry);
    LineView {
        node: line.node(),
        line: line.text().to_owned(),
        pot: line.pot(),
        stack: line.stack(),
        reach: ranges::share_of_deals(reach),
        values: String::from(match entry {
            Some(entry) if entry.is_solved(reach) => "solved",
            Some(_) => "partly_solved",
            None => "modeled",
        }),
        reason: valued.reason.clone(),
        pack: valued.pack.clone(),
        flops: classes.map_or(0, ClassValues::flops),
        sampling_error: classes
            .filter(|_| !iteration.flops_are_listed())
            .and_then(|classes| error_view(classes, big_blind)),
        // The big blind, seat 1, is out of position.
        modeled_share: [
            entry.map_or(1.0, |entry| entry.modeled_share(0, &reach[1])),
            entry.map_or(1.0, |entry| entry.modeled_share(1, &reach[0])),
        ],
        next: None,
    }
}

/// Returns every line that reaches the flop as the result shows it, and
/// what the next round does with it: the ranges of its job, if it is
/// solved. `at_flops` holds the ranges of the mean strategy at the lines.
fn lines_and_plans(
    iteration: &Iteration,
    number: u32,
    prior: Option<&RoundFile>,
    stored: &[Option<ClassValues>],
    all: &[Option<Entry>],
    at_flops: &[Reach],
) -> Result<(Vec<LineView>, Vec<Option<Plan>>), CliError> {
    let mut plans = Vec::with_capacity(at_flops.len());
    let mut lines = Vec::with_capacity(at_flops.len());
    for (index, (line, reach)) in iteration.lines().iter().zip(at_flops).enumerate() {
        let kept = prior.and_then(|prior| prior.plans[index].as_ref());
        let next = plan(iteration, number, line, reach, kept)?;
        let reason = match (&all[index], prior) {
            (Some(_), _) => None,
            (None, Some(prior)) => prior.round.lines[index].next.clone(),
            (None, None) => Some(String::from("first_round")),
        };
        let valued = Valued {
            classes: stored[index].as_ref(),
            entry: all[index].as_ref(),
            pack: all[index]
                .as_ref()
                .and(prior)
                .map(|prior| line_name(prior.round.number, line, "pack")),
            reason,
        };
        let mut view = line_view(iteration, line, reach, &valued);
        view.next = Some(match &next {
            Ok(_) => String::from("solve"),
            Err(reason) => String::from(*reason),
        });
        lines.push(view);
        plans.push(next.ok());
    }
    Ok((lines, plans))
}

/// Solves the preflop tree of a round with the values of the packs of the
/// round before, takes the mean of the strategies of all rounds, evaluates
/// it within the same values, and returns what the round found.
fn solve_round(
    dir: &IterationDir,
    iteration: &Iteration,
    number: u32,
    prior: Option<&RoundFile>,
    stored: &[Option<ClassValues>],
) -> Result<RoundFile, CliError> {
    let args = preflop_args(iteration);
    let model = preflop::model(&args)?;
    let all: Vec<Option<Entry>> = stored
        .iter()
        .map(|classes| classes.as_ref().map(Entry::new))
        .collect();
    let entries: Vec<Entry> = all.iter().flatten().cloned().collect();
    let source = LineValues {
        entries: &entries,
        model: &model,
    };
    let (output, _) = preflop::solve_with(&args, &source, None)?;
    let reach = ranges::node_reach(iteration, |node| output.frequencies(node))?;
    // The mean of the ranges of all rounds so far, at every node. Its
    // strategy is the mean of the strategies of the rounds, and its ranges
    // at the flops are the ranges of the jobs.
    let mean_reach = match prior {
        Some(prior) => ranges::moved(&prior.mean_reach, &reach, 1.0 / f64::from(number)),
        None => reach.clone(),
    };
    let strategy = ranges::strategy_of(iteration, &mean_reach);
    let (mean, _) = preflop::solve_with(&args, &source, Some(&strategy))?;
    let measured = mean.reached();
    let sampling = sampling_move(
        iteration,
        number,
        stored,
        &all,
        &strategy,
        measured.exploitability,
    )?;

    let at_flops = ranges::at_lines(iteration, &mean_reach);
    let before = prior.map(|prior| ranges::at_lines(iteration, &prior.mean_reach));
    let change = before
        .as_ref()
        .map(|before| ranges::change(before, &at_flops));
    let distance = before
        .as_ref()
        .map(|before| ranges::change(before, &ranges::at_lines(iteration, &reach)));

    let (mut lines, mut plans) =
        lines_and_plans(iteration, number, prior, stored, &all, &at_flops)?;

    let big_blind = f64::from(iteration.tree().config().big_blind());
    let exploitability = measured.exploitability / big_blind;
    let sampling = sampling.map(|moved| moved / big_blind);
    let stopped = stop(
        iteration,
        number,
        &entries,
        exploitability,
        sampling,
        &plans,
    );
    if stopped.is_some() {
        // No round follows, so nothing is solved for one.
        plans.fill(None);
        for line in &mut lines {
            line.next = None;
        }
    }
    let reached = output.reached();
    let round = Round {
        number,
        preflop: PreflopView {
            iterations: reached.iterations,
            converged: reached.converged,
            exploitability: reached.exploitability / big_blind,
        },
        exploitability,
        gains: measured.gains.map(|gain| gain / big_blind),
        change,
        distance,
        sampling,
        stopped: stopped.map(String::from),
        lines,
    };
    log(&round_line(&round));
    // The solutions are written before the round file, so that a round
    // file always has them.
    let mut solutions = [0; 2];
    for (index, (solution, ending)) in [(&output, "preflop.json"), (&mean, "mean.json")]
        .into_iter()
        .enumerate()
    {
        let mut text =
            serde_json::to_string(solution).map_err(|error| CliError::Store(error.to_string()))?;
        text.push('\n');
        write_bounded(dir, iteration, &round_name(number, ending), &text)?;
        solutions[index] = crc32(text.as_bytes());
    }
    Ok(RoundFile {
        schema: SCHEMA,
        kind: String::from("round"),
        iteration_crc: dir.crc(),
        round,
        mean_reach,
        plans,
        solutions,
        // The checksum is set when the file is written.
        checksum: 0,
    })
}

/// Decides whether the rounds stop after a round, and why.
///
/// The target can stop the rounds only in a round whose flops were valued
/// by packs: the first round is solved within the model alone, and its
/// exploitability says nothing about the flops. The sampling error stops
/// the rounds when the exploitability is above the target by no more than
/// one standard error of the values moves it: the sample cannot tell such
/// a strategy from one at the target.
///
/// A round within the model alone after which no line is solved stops the
/// rounds with `no_lines`, also with a round limit of 1: a second round
/// would repeat it, so the limit is not what ends the rounds.
fn stop(
    iteration: &Iteration,
    number: u32,
    entries: &[Entry],
    exploitability: f64,
    sampling: Option<f64>,
    plans: &[Option<Plan>],
) -> Option<&'static str> {
    stop_reason(
        (iteration.target(), iteration.rounds()),
        number,
        !entries.is_empty(),
        (exploitability, sampling),
        plans.iter().any(Option::is_some),
    )
}

/// Decides the stop of [`stop`] from its numbers: the target and the round
/// limit, the number of the round, whether a pack valued a line in it, its
/// exploitability with what one standard error moves it, and whether a
/// line is solved for the next round.
fn stop_reason(
    (target, limit): (f64, u32),
    number: u32,
    valued: bool,
    (exploitability, sampling): (f64, Option<f64>),
    solves: bool,
) -> Option<&'static str> {
    if valued && exploitability <= target {
        Some("target")
    } else if valued && sampling.is_some_and(|moved| exploitability - target <= moved) {
        Some("sampling_error")
    } else if !valued && !solves {
        Some("no_lines")
    } else if number >= limit {
        Some("round_limit")
    } else if !solves {
        Some("no_lines")
    } else {
        None
    }
}

/// Returns the sampling error of the values of a pack in big blinds, or
/// `None` for a pack that holds every flop of its set, which has none.
fn error_view(classes: &ClassValues, big_blind: f64) -> Option<ErrorView> {
    if classes.sample().is_complete() {
        return None;
    }
    let largest = Position::ALL
        .iter()
        .filter_map(|position| classes.largest_error(*position))
        .reduce(f64::max);
    let means: Vec<f64> = Position::ALL
        .iter()
        .filter_map(|position| classes.mean_error(*position))
        .collect();
    let count = f64::from(u8::try_from(means.len()).unwrap_or(u8::MAX));
    Some(ErrorView {
        largest: largest.map(|error| error / big_blind),
        mean: (!means.is_empty()).then(|| means.iter().sum::<f64>() / count / big_blind),
        without_error: Position::ALL.map(|position| {
            classes
                .unstated(position)
                .iter()
                .map(ToString::to_string)
                .collect()
        }),
        small_sample: classes.sample().is_small(),
    })
}

/// Returns `true` if the standard errors of a pack can carry a stop: the
/// sample is not too small, every class with a value has an error, and an
/// error is above 0.
fn errors_are_stated(classes: &ClassValues) -> bool {
    !classes.sample().is_small()
        && Position::ALL.iter().all(|position| {
            classes.unstated(*position).is_empty()
                && classes
                    .largest_error(*position)
                    .is_some_and(|error| error > 0.0)
        })
}

/// Writes what a round reached as one line.
fn round_line(round: &Round) -> String {
    let mut text = format!(
        "round {}: preflop solved in {} iterations; the mean strategy of the rounds is \
         exploitable by {:.5} big blinds within the values of the round",
        round.number, round.preflop.iterations, round.exploitability
    );
    if let (Some(change), Some(distance)) = (&round.change, &round.distance) {
        let _ = write!(
            text,
            "; its ranges changed by {:.5} on average, and the ranges of the solution of the \
             round are {:.5} from those of its flops",
            change.mean, distance.mean
        );
    }
    if let Some(moved) = round.sampling {
        let _ = write!(
            text,
            "; one standard error of the values moves the exploitability by {moved:.5}"
        );
    }
    text
}

impl IterateOutput {
    /// Writes the result as text: the rounds as a table, and the lines of
    /// the last round with how they were valued.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        let put = |text: &mut String, line: std::fmt::Arguments<'_>| {
            // Writing to a `String` cannot fail.
            let _ = writeln!(text, "{line}");
        };
        let flops = &self.flops;
        let chosen = match (flops.chosen, flops.seed) {
            ("sample", Some(seed)) => format!(
                "a sample of {} of {} flops with the seed {seed}",
                flops.count, flops.population
            ),
            ("list", _) => format!(
                "a list of {}, for which no sampling error is stated",
                counted(flops.count)
            ),
            _ => format!("all {} flops", flops.count),
        };
        put(
            &mut text,
            format_args!("iteration {} in {}", self.name, self.work),
        );
        put(&mut text, format_args!("flops: {chosen}"));
        put(&mut text, format_args!("stopped: {}", self.stopped_text()));
        self.write_rounds(&mut text);
        if let Some(round) = self.rounds.last() {
            put(&mut text, format_args!("lines of round {}:", round.number));
            for line in &round.lines {
                line.write(&mut text);
            }
        }
        if let Some(strategy) = &self.strategy {
            put(
                &mut text,
                format_args!("mean preflop strategy of all rounds: {strategy}"),
            );
        }
        text
    }
}

/// Returns a number of flops with its noun, such as `1 flop` or `3 flops`.
fn counted(flops: usize) -> String {
    if flops == 1 {
        String::from("1 flop")
    } else {
        format!("{flops} flops")
    }
}

impl IterateOutput {
    /// Returns why the rounds stopped, as a sentence.
    fn stopped_text(&self) -> String {
        match self.stopped.as_deref() {
            Some("target") => format!(
                "the mean strategy is exploitable by at most the target of {} big blinds, \
                 within the values of the last round",
                self.target
            ),
            Some("sampling_error") => format!(
                "the mean strategy is above the target of {} big blinds by no more than one \
                 standard error of the values moves its exploitability; more rounds do not \
                 help, more flops do",
                self.target
            ),
            Some("round_limit") => self.limit_text(),
            Some("no_lines") if self.rounds.len() <= 1 => {
                String::from("no line is solved, so a second round would repeat the first")
            }
            Some("no_lines") => String::from("no line is solved for another round"),
            _ => String::from("not yet; the run is not complete"),
        }
    }

    /// Returns the sentence for the rounds that stopped at their limit. It
    /// says about the target only what the numbers of the last round say:
    /// a round within the model alone is not compared with the target.
    fn limit_text(&self) -> String {
        let limit = match self.round_limit {
            1 => String::from("the limit of 1 round was reached"),
            limit => format!("the limit of {limit} rounds was reached"),
        };
        let Some(last) = self.rounds.last() else {
            return limit;
        };
        if last.lines.iter().all(|line| line.pack.is_none()) {
            format!(
                "{limit}; no pack valued a line in the last round, so its exploitability is \
                 that of a solve within the model and is not compared with the target of {} big \
                 blinds",
                self.target
            )
        } else if last.exploitability > self.target {
            format!(
                "{limit}, and the mean strategy is exploitable by more than the target of {} big \
                 blinds",
                self.target
            )
        } else {
            limit
        }
    }

    /// Writes the rounds as a table, with what its columns mean and how
    /// far the result is from the ranges of its flops.
    fn write_rounds(&self, text: &mut String) {
        let put = |text: &mut String, line: std::fmt::Arguments<'_>| {
            // Writing to a `String` cannot fail.
            let _ = writeln!(text, "{line}");
        };
        put(
            text,
            format_args!(
                "round  exploitability  gains by seat     change  largest  distance  largest  \
                 one error"
            ),
        );
        let number = |change: Option<&Change>, mean: bool| {
            change.map_or_else(
                || String::from("-"),
                |change| format!("{:.5}", if mean { change.mean } else { change.largest }),
            )
        };
        for round in &self.rounds {
            put(
                text,
                format_args!(
                    "{:>5}  {:>14.5}  {:>7.5} {:>7.5}  {:>7}  {:>7}  {:>8}  {:>7}  {:>9}",
                    round.number,
                    round.exploitability,
                    round.gains[0],
                    round.gains[1],
                    number(round.change.as_ref(), true),
                    number(round.change.as_ref(), false),
                    number(round.distance.as_ref(), true),
                    number(round.distance.as_ref(), false),
                    round
                        .sampling
                        .map_or_else(|| String::from("-"), |moved| format!("{moved:.5}")),
                ),
            );
        }
        for note in [
            "exploitability: of the mean of the preflop strategies of all rounds so far, within \
             the values of the round, in big blinds; the gains of the two seats are next to it",
            "change: of the ranges of that mean strategy since the round before, on average and \
             at most",
            "distance: of the ranges of the preflop solution of the round from the ranges of its \
             flops",
            "one error: the move of the exploitability when every value moves by its standard \
             error",
        ] {
            put(text, format_args!("{note}"));
        }
        if let (Some(change), Some(round)) = (&self.remaining_change, self.rounds.last()) {
            put(
                text,
                format_args!(
                    "the flops of round {} were solved for the mean strategy of the round \
                     before; the ranges of the result are {:.5} on average and {:.5} at most \
                     from those",
                    round.number, change.mean, change.largest
                ),
            );
        }
    }
}

impl ErrorView {
    /// Writes the sampling error of a line, and what limits it.
    fn write(&self, text: &mut String) {
        match (self.largest, self.mean) {
            (Some(largest), Some(mean)) => {
                let _ = write!(
                    text,
                    "; sampling error {largest:.4} at most and {mean:.4} on average, in big blinds"
                );
            }
            _ => text.push_str("; no sampling error can be stated from this sample"),
        }
        let [first, second] = &self.without_error;
        let named: Vec<&str> = first.iter().chain(second).map(String::as_str).collect();
        if !named.is_empty() && self.largest.is_some() {
            let _ = write!(
                text,
                "; {} and {} classes of the two players show no spread in the sample and have \
                 no stated error: {}",
                first.len(),
                second.len(),
                named.join(" ")
            );
        }
        if self.small_sample && self.largest.is_some() {
            text.push_str(
                "; warning: the sample has fewer than 10 flops, and a stated error is too small",
            );
        }
    }
}

impl LineView {
    /// Writes how the line was valued.
    fn write(&self, text: &mut String) {
        let mut valued = match (self.values.as_str(), &self.pack) {
            ("modeled", _) | (_, None) => format!(
                "modeled ({})",
                self.reason
                    .as_deref()
                    .unwrap_or("no pack")
                    .replace('_', " ")
            ),
            (values, Some(pack)) => format!(
                "{} from {pack} with {}",
                values.replace('_', " "),
                counted(self.flops)
            ),
        };
        if let Some(error) = &self.sampling_error {
            error.write(&mut valued);
        }
        if self.pack.is_some() {
            let _ = write!(
                valued,
                "; {:.2} and {:.2} percent of the ranges valued by the model",
                100.0 * self.modeled_share[0],
                100.0 * self.modeled_share[1]
            );
        }
        let _ = writeln!(
            text,
            "  {}: pot {}, stack {}, {:.2} percent of the deals: {valued}",
            self.line,
            self.pot,
            self.stack,
            100.0 * self.reach
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_of_a_stop_follows_from_the_numbers_of_the_round() {
        // A target of 0.01 big blinds and a limit of 3 rounds.
        let reason = |number, valued, exploitability, sampling, solves| {
            stop_reason(
                (0.01, 3),
                number,
                valued,
                (exploitability, sampling),
                solves,
            )
        };
        // A round within the model alone never stops at the target.
        assert_eq!(reason(1, false, 0.0001, None, true), None);
        assert_eq!(reason(2, true, 0.0001, None, true), Some("target"));
        assert_eq!(reason(2, true, 0.01, None, true), Some("target"));
        assert_eq!(reason(2, true, 0.02, None, true), None);
        // One standard error of the values hides the rest.
        let hidden = reason(2, true, 0.02, Some(0.01), true);
        assert_eq!(hidden, Some("sampling_error"));
        assert_eq!(reason(2, true, 0.02, Some(0.009), true), None);
        assert_eq!(reason(1, false, 0.02, Some(0.5), true), None);
        // The limit, also within the target in a round without packs.
        assert_eq!(reason(3, true, 0.02, None, true), Some("round_limit"));
        assert_eq!(reason(3, false, 0.0001, None, true), Some("round_limit"));
        assert_eq!(reason(3, true, 0.0001, None, true), Some("target"));
        // No line is solved: the reason of a first round also at its
        // limit, and the limit comes first once a pack valued a line.
        assert_eq!(reason(1, false, 0.0001, None, false), Some("no_lines"));
        assert_eq!(reason(3, false, 0.0001, None, false), Some("no_lines"));
        assert_eq!(reason(2, true, 0.02, None, false), Some("no_lines"));
        assert_eq!(reason(3, true, 0.02, None, false), Some("round_limit"));
        let one = stop_reason((0.01, 1), 1, false, (0.0001, None), false);
        assert_eq!(one, Some("no_lines"));
        let limit = stop_reason((0.01, 1), 1, false, (0.0001, None), true);
        assert_eq!(limit, Some("round_limit"));
    }

    /// Returns a small round file: one node, no line.
    fn small_file() -> RoundFile {
        RoundFile {
            schema: SCHEMA,
            kind: String::from("round"),
            iteration_crc: 7,
            round: Round {
                number: 2,
                preflop: PreflopView {
                    iterations: 40,
                    converged: true,
                    exploitability: 0.25,
                },
                exploitability: 0.5,
                gains: [0.75, 0.25],
                change: None,
                distance: None,
                sampling: None,
                stopped: Some(String::from("round_limit")),
                lines: Vec::new(),
            },
            mean_reach: vec![[vec![1.0, 0.5], vec![0.25]]],
            plans: Vec::new(),
            solutions: [11, 12],
            checksum: 0,
        }
    }

    /// The checksum of the file of [`small_file`].
    const PINNED: u32 = 1_492_742_081;

    #[test]
    fn the_solves_of_a_round_have_the_number_of_nodes_as_their_limit() {
        // The limit of the iteration file is not what a solution states.
        let text = |limit: &str| {
            r#"{
                "schema": 1,
                "name": "nodes",
                "preflop": { "stacks": [2000, 2000]LIMIT },
                "postflop": { "tree": { "max_raises": 0 } },
                "flops": ["Ks 7d 4c"],
                "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
            }"#
            .replace("LIMIT", limit)
        };
        let plain = Iteration::parse(&text("")).unwrap();
        let nodes = plain.tree().len();
        assert_eq!(plain.tree().config().max_nodes(), 10_000);
        assert_eq!(
            preflop_args(&plain).max_nodes,
            u32::try_from(nodes).unwrap()
        );
        let other = Iteration::parse(&text(", \"max_nodes\": 500")).unwrap();
        assert_eq!(other.tree().config().max_nodes(), 500);
        assert_eq!(
            preflop_args(&other).max_nodes,
            u32::try_from(nodes).unwrap()
        );
    }

    #[test]
    fn the_classes_without_an_error_are_named_in_one_line() {
        let mut view = ErrorView {
            largest: Some(0.5),
            mean: Some(0.25),
            without_error: [
                vec![String::from("AKo")],
                vec![String::from("22"), String::from("72o")],
            ],
            small_sample: false,
        };
        let mut text = String::new();
        view.write(&mut text);
        assert_eq!(
            text,
            "; sampling error 0.5000 at most and 0.2500 on average, in big blinds; 1 and 2 \
             classes of the two players show no spread in the sample and have no stated error: \
             AKo 22 72o"
        );
        // A small sample adds its warning, and a line without such classes
        // does not name any.
        view.small_sample = true;
        view.without_error = [Vec::new(), Vec::new()];
        let mut text = String::new();
        view.write(&mut text);
        assert_eq!(
            text,
            "; sampling error 0.5000 at most and 0.2500 on average, in big blinds; warning: the \
             sample has fewer than 10 flops, and a stated error is too small"
        );
        // Without any error, the line says so and names no class.
        view.largest = None;
        view.mean = None;
        view.without_error = [vec![String::from("AKo")], Vec::new()];
        let mut text = String::new();
        view.write(&mut text);
        assert_eq!(text, "; no sampling error can be stated from this sample");
    }

    #[test]
    fn a_round_file_states_the_checksum_of_its_bytes() {
        let mut file = small_file();
        let text = sealed(&mut file).unwrap();
        // The format is pinned: one line, the checksum as the last field,
        // and the CRC-32 of the bytes before the field in it.
        let body = "{\"schema\":1,\"kind\":\"round\",\"iteration_crc\":7,\"round\":{\"round\":2,\
                    \"preflop\":{\"iterations\":40,\"converged\":true,\"exploitability\":0.25},\
                    \"exploitability\":0.5,\"gains\":[0.75,0.25],\"change\":null,\
                    \"distance\":null,\"sampling\":null,\"stopped\":\"round_limit\",\
                    \"lines\":[]},\"mean_reach\":[[[1.0,0.5],[0.25]]],\"plans\":[],\
                    \"solutions\":[11,12]";
        assert_eq!(file.checksum, crc32(body.as_bytes()));
        assert_eq!(file.checksum, PINNED);
        assert_eq!(text, format!("{body},\"checksum\":{PINNED}}}\n"));
        assert!(is_sealed(text.as_bytes(), file.checksum));
        // The file is read back to the same round, and the same round is
        // written to the same text.
        let mut read: RoundFile = serde_json::from_str(&text).unwrap();
        assert_eq!(read, file);
        assert_eq!(sealed(&mut read).unwrap(), text);

        // A changed number, a changed reason and an added space each give
        // a file that reads as a round and does not have its checksum.
        for (from, to) in [
            ("[[[1.0,0.5]", "[[[1.0,0.4]"),
            ("\"round_limit\"", "\"target\""),
            ("\"exploitability\":0.5", "\"exploitability\":0.001"),
            ("\"solutions\":[11,12]", "\"solutions\":[11,13]"),
            ("\"plans\":[]", "\"plans\": []"),
            ("}\n", " }\n"),
        ] {
            let changed = text.replacen(from, to, 1);
            assert_ne!(changed, text, "{from}");
            let read: RoundFile = serde_json::from_str(&changed).unwrap();
            assert!(!is_sealed(changed.as_bytes(), read.checksum), "{from}");
        }
        // No bit of the file can change alone: the file is then no round
        // file, or it does not have the checksum that it states.
        for place in 0..text.len() {
            for bit in 0..8 {
                let mut changed = text.clone().into_bytes();
                changed[place] ^= 1 << bit;
                let read = serde_json::from_slice::<RoundFile>(&changed);
                let taken = read.is_ok_and(|read| is_sealed(&changed, read.checksum));
                assert!(!taken, "byte {place}, bit {bit}");
            }
        }
        // Nor can a byte go or come at the end.
        let cut = &text.as_bytes()[..text.len() - 1];
        assert!(!is_sealed(cut, file.checksum));
        let longer = format!("{text}\n");
        assert!(!is_sealed(longer.as_bytes(), file.checksum));
        // A file with the checksum of other bytes.
        let other = text.replacen(&PINNED.to_string(), "1", 1);
        let read: RoundFile = serde_json::from_str(&other).unwrap();
        assert_eq!(read.checksum, 1);
        assert!(!is_sealed(other.as_bytes(), read.checksum));
    }

    #[test]
    fn a_round_file_is_within_the_limit_with_which_it_is_read() {
        // A tree with three sizes at each level.
        let iteration = Iteration::parse(
            r#"{
                "schema": 1,
                "name": "wide",
                "preflop": {
                    "stacks": [40000000, 40000000],
                    "open_sizes": [2, 2.5, 3],
                    "three_bet_sizes": [2.5, 3, 3.5],
                    "four_bet_sizes": [2.2, 2.5, 3]
                },
                "postflop": { "tree": { "max_raises": 0 } },
                "flops": ["Ks 7d 4c"],
                "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
            }"#,
        )
        .unwrap();
        let (nodes, lines) = (iteration.tree().len(), iteration.lines().len());
        assert!(nodes > 100 && lines > 20, "{nodes} nodes, {lines} lines");

        // The largest round file of this tree: every number with as many
        // digits as a number has, every range with the longest notation,
        // every line with every text at its longest.
        let number = 1.234_567_890_123_456_7e-5;
        assert!(serde_json::to_string(&number).unwrap().len() >= 22);
        let names = vec![String::from("AKo"); 169];
        let view = LineView {
            node: usize::MAX,
            line: "all_in:4000000000,".repeat(8),
            pot: u32::MAX,
            stack: u32::MAX,
            reach: number,
            values: String::from("partly_solved"),
            reason: Some(String::from("reach_below_minimum")),
            pack: Some(String::from("round-999.line-4294967295.pack")),
            flops: 1_755,
            sampling_error: Some(ErrorView {
                largest: Some(number),
                mean: Some(number),
                without_error: [names.clone(), names],
                small_sample: false,
            }),
            modeled_share: [number, number],
            next: Some(String::from("reach_below_minimum")),
        };
        let file = RoundFile {
            schema: SCHEMA,
            kind: String::from("round"),
            iteration_crc: u32::MAX,
            round: Round {
                number: 999,
                preflop: PreflopView {
                    iterations: u64::MAX,
                    converged: false,
                    exploitability: number,
                },
                exploitability: number,
                gains: [number, number],
                change: Some(Change {
                    largest: number,
                    mean: number,
                }),
                distance: Some(Change {
                    largest: number,
                    mean: number,
                }),
                sampling: Some(number),
                stopped: Some(String::from("sampling_error")),
                lines: vec![view; lines],
            },
            mean_reach: vec![[vec![number; 169], vec![number; 169]]; nodes],
            plans: vec![
                Some(Plan {
                    out_of_position: "x".repeat(65_536),
                    in_position: "x".repeat(65_536),
                });
                lines
            ],
            solutions: [u32::MAX; 2],
            checksum: u32::MAX,
        };
        let written = u64::try_from(serde_json::to_string(&file).unwrap().len()).unwrap();
        let limit = round_limit(&iteration);
        assert!(written <= limit, "{written} bytes against {limit}");
        // The limit is not far above what such a file has.
        assert!(written * 2 > limit, "{written} bytes against {limit}");

        // The limit follows the tree. For a tree at the bounds of the
        // file, with 16 sizes at each level, 26,213 nodes and 4,368 lines,
        // it is 940 MB. Such a tree is read, and its round files are large.
        assert_eq!(limit, limit_for(nodes, lines));
        assert_eq!(limit_for(0, 0), 1 << 20);
        assert_eq!(limit_for(1, 0) - limit_for(0, 0), 10_816);
        assert_eq!(limit_for(0, 1) - limit_for(0, 0), 150_000);
        assert_eq!(limit_for(26_213, 4_368), 939_768_384);
    }
}
