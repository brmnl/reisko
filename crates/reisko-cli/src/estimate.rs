//! The command `estimate`: the memory, the storage and the time of a job.
//!
//! The memory and the time are measured on a sample of the flops and
//! extrapolated to the others by flop type. The storage follows from the
//! layout of a pack. The time comes from a short timed run on this machine
//! and an assumed number of iterations. This module reads the clock for
//! that run.

use std::collections::BTreeMap;
use std::time::Instant;

use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_cli::Job;
use reisko_postflop::{Solver, Subgame};
use reisko_store::{
    ALIGNMENT, ENTRY_LEN, FrequencyBlock, HANDS_PER_FLOP, HEADER_LEN, Manifest, PackInfo,
    TURN_VALUE_COLUMNS, ValueBlock,
};
use reisko_tree::{NodeKind, Position, Street};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::EstimateArgs;
use crate::error::CliError;
use crate::flops::{FlopType, sample_by_type};
use crate::generate::threads;
use crate::input;
use crate::work::flop_name;

/// The time of a job with predicted checks counts a check of the
/// exploitability after this many iterations: the step of the predicted
/// checks of `reisko_postflop::SolveOptions`. A solve with predicted checks
/// makes at most that many checks. A job with a fixed interval counts its
/// own interval.
const CHECK_INTERVAL: u64 = 10;

/// The result of `estimate` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct EstimateOutput<'a> {
    schema: u32,
    kind: &'static str,
    /// The job with every default filled in.
    job: &'a Job,
    tree: Tree,
    flops: Flops,
    memory: Memory,
    storage: Storage,
    time: Time,
}

/// The size of the betting tree, which is the same for every flop.
#[derive(Debug, Serialize)]
struct Tree {
    nodes: usize,
    decisions: PerStreet,
    actions: PerStreet,
}

/// One number for each street.
#[derive(Debug, Serialize)]
struct PerStreet {
    flop: usize,
    turn: usize,
    river: usize,
}

/// The flops of the job and the sample that was measured.
#[derive(Debug, Serialize)]
struct Flops {
    count: usize,
    measured: usize,
    /// `None` when every flop was measured.
    seed: Option<u64>,
    types: Vec<TypeSummary>,
    measurements: Vec<Measurement>,
}

/// The flops of one type.
#[derive(Debug, Serialize)]
struct TypeSummary {
    #[serde(rename = "type")]
    flop_type: FlopType,
    count: usize,
    measured: usize,
    /// The mean memory of the measured flops of the type.
    memory_bytes: u64,
    /// `None` without calibration.
    seconds_per_iteration: Option<f64>,
    seconds_per_check: Option<f64>,
}

/// What was measured on one flop.
#[derive(Debug, Serialize)]
struct Measurement {
    flop: String,
    #[serde(rename = "type")]
    flop_type: FlopType,
    hands: PerPlayer,
    memory_bytes: u64,
    /// `None` without calibration.
    seconds_per_iteration: Option<f64>,
    seconds_per_check: Option<f64>,
}

/// One number for each player.
#[derive(Debug, Serialize)]
struct PerPlayer {
    out_of_position: usize,
    in_position: usize,
}

/// The memory of the stored values of the solve of one flop. Flops are
/// solved one at a time.
#[derive(Debug, Serialize)]
struct Memory {
    limit_bytes: u64,
    largest_measured_bytes: u64,
    largest_measured_flop: String,
    upper_bound_bytes: u64,
}

/// The size of the pack of the job.
#[derive(Debug, Serialize)]
struct Storage {
    frequency_bits: u8,
    value_bits: u8,
    blocks_per_flop: usize,
    bytes_per_flop: u64,
    manifest_bytes: u64,
    pack_bytes: u64,
    /// Whether the job asks for the values for a safe re-solve of the turn.
    /// The numbers above include them if it does.
    turn_values: bool,
    /// The blocks and the bytes that these values take for one flop, or
    /// would take.
    turn_value_blocks_per_flop: usize,
    turn_value_bytes_per_flop: u64,
    /// The size of the pack without these values and with them.
    pack_bytes_without_turn_values: u64,
    pack_bytes_with_turn_values: u64,
}

