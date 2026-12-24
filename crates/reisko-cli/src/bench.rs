//! The command `bench`: measure speed and memory on this machine.
//!
//! The cases are the reference subgames of `docs/BENCHMARKS.md` and a
//! lookup in a pack. All three subgames are a single-raised pot between the
//! button and the big blind at 100 big blinds: a pot of 550 chips and 9,750
//! chips behind, with a big blind of 100 chips. They are the subgames of
//! the criterion benchmark `targets` of `reisko-postflop`.
//!
//! This module reads the clock to time the cases. It reads `/proc/cpuinfo`,
//! `/proc/meminfo` and `/proc/self/status` to state the machine and the
//! memory of the process, where these files exist.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Instant;

use reisko_cards::{Card, canonical_flops};
use reisko_cfr::Discount;
use reisko_postflop::{SolveOptions, Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_reader::PackReader;
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, PackInfo, PackWriter, Precision, ValueBlock,
    hands,
};
use reisko_tree::{BetTree, Position, Street, TreeConfig};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::{BenchArgs, BenchCase};
use crate::error::CliError;
use crate::flops::SplitMix64;
use crate::generate::threads;
use crate::packs::{line, percent};
use crate::work::{flop_name, shown};

/// The range of the big blind after a call of a button raise.
const BIG_BLIND: &str = "22-99, A2s-A9s, K2s+, Q5s+, J7s+, T7s+, 96s+, 85s+, 75s+, 64s+, 54s, \
                         A2o-AJo, K8o+, Q9o+, J9o+, T9o, 98o";

/// The range of a button raise.
const BUTTON: &str = "22+, A2s+, K2s+, Q4s+, J6s+, T6s+, 96s+, 85s+, 75s+, 64s+, 53s+, A2o+, \
                      K8o+, Q9o+, J9o+, T8o+, 98o";

/// The pot and the chips behind of the reference subgames.
const POT: u32 = 550;
const STACK: u32 = 9_750;

/// The iterations that are timed when a case is not solved to the target.
const TIMED_ITERATIONS: u64 = 2;

/// The flops, the decisions per flop and the actions per decision of the
/// pack of the lookup case.
const LOOKUP_FLOPS: usize = 60;
const LOOKUP_NODES: u32 = 4;
const LOOKUP_ACTIONS: usize = 3;

/// The name of the pack of the lookup case inside the directory of the run.
const LOOKUP_PACK: &str = "lookup.pack";

/// The names that are tried for the directory of the run.
const DIRECTORY_NAMES: u32 = 100;

/// The significant digits of a time in the text.
const TIME_DIGITS: usize = 3;

/// The most decimals of a time in the text. No time of this command is
/// shorter than what these show.
const TIME_DECIMALS: usize = 12;

/// The result of `bench` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct BenchOutput {
    schema: u32,
    kind: &'static str,
    version: &'static str,
    quick: bool,
    threads: usize,
    memory_limit: u64,
    machine: Machine,
    subgames: Vec<SubgameCase>,
    /// `None` if the lookup case was not run.
    lookup: Option<LookupCase>,
}

/// The machine that ran the cases.
#[derive(Debug, Serialize)]
struct Machine {
    /// `None` where the system does not say.
    processor: Option<String>,
    /// The logical processors that the process can use. A core with two
    /// threads counts as two.
    logical_processors: usize,
    memory_bytes: Option<u64>,
}

/// One reference subgame.
#[derive(Debug, Serialize)]
struct SubgameCase {
    case: &'static str,
    board: String,
    tree: &'static str,
    nodes: usize,
    hands: Hands,
    /// The memory of the stored values of a solve.
    memory_bytes: u64,
    /// Why the case was not run. `None` if it was.
    skipped: Option<String>,
    /// The time of one iteration and of one check of the exploitability,
    /// from a few timed iterations. `None` if the case was solved to the
    /// target or skipped.
    seconds_per_iteration: Option<f64>,
    seconds_per_check: Option<f64>,
    /// The solve to the target. `None` if the case was only timed or
    /// skipped.
    solve: Option<Solve>,
    /// The largest memory that the process held up to the end of the case.
    /// `None` where the system does not say.
    peak_memory_bytes: Option<u64>,
}

/// The hands of each player on the board.
#[derive(Debug, Serialize)]
struct Hands {
    out_of_position: usize,
    in_position: usize,
}

