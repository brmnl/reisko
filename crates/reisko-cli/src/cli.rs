//! The command line: commands, arguments and help texts.

use std::path::PathBuf;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory as _, Parser, Subcommand, ValueEnum};
use reisko_cards::Card;

use crate::date;
use crate::line::{self, LineArg, Step};
use crate::parse::{self, Board, FlopArg, HandArg, IterationRange, RangeArg, SizeList};
use crate::preflop::{self, PreflopLine, RaiseList};
use crate::study::{self, RankRange};

/// The largest number of sampled deals that `solve pushfold` accepts.
///
/// The push/fold solver has no memory limit of its own. It keeps the hand
/// classes, the showdown ranks and the odds of every pair of seats for each
/// deal: about 100 bytes for three seats and about 700 bytes for nine. This
/// limit keeps the sample of a game of nine seats below 1 GB.
pub(crate) const MAX_DEALS: i64 = 1_000_000;

/// Reisko GTO Solver: a No-Limit Hold'em solver
///
/// Results are written to standard output as JSON. The commands that check,
/// show and study packs, bench, iterate and solve preflop write text unless
/// --json is given. Messages and progress are written to standard error.
///
/// The exit status is 0 on success, 1 if a spot or a job cannot be solved
/// as given, a file cannot be read or written or a pack is not valid, and 2
/// if the command line is invalid.
#[derive(Debug, Parser)]
#[command(
    name = "reisko",
    version,
    propagate_version = true,
    verbatim_doc_comment
)]
pub(crate) struct Cli {
    /// The command to run.
    #[command(subcommand)]
    pub(crate) command: Command,
}