/// The time of the job on this machine.
#[derive(Debug, Serialize)]
struct Time {
    calibrated: bool,
    calibration_iterations: u64,
    threads: usize,
    iterations: Range<u64>,
    /// `None` without calibration.
    seconds: Option<Range<f64>>,
    method: String,
}

/// A low and a high assumption, and the value at the iteration limit of
/// the job.
#[derive(Debug, Serialize)]
struct Range<T> {
    low: T,
    high: T,
    limit: T,
}

/// Estimates the memory, the storage and the time of a job.
pub(crate) fn estimate<'a>(
    args: &EstimateArgs,
    job: &'a Job,
) -> Result<EstimateOutput<'a>, CliError> {
    let invalid = |source| CliError::Job {
        path: args.job.display().to_string(),
        source,
    };
    job.check_memory().map_err(invalid)?;
    let threads = threads(args.threads);

    let per_type = usize::try_from(args.sample).unwrap_or(usize::MAX);
    let sampled = sample_by_type(job.flops(), per_type, args.seed);
    let seed = (sampled.len() < job.flops().len()).then_some(args.seed);
    let iterations = if args.no_calibration {
        0
    } else {
        args.calibration_iterations
    };
    let mut measurements = Vec::with_capacity(sampled.len());
    for flop in &sampled {
        let subgame = job.subgame(*flop).map_err(invalid)?;
        measurements.push(measure(job, *flop, subgame, iterations, threads)?);
    }

    let types = summarize(job.flops(), &measurements);
    let largest = measurements
        .iter()
        .max_by_key(|measurement| measurement.memory_bytes);
    let memory = Memory {
        limit_bytes: job.memory_limit(),
        largest_measured_bytes: largest.map_or(0, |measurement| measurement.memory_bytes),
        largest_measured_flop: largest.map_or_else(String::new, |found| found.flop.clone()),
        upper_bound_bytes: job
            .flops()
            .iter()
            .map(|flop| job.memory_bound(*flop))
            .max()
            .unwrap_or(0),
    };

    let limit = job.solve_options().max_iterations();
    let [low, high] = args.iterations.0.map(|count| count.min(limit));
    let assumed = Range { low, high, limit };
    let interval = check_interval(job);
    let seconds = (iterations > 0).then(|| Range {
        low: seconds(&types, assumed.low, interval),
        high: seconds(&types, assumed.high, interval),
        limit: seconds(&types, assumed.limit, interval),
    });
    let time = Time {
        calibrated: iterations > 0,
        calibration_iterations: iterations,
        threads,
        method: method(args, iterations, threads, &measurements, job, &assumed),
        iterations: assumed,
        seconds,
    };

    let stats = job.tree().stats();
    let per_street = |count: &dyn Fn(Street) -> usize| PerStreet {
        flop: count(Street::Flop),
        turn: count(Street::Turn),
        river: count(Street::River),
    };
    Ok(EstimateOutput {
        schema: SCHEMA,
        kind: "estimate",
        job,
        tree: Tree {
            nodes: stats.nodes(),
            decisions: per_street(&|street| stats.decisions(street)),
            actions: per_street(&|street| stats.actions(street)),
        },
        flops: Flops {
            count: job.flops().len(),
            measured: measurements.len(),
            seed,
            types,
            measurements,
        },
        memory,
        storage: storage(job, &input::file_name(&args.job))?,
        time,
    })
}