/// A solve to the target.
#[derive(Debug, Serialize)]
struct Solve {
    target: f64,
    iterations: u64,
    converged: bool,
    exploitability_share: f64,
    seconds: f64,
    seconds_per_iteration: f64,
}

/// Lookups in a pack.
#[derive(Debug, Serialize)]
struct LookupCase {
    pack_bytes: usize,
    flops: usize,
    blocks: usize,
    lookups: u64,
    /// The time to open the pack: to read and check its header, its index
    /// and its manifest.
    open_microseconds: f64,
    /// The mean time of a lookup of the frequencies, and of the values, of
    /// one hand at one decision.
    frequencies_microseconds: f64,
    values_microseconds: f64,
}

/// A reference subgame before it is set up.
struct Reference {
    case: BenchCase,
    name: &'static str,
    board: &'static str,
    tree: &'static str,
    config: TreeConfig,
}

/// Returns the reference subgames.
fn references() -> [Reference; 3] {
    [
        Reference {
            case: BenchCase::River,
            name: "river",
            board: "Ks 7d 4c 3h 2s",
            tree: "default: two bet sizes, two raise sizes, all-in, three raises",
            config: TreeConfig::new(Street::River, POT, STACK),
        },
        Reference {
            case: BenchCase::Turn,
            name: "turn",
            board: "Ks 7d 4c 3h",
            tree: "default: two bet sizes, two raise sizes, all-in, three raises",
            config: TreeConfig::new(Street::Turn, POT, STACK),
        },
        Reference {
            case: BenchCase::Flop,
            name: "flop",
            board: "Ks 7d 4c",
            tree: "two bet sizes and all-in, no raises",
            config: TreeConfig::new(Street::Flop, POT, STACK).with_max_raises(0),
        },
    ]
}

/// Runs the cases that were asked for.
pub(crate) fn bench(args: &BenchArgs) -> Result<BenchOutput, CliError> {
    let wanted = |case: BenchCase| args.cases.is_empty() || args.cases.contains(&case);
    let threads = threads(args.threads);
    // The directory of the lookup case is created before the first case,
    // so that a temporary directory that cannot be used is found at once
    // and not after the subgames. It is removed when the run ends, also if
    // a case fails.
    let directory = if wanted(BenchCase::Lookup) {
        Some(PrivateDirectory::create(&std::env::temp_dir())?)
    } else {
        None
    };
    let mut subgames = Vec::new();
    for reference in references() {
        if wanted(reference.case) {
            subgames.push(subgame_case(&reference, args, threads)?);
        }
    }
    let lookup = match &directory {
        Some(directory) => Some(lookup_case(args.quick, directory)?),
        None => None,
    };
    drop(directory);
    Ok(BenchOutput {
        schema: SCHEMA,
        kind: "bench",
        version: env!("CARGO_PKG_VERSION"),
        quick: args.quick,
        threads,
        memory_limit: args.memory_limit,
        machine: machine(),
        subgames,
        lookup,
    })
}

/// Returns the error of a reference that cannot be set up. That would be a
/// mistake in this module.
fn broken(error: &dyn std::fmt::Display) -> CliError {
    CliError::Store(format!("a reference subgame cannot be set up: {error}"))
}