/// The commands of the tool.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Predict the memory, the storage and the time of a job before it runs
    ///
    /// The job file is read and checked in full. An invalid job is rejected
    /// with a message that names the field.
    ///
    /// The memory and the time are measured on a sample of the flops: all
    /// flops of a job with at most ten flops, and otherwise a few flops of
    /// each flop type, picked with a seed. The other flops are extrapolated
    /// by their type. The storage follows from the layout of a pack.
    ///
    /// The time comes from a few timed iterations on this machine and an
    /// assumed number of iterations per flop, so it is a range. The result
    /// says how it was estimated. --no-calibration skips the timed
    /// iterations and gives no time.
    #[command(verbatim_doc_comment)]
    Estimate(EstimateArgs),
    /// Solve the flops of a job and write a pack
    ///
    /// The job file is read and checked in full before anything runs. The
    /// flops are solved one after another, each with all threads. Every
    /// finished flop is checked and saved at once as a part in a work
    /// directory. Its path is that of the pack with .work added, unless
    /// --work names another one. When every flop is solved, the parts are
    /// put together to the pack, a report is written next to the pack with
    /// .report.json added to its name, and the work directory is removed.
    ///
    /// A run that was stopped goes on with `reisko resume`. --max-flops
    /// stops a run after a number of flops, to run a job in slices. A job
    /// that was stopped and resumed gives the same pack, byte for byte, as
    /// a job that ran through.
    ///
    /// A flop that hits the iteration limit before it reaches the target is
    /// stored with the exploitability that it reached. The progress lines,
    /// the summary, the result and the report name every such flop.
    /// --strict fails the run at the first such flop and writes no pack.
    ///
    /// Progress is written to standard error: the exploitability and the
    /// time of every flop, the worst exploitability so far and the time
    /// that the rest may take.
    #[command(verbatim_doc_comment)]
    Generate(GenerateArgs),
    /// Go on with a job that was stopped
    ///
    /// The work directory holds the job, the date of the generation and the
    /// part of every flop that is finished. It can be copied to another
    /// machine. A part that is damaged is solved again. The same version of
    /// the tool that started a job finishes it.
    ///
    /// The pack is written to the path of the work directory without the
    /// ending .work, unless --out names another path.
    #[command(verbatim_doc_comment)]
    Resume(ResumeArgs),
    /// Solve preflop and the flops of its lines in turn
    ///
    /// The iteration file describes a preflop tree of two players, the
    /// betting tree of the flops, the flops and when the rounds stop. Every
    /// round solves preflop. The first round values the lines that reach
    /// the flop with a model. A later round values a line with the pack
    /// that the round before solved for it.
    ///
    /// The result is the mean of the preflop strategies of all rounds, and
    /// the flops are solved for the ranges of that mean strategy. Every
    /// round states what a best response gains against it within the
    /// values of the round. The rounds stop when that exploitability is at
    /// most the target, when the sampling error of the flops hides the
    /// rest, at the round limit, or when no line is solved for another
    /// round. The loop has no proof of convergence. Every line is labeled
    /// as solved or modeled, with the sampling error of its values.
    ///
    /// Everything is kept in the directory of --work: the rounds, the job
    /// and the pack of every line and round, and the preflop solutions. The
    /// same command on the same directory goes on with a run that was
    /// stopped, and answers from a run that is finished without solving.
    /// The packs, the jobs and the rounds are never removed. What goes is
    /// the work directory of a pack when the pack is written, and the
    /// temporary files of a run that was killed. A pack that is in place
    /// is never solved again or replaced.
    #[command(verbatim_doc_comment)]
    Iterate(IterateArgs),
    /// Divide a job into parts that run on their own
    ///
    /// Every part is a job file: the job with some of its flops. The flops
    /// are dealt out in turn, so the parts are of about the same size. A
    /// part runs with `reisko generate` like every job, on any machine, and
    /// gives a pack. `reisko merge` puts the packs together.
    ///
    /// The files are written to the directory of --out-dir. Their names are
    /// that of the job file with the number of the part, such as
    /// button.part-1-of-4.json.
    #[command(verbatim_doc_comment)]
    Split(SplitArgs),
    /// Put the packs of the parts of a job together to one pack
    ///
    /// The job file is the one that was split. Every pack must be the pack
    /// of a part of this job. No flop may be in two packs, and every flop
    /// of the job must be in one. The packs must come from the same version
    /// of the solver.
    ///
    /// The pack is the same, byte for byte, as the pack of one run of the
    /// job with the same date. The parts must state one date, or --date
    /// gives the date of the pack. If every part has its report, the
    /// reports are put together too.
    #[command(verbatim_doc_comment)]
    Merge(MergeArgs),
    /// Check a pack and solve a sample of its flops again
    ///
    /// The checks: the structure of the file with the checksum of every
    /// block and the content hashes of the manifest; the job in the
    /// manifest; that every flop has the blocks of its decisions in the
    /// shape of the job; the report next to the pack, if there is one; and
    /// that no flop is above the target of the job.
    ///
    /// Then a sample of the flops is solved again from the job in the
    /// manifest. The solver is deterministic, so the solve gives the
    /// numbers that were stored. A flop is accurate if every stored
    /// frequency and value is within the error of the quantization of the
    /// solved one, and if the solve reaches the exploitability and takes
    /// the iterations that the manifest and the report state.
    ///
    /// The result is written also for a pack that fails. The exit status is
    /// 1 if a check finds a problem.
    #[command(verbatim_doc_comment)]
    Verify(VerifyArgs),
    /// Show the manifest of a pack, or a decision on a flop
    ///
    /// Without --flop the manifest is shown, with the job that made the
    /// pack. With --flop a decision of the flop is shown: who acts, the
    /// actions and where they lead, and the frequency and the value of
    /// every action for one hand or for every hand of the range.
    ///
    /// The decision is the first one of the flop, or the one that --node or
    /// --line names. A line is the actions from the start of the flop,
    /// separated by commas, such as check,bet:30. The chips of an action
    /// are needed only if the decision has more than one action of that
    /// name.
    #[command(verbatim_doc_comment)]
    Inspect(InspectArgs),
    /// List which flops of a situation are solved and which are missing
    ///
    /// The flops of the packs are compared with all 1,755 strategically
    /// distinct flops, by flop type, and with the flops that the jobs of
    /// the packs list. Flops above the target of the job are listed. More
    /// than one pack can be given if they are of the same situation.
    #[command(verbatim_doc_comment)]
    Coverage(CoverageArgs),
    /// Compare two packs
    ///
    /// The manifests and the settings of the jobs are compared field by
    /// field, then the flops that each pack holds, then the frequencies and
    /// the values of every block that both packs hold. The largest
    /// differences are listed with their flop, node, hand and action.
    #[command(verbatim_doc_comment)]
    Diff(DiffArgs),
    /// Evaluate a decision for a hand against the strategy of a pack
    ///
    /// The result lists every action of the decision with its frequency in
    /// the strategy and its value for the hand. It names the best action
    /// and states what the action of --select loses against it.
    ///
    /// The flop and the hand are given with their real suits. A line is the
    /// actions from the start of a street, separated by commas, such as
    /// check,bet:50. The chips of an action are needed only if the decision
    /// has more than one action of that name.
    ///
    /// A spot that the pack does not cover is a result with its reason, and
    /// the exit status is 0. Such a spot is on a flop that the pack does not
    /// hold, has a hand outside the range of the player, or has a bet size
    /// that the tree does not have. --translate replaces such a size by a
    /// size of the tree, and the result says so.
    ///
    /// With --turn the decision is on the turn or the river. A pack holds
    /// the decisions of the flop, so the rest of the hand is solved now, for
    /// the ranges that the stored strategy brings to the turn. If the pack
    /// holds the values of the hands at the start of the turn, this is a safe
    /// re-solve. If not, or with --from-ranges, it is a solve from the ranges
    /// alone, which is not a safe re-solve. The result names the kind of its
    /// reference.
    #[command(verbatim_doc_comment)]
    Evaluate(Box<EvaluateArgs>),
    /// Show the range of the player who acts at a decision of a flop
    ///
    /// The result has a summary for every action: how often the range takes
    /// it, and which share of the hands that take it has made a hand, has a
    /// draw or has nothing. Then every hand class follows with its weight at
    /// the decision, its frequencies and its values. --hands adds every
    /// hand with what it has made and what it draws to.
    ///
    /// The weight of a hand at the decision is its weight in the range of
    /// the job times how often the player takes the line with it.
    #[command(verbatim_doc_comment)]
    Range(RangeArgs),
    /// Report a decision across all flops of a pack
    ///
    /// The result states how often each action is taken at the decision and
    /// the mean value of a hand there: over all flops of the pack, and over
    /// the flops of each type. The types are flops with and without a pair,
    /// flops of three, two and one suit, connected flops and the others, and
    /// the flops by their highest card. --flops adds every flop.
    ///
    /// A flop of the pack counts with the number of actual flops that differ
    /// from it only by the names of the suits.
    #[command(verbatim_doc_comment)]
    Report(ReportArgs),
    /// Draw spots from a pack with a seed
    ///
    /// A spot is a flop, a decision of the flop and a hand of the player who
    /// acts. The text has one line per spot with the arguments of the
    /// command evaluate, and the gap between the values of the two best
    /// actions for the hand. A small gap is a difficult spot.
    ///
    /// The same pack, arguments and seed give the same spots. Fewer spots
    /// than --count are written if the filters accept too few.
    #[command(verbatim_doc_comment)]
    Sample(Box<SampleArgs>),
    /// Measure speed and memory on this machine
    ///
    /// The cases are the subgames of docs/BENCHMARKS.md and lookups in a
    /// pack. The subgames are one hand of a single-raised pot between the
    /// button and the big blind at 100 big blinds. The cases that start
    /// with reference- are the reference game of the speed targets, with
    /// one raise per street. river, turn and flop are the same hand with
    /// the default tree, the flop without raises. They were measured before
    /// the reference game. Without --case all cases run.
    ///
    /// A subgame is solved to --target, and the iterations and the time are
    /// reported. With --quick only the rivers are solved. For the turns and
    /// the flops a few iterations and one check of the exploitability are
    /// timed. A quick run takes less than a minute.
    ///
    /// A subgame whose stored values need more memory than --memory-limit
    /// is not run, and the result says what they need. The flops need
    /// 1.5 GB to 15.4 GB, so they do not run with the default limit.
    ///
    /// The result states the processor, the logical processors and the
    /// memory of the machine.
    #[command(verbatim_doc_comment)]
    Bench(BenchArgs),
    /// Solve a single spot and print the result
    #[command(verbatim_doc_comment)]
    Solve {
        /// The kind of spot.
        #[command(subcommand)]
        spot: Spot,
    },
}