/// Measures the subgame of a flop, and times iterations and one check of
/// the exploitability on it if `iterations` is not 0.
fn measure(
    job: &Job,
    flop: [Card; 3],
    subgame: Subgame,
    iterations: u64,
    threads: usize,
) -> Result<Measurement, CliError> {
    let mut measurement = Measurement {
        flop: flop_name(flop),
        flop_type: FlopType::of(flop),
        hands: PerPlayer {
            out_of_position: subgame.hands(Position::OutOfPosition).len(),
            in_position: subgame.hands(Position::InPosition).len(),
        },
        memory_bytes: subgame.memory_bytes(),
        seconds_per_iteration: None,
        seconds_per_check: None,
    };
    if iterations > 0 {
        // The memory was checked against the limit of the job before, and
        // the solver checks it again before it allocates.
        let solver = Solver::with_memory_limit(subgame, Discount::dcfr(), job.memory_limit())?;
        let mut solver = solver.with_threads(threads);
        let start = Instant::now();
        solver.run(iterations);
        let run = start.elapsed().as_secs_f64();
        let start = Instant::now();
        // Only the time of the check is of interest.
        let _ = solver.exploitability();
        let check = start.elapsed().as_secs_f64();
        measurement.seconds_per_iteration = Some(run / count(iterations));
        measurement.seconds_per_check = Some(check);
    }
    Ok(measurement)
}

/// Returns a count as a floating-point number. The conversion is exact up
/// to 2^53. A larger count becomes the nearest number that exists, which
/// is within one part in 2^53 of it.
fn count<T: TryInto<u64>>(number: T) -> f64 {
    let number: u64 = number.try_into().unwrap_or(u64::MAX);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a count above 2^53 is rounded, which the documentation states"
    )]
    let converted = number as f64;
    converted
}

/// Returns the flops of each type with the means of what was measured.
fn summarize(flops: &[[Card; 3]], measurements: &[Measurement]) -> Vec<TypeSummary> {
    let mut counts: BTreeMap<FlopType, usize> = BTreeMap::new();
    for flop in flops {
        *counts.entry(FlopType::of(*flop)).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(flop_type, total)| {
            let measured: Vec<&Measurement> = measurements
                .iter()
                .filter(|measurement| measurement.flop_type == flop_type)
                .collect();
            let mean = |value: &dyn Fn(&Measurement) -> Option<f64>| -> Option<f64> {
                let values: Vec<f64> = measured.iter().filter_map(|found| value(found)).collect();
                (!values.is_empty()).then(|| values.iter().sum::<f64>() / count(values.len()))
            };
            TypeSummary {
                flop_type,
                count: total,
                measured: measured.len(),
                memory_bytes: measured
                    .iter()
                    .map(|found| found.memory_bytes)
                    .sum::<u64>()
                    .checked_div(u64::try_from(measured.len()).unwrap_or(u64::MAX))
                    .unwrap_or(0),
                seconds_per_iteration: mean(&|found| found.seconds_per_iteration),
                seconds_per_check: mean(&|found| found.seconds_per_check),
            }
        })
        .collect()
}

/// Returns the number of iterations between two checks of the
/// exploitability that the time of a job counts: the fixed interval of the
/// job, or [`CHECK_INTERVAL`] for a job with predicted checks.
fn check_interval(job: &Job) -> u64 {
    job.check_interval().unwrap_or(CHECK_INTERVAL)
}

/// Returns the seconds of the whole job if every flop runs the given
/// number of iterations: the iterations, one check of the exploitability at
/// the start and one after every `interval` iterations, the last one at the
/// end.
fn seconds(types: &[TypeSummary], iterations: u64, interval: u64) -> f64 {
    let checks = 1 + iterations.div_ceil(interval.max(1));
    types
        .iter()
        .map(|summary| {
            let iteration = summary.seconds_per_iteration.unwrap_or(0.0);
            let check = summary.seconds_per_check.unwrap_or(0.0);
            count(summary.count) * (count(iterations) * iteration + count(checks) * check)
        })
        .sum()
}