/// Sets up a reference subgame and solves or times it.
///
/// The river is always solved to the target. The turn and the flop are
/// solved to the target unless the run is quick. A quick run times a few
/// iterations and one check of the exploitability instead. A subgame that
/// needs more than the memory limit is not run.
fn subgame_case(
    reference: &Reference,
    args: &BenchArgs,
    threads: usize,
) -> Result<SubgameCase, CliError> {
    let board = Card::parse_list(reference.board).map_err(|error| broken(&error))?;
    let range = |notation: &str| -> Result<Vec<([Card; 2], f64)>, CliError> {
        let range: HandRange = notation.parse().map_err(|error| broken(&error))?;
        Ok(range.iter().collect())
    };
    let tree = BetTree::build(&reference.config).map_err(|error| broken(&error))?;
    let nodes = tree.len();
    let subgame = Subgame::new(&board, &range(BIG_BLIND)?, &range(BUTTON)?, tree)
        .map_err(|error| broken(&error))?;
    let mut case = SubgameCase {
        case: reference.name,
        board: board.iter().map(ToString::to_string).collect(),
        tree: reference.tree,
        nodes,
        hands: Hands {
            out_of_position: subgame.hands(Position::OutOfPosition).len(),
            in_position: subgame.hands(Position::InPosition).len(),
        },
        memory_bytes: subgame.memory_bytes(),
        skipped: None,
        seconds_per_iteration: None,
        seconds_per_check: None,
        solve: None,
        peak_memory_bytes: None,
    };
    if case.memory_bytes > args.memory_limit {
        case.skipped = Some(format!(
            "the solve needs {} bytes, above the memory limit of {} bytes",
            case.memory_bytes, args.memory_limit
        ));
        return Ok(case);
    }
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
    if args.quick && reference.case != BenchCase::River {
        let start = Instant::now();
        solver.run(TIMED_ITERATIONS);
        let run = start.elapsed().as_secs_f64();
        let start = Instant::now();
        // Only the time of the check is of interest.
        let _ = solver.exploitability();
        case.seconds_per_check = Some(start.elapsed().as_secs_f64());
        case.seconds_per_iteration = Some(run / count(TIMED_ITERATIONS));
    } else {
        let options = SolveOptions::new();
        let start = Instant::now();
        let reached = solver.solve(&options);
        let seconds = start.elapsed().as_secs_f64();
        case.solve = Some(Solve {
            target: options.target(),
            iterations: reached.iterations(),
            converged: reached.converged(),
            exploitability_share: reached.exploitability_share(),
            seconds,
            seconds_per_iteration: seconds / count(reached.iterations().max(1)),
        });
    }
    case.peak_memory_bytes = peak_memory();
    Ok(case)
}

/// Returns a count as a floating-point number. A count above 2^53 is
/// rounded to the nearest number that the type has.
fn count(number: u64) -> f64 {
    let half = |bits: u64| f64::from(u32::try_from(bits & 0xFFFF_FFFF).unwrap_or(u32::MAX));
    half(number >> 32) * 4_294_967_296.0 + half(number)
}

/// A directory that this run created in the temporary directory of the
/// system. It is removed with the pack in it when the value is dropped, so
/// also if the case fails.
struct PrivateDirectory {
    path: PathBuf,
}

impl PrivateDirectory {
    /// Creates the directory. Its name has the number of this process and
    /// a counter. A name that exists, as a directory, a file or a link, is
    /// never used: the next one is tried.
    fn create(parent: &Path) -> Result<Self, CliError> {
        let mut taken = None;
        for counter in 0..DIRECTORY_NAMES {
            let name = format!("reisko-bench-{}-{counter}", std::process::id());
            let path = parent.join(name);
            match create_private(&path) {
                Ok(()) => return Ok(PrivateDirectory { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    taken = Some((path, error));
                }
                Err(source) => {
                    return Err(CliError::Write {
                        path: shown(&path),
                        source,
                    });
                }
            }
        }
        let (path, source) =
            taken.unwrap_or_else(|| (parent.to_owned(), io::ErrorKind::AlreadyExists.into()));
        Err(CliError::Write {
            path: shown(&path),
            source,
        })
    }

    /// Writes the pack into the directory and returns its path. The
    /// directory is new and belongs to this run, so no file is there.
    fn write_pack(&self, bytes: &[u8]) -> Result<PathBuf, CliError> {
        let path = self.path.join(LOOKUP_PACK);
        File::options()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|source| CliError::Write {
                path: shown(&path),
                source,
            })?;
        Ok(path)
    }
}

impl Drop for PrivateDirectory {
    fn drop(&mut self) {
        // Nothing can be done about a failure here. Only the file that the
        // run wrote is removed, and the directory if it is then empty.
        let _ = fs::remove_file(self.path.join(LOOKUP_PACK));
        let _ = fs::remove_dir(&self.path);
    }
}