/// The kinds of spot that `solve` knows.
#[derive(Debug, Subcommand)]
pub(crate) enum Spot {
    /// Solve an all-in or fold game before the flop for 2 to 9 players
    ///
    /// Every seat acts once, in the order of the stacks. A seat moves all-in
    /// or folds. After an all-in a seat calls all-in or folds. The last two
    /// seats are the small blind and the big blind. With two seats the first
    /// seat is the small blind.
    ///
    /// A game of two players is solved exactly on the 169 hand classes. A
    /// game of three or more players is solved on a seeded sample of deals,
    /// and the result states the standard error of each value.
    ///
    /// Without payouts a stack is worth its chips. With payouts a stack is
    /// worth its prize equity under the Independent Chip Model.
    #[command(verbatim_doc_comment)]
    Pushfold(PushfoldArgs),
    /// Solve a heads-up subgame that starts on the flop, the turn or the river
    ///
    /// The board has three cards for a flop, four for a turn and five for a
    /// river. Later board cards are dealt as chance events. Ranges are in
    /// range notation, such as "TT+, AKs, A5s-A2s, KQo:0.5" or "AsKs, QhJh".
    ///
    /// Bet sizes are shares of the pot. Raise sizes are shares of the pot
    /// after a call. The sizes apply to every street.
    ///
    /// The solve stops when the exploitability is at most the target or at
    /// the iteration limit. The exploitability comes from an exact best
    /// response.
    #[command(verbatim_doc_comment)]
    #[expect(
        clippy::doc_markdown,
        reason = "the text is printed as help, where backticks would show"
    )]
    Postflop(Box<PostflopArgs>),
    /// Solve the round before the flop for 2 to 9 players
    ///
    /// The betting tree is built from the table and the raise sizes. Seats
    /// are in the order in which they act. With three or more players the
    /// first seat is the one after the big blind, and the last two seats are
    /// the small blind and the big blind. With two players the first seat is
    /// the small blind.
    ///
    /// A raise size is a multiple of the bet that is raised: an open of 2.5
    /// over a big blind of 100 is a raise to 250. After a 4-bet the only
    /// raise is an all-in.
    ///
    /// A tree of two players is solved on the 169 hand classes, and the
    /// result states its exploitability. A tree of three or more players is
    /// solved on a seeded sample of deals, and the result states what each
    /// seat could gain by deviating.
    ///
    /// A line that reaches the flop is valued by a model: each hand gets the
    /// share of the pot that it wins at a showdown. With three or more
    /// players the model moves that share along a line that stands for the
    /// betting after the flop: a hand above the equal share of the pot gets
    /// more, a hand below it gets less. The result says that these values
    /// are modeled and not solved.
    ///
    /// The text shows the decisions that only folds lead to: the first
    /// decision of every seat but the last one to act. --line shows one
    /// other decision, and --json writes all of them.
    #[command(verbatim_doc_comment)]
    Preflop(Box<PreflopArgs>),
}

/// Options for the form of the output.
#[derive(Debug, Args)]
pub(crate) struct OutputArgs {
    /// Indent the JSON instead of writing it on one line
    #[arg(long)]
    pub(crate) pretty: bool,
}

/// Options for the form of a result that is text or JSON.
#[derive(Debug, Args)]
pub(crate) struct ViewArgs {
    /// Write the result as JSON on one line instead of text
    #[arg(long)]
    pub(crate) json: bool,

    /// Write the result as indented JSON
    #[arg(long)]
    pub(crate) pretty: bool,
}

/// The arguments of `split`.
#[derive(Debug, Args)]
pub(crate) struct SplitArgs {
    /// Job file
    #[arg(value_name = "JOB")]
    pub(crate) job: PathBuf,

    /// Number of parts, at most the number of flops of the job
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1755),
    )]
    pub(crate) parts: u32,

    /// Directory for the job files of the parts
    #[arg(long, value_name = "DIR")]
    pub(crate) out_dir: PathBuf,

    /// Replace job files of parts that exist
    #[arg(long)]
    pub(crate) overwrite: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

/// The arguments of `merge`.
#[derive(Debug, Args)]
pub(crate) struct MergeArgs {
    /// Job file of the whole job
    #[arg(value_name = "JOB")]
    pub(crate) job: PathBuf,

    /// Packs of the parts of the job
    #[arg(value_name = "PACK", required = true)]
    pub(crate) parts: Vec<PathBuf>,

    /// Path of the pack to write
    #[arg(long, value_name = "PACK")]
    pub(crate) out: PathBuf,

    /// Date of the generation as YYYY-MM-DD [default: the date of the parts]
    #[arg(long, value_name = "DATE", value_parser = date::parse)]
    pub(crate) date: Option<String>,

    /// Replace the pack and its report if they exist
    #[arg(long)]
    pub(crate) overwrite: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

/// A case of `bench`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum BenchCase {
    /// The river of the reference game.
    ReferenceRiver,
    /// The turn of the reference game.
    ReferenceTurn,
    /// The flop of the reference game.
    ReferenceFlop,
    /// The flop of the reference game without raises.
    ReferenceFlopNoRaises,
    /// The river subgame with the default tree.
    River,
    /// The turn subgame with the default tree.
    Turn,
    /// The flop subgame with the default tree without raises.
    Flop,
    /// Lookups in a pack.
    Lookup,
}

/// The arguments of `bench`.
#[derive(Debug, Args)]
pub(crate) struct BenchArgs {
    /// Time a few iterations of the turn and the flop instead of solving them
    #[arg(long)]
    pub(crate) quick: bool,

    /// Case to run [default: all]
    ///
    /// The flag can be given more than once. The cases are:
    ///
    ///   reference-river           the river of the reference game
    ///   reference-turn            the turn of the reference game
    ///   reference-flop            the flop of the reference game
    ///   reference-flop-no-raises  the same flop without raises
    ///   river                     the river with the default tree
    ///   turn                      the turn with the default tree
    ///   flop                      the flop with the default tree, without raises
    ///   lookup                    lookups in a pack
    // The names are listed here, because the list that clap adds to the
    // short help would be wider than a terminal.
    #[arg(
        long = "case",
        value_name = "CASE",
        value_enum,
        hide_possible_values = true,
        verbatim_doc_comment
    )]
    pub(crate) cases: Vec<BenchCase>,

    /// Number of threads that work on a subgame [default: all cores]
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1024),
    )]
    pub(crate) threads: Option<u32>,

    /// Target exploitability of a solve as a share of the pot
    #[arg(
        long,
        value_name = "SHARE",
        default_value = "0.003",
        allow_negative_numbers = true,
        value_parser = parse::target,
    )]
    pub(crate) target: f64,

    /// Largest memory of the stored values of a subgame
    ///
    /// A number of bytes with an optional unit, as for solve postflop. A
    /// solve holds working memory on top, which the limit does not count.
    #[arg(
        long,
        value_name = "SIZE",
        default_value = "1GiB",
        value_parser = parse::memory,
        verbatim_doc_comment,
    )]
    pub(crate) memory_limit: u64,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `verify`.
#[derive(Debug, Args)]
pub(crate) struct VerifyArgs {
    /// Pack file
    #[arg(value_name = "PACK")]
    pub(crate) pack: PathBuf,

