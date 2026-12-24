//! The command `iterate`: solve preflop and the flops in turn until the
//! ranges at the flops stop changing.
//!
//! A round solves the preflop tree of two players. The first round values
//! the lines that reach the flop with the model. Every later round values
//! a line with the pack that the round before solved for the ranges of that
//! line. The rounds stop when the ranges change by less than the tolerance,
//! when they change by less than the sampling error of the flops can
//! explain, or at the round limit.
//!
//! Everything is kept in the directory of the iteration: see [`dir`]. A
//! run that was stopped goes on from what the directory holds, and a run
//! that is finished answers from it without solving.
//!
//! The result depends only on the iteration file. It does not depend on
//! the number of threads, on the number of runs or on the date.

mod dir;
mod ranges;

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write as _};
use std::path::Path;

use reisko_cards::Card;
use reisko_cli::{FlopLine, Iteration, Job, MAX_ITERATION_BYTES};
use reisko_ranges::HandRange;
use reisko_reader::PackReader;
use reisko_store::Pack;
use reisko_study::{ClassValues, FlopSample, Library};
use reisko_tree::Position;
use serde::{Deserialize, Serialize};

use self::dir::IterationDir;
use self::ranges::{Change, Coins, Entry, LineValues, Reach, flop_ranges};
use crate::SCHEMA;
use crate::cli::{
    GenerateArgs, IterateArgs, OutputArgs, PreflopArgs, ResumeArgs, RunArgs, ViewArgs,
};
use crate::error::CliError;
use crate::generate;
use crate::packs::quoted;
use crate::preflop::{self, RaiseList};
use crate::work::{SOLVER_VERSION, blocks_per_flop, part_limit, present, shown};