/// Creates one directory, as `std::fs::create_dir` does: the call fails if
/// anything has the name, and it does not follow a link. Where the system
/// has permissions, only the user of the run can use the directory.
fn create_private(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Writes a pack with made-up numbers to a file in the directory of this
/// run, and times lookups of hands in it. The file is removed with the
/// directory.
fn lookup_case(quick: bool, directory: &PrivateDirectory) -> Result<LookupCase, CliError> {
    let store = |error: &dyn std::fmt::Display| CliError::Store(error.to_string());
    let flops: Vec<[Card; 3]> = canonical_flops()
        .iter()
        .step_by(1_755 / LOOKUP_FLOPS)
        .take(LOOKUP_FLOPS)
        .map(|flop| flop.cards())
        .collect();
    let mut generator = SplitMix64::new(1);
    // A number from 0 to 1 with 16 bits.
    let mut unit = || f64::from(u16::try_from(generator.next() >> 48).unwrap_or(0)) / 65_535.0;
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new(env!("CARGO_PKG_VERSION"), "2000-01-01")
        .with_license("CC0-1.0")
        .with_origin("reisko bench", "none");
    for flop in &flops {
        let ids = flop.map(Card::id);
        info = info.with_exploitability(ids, 0.003);
        for node in 0..LOOKUP_NODES {
            let mut frequencies = Vec::with_capacity(HANDS_PER_FLOP * LOOKUP_ACTIONS);
            let mut values = Vec::with_capacity(HANDS_PER_FLOP * LOOKUP_ACTIONS);
            for _ in 0..HANDS_PER_FLOP {
                // Three frequencies that sum to one.
                let (first, second) = (unit(), unit());
                let (low, high) = (first.min(second), first.max(second));
                frequencies.extend([low, high - low, 1.0 - high]);
                values.extend([unit() * 1_000.0, unit() * 1_000.0, unit() * 1_000.0]);
            }
            let block = FrequencyBlock::encode(&frequencies, LOOKUP_ACTIONS, Precision::Bits16);
            let key = Key::new(ids, node, BlockKind::FREQUENCIES).map_err(|error| store(&error))?;
            writer
                .add(key, block.map_err(|error| store(&error))?)
                .map_err(|error| store(&error))?;
            let block = ValueBlock::encode(&values, LOOKUP_ACTIONS, Precision::Bits16);
            let key = Key::new(ids, node, BlockKind::VALUES).map_err(|error| store(&error))?;
            writer
                .add(key, block.map_err(|error| store(&error))?)
                .map_err(|error| store(&error))?;
        }
    }
    let blocks = writer.len();
    let bytes = writer.finish(&info).map_err(|error| store(&error))?;

    // No file is opened at a name that existed before the run.
    let path = directory.write_pack(&bytes)?;
    let (lookups, open, frequencies, values) =
        time_lookups(&path, &flops, if quick { 2_000 } else { 20_000 })?;
    Ok(LookupCase {
        pack_bytes: bytes.len(),
        flops: flops.len(),
        blocks,
        lookups,
        open_microseconds: open,
        frequencies_microseconds: frequencies,
        values_microseconds: values,
    })
}

/// Opens a pack and looks up hands at decisions on its flops, picked with
/// a fixed seed. Returns the number of lookups of each kind, and the time
/// in microseconds to open the pack, of a lookup of frequencies and of a
/// lookup of values.
fn time_lookups(
    path: &Path,
    flops: &[[Card; 3]],
    lookups: u64,
) -> Result<(u64, f64, f64, f64), CliError> {
    let failed = |error: &dyn std::fmt::Display| CliError::Pack {
        path: shown(path),
        reason: error.to_string(),
    };
    let start = Instant::now();
    let reader = PackReader::open(path).map_err(|error| failed(&error))?;
    let open = start.elapsed().as_secs_f64() * 1e6;

    // The places to look at, picked before the clock starts.
    let mut generator = SplitMix64::new(2);
    let mut places = Vec::new();
    for _ in 0..lookups {
        let flop = flops[generator.below(flops.len())];
        let node = u32::try_from(generator.below(LOOKUP_NODES as usize)).unwrap_or(0);
        let hand = hands(flop.map(Card::id))
            .and_then(|hands| hands.get(generator.below(HANDS_PER_FLOP)).copied())
            .and_then(|[low, high]| Some([Card::from_id(low)?, Card::from_id(high)?]))
            .ok_or_else(|| failed(&format!("no hand on the flop {}", flop_name(flop))))?;
        places.push((flop, node, hand));
    }
    let start = Instant::now();
    for (flop, node, hand) in &places {
        let found = reader
            .frequencies(*flop, *node, *hand)
            .map_err(|error| failed(&error))?;
        if !found.is_found() {
            return Err(failed(&"a lookup did not find its block"));
        }
    }
    let frequencies = start.elapsed().as_secs_f64() * 1e6 / count(lookups);
    let start = Instant::now();
    for (flop, node, hand) in &places {
        let found = reader
            .values(*flop, *node, *hand)
            .map_err(|error| failed(&error))?;
        if !found.is_found() {
            return Err(failed(&"a lookup did not find its block"));
        }
    }
    let values = start.elapsed().as_secs_f64() * 1e6 / count(lookups);
    Ok((lookups, open, frequencies, values))
}

/// States the machine: the name of the processor and the memory from the
/// files of the system where they exist, and the number of logical
/// processors.
fn machine() -> Machine {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    Machine {
        processor: processor(&cpuinfo),
        logical_processors: std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        memory_bytes: kilobytes(&meminfo, "MemTotal:"),
    }
}

/// Returns the name of the first processor of the text of
/// `/proc/cpuinfo`.
fn processor(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find(|line| line.starts_with("model name"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, name)| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// Returns the bytes of a line such as `MemTotal:  16303528 kB` of a file
/// of the system that counts in units of 1,024 bytes.
fn kilobytes(text: &str, field: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with(field))?;
    let number = line.trim_start_matches(field).trim().trim_end_matches("kB");
    number.trim().parse::<u64>().ok()?.checked_mul(1_024)
}

/// Returns the largest memory that this process held so far, where the
/// system says.
fn peak_memory() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    kilobytes(&status, "VmHWM:")
}

/// Writes a number of bytes with a unit of 1,024. No size is too large.
fn bytes_text(bytes: u64) -> String {
    let megabytes = count(bytes) / 1_048_576.0;
    if megabytes >= 1_024.0 {
        format!("{:.2} GiB", megabytes / 1_024.0)
    } else {
        format!("{megabytes:.1} MiB")
    }
}

/// Writes a time with three significant digits, so that a short time keeps
/// its digits: `0.00331`, `1.02`, `275`, `1540`.
fn time_text(time: f64) -> String {
    // The number in the form `3.31e-3`, rounded to the digits. Its exponent
    // says where the digits are.
    let rounded = format!("{time:.*e}", TIME_DIGITS - 1);
    let parts = rounded.split_once('e').and_then(|(_, exponent)| {
        Some((rounded.parse::<f64>().ok()?, exponent.parse::<i64>().ok()?))
    });
    // A time that is not a number has no such form and is written as it is.
    let Some((value, exponent)) = parts else {
        return rounded;
    };
    let last = i64::try_from(TIME_DIGITS - 1).unwrap_or(0);
    let decimals = usize::try_from(last.saturating_sub(exponent))
        .unwrap_or(0)
        .min(TIME_DECIMALS);
    format!("{value:.decimals$}")
}

impl BenchOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        let unknown = || String::from("unknown");
        line(
            &mut text,
            format_args!(
                "machine: {}, {} logical processors, {} of memory",
                self.machine.processor.clone().unwrap_or_else(unknown),
                self.machine.logical_processors,
                self.machine.memory_bytes.map_or_else(unknown, bytes_text)
            ),
        );
        line(
            &mut text,
            format_args!(
                "reisko {}, {} run, {} threads, memory limit {}",
                self.version,
                if self.quick { "quick" } else { "full" },
                self.threads,
                bytes_text(self.memory_limit)
            ),
        );
        for case in &self.subgames {
            line(
                &mut text,
                format_args!(
                    "{}: board {}, {} and {} hands, {} nodes, {} of stored values",
                    case.case,
                    case.board,
                    case.hands.out_of_position,
                    case.hands.in_position,
                    case.nodes,
                    bytes_text(case.memory_bytes)
                ),
            );
            if let Some(reason) = &case.skipped {
                line(&mut text, format_args!("  not run: {reason}"));
            }
            if let Some(solve) = &case.solve {
                line(
                    &mut text,
                    format_args!(
                        "  solved to {} of the pot in {} iterations and {} s, {} s per \
                         iteration with its checks{}",
                        percent(solve.exploitability_share),
                        solve.iterations,
                        time_text(solve.seconds),
                        time_text(solve.seconds_per_iteration),
                        if solve.converged {
                            ""
                        } else {
                            "; the target was not reached"
                        }
                    ),
                );
            }
            if let (Some(iteration), Some(check)) =
                (case.seconds_per_iteration, case.seconds_per_check)
            {
                line(
                    &mut text,
                    format_args!(
                        "  {} s per iteration and {} s per check of the exploitability, from \
                         {TIMED_ITERATIONS} iterations",
                        time_text(iteration),
                        time_text(check)
                    ),
                );
            }
            if let Some(peak) = case.peak_memory_bytes {
                line(
                    &mut text,
                    format_args!("  peak memory of the process so far: {}", bytes_text(peak)),
                );
            }
        }
        if let Some(lookup) = &self.lookup {
            line(
                &mut text,
                format_args!(
                    "lookup: pack of {} with {} blocks of {} flops, opened in {} microseconds",
                    bytes_text(u64::try_from(lookup.pack_bytes).unwrap_or(u64::MAX)),
                    lookup.blocks,
                    lookup.flops,
                    time_text(lookup.open_microseconds)
                ),
            );
            line(
                &mut text,
                format_args!(
                    "  {} microseconds per lookup of frequencies and {} of values, from {} \
                     lookups each",
                    time_text(lookup.frequencies_microseconds),
                    time_text(lookup.values_microseconds),
                    lookup.lookups
                ),
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_the_system_are_read() {
        let cpuinfo = "processor\t: 0\nvendor_id\t: Example\nmodel name\t: Example CPU 3000\n\
                       processor\t: 1\nmodel name\t: Example CPU 3000\n";
        assert_eq!(processor(cpuinfo), Some(String::from("Example CPU 3000")));
        assert_eq!(processor("processor\t: 0\n"), None);
        assert_eq!(processor("model name\t:\n"), None);
        assert_eq!(processor(""), None);

        let meminfo = "MemTotal:       16303528 kB\nMemFree:         1234 kB\n";
        assert_eq!(kilobytes(meminfo, "MemTotal:"), Some(16_303_528 * 1_024));
        assert_eq!(kilobytes(meminfo, "MemFree:"), Some(1_234 * 1_024));
        assert_eq!(kilobytes(meminfo, "VmHWM:"), None);
        assert_eq!(kilobytes("MemTotal: many kB\n", "MemTotal:"), None);
    }

    #[test]
    fn bytes_are_written_with_a_unit() {
        assert_eq!(bytes_text(0), "0.0 MiB");
        assert_eq!(bytes_text(1 << 20), "1.0 MiB");
        assert_eq!(bytes_text(268 << 20), "268.0 MiB");
        assert_eq!(bytes_text(1 << 30), "1.00 GiB");
        assert_eq!(bytes_text(3 << 30), "3.00 GiB");
        // A size has no cap.
        assert_eq!(bytes_text(4_096 << 30), "4096.00 GiB");
        assert_eq!(bytes_text(5_000 << 30), "5000.00 GiB");
        assert_eq!(bytes_text(u64::MAX), "17179869184.00 GiB");
        assert_eq!(count(u64::MAX).to_bits(), 2.0_f64.powi(64).to_bits());
        let exact = 2.0_f64.powi(53) + 2.0;
        assert_eq!(count((1 << 53) + 2).to_bits(), exact.to_bits());
    }

    #[test]
    fn times_are_written_with_three_significant_digits() {
        let cases = [
            (0.003_312, "0.00331"),
            (0.000_045_678, "0.0000457"),
            (0.033, "0.0330"),
            (0.2071, "0.207"),
            (1.0204, "1.02"),
            (1.0972, "1.10"),
            (9.996, "10.0"),
            (0.9996, "1.00"),
            (27.449, "27.4"),
            (275.4, "275"),
            (1_537.0, "1540"),
            (123_456.0, "123000"),
            (0.0, "0.00"),
            (1e-30, "0.000000000000"),
        ];
        for (time, text) in cases {
            assert_eq!(time_text(time), text, "{time}");
        }
        assert_eq!(time_text(f64::INFINITY), "inf");
        assert_eq!(time_text(f64::NAN), "NaN");
    }

    #[test]
    fn the_references_are_those_of_the_benchmarks() {
        // The ranges and the chips of the criterion benchmark of the
        // postflop solver, which the documentation of the benchmarks
        // describes.
        let targets = include_str!("../../reisko-postflop/benches/targets.rs");
        let joined = |text: &str| text.split_whitespace().collect::<String>();
        let source = joined(&targets.replace("\\\n", ""));
        for range in [BIG_BLIND, BUTTON] {
            assert!(source.contains(&joined(range)), "{range}");
        }
        assert!(targets.contains("const POT: u32 = 550;"));
        assert!(targets.contains("const STACK: u32 = 9_750;"));
        let boards: Vec<&str> = references()
            .iter()
            .map(|reference| reference.board)
            .collect();
        for board in &boards {
            assert!(targets.contains(&format!("\"{board}\"")), "{board}");
        }
        assert!(targets.contains("TreeConfig::new(Street::Flop, POT, STACK).with_max_raises(0)"));
        for range in [BIG_BLIND, BUTTON] {
            assert!(range.parse::<HandRange>().is_ok());
        }
    }
}