    /// Number of flops that are solved again
    ///
    /// 0 leaves the accuracy check out.
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "2",
        allow_negative_numbers = true,
        verbatim_doc_comment
    )]
    pub(crate) sample: u32,

    /// Solve every flop again
    #[arg(long, conflicts_with = "sample")]
    pub(crate) all: bool,

    /// Seed of the sample of flops
    #[arg(
        long,
        value_name = "NUMBER",
        default_value = "0",
        allow_negative_numbers = true
    )]
    pub(crate) seed: u64,

    /// Number of threads that work on a flop [default: all cores]
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1024),
    )]
    pub(crate) threads: Option<u32>,

    /// Accept flops that are above the target of the job
    ///
    /// Without this flag such a flop is a problem.
    #[arg(long, verbatim_doc_comment)]
    pub(crate) allow_missed: bool,

    /// Largest iteration limit of a job to solve again
    ///
    /// The job comes from the manifest of the pack. If it allows more
    /// iterations for a flop, that is a problem, and no flop is solved
    /// again. The default is the default limit of a job file.
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "1000",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
        verbatim_doc_comment
    )]
    pub(crate) max_iterations: u64,

    /// Largest memory of the stored values of a flop
    ///
    /// A number of bytes with an optional unit: kB, MB and GB count in
    /// powers of 1000, and KiB, MiB and GiB in powers of 1024. A flop that
    /// needs more is a problem, and no flop is solved again. The default is
    /// the default limit of a job file. A solve holds working memory on
    /// top, which the limit does not count.
    #[arg(
        long,
        value_name = "SIZE",
        default_value = "1GiB",
        value_parser = parse::memory,
        verbatim_doc_comment
    )]
    pub(crate) memory_limit: u64,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `inspect`.
#[derive(Debug, Args)]
pub(crate) struct InspectArgs {
    /// Pack file
    #[arg(value_name = "PACK")]
    pub(crate) pack: PathBuf,

    /// Flop of the decision to show, with any suits, such as Ks7d4c
    #[arg(long, value_name = "CARDS", value_parser = parse::flop)]
    pub(crate) flop: Option<FlopArg>,

    /// Node number of the decision in the betting tree [default: 0]
    #[arg(
        long,
        value_name = "NUMBER",
        allow_negative_numbers = true,
        conflicts_with = "line"
    )]
    pub(crate) node: Option<u32>,

    /// Actions that lead to the decision, such as check,bet:30
    #[arg(long, value_name = "ACTIONS", value_parser = line::line)]
    pub(crate) line: Option<LineArg>,

    /// Hand to show, two cards with their suits [default: every hand of the range]
    #[arg(long, value_name = "CARDS", value_parser = parse::hand)]
    pub(crate) hand: Option<HandArg>,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `coverage`.
#[derive(Debug, Args)]
pub(crate) struct CoverageArgs {
    /// Pack files of one situation
    #[arg(value_name = "PACK", required = true)]
    pub(crate) packs: Vec<PathBuf>,

    /// List every missing flop in the text, also if there are many
    #[arg(long)]
    pub(crate) list: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `diff`.
#[derive(Debug, Args)]
pub(crate) struct DiffArgs {
    /// First pack file
    #[arg(value_name = "A")]
    pub(crate) a: PathBuf,

    /// Second pack file
    #[arg(value_name = "B")]
    pub(crate) b: PathBuf,

    /// Number of the largest differences that are listed
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "10",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(0..=1000),
    )]
    pub(crate) top: u32,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `estimate`.
#[derive(Debug, Args)]
pub(crate) struct EstimateArgs {
    /// Job file
    #[arg(value_name = "JOB")]
    pub(crate) job: PathBuf,

    /// Do not time iterations on this machine
    ///
    /// The memory and the storage are still estimated. Use this where even
    /// one iteration of a flop takes too long.
    #[arg(long, conflicts_with = "calibration_iterations", verbatim_doc_comment)]
    pub(crate) no_calibration: bool,

    /// Iterations that are timed on each measured flop
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "2",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..=1000),
    )]
    pub(crate) calibration_iterations: u64,

    /// Flops of each flop type that are measured
    ///
    /// A job with at most ten flops is measured in full.
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "2",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) sample: u32,

    /// Seed of the sample of flops
    #[arg(
        long,
        value_name = "NUMBER",
        default_value = "0",
        allow_negative_numbers = true
    )]
    pub(crate) seed: u64,

    /// Threads of the timed iterations [default: all cores]
    ///
    /// The default is that of generate, so the estimate is for the number
    /// of threads that a run uses. A job file holds no number of threads.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1024),
        verbatim_doc_comment,
    )]
    pub(crate) threads: Option<u32>,

    /// Assumed iterations of the solve of a flop
    ///
    /// The number of iterations that a target needs is not known before a
    /// solve. The default is the range that the benchmark subgames of the
    /// project needed for a target of 0.3 percent of the pot. Both numbers
    /// are capped at the iteration limit of the job.
    #[arg(
        long,
        value_name = "LOW,HIGH",
        default_value = "190,370",
        allow_hyphen_values = true,
        value_parser = parse::iterations,
        verbatim_doc_comment,
    )]
    pub(crate) iterations: IterationRange,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

/// The arguments that `generate` and `resume` share.
#[derive(Debug, Args)]
pub(crate) struct RunArgs {
    /// Number of threads that work on a flop [default: all cores]
    ///
    /// A job file holds no number of threads. The pack does not depend on
    /// it.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1024),
        verbatim_doc_comment,
    )]
    pub(crate) threads: Option<u32>,

    /// Solve at most this number of flops in this run
    ///
    /// The run then stops without a pack, and `reisko resume` goes on. This
    /// runs a job in slices.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) max_flops: Option<u64>,

    /// Fail and write no pack if a flop misses the target
    ///
    /// The run stops at the first such flop. The parts stay in the work
    /// directory, so a run without this flag can go on.
    #[arg(long, verbatim_doc_comment)]
    pub(crate) strict: bool,

    /// Replace the pack and its report if they exist
    #[arg(long)]
    pub(crate) overwrite: bool,

    /// Keep the work directory after the pack is written
    #[arg(long)]
    pub(crate) keep_work: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

/// The arguments of `generate`.
#[derive(Debug, Args)]
pub(crate) struct GenerateArgs {
    /// Job file
    #[arg(value_name = "JOB")]
    pub(crate) job: PathBuf,

    /// Path of the pack to write
    #[arg(long, value_name = "PACK")]
    pub(crate) out: PathBuf,

    /// Work directory [default: the path of the pack with .work added]
    #[arg(long, value_name = "DIR")]
    pub(crate) work: Option<PathBuf>,

    /// Date of the generation as YYYY-MM-DD [default: today in UTC]
    ///
    /// The manifest of the pack records it. Give it to get the same pack
    /// on another day.
    #[arg(long, value_name = "DATE", value_parser = date::parse, verbatim_doc_comment)]
    pub(crate) date: Option<String>,

    /// How the run goes.
    #[command(flatten)]
    pub(crate) run: RunArgs,
}

/// The arguments of `resume`.
#[derive(Debug, Args)]
pub(crate) struct ResumeArgs {
    /// Work directory of the job
    #[arg(value_name = "WORK")]
    pub(crate) work: PathBuf,

    /// Path of the pack to write [default: the work directory without .work]
    #[arg(long, value_name = "PACK")]
    pub(crate) out: Option<PathBuf>,

    /// How the run goes.
    #[command(flatten)]
    pub(crate) run: RunArgs,
}