/// Says in words how the time was estimated.
fn method(
    args: &EstimateArgs,
    iterations: u64,
    threads: usize,
    measurements: &[Measurement],
    job: &Job,
    assumed: &Range<u64>,
) -> String {
    let flops = job.flops().len();
    let measured = measurements.len();
    let sample = if measured == flops {
        format!("all {} of the job", plural(flops, "flop"))
    } else {
        format!(
            "{measured} of the {flops} flops of the job, up to {} of each flop type, picked with \
             the seed {}; the other flops are extrapolated with the mean of their type",
            args.sample, args.seed
        )
    };
    if iterations == 0 {
        return format!(
            "No time was measured, because the calibration was switched off. The memory was \
             measured on {sample}."
        );
    }
    format!(
        "Timed {} and one check of the exploitability with {} on {sample}. A flop is assumed to \
         need {} to {} iterations, with a check at the start and after every {} \
         iterations; `limit` is the time if every flop runs to the limit of {} iterations. The \
         flops are assumed to be solved one after another. The number of iterations that a \
         target needs is not known before a solve.",
        plural(
            usize::try_from(iterations).unwrap_or(usize::MAX),
            "iteration"
        ),
        plural(threads, "thread"),
        assumed.low,
        assumed.high,
        check_interval(job),
        assumed.limit
    )
}

/// Returns a count with its noun, such as `1 thread` or `4 threads`.
fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Returns the length of a block rounded up to the alignment of a pack.
fn aligned(length: usize) -> u64 {
    u64::try_from(length)
        .unwrap_or(u64::MAX)
        .next_multiple_of(ALIGNMENT)
}

/// Computes the size of the pack of a job: for every decision of the flop
/// and every flop, a block of frequencies and a block of values for all
/// 1,176 hands, each with an entry in the index, plus the header and the
/// manifest. `file` is the name of the job file as the manifest records it.
fn storage(job: &Job, file: &str) -> Result<Storage, CliError> {
    let store = |error: &dyn std::fmt::Display| CliError::Store(error.to_string());
    let frequency = job.frequency_precision();
    let value = job.value_precision();

    // The length of the blocks of a decision by its number of actions,
    // taken from the encoder of the pack format.
    let mut lengths: BTreeMap<usize, u64> = BTreeMap::new();
    let mut blocks = 0_usize;
    let mut per_flop = 0_u64;
    for node in job.tree().nodes() {
        let NodeKind::Decision { children, .. } = node.kind() else {
            continue;
        };
        if node.street() != Street::Flop {
            continue;
        }
        let actions = children.len();
        let length = if let Some(length) = lengths.get(&actions) {
            *length
        } else {
            let numbers = HANDS_PER_FLOP * actions;
            let frequencies = vec![1.0 / count(actions); numbers];
            let frequencies = FrequencyBlock::encode(&frequencies, actions, frequency)
                .map_err(|error| store(&error))?;
            let values = ValueBlock::encode(&vec![0.0; numbers], actions, value)
                .map_err(|error| store(&error))?;
            let length = aligned(frequencies.len()) + aligned(values.len());
            lengths.insert(actions, length);
            length
        };
        blocks += 2;
        per_flop += length + 2 * aligned(ENTRY_LEN);
    }

    let zeros = "0".repeat(64);
    let manifest = Manifest::new(pack_info(job, file), &zeros, &zeros)
        .and_then(|manifest| manifest.to_json())
        .map_err(|error| store(&error))?;
    let manifest_bytes = u64::try_from(manifest.len()).unwrap_or(u64::MAX);

    // One block for every line of the flop that leads to the turn, with a
    // value for each hand, turn card and player.
    let turn_blocks = job.turn_nodes().len();
    let turn_block = ValueBlock::encode(
        &vec![0.0; HANDS_PER_FLOP * TURN_VALUE_COLUMNS],
        TURN_VALUE_COLUMNS,
        value,
    )
    .map_err(|error| store(&error))?;
    let turn_per_flop = u64::try_from(turn_blocks)
        .unwrap_or(u64::MAX)
        .saturating_mul(aligned(turn_block.len()).saturating_add(aligned(ENTRY_LEN)));

    let flops = u64::try_from(job.flops().len()).unwrap_or(u64::MAX);
    let size = |per_flop: u64| {
        aligned(HEADER_LEN)
            .saturating_add(flops.saturating_mul(per_flop))
            .saturating_add(manifest_bytes)
    };
    let (without, with) = (size(per_flop), size(per_flop.saturating_add(turn_per_flop)));
    let stored = job.turn_values();
    Ok(Storage {
        frequency_bits: job.frequency_bits(),
        value_bits: job.value_bits(),
        blocks_per_flop: blocks.saturating_add(if stored { turn_blocks } else { 0 }),
        bytes_per_flop: per_flop.saturating_add(if stored { turn_per_flop } else { 0 }),
        manifest_bytes,
        pack_bytes: if stored { with } else { without },
        turn_values: stored,
        turn_value_blocks_per_flop: turn_blocks,
        turn_value_bytes_per_flop: turn_per_flop,
        pack_bytes_without_turn_values: without,
        pack_bytes_with_turn_values: with,
    })
}