/// The largest round file in bytes that is read. A round file holds 338
/// numbers and two ranges for every line that reaches the flop.
const MAX_ROUND_BYTES: u64 = 64 << 20;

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
    /// The largest error of a class of either player.
    largest: f64,
    /// The mean over the classes, each with its share of the deals, and
    /// over the two players.
    mean: f64,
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
    preflop: PreflopView,
    /// How far the ranges of the jobs are from those of the round before.
    change: Option<Change>,
    /// How far the ranges of the preflop solution of the round are from
    /// the ranges that its flops were solved for.
    distance: Option<Change>,
    /// How far the ranges of the jobs move when every value of a pack is
    /// moved by its standard error.
    sampling_change: Option<Change>,
    /// Why the rounds stop here: `converged`, `sampling_error`,
    /// `round_limit` or `no_lines`.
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
    /// For every line, how often each hand class of each seat takes it in
    /// the preflop solution of the round.
    ranges: Vec<Reach>,
    /// For every line, the ranges that the jobs of the round are made
    /// from: the mean of `ranges` over the rounds so far.
    job_ranges: Vec<Reach>,
    /// For every line, the ranges of the job that solves it for the next
    /// round, if it is solved.
    plans: Vec<Option<Plan>>,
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
    tolerance: f64,
    round_limit: u32,
    flops: FlopsView,
    rounds: Vec<Round>,
    /// The file with the preflop solution of the last round.
    preflop: Option<String>,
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
    let input_file = crate::input::file_name(&args.input);
    let dir = IterationDir::open(&args.work, &iteration, &input_file, args.date.as_deref())?;
    let mut budget = args.max_flops;
    let mut rounds: Vec<RoundFile> = Vec::new();
    loop {
        let number = u32::try_from(rounds.len() + 1).unwrap_or(u32::MAX);
        let round = if let Some(round) = load_round(&dir, &iteration, number)? {
            round
        } else {
            let prior = rounds.last();
            let stored = match prior {
                Some(prior) => {
                    if !ensure_packs(&dir, &iteration, prior, args, &mut budget)? {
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
            let round = solve_round(&dir, &iteration, number, prior, &stored)?;
            save_round(&dir, &round)?;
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
        preflop: last.map(|round| shown(&dir.file(&round_name(round.number, "preflop.json")))),
        stopped,
        tolerance: iteration.tolerance(),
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

/// Returns the error of a round file that cannot be used.
fn bad_round(dir: &IterationDir, name: &str, reason: &str) -> CliError {
    CliError::Work {
        path: shown(&dir.file(name)),
        reason: format!(
            "the file is not the round file of this iteration: {reason}; the command does not \
             replace it"
        ),
    }
}

/// Reads the file of a round, or returns `None` if the round is not solved
/// yet. A file that does not fit the iteration is an error.
fn load_round(
    dir: &IterationDir,
    iteration: &Iteration,
    number: u32,
) -> Result<Option<RoundFile>, CliError> {
    let name = round_name(number, "json");
    let Some(bytes) = dir.read(&name, MAX_ROUND_BYTES)? else {
        return Ok(None);
    };
    let file: RoundFile = serde_json::from_slice(&bytes)
        .map_err(|error| bad_round(dir, &name, &quoted(&error.to_string())))?;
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
        && file.ranges.len() == lines.len()
        && file.job_ranges.len() == lines.len()
        && file.ranges.iter().flatten().all(weights)
        && file.job_ranges.iter().flatten().all(weights)
        && file
            .round
            .lines
            .iter()
            .zip(lines)
            .all(|(view, line)| view.node == line.node());
    if !fitting {
        return Err(bad_round(dir, &name, "it holds another round"));
    }
    Ok(Some(file))
}

/// Writes the file of a round.
fn save_round(dir: &IterationDir, round: &RoundFile) -> Result<(), CliError> {
    let mut text =
        serde_json::to_string_pretty(round).map_err(|error| CliError::Store(error.to_string()))?;
    text.push('\n');
    dir.write(&round_name(round.round.number, "json"), text.as_bytes())
}

/// Returns the job of a line for the ranges of a plan, on the flops of the
/// iteration that the ranges can be dealt on.
fn job_of(
    iteration: &Iteration,
    round: u32,
    line: &FlopLine,
    plan: &Plan,
) -> Result<Job, CliError> {
    let failed = |reason: String| {
        CliError::PreflopLine(format!(
            "the job of the line {} in round {round} cannot be set up: {reason}",
            line.text()
        ))
    };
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
    iteration
        .job(
            round,
            line,
            [&plan.out_of_position, &plan.in_position],
            &flops,
        )
        .map_err(|error| failed(error.to_string()))
}

/// Returns `Ok(true)` if a file is the complete pack of a job, `Ok(false)`
/// if nothing has its path, and the reason if something else is there.
///
/// The pack is read in full and checked like every pack: its structure,
/// the checksums of its blocks and the content hashes. It must state the
/// job, this version of the solver and every flop with all of its blocks.
/// A pack that `reisko merge` put together from parts passes like one that
/// this command generated. The date of the pack is not compared.
fn pack_in_place(job: &Job, path: &Path) -> Result<bool, String> {
    if !present(path) {
        return Ok(false);
    }
    let flops = job.flops();
    let count = u64::try_from(flops.len()).unwrap_or(u64::MAX);
    let regular = std::fs::symlink_metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .ok_or("it is not a regular file")?;
    if regular.len() > part_limit(job).saturating_mul(count) {
        return Err(String::from("it is larger than the pack of the job can be"));
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let pack = Pack::parse(&bytes).map_err(|error| error.to_string())?;
    let info = pack.manifest().info();
    if info.settings() != &job.to_value() {
        return Err(String::from("it is the pack of another job"));
    }
    if info.solver_version() != SOLVER_VERSION {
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

/// Makes sure that every line that a round plans to solve has its pack:
/// a pack that is in place is taken, and any other is generated, or its
/// generation is resumed. Returns `false` if the limit of the flops of
/// this run stopped the generation, or if the run only writes the jobs and
/// a pack is missing.
fn ensure_packs(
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
        let job = job_of(iteration, round, line, plan)?;
        let pack = dir.file(&line_name(round, line, "pack"));
        let found = pack_in_place(&job, &pack).map_err(|reason| CliError::Pack {
            path: shown(&pack),
            reason: format!(
                "{reason}; the file is not the pack of the line {} in round {round}, and the \
                 command does not replace it; move it away",
                line.text()
            ),
        })?;
        if found {
            continue;
        }
        if *budget == Some(0) {
            return Ok(false);
        }
        // The job file is written again if it is not the job of the plan.
        let job_name = line_name(round, line, "json");
        let text = job.to_json();
        let limit = u64::try_from(reisko_cli::MAX_JOB_BYTES).unwrap_or(u64::MAX);
        if dir.read(&job_name, limit).ok().flatten().as_deref() != Some(text.as_bytes()) {
            dir.write(&job_name, text.as_bytes())?;
        }
        dir.check()?;
        if args.jobs_only {
            log(&format!(
                "round {round}: the line {} needs the pack {} of the job {}",
                line.text(),
                shown(&pack),
                shown(&dir.file(&job_name))
            ));
            missing = true;
            continue;
        }
        log(&format!(
            "round {round}: solving the flops of the line {}",
            line.text()
        ));
        let run = RunArgs {
            threads: args.threads,
            max_flops: *budget,
            strict: false,
            overwrite: false,
            keep_work: false,
            output: OutputArgs { pretty: false },
        };
        let mut work = pack.clone().into_os_string();
        work.push(crate::work::WORK_SUFFIX);
        let work = std::path::PathBuf::from(work);
        // A work directory with a state is that of a job that was started.
        let output = if present(&work.join("state.json")) {
            generate::resume(&ResumeArgs {
                work,
                out: Some(pack),
                run,
            })?
        } else {
            generate::generate(&GenerateArgs {
                job: dir.file(&job_name),
                out: pack,
                work: Some(work),
                date: Some(dir.state.date.clone()),
                run,
            })?
        };
        if let Some(left) = budget.as_mut() {
            let solved = u64::try_from(output.solved_in_this_run()).unwrap_or(u64::MAX);
            *left = left.saturating_sub(solved);
        }
        if !output.is_complete() {
            return Ok(false);
        }
    }
    Ok(!missing)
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
        max_nodes: u32::try_from(config.max_nodes()).unwrap_or(u32::MAX),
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
    job_of(iteration, number, line, &plan)?;
    Ok(Ok(plan))
}

/// Returns how far the ranges of a round move when every value of a pack
/// is moved by its standard error: one more preflop solve with such
/// values, compared with the ranges of the round. It shows what the sample
/// of flops leaves open in the ranges. Returns `None` if no value has a
/// sampling error.
fn sampling_change(
    iteration: &Iteration,
    number: u32,
    stored: &[Option<ClassValues>],
    entries: &[Option<Entry>],
    reach: &[Reach],
) -> Result<Option<Change>, CliError> {
    let sampled = stored.iter().flatten().any(|classes| {
        Position::ALL.iter().any(|position| {
            classes
                .largest_error(*position)
                .is_some_and(|error| error > 0.0)
        })
    });
    if !sampled {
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
    let (other, _) = preflop::solve_with(&args, &source)?;
    Ok(Some(ranges::change(
        reach,
        &flop_ranges(iteration, &other)?,
    )))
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

/// Returns a line as the result shows it, for the ranges that the preflop
/// solution of the round brings to it.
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

/// Solves the preflop tree of a round with the values of the packs of the
/// round before, and returns what the round found.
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
    let (output, _) = preflop::solve_with(&args, &source)?;
    let reach = flop_ranges(iteration, &output)?;
    // The jobs are solved for the mean of the ranges of all rounds so far.
    let share = 1.0 / f64::from(number);
    let job_ranges = match prior {
        Some(prior) => ranges::moved(&prior.job_ranges, &reach, share),
        None => reach.clone(),
    };
    let change = prior.map(|prior| ranges::change(&prior.job_ranges, &job_ranges));
    let distance = prior.map(|prior| ranges::change(&prior.job_ranges, &reach));
    let sampling_change = sampling_change(iteration, number, stored, &all, &reach)?.map(|moved| {
        // The mean of the rounds moves by its share of what one round moves.
        Change {
            largest: moved.largest * share,
            mean: moved.mean * share,
        }
    });

    let big_blind = f64::from(iteration.tree().config().big_blind());
    let mut plans = Vec::with_capacity(reach.len());
    let mut lines = Vec::with_capacity(reach.len());
    for (index, (line, reach)) in iteration.lines().iter().zip(&reach).enumerate() {
        let kept = prior.and_then(|prior| prior.plans[index].as_ref());
        let next = plan(iteration, number, line, &job_ranges[index], kept)?;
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

    let reached = output.reached();
    let tolerance = iteration.tolerance();
    let stopped = match (&change, &sampling_change) {
        (Some(change), _) if change.mean <= tolerance => Some("converged"),
        (Some(change), Some(sampling)) if change.mean <= sampling.mean => Some("sampling_error"),
        _ if number >= iteration.rounds() => Some("round_limit"),
        _ if plans.iter().all(Option::is_none) => Some("no_lines"),
        _ => None,
    };
    if stopped.is_some() {
        // No round follows, so nothing is solved for one.
        plans.fill(None);
        for line in &mut lines {
            line.next = None;
        }
    }
    let round = Round {
        number,
        preflop: PreflopView {
            iterations: reached.iterations,
            converged: reached.converged,
            exploitability: reached.exploitability / big_blind,
        },
        change,
        distance,
        sampling_change,
        stopped: stopped.map(String::from),
        lines,
    };
    log(&round_line(&round));
    // The preflop solution is written before the round file, so that a
    // round file always has its solution.
    let mut solution =
        serde_json::to_string(&output).map_err(|error| CliError::Store(error.to_string()))?;
    solution.push('\n');
    dir.write(&round_name(number, "preflop.json"), solution.as_bytes())?;
    Ok(RoundFile {
        schema: SCHEMA,
        kind: String::from("round"),
        iteration_crc: dir.crc(),
        round,
        ranges: reach,
        job_ranges,
        plans,
    })
}

/// Returns the sampling error of the values of a pack in big blinds, or
/// `None` if the sample states none.
fn error_view(classes: &ClassValues, big_blind: f64) -> Option<ErrorView> {
    let largest = Position::ALL
        .iter()
        .filter_map(|position| classes.largest_error(*position))
        .reduce(f64::max)?;
    let means: Vec<f64> = Position::ALL
        .iter()
        .filter_map(|position| classes.mean_error(*position))
        .collect();
    let count = f64::from(u8::try_from(means.len()).unwrap_or(u8::MAX));
    Some(ErrorView {
        largest: largest / big_blind,
        mean: means.iter().sum::<f64>() / count.max(1.0) / big_blind,
    })
}

/// Writes what a round reached as one line.
fn round_line(round: &Round) -> String {
    let mut text = format!(
        "round {}: preflop solved in {} iterations, exploitability {:.5} big blinds",
        round.number, round.preflop.iterations, round.preflop.exploitability
    );
    if let (Some(change), Some(distance)) = (&round.change, &round.distance) {
        let _ = write!(
            text,
            "; the ranges of the jobs changed by {:.5} on average, and the ranges of the solution \
             are {:.5} from them",
            change.mean, distance.mean
        );
    }
    if let Some(change) = &round.sampling_change {
        let _ = write!(
            text,
            "; one standard error of the values moves them by {:.5}",
            change.mean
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
        let stopped = match self.stopped.as_deref() {
            Some("converged") => format!(
                "the ranges of the jobs changed by at most the tolerance of {}",
                self.tolerance
            ),
            Some("sampling_error") => format!(
                "the ranges of the jobs changed by more than the tolerance of {}, and by no \
                 more than one standard error of the values moves them; more rounds do not \
                 help, more flops do",
                self.tolerance
            ),
            Some("round_limit") => format!(
                "the limit of {} rounds was reached before the ranges of the jobs changed by at \
                 most the tolerance of {}",
                self.round_limit, self.tolerance
            ),
            Some("no_lines") => {
                String::from("no line is solved, so a second round would repeat the first")
            }
            _ => String::from("not yet; the run is not complete"),
        };
        put(&mut text, format_args!("stopped: {stopped}"));
        put(
            &mut text,
            format_args!(
                "round  iterations  exploitability   change  largest  distance  largest  one error"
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
                &mut text,
                format_args!(
                    "{:>5}  {:>10}  {:>14.5}  {:>7}  {:>7}  {:>8}  {:>7}  {:>9}",
                    round.number,
                    round.preflop.iterations,
                    round.preflop.exploitability,
                    number(round.change.as_ref(), true),
                    number(round.change.as_ref(), false),
                    number(round.distance.as_ref(), true),
                    number(round.distance.as_ref(), false),
                    number(round.sampling_change.as_ref(), true),
                ),
            );
        }
        for note in [
            "exploitability: of the preflop strategy within the values of its round, in big blinds",
            "change: of the ranges of the jobs since the round before, on average and at most",
            "distance: of the ranges of the preflop solution from the ranges of its flops",
            "one error: the change when every value moves by its standard error, on average",
        ] {
            put(&mut text, format_args!("{note}"));
        }
        if let Some(round) = self.rounds.last() {
            put(&mut text, format_args!("lines of round {}:", round.number));
            for line in &round.lines {
                line.write(&mut text);
            }
        }
        if let Some(preflop) = &self.preflop {
            put(
                &mut text,
                format_args!("preflop solution of the last round: {preflop}"),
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
            let _ = write!(
                valued,
                "; sampling error {:.4} at most and {:.4} on average, in big blinds",
                error.largest, error.mean
            );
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