/// The arguments of `iterate`.
#[derive(Debug, Args)]
pub(crate) struct IterateArgs {
    /// Iteration file
    #[arg(value_name = "ITERATION")]
    pub(crate) input: PathBuf,

    /// Directory of the iteration
    ///
    /// It is created if it does not exist. A directory that holds another
    /// iteration is refused, and so is a directory with files that was not
    /// started by this command.
    #[arg(long, value_name = "DIR", verbatim_doc_comment)]
    pub(crate) work: PathBuf,

    /// Date of the generation of the packs as YYYY-MM-DD [default: today in UTC]
    ///
    /// The date of the first start is kept for all rounds.
    #[arg(long, value_name = "DATE", value_parser = date::parse, verbatim_doc_comment)]
    pub(crate) date: Option<String>,

    /// Number of threads that work on a flop [default: all cores]
    ///
    /// The result does not depend on it.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1024),
        verbatim_doc_comment,
    )]
    pub(crate) threads: Option<u32>,

    /// Solve at most this number of flops in this run
    ///
    /// The run then stops, and the same command goes on.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) max_flops: Option<u64>,

    /// Write the job files of the round that is due and solve no flop
    ///
    /// The run then stops and names the job and the pack of every line.
    /// The packs can be generated elsewhere and put in their places.
    #[arg(long, conflicts_with = "max_flops", verbatim_doc_comment)]
    pub(crate) jobs_only: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `solve pushfold`.
#[derive(Debug, Args)]
pub(crate) struct PushfoldArgs {
    /// Stacks of the seats in the order in which they act
    ///
    /// Two to nine numbers separated by commas, such as 10,10 for two
    /// players with 10 big blinds each. A stack counts the chips before
    /// blinds and antes are posted.
    #[arg(
        long,
        value_name = "LIST",
        required = true,
        value_delimiter = ',',
        allow_hyphen_values = true,
        value_parser = parse::finite,
        verbatim_doc_comment,
    )]
    pub(crate) stacks: Vec<f64>,

    /// Small blind, in the unit of the stacks
    #[arg(
        long,
        value_name = "CHIPS",
        default_value = "0.5",
        allow_negative_numbers = true,
        value_parser = parse::finite,
    )]
    pub(crate) small_blind: f64,

    /// Big blind, in the unit of the stacks
    #[arg(
        long,
        value_name = "CHIPS",
        default_value = "1",
        allow_negative_numbers = true,
        value_parser = parse::finite,
    )]
    pub(crate) big_blind: f64,

    /// Ante that every seat posts, in the unit of the stacks
    #[arg(
        long,
        value_name = "CHIPS",
        default_value = "0",
        allow_negative_numbers = true,
        value_parser = parse::finite,
    )]
    pub(crate) ante: f64,

    /// Prizes of a tournament, starting with first place
    ///
    /// Numbers separated by commas, such as 50,30,20. With payouts the
    /// values of the result are prize equities, in the unit of the
    /// payouts.
    #[arg(
        long,
        value_name = "LIST",
        value_delimiter = ',',
        allow_hyphen_values = true,
        value_parser = parse::finite,
        verbatim_doc_comment,
    )]
    pub(crate) payouts: Option<Vec<f64>>,

    /// Stacks of the tournament players who are not in the hand
    ///
    /// A tournament has at most nine players in total.
    #[arg(
        long,
        value_name = "LIST",
        value_delimiter = ',',
        requires = "payouts",
        allow_hyphen_values = true,
        value_parser = parse::finite,
        verbatim_doc_comment,
    )]
    pub(crate) other_stacks: Vec<f64>,

    /// Target exploitability as a share of the blinds and antes
    ///
    /// The default is 0.000001 for two players and 0.01 for three or
    /// more. With two players the exploitability is the mean of the two
    /// gains from deviating. With more players it is the largest gain.
    #[arg(
        long,
        value_name = "SHARE",
        allow_negative_numbers = true,
        value_parser = parse::target,
        verbatim_doc_comment,
    )]
    pub(crate) target: Option<f64>,

    /// Largest number of iterations
    ///
    /// The default is 10000 for two players and 200 for three or more.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) max_iterations: Option<u64>,

    /// Number of sampled deals, for three or more players
    ///
    /// The default is 50000 for 3 players, 100000 for 4, 200000 for 5 and
    /// 400000 for 6 to 9.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=MAX_DEALS),
    )]
    pub(crate) deals: Option<u32>,

    /// Seed of the sample of deals, for three or more players [default: 0]
    #[arg(long, value_name = "NUMBER", allow_negative_numbers = true)]
    pub(crate) seed: Option<u64>,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

/// The arguments of `solve postflop`.
#[derive(Debug, Args)]
pub(crate) struct PostflopArgs {
    /// Board cards, such as "Ks 7d 4c" or Ks7d4c3h2s
    #[arg(long, value_name = "CARDS", value_parser = parse::board)]
    pub(crate) board: Board,

    /// Range of the player out of position, who acts first
    #[arg(long, value_name = "RANGE", value_parser = parse::range)]
    pub(crate) oop: RangeArg,

    /// Range of the player in position, who acts last
    #[arg(long, value_name = "RANGE", value_parser = parse::range)]
    pub(crate) ip: RangeArg,

    /// Chips in the pot at the start
    #[arg(long, value_name = "CHIPS", allow_negative_numbers = true)]
    pub(crate) pot: u32,

    /// Chips that each player has behind at the start
    #[arg(long, value_name = "CHIPS", allow_negative_numbers = true)]
    pub(crate) stack: u32,