/// Returns the statement of a pack with the settings of a job and one
/// exploitability per flop, to measure the length of the manifest. The
/// version, the date and the exploitabilities are placeholders of the usual
/// length, so the length is close to that of the real manifest but not
/// exact.
fn pack_info(job: &Job, file: &str) -> PackInfo {
    let mut info = PackInfo::new("0.0.0", "2000-01-01")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), file);
    for flop in job.flops() {
        info = info.with_exploitability(flop.map(Card::id), 0.001_234_567_890_123_4);
    }
    info
}

#[cfg(test)]
mod tests {
    use reisko_cards::canonical_flops;
    use reisko_store::{BlockKind, Key, Pack, PackWriter};

    use super::*;
    use crate::flops::{MEASURE_ALL, SplitMix64};

    #[test]
    fn a_count_is_converted_without_a_cap() {
        assert_eq!(count(0_usize).to_bits(), 0.0_f64.to_bits());
        assert_eq!(count(1_755_usize).to_bits(), 1_755.0_f64.to_bits());
        // Above 2^32, and exact up to 2^53.
        let above: u64 = (1 << 32) + 1;
        assert_eq!(count(above).to_bits(), 4_294_967_297.0_f64.to_bits());
        let largest_exact: u64 = 1 << 53;
        assert_eq!(
            count(largest_exact - 1).to_bits(),
            9_007_199_254_740_991.0_f64.to_bits()
        );
        assert_eq!(
            count(u64::MAX).to_bits(),
            18_446_744_073_709_551_615.0_f64.to_bits()
        );
    }

    #[test]
    fn twice_the_iterations_take_twice_the_time_above_2_to_the_32() {
        let types = [TypeSummary {
            flop_type: FlopType::Rainbow,
            count: 3,
            measured: 3,
            memory_bytes: 0,
            seconds_per_iteration: Some(0.5),
            seconds_per_check: Some(0.0),
        }];
        let low = seconds(&types, 4_294_967_295, CHECK_INTERVAL);
        let high = seconds(&types, 8_589_934_590, CHECK_INTERVAL);
        assert_eq!(low.to_bits(), (3.0 * 0.5 * 4_294_967_295.0_f64).to_bits());
        assert_eq!(high.to_bits(), (2.0 * low).to_bits());
    }

