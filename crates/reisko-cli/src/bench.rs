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

use std::fs;
use std::path::PathBuf;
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
use crate::work::{flop_name, shown, write_file};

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
    cores: usize,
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
    let mut subgames = Vec::new();
    for reference in references() {
        if wanted(reference.case) {
            subgames.push(subgame_case(&reference, args, threads)?);
        }
    }
    let lookup = if wanted(BenchCase::Lookup) {
        Some(lookup_case(args.quick)?)
    } else {
        None
    };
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

/// Returns a count as a floating-point number. Counts of this command are
/// far below the 2^32 from which the conversion would be capped.
fn count(number: u64) -> f64 {
    f64::from(u32::try_from(number).unwrap_or(u32::MAX))
}

/// Writes a pack with made-up numbers to a file in the temporary directory
/// of the system, and times lookups of hands in it. The file is removed.
fn lookup_case(quick: bool) -> Result<LookupCase, CliError> {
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

    let path = temporary_file();
    write_file(&path, &bytes)?;
    let measured = time_lookups(&path, &flops, if quick { 2_000 } else { 20_000 });
    // The file is removed also if the lookups failed.
    let _ = fs::remove_file(&path);
    let (lookups, open, frequencies, values) = measured?;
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

/// Returns the path of the pack of the lookup case: a name with the number
/// of this process in the temporary directory of the system.
fn temporary_file() -> PathBuf {
    std::env::temp_dir().join(format!("reisko-bench-{}.pack", std::process::id()))
}

/// Opens a pack and looks up hands at decisions on its flops, picked with
/// a fixed seed. Returns the number of lookups of each kind, and the time
/// in microseconds to open the pack, of a lookup of frequencies and of a
/// lookup of values.
fn time_lookups(
    path: &std::path::Path,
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
/// files of the system where they exist, and the number of cores.
fn machine() -> Machine {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    Machine {
        processor: processor(&cpuinfo),
        cores: std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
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

/// Writes a number of bytes with a unit of 1,024.
fn bytes_text(bytes: u64) -> String {
    let megabytes = count(bytes >> 10) / 1_024.0;
    if megabytes >= 1_024.0 {
        format!("{:.2} GiB", megabytes / 1_024.0)
    } else {
        format!("{megabytes:.1} MiB")
    }
}

impl BenchOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        let unknown = || String::from("unknown");
        line(
            &mut text,
            format_args!(
                "machine: {}, {} cores, {} of memory",
                self.machine.processor.clone().unwrap_or_else(unknown),
                self.machine.cores,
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
                        "  solved to {} of the pot in {} iterations and {:.2} s, {:.4} s per \
                         iteration with its checks{}",
                        percent(solve.exploitability_share),
                        solve.iterations,
                        solve.seconds,
                        solve.seconds_per_iteration,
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
                        "  {iteration:.4} s per iteration and {check:.4} s per check of the \
                         exploitability, from {TIMED_ITERATIONS} iterations"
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
                    "lookup: pack of {} with {} blocks of {} flops, opened in {:.0} microseconds",
                    bytes_text(u64::try_from(lookup.pack_bytes).unwrap_or(u64::MAX)),
                    lookup.blocks,
                    lookup.flops,
                    lookup.open_microseconds
                ),
            );
            line(
                &mut text,
                format_args!(
                    "  {:.1} microseconds per lookup of frequencies and {:.1} of values, from {} \
                     lookups each",
                    lookup.frequencies_microseconds, lookup.values_microseconds, lookup.lookups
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