    /// Bet sizes of both players, or "none"
    #[arg(
        long,
        value_name = "LIST",
        default_value = "0.33,0.75",
        allow_hyphen_values = true,
        value_parser = parse::sizes,
    )]
    pub(crate) bet_sizes: SizeList,

    /// Raise sizes of both players, or "none"
    #[arg(
        long,
        value_name = "LIST",
        default_value = "0.5,1",
        allow_hyphen_values = true,
        value_parser = parse::sizes,
    )]
    pub(crate) raise_sizes: SizeList,

    /// Bet sizes of the player out of position, in place of --bet-sizes
    #[arg(long, value_name = "LIST", allow_hyphen_values = true, value_parser = parse::sizes)]
    pub(crate) oop_bet_sizes: Option<SizeList>,

    /// Raise sizes of the player out of position, in place of --raise-sizes
    #[arg(long, value_name = "LIST", allow_hyphen_values = true, value_parser = parse::sizes)]
    pub(crate) oop_raise_sizes: Option<SizeList>,

    /// Bet sizes of the player in position, in place of --bet-sizes
    #[arg(long, value_name = "LIST", allow_hyphen_values = true, value_parser = parse::sizes)]
    pub(crate) ip_bet_sizes: Option<SizeList>,

    /// Raise sizes of the player in position, in place of --raise-sizes
    #[arg(long, value_name = "LIST", allow_hyphen_values = true, value_parser = parse::sizes)]
    pub(crate) ip_raise_sizes: Option<SizeList>,

    /// Raises per street, not counting the first bet
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "3",
        allow_negative_numbers = true
    )]
    pub(crate) max_raises: u8,

    /// Do not add an all-in to the sizes of every bet and raise
    #[arg(long)]
    pub(crate) no_all_in: bool,

    /// Share of the pot that the house takes, from 0 to 1
    #[arg(
        long,
        value_name = "RATE",
        default_value = "0",
        allow_negative_numbers = true,
        value_parser = parse::finite,
    )]
    pub(crate) rake: f64,

    /// Largest rake in chips [default: no cap]
    #[arg(
        long,
        value_name = "CHIPS",
        requires = "rake",
        allow_negative_numbers = true
    )]
    pub(crate) rake_cap: Option<u32>,

    /// Target exploitability as a share of the pot
    #[arg(
        long,
        value_name = "SHARE",
        default_value = "0.003",
        allow_negative_numbers = true,
        value_parser = parse::target,
    )]
    pub(crate) target: f64,

    /// Largest number of iterations
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "1000",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
    )]
    pub(crate) max_iterations: u64,

    /// Check the exploitability every COUNT iterations [default: predicted]
    ///
    /// Without this option the checks are predicted: they are at some of
    /// the multiples of 10 iterations, and far from the target they are
    /// further apart. With it the exploitability is computed at every
    /// multiple of COUNT iterations. Both schedules also check at the
    /// start and at the iteration limit. A check costs about as much as
    /// one and a half iterations.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) check_interval: Option<u64>,

    /// Largest memory of the stored values of the solve
    ///
    /// A number of bytes with an optional unit: kB, MB and GB count in
    /// powers of 1000, and KiB, MiB and GiB in powers of 1024. The
    /// memory of the stored values is computed before the solve starts.
    /// A spot that needs more is refused with a message that names the
    /// needed bytes. A solve holds working memory on top, which the
    /// limit does not count and which grows with the threads.
    #[arg(
        long,
        value_name = "SIZE",
        default_value = "1GiB",
        value_parser = parse::memory,
        verbatim_doc_comment,
    )]
    pub(crate) memory_limit: u64,

    /// Number of threads
    ///
    /// The result does not depend on it.
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "1",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) threads: u32,

    /// Print only the first decision of the starting street
    ///
    /// Without this flag every decision of the starting street is
    /// printed. Decisions after a dealt card are never printed.
    #[arg(long, verbatim_doc_comment)]
    pub(crate) root_only: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