    #[test]
    fn the_storage_is_the_length_of_a_pack_with_that_layout() {
        // A pack with a block of frequencies and a block of values for
        // every decision of the flop and every flop, written by the writer
        // of the pack format.
        for (name, text) in [
            ("small.json", include_str!("../tests/data/jobs/small.json")),
            (
                "all-flops.json",
                include_str!("../tests/data/jobs/all-flops.json"),
            ),
        ] {
            let job = Job::parse(text).unwrap();
            let frequency = job.frequency_precision();
            let value = job.value_precision();
            // A few flops are enough to check the layout.
            let flops = &job.flops()[..job.flops().len().min(3)];
            let mut writer = PackWriter::new();
            let mut blocks = 0;
            for flop in flops {
                for (id, node) in job.tree().nodes().iter().enumerate() {
                    let NodeKind::Decision { children, .. } = node.kind() else {
                        continue;
                    };
                    if node.street() != Street::Flop {
                        continue;
                    }
                    let actions = children.len();
                    let numbers = HANDS_PER_FLOP * actions;
                    // Every hand takes its first action.
                    let mut frequencies = vec![0.0; numbers];
                    frequencies
                        .iter_mut()
                        .step_by(actions)
                        .for_each(|first| *first = 1.0);
                    let frequencies = FrequencyBlock::encode(&frequencies, actions, frequency);
                    let values = ValueBlock::encode(&vec![1.5; numbers], actions, value);
                    let node = u32::try_from(id).unwrap();
                    let cards = flop.map(Card::id);
                    let key = Key::new(cards, node, BlockKind::FREQUENCIES).unwrap();
                    writer.add(key, frequencies.unwrap()).unwrap();
                    let key = Key::new(cards, node, BlockKind::VALUES).unwrap();
                    writer.add(key, values.unwrap()).unwrap();
                    blocks += 2;
                }
            }
            let pack = writer.finish(&pack_info(&job, name)).unwrap();

            let storage = storage(&job, name).unwrap();
            assert_eq!(storage.blocks_per_flop * flops.len(), blocks, "{name}");
            // The estimate is for all flops of the job. Without the
            // manifest it is the header and the same bytes for every flop.
            let all = u64::try_from(job.flops().len()).unwrap();
            let written = u64::try_from(flops.len()).unwrap();
            let fixed = aligned(HEADER_LEN) + storage.manifest_bytes;
            assert_eq!(
                storage.pack_bytes,
                fixed + all * storage.bytes_per_flop,
                "{name}"
            );
            if all == written {
                assert_eq!(
                    u64::try_from(pack.len()).unwrap(),
                    storage.pack_bytes,
                    "{name}"
                );
            } else {
                // The manifest of the shorter pack lists fewer flops.
                let manifest = Pack::parse(&pack).unwrap().header().manifest_len();
                let without_manifest = u64::try_from(pack.len()).unwrap() - manifest;
                let expected = aligned(HEADER_LEN) + written * storage.bytes_per_flop;
                assert_eq!(without_manifest, expected, "{name}");
            }
        }
    }

    fn flop(codes: &str) -> [Card; 3] {
        let cards = Card::parse_list(codes).unwrap();
        [cards[0], cards[1], cards[2]]
    }

    #[test]
    fn flops_have_five_types() {
        assert_eq!(FlopType::of(flop("Ks 7d 4c")), FlopType::Rainbow);
        assert_eq!(FlopType::of(flop("Ks 7s 4c")), FlopType::TwoTone);
        assert_eq!(FlopType::of(flop("Ks 7d 4s")), FlopType::TwoTone);
        assert_eq!(FlopType::of(flop("Kd 7s 4s")), FlopType::TwoTone);
        assert_eq!(FlopType::of(flop("Ks 7s 4s")), FlopType::Monotone);
        assert_eq!(FlopType::of(flop("Ks Kd 4c")), FlopType::Paired);
        assert_eq!(FlopType::of(flop("Ks 4d 4s")), FlopType::Paired);
        assert_eq!(FlopType::of(flop("Ks 4s Kd")), FlopType::Paired);
        assert_eq!(FlopType::of(flop("Ks Kd Kc")), FlopType::Trips);
    }

    #[test]
    fn the_types_of_all_flops_have_the_known_counts() {
        // 286 sets of three ranks: once in three suits, three times in two
        // suits and once in one suit. 156 pairs with a third rank, each
        // with two suit patterns. 13 ranks of three of a kind.
        let mut counts: BTreeMap<FlopType, usize> = BTreeMap::new();
        for flop in canonical_flops() {
            *counts.entry(FlopType::of(flop.cards())).or_default() += 1;
        }
        let expected = [
            (FlopType::Rainbow, 286),
            (FlopType::TwoTone, 858),
            (FlopType::Monotone, 286),
            (FlopType::Paired, 312),
            (FlopType::Trips, 13),
        ];
        assert_eq!(counts.into_iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_small_job_is_measured_in_full() {
        let flops: Vec<[Card; 3]> = canonical_flops()
            .iter()
            .take(MEASURE_ALL)
            .map(|flop| flop.cards())
            .collect();
        assert_eq!(sample_by_type(&flops, 1, 0), flops);
        assert_eq!(sample_by_type(&flops, 0, 7), flops);
    }

    #[test]
    fn a_sample_covers_every_type_and_depends_only_on_the_seed() {
        let flops: Vec<[Card; 3]> = canonical_flops().iter().map(|flop| flop.cards()).collect();
        let picked = sample_by_type(&flops, 2, 0);
        assert_eq!(picked.len(), 10);
        for flop_type in [
            FlopType::Rainbow,
            FlopType::TwoTone,
            FlopType::Monotone,
            FlopType::Paired,
            FlopType::Trips,
        ] {
            let of_type = picked
                .iter()
                .filter(|flop| FlopType::of(**flop) == flop_type)
                .count();
            assert_eq!(of_type, 2, "{flop_type:?}");
        }
        // The sample keeps the order of the job and has no flop twice.
        let places: Vec<usize> = picked
            .iter()
            .map(|flop| flops.iter().position(|other| other == flop).unwrap())
            .collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]));

        assert_eq!(sample_by_type(&flops, 2, 0), picked);
        assert_ne!(sample_by_type(&flops, 2, 1), picked);
        // A type with fewer flops than asked for is taken in full.
        assert_eq!(sample_by_type(&flops, 20, 0).len(), 4 * 20 + 13);
        assert_eq!(sample_by_type(&flops, 0, 0), Vec::<[Card; 3]>::new());
    }

    #[test]
    fn the_generator_matches_its_reference_values() {
        // The first outputs of SplitMix64 for the seed 0, as its reference
        // implementation gives them.
        let mut generator = SplitMix64::new(0);
        assert_eq!(generator.next(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(generator.next(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(generator.next(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn the_time_counts_iterations_and_checks() {
        let summary = |total: usize, iteration: f64, check: f64| TypeSummary {
            flop_type: FlopType::Rainbow,
            count: total,
            measured: 1,
            memory_bytes: 0,
            seconds_per_iteration: Some(iteration),
            seconds_per_check: Some(check),
        };
        // 3 flops with 100 iterations of 2 s and 11 checks of 4 s, and 1
        // flop with 100 iterations of 1 s and 11 checks of 1 s.
        let types = [summary(3, 2.0, 4.0), summary(1, 1.0, 1.0)];
        let total = seconds(&types, 100, CHECK_INTERVAL);
        assert!((total - (3.0 * (200.0 + 44.0) + 111.0)).abs() < 1e-9);
        // 95 iterations have a check at the start and ten more.
        let total = seconds(&types[1..], 95, CHECK_INTERVAL);
        assert!((total - (95.0 + 11.0)).abs() < 1e-9);
        // With a check every 25 iterations, 100 iterations have five
        // checks, and 95 iterations too: the last one is at the end.
        let total = seconds(&types[1..], 100, 25);
        assert!((total - (100.0 + 5.0)).abs() < 1e-9);
        let total = seconds(&types[1..], 95, 25);
        assert!((total - (95.0 + 5.0)).abs() < 1e-9);
        // An interval above the iterations leaves the check at the start
        // and the one at the end, and an interval of 1 checks after every
        // iteration.
        let total = seconds(&types[1..], 95, 1_000);
        assert!((total - (95.0 + 2.0)).abs() < 1e-9);
        let total = seconds(&types[1..], 95, 1);
        assert!((total - (95.0 + 96.0)).abs() < 1e-9);
    }
}