/// The arguments of `solve preflop`.
#[derive(Debug, Args)]
pub(crate) struct PreflopArgs {
    /// Number of players, 2 to 9 [default: 2, or the number of stacks]
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u8).range(2..=9),
    )]
    pub(crate) players: Option<u8>,

    /// Stack of every seat in chips, before blinds and antes are posted
    #[arg(
        long,
        value_name = "CHIPS",
        allow_negative_numbers = true,
        required_unless_present = "stacks",
        conflicts_with = "stacks"
    )]
    pub(crate) stack: Option<u32>,

    /// Stacks of the seats in chips, in the order in which they act
    ///
    /// Two to nine whole numbers separated by commas, in place of --stack.
    #[arg(
        long,
        value_name = "LIST",
        value_delimiter = ',',
        allow_hyphen_values = true,
        verbatim_doc_comment
    )]
    pub(crate) stacks: Option<Vec<u32>>,

    /// Small blind in chips
    #[arg(
        long,
        value_name = "CHIPS",
        default_value = "50",
        allow_negative_numbers = true
    )]
    pub(crate) small_blind: u32,

    /// Big blind in chips
    #[arg(
        long,
        value_name = "CHIPS",
        default_value = "100",
        allow_negative_numbers = true
    )]
    pub(crate) big_blind: u32,

    /// Ante that every seat posts, in chips
    #[arg(
        long,
        value_name = "CHIPS",
        default_value = "0",
        allow_negative_numbers = true
    )]
    pub(crate) ante: u32,

    /// Straddle that the first seat posts, in chips [default: none]
    ///
    /// It is larger than the big blind and needs three or more players.
    /// The first seat then acts last before the flop.
    #[arg(
        long,
        value_name = "CHIPS",
        allow_negative_numbers = true,
        verbatim_doc_comment
    )]
    pub(crate) straddle: Option<u32>,

    /// Allow a call of the big blind before anyone has raised
    #[arg(long)]
    pub(crate) limp: bool,

    /// Sizes of an open raise, as multiples of the bet
    ///
    /// Numbers above 1 and of at most 1000 separated by commas, or none. A
    /// size is a multiple of the bet that is raised. The sizes are those of
    /// every seat.
    #[arg(
        long,
        value_name = "LIST",
        default_value = "2.5",
        value_parser = preflop::raise_sizes,
        verbatim_doc_comment
    )]
    pub(crate) open_sizes: RaiseList,

    /// Sizes of a 3-bet, as multiples of the bet
    #[arg(
        long,
        value_name = "LIST",
        default_value = "3",
        value_parser = preflop::raise_sizes
    )]
    pub(crate) three_bet_sizes: RaiseList,

    /// Sizes of a 4-bet, as multiples of the bet
    #[arg(
        long,
        value_name = "LIST",
        default_value = "2.3",
        value_parser = preflop::raise_sizes
    )]
    pub(crate) four_bet_sizes: RaiseList,

    /// What a raise grows by per caller, in bets, 0 to 1000
    #[arg(
        long,
        value_name = "NUMBER",
        default_value = "1",
        allow_negative_numbers = true,
        value_parser = preflop::per_caller,
    )]
    pub(crate) per_caller: f64,

    /// Do not offer an all-in next to the sized raises at every decision
    #[arg(long)]
    pub(crate) no_all_in: bool,

    /// Largest number of nodes of the tree
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "2000000",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..),
    )]
    pub(crate) max_nodes: u32,

    /// Prizes of a tournament, starting with first place
    ///
    /// Numbers separated by commas, such as 50,30,20. With payouts the
    /// values of the result are prize equities, in the unit of the
    /// payouts.
    #[arg(
        long,
        value_name = "LIST",
        value_delimiter = ',',
        allow_hyphen_values = true,
        value_parser = parse::finite,
        verbatim_doc_comment,
    )]
    pub(crate) payouts: Option<Vec<f64>>,

    /// Stacks of the tournament players who are not in the hand, in chips
    #[arg(
        long,
        value_name = "LIST",
        value_delimiter = ',',
        requires = "payouts",
        allow_hyphen_values = true,
        value_parser = parse::finite,
    )]
    pub(crate) other_stacks: Vec<f64>,

    /// Share of equity given up out of position on a flop
    ///
    /// A setting of the model that values a flop of two players, from 0 to
    /// 1.
    #[arg(
        long,
        value_name = "SHARE",
        default_value = "0",
        allow_negative_numbers = true,
        value_parser = preflop::share,
        verbatim_doc_comment
    )]
    pub(crate) position_edge: f64,

    /// Share of a pot on the flop that the house takes
    #[arg(
        long,
        value_name = "RATE",
        default_value = "0",
        allow_negative_numbers = true,
        value_parser = preflop::share,
    )]
    pub(crate) rake: f64,

    /// Largest rake in chips [default: no cap]
    #[arg(
        long,
        value_name = "CHIPS",
        requires = "rake",
        allow_negative_numbers = true,
        value_parser = parse::target,
    )]
    pub(crate) rake_cap: Option<f64>,

    /// Target in big blinds
    ///
    /// For two players the exploitability, with a default of 0.001. For
    /// three or more players the largest gain of a seat from deviating,
    /// with a default of 0.01.
    #[arg(
        long,
        value_name = "BLINDS",
        allow_negative_numbers = true,
        value_parser = parse::target,
        verbatim_doc_comment,
    )]
    pub(crate) target: Option<f64>,

    /// Largest number of iterations
    ///
    /// The default is 5000 for two players and 300 for three or more.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
        verbatim_doc_comment,
    )]
    pub(crate) max_iterations: Option<u64>,

    /// Number of sampled deals, for three or more players [default: 50000]
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..),
    )]
    pub(crate) deals: Option<u32>,

    /// Seed of the sample of deals, for three or more players [default: 0]
    #[arg(long, value_name = "NUMBER", allow_negative_numbers = true)]
    pub(crate) seed: Option<u64>,

    /// Number of threads, for three or more players [default: 1]
    ///
    /// The result does not depend on it.
    #[arg(
        long,
        value_name = "COUNT",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=1024),
        verbatim_doc_comment,
    )]
    pub(crate) threads: Option<u32>,

    /// Largest memory, for three or more players [default: 2GiB]
    ///
    /// A number of bytes with an optional unit: kB, MB and GB count in
    /// powers of 1000, and KiB, MiB and GiB in powers of 1024. The limit
    /// covers the tables of the solver and its deals. It does not cover
    /// the table of 17 MB that the model keeps for flops of three or more
    /// players.
    #[arg(
        long,
        value_name = "SIZE",
        value_parser = parse::memory,
        verbatim_doc_comment,
    )]
    pub(crate) memory_limit: Option<u64>,

    /// Show the decision after these actions, such as fold,raise:250
    ///
    /// The actions from the start of the hand, separated by commas: fold,
    /// check, call, raise or all_in. The chips of a raise or an all-in
    /// follow a colon. They are needed only if the decision has more than
    /// one such action.
    #[expect(
        clippy::doc_markdown,
        reason = "the text is printed as help, where backticks would show"
    )]
    #[arg(
        long,
        value_name = "ACTIONS",
        value_parser = preflop::line,
        verbatim_doc_comment
    )]
    pub(crate) line: Option<PreflopLine>,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn solve_postflop_has_the_documented_defaults() {
        let cli = Cli::try_parse_from([
            "reisko",
            "solve",
            "postflop",
            "--board",
            "Ks7d4c3h2s",
            "--oop",
            "KK",
            "--ip",
            "AK",
            "--pot",
            "100",
            "--stack",
            "200",
        ])
        .unwrap();
        let Command::Solve {
            spot: Spot::Postflop(args),
        } = cli.command
        else {
            panic!("expected a postflop spot");
        };
        assert_eq!(args.bet_sizes, SizeList(vec![0.33, 0.75]));
        assert_eq!(args.raise_sizes, SizeList(vec![0.5, 1.0]));
        assert_eq!(args.max_raises, 3);
        assert!(!args.no_all_in);
        assert_eq!(args.rake.to_bits(), 0.0_f64.to_bits());
        assert_eq!(args.rake_cap, None);
        assert_eq!(args.target.to_bits(), 0.003_f64.to_bits());
        assert_eq!(args.max_iterations, 1_000);
        assert_eq!(args.check_interval, None);
        assert_eq!(args.memory_limit, 1 << 30);
        assert_eq!(args.threads, 1);
        assert!(!args.root_only);
        assert!(!args.output.pretty);
    }

    #[test]
    fn estimate_has_the_documented_defaults() {
        let cli = Cli::try_parse_from(["reisko", "estimate", "jobs/button.json"]).unwrap();
        let Command::Estimate(args) = cli.command else {
            panic!("expected the command estimate");
        };
        assert_eq!(args.job, PathBuf::from("jobs/button.json"));
        assert!(!args.no_calibration);
        assert_eq!(args.calibration_iterations, 2);
        assert_eq!(args.sample, 2);
        assert_eq!(args.seed, 0);
        assert_eq!(args.iterations, IterationRange([190, 370]));
        assert!(!args.output.pretty);
    }

    #[test]
    fn solve_pushfold_reads_lists() {
        let cli = Cli::try_parse_from([
            "reisko",
            "solve",
            "pushfold",
            "--stacks",
            "10,12.5,8",
            "--payouts",
            "50,30,20",
            "--other-stacks",
            "20",
        ])
        .unwrap();
        let Command::Solve {
            spot: Spot::Pushfold(args),
        } = cli.command
        else {
            panic!("expected a push/fold spot");
        };
        assert_eq!(args.stacks, [10.0, 12.5, 8.0]);
        assert_eq!(args.payouts, Some(vec![50.0, 30.0, 20.0]));
        assert_eq!(args.other_stacks, [20.0]);
        assert_eq!(args.small_blind.to_bits(), 0.5_f64.to_bits());
        assert_eq!(args.big_blind.to_bits(), 1.0_f64.to_bits());
        assert_eq!(args.ante.to_bits(), 0.0_f64.to_bits());
        assert_eq!(args.target, None);
        assert_eq!(args.max_iterations, None);
        assert_eq!(args.deals, None);
        assert_eq!(args.seed, None);
    }
}

/// A player of a postflop spot as an argument names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum PlayerArg {
    /// The player out of position, who acts first.
    Oop,
    /// The player in position.
    Ip,
}

/// The arguments of `evaluate`.
#[derive(Debug, Args)]
pub(crate) struct EvaluateArgs {
    /// Pack file
    #[arg(value_name = "PACK")]
    pub(crate) pack: PathBuf,

    /// Flop of the decision, with its real suits, such as Ks7d4c
    #[arg(long, value_name = "CARDS", value_parser = parse::flop)]
    pub(crate) flop: FlopArg,

    /// Hand of the player who acts, two cards with their suits
    #[arg(long, value_name = "CARDS", value_parser = parse::hand)]
    pub(crate) hand: HandArg,

    /// Actions of the flop that lead to the decision, such as check,bet:50
    #[arg(long, value_name = "ACTIONS", value_parser = line::line)]
    pub(crate) line: Option<LineArg>,

    /// Action whose loss against the best action is stated, such as bet:50
    #[arg(long, value_name = "ACTION", value_parser = line::action)]
    pub(crate) select: Option<Step>,

    /// Replace a bet size that the tree does not have by a size of the tree
    ///
    /// With --turn this holds for the lines of the turn and the river. The
    /// line of the flop then has to be a line of the tree.
    #[arg(long, verbatim_doc_comment)]
    pub(crate) translate: bool,

    /// Big blind in chips, at least 1, to state the loss in big blinds too
    #[arg(long, value_name = "CHIPS", value_parser = study::big_blind)]
    pub(crate) big_blind: Option<f64>,

    /// Turn card: evaluate a decision of the turn or the river
    ///
    /// The line of the flop must lead to the turn.
    #[arg(long, value_name = "CARD", value_parser = study::card, verbatim_doc_comment)]
    pub(crate) turn: Option<Card>,

    /// Actions of the turn that lead to the decision
    #[arg(long, value_name = "ACTIONS", requires = "turn", value_parser = line::line)]
    pub(crate) turn_line: Option<LineArg>,

    /// River card: evaluate a decision of the river
    ///
    /// The line of the turn must lead to the river.
    #[arg(
        long,
        value_name = "CARD",
        requires = "turn",
        value_parser = study::card,
        verbatim_doc_comment
    )]
    pub(crate) river: Option<Card>,

    /// Actions of the river that lead to the decision
    #[arg(long, value_name = "ACTIONS", requires = "river", value_parser = line::line)]
    pub(crate) river_line: Option<LineArg>,

    /// Target of the live solve as a share of the pot [default: 0.003]
    #[arg(
        long,
        value_name = "SHARE",
        requires = "turn",
        allow_negative_numbers = true,
        value_parser = parse::target,
    )]
    pub(crate) target: Option<f64>,

    /// Largest number of iterations of the live solve [default: 1000]
    #[arg(
        long,
        value_name = "COUNT",
        requires = "turn",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u64).range(1..),
    )]
    pub(crate) max_iterations: Option<u64>,

    /// Memory limit of the stored values of the live solve [default: 1GiB]
    #[arg(long, value_name = "SIZE", requires = "turn", value_parser = parse::memory)]
    pub(crate) memory_limit: Option<u64>,

    /// Solve the turn from the ranges alone, without the values of the pack
    #[arg(long, requires = "turn")]
    pub(crate) from_ranges: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `range`.
#[derive(Debug, Args)]
pub(crate) struct RangeArgs {
    /// Pack file
    #[arg(value_name = "PACK")]
    pub(crate) pack: PathBuf,

    /// Flop of the decision, with its real suits, such as Ks7d4c
    #[arg(long, value_name = "CARDS", value_parser = parse::flop)]
    pub(crate) flop: FlopArg,

    /// Actions of the flop that lead to the decision, such as check,bet:50
    #[arg(long, value_name = "ACTIONS", value_parser = line::line)]
    pub(crate) line: Option<LineArg>,

    /// List every hand of the range too
    #[arg(long)]
    pub(crate) hands: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

/// The arguments of `report`.
#[derive(Debug, Args)]
pub(crate) struct ReportArgs {
    /// Pack file
    #[arg(value_name = "PACK")]
    pub(crate) pack: PathBuf,

    /// Actions of the flop that lead to the decision, such as check,bet:50
    #[arg(long, value_name = "ACTIONS", value_parser = line::line)]
    pub(crate) line: Option<LineArg>,

    /// List every flop of the pack too
    #[arg(long)]
    pub(crate) flops: bool,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}

impl SampleArgs {
    /// Checks what the parser of one argument cannot: the smallest gap is
    /// not above the largest.
    ///
    /// # Errors
    ///
    /// Returns the error of the command line, as the parser writes one.
    pub(crate) fn check(&self) -> Result<(), clap::Error> {
        let (Some(smallest), Some(largest)) = (self.min_gap, self.max_gap) else {
            return Ok(());
        };
        if smallest <= largest {
            return Ok(());
        }
        let reason = format!(
            "the smallest gap of --min-gap, {smallest}, is above the largest gap of --max-gap, \
             {largest}"
        );
        let mut tool = Cli::command();
        tool.build();
        Err(match tool.find_subcommand_mut("sample") {
            Some(command) => command.error(ErrorKind::ValueValidation, reason),
            None => tool.error(ErrorKind::ValueValidation, reason),
        })
    }
}

/// The arguments of `sample`.
#[derive(Debug, Args)]
pub(crate) struct SampleArgs {
    /// Pack file
    #[arg(value_name = "PACK")]
    pub(crate) pack: PathBuf,

    /// Number of spots to draw
    #[arg(
        long,
        value_name = "COUNT",
        default_value = "10",
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(u32).range(1..=10_000),
    )]
    pub(crate) count: u32,

    /// Seed of the draws
    #[arg(
        long,
        value_name = "NUMBER",
        default_value = "0",
        allow_negative_numbers = true
    )]
    pub(crate) seed: u64,

    /// Only decisions of this player
    #[arg(long, value_name = "PLAYER", value_enum)]
    pub(crate) position: Option<PlayerArg>,

    /// Only decisions after this line of the flop; can be given more than once
    ///
    /// A line that leads to no decision of the flop is an error.
    #[arg(long, value_name = "ACTIONS", value_parser = line::line, verbatim_doc_comment)]
    pub(crate) line: Vec<LineArg>,

    /// Only flops with a pair (true) or without one (false)
    #[arg(long, value_name = "BOOL", hide_possible_values = true)]
    pub(crate) paired: Option<bool>,

    /// Only flops of one suit (true) or of two or three suits (false)
    #[arg(long, value_name = "BOOL", hide_possible_values = true)]
    pub(crate) monotone: Option<bool>,

    /// Only flops that one straight holds (true) or the others (false)
    #[arg(long, value_name = "BOOL", hide_possible_values = true)]
    pub(crate) connected: Option<bool>,

    /// Highest card of the flops: a rank such as K, or a span such as T-A
    #[arg(long, value_name = "RANKS", value_parser = study::rank_range)]
    pub(crate) high_card: Option<RankRange>,

    /// Smallest gap of the two best actions as a share of the pot [default: 0]
    #[arg(
        long,
        value_name = "SHARE",
        allow_negative_numbers = true,
        value_parser = parse::target,
    )]
    pub(crate) min_gap: Option<f64>,

    /// Largest gap of the two best actions as a share of the pot [default: none]
    #[arg(
        long,
        value_name = "SHARE",
        allow_negative_numbers = true,
        value_parser = parse::target,
    )]
    pub(crate) max_gap: Option<f64>,

    /// The form of the output.
    #[command(flatten)]
    pub(crate) view: ViewArgs,
}
