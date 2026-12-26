//! Tests of `reisko estimate`. They run the built command.

mod common;

use std::path::{Path, PathBuf};

use common::{Run, TestResult, list, number, reisko, reisko_args, shape, text};
use reisko_cli::Job;
use serde_json::{Value, json};

/// The directory of the job files of the tests.
const JOBS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/jobs");

/// A small job with three flops and a small tree.
const SMALL: &str = include_str!("data/jobs/small.json");

/// Returns the path of a job file of the tests.
fn job(name: &str) -> String {
    format!("{JOBS}/{name}.json")
}

/// Writes a file into the directory that cargo gives to integration tests
/// and returns its path.
fn temporary(name: &str, content: &[u8]) -> TestResult<PathBuf> {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, content)?;
    Ok(path)
}

/// Runs `reisko estimate` on a file with more arguments, which are
/// separated by whitespace. The path can hold spaces.
fn run(path: &str, arguments: &str) -> TestResult<Run> {
    let mut all = vec!["estimate", path];
    all.extend(arguments.split_whitespace());
    // One thread unless a test says otherwise. The default is all cores.
    if !arguments.contains("--threads") {
        all.extend(["--threads", "1"]);
    }
    reisko_args(&all)
}

/// Runs `reisko estimate` on a job file of the tests and parses the result.
fn estimate(name: &str, arguments: &str) -> TestResult<Value> {
    run(&job(name), arguments)?.json()
}

#[test]
fn a_small_job_is_measured_in_full() -> TestResult {
    let first = run(&job("small"), "--no-calibration")?;
    let result = first.json()?;
    assert_eq!(result["schema"], json!(1));
    assert_eq!(result["kind"], json!("estimate"));

    // The job is written with every default filled in.
    assert_eq!(result["job"], Job::parse(SMALL)?.to_value());
    assert_eq!(result["job"]["solve"]["memory_limit"], json!(1_073_741_824));
    assert_eq!(
        result["job"]["flops"],
        json!(["4c7dKh", "3c8d8h", "2c9cTc"])
    );

    assert_eq!(result["tree"]["nodes"], json!(66));
    assert_eq!(
        result["tree"]["decisions"],
        json!({ "flop": 6, "turn": 11, "river": 12 })
    );
    assert_eq!(
        result["tree"]["actions"],
        json!({ "flop": 14, "turn": 21, "river": 24 })
    );

    // Three flops are few, so every flop is measured and no seed is used.
    assert_eq!(result["flops"]["count"], json!(3));
    assert_eq!(result["flops"]["measured"], json!(3));
    assert_eq!(result["flops"]["seed"], Value::Null);
    let measurements = list(&result, "/flops/measurements")?;
    let expected = [
        ("4c7dKh", "rainbow", 18, 22, 9_197_776_u64),
        ("3c8d8h", "paired", 22, 22, 6_373_840),
        ("2c9cTc", "monotone", 22, 16, 2_538_496),
    ];
    assert_eq!(measurements.len(), expected.len());
    for (measurement, (flop, flop_type, first, second, memory)) in measurements.iter().zip(expected)
    {
        assert_eq!(measurement["flop"], json!(flop));
        assert_eq!(measurement["type"], json!(flop_type));
        // Queens and better with ace-king suited are 22 hands, and four of
        // them hold the king of the first flop.
        assert_eq!(
            measurement["hands"],
            json!({ "out_of_position": first, "in_position": second })
        );
        assert_eq!(measurement["memory_bytes"], json!(memory));
        assert_eq!(measurement["seconds_per_iteration"], Value::Null);
        assert_eq!(measurement["seconds_per_check"], Value::Null);
    }
    let types: Vec<&str> = list(&result, "/flops/types")?
        .iter()
        .map(|summary| summary["type"].as_str().unwrap_or("?"))
        .collect();
    assert_eq!(types, ["rainbow", "monotone", "paired"]);
    assert_eq!(result["flops"]["types"][0]["count"], json!(1));
    assert_eq!(result["flops"]["types"][0]["measured"], json!(1));
    assert_eq!(
        result["flops"]["types"][0]["memory_bytes"],
        json!(9_197_776_u64)
    );

    // The flop without a symmetry needs the most. The bound has 22 hands
    // for each player: 8 bytes for 14 actions on the flop, 21 on each of 49
    // turns and 24 on each of 2,352 turns and rivers.
    assert_eq!(
        result["memory"],
        json!({
            "limit_bytes": 1_073_741_824_u64,
            "largest_measured_bytes": 9_197_776_u64,
            "largest_measured_flop": "4c7dKh",
            "upper_bound_bytes": 8 * 22 * (14 + 21 * 49 + 24 * 2_352),
        })
    );

    // A decision with `a` actions has a block of frequencies of 4 bytes
    // and 1,176 * a numbers of 2 bytes, and a block of values with 20
    // bytes before the numbers. Padded to 8 bytes they have 4,704 * a + 32
    // bytes, and their two entries in the index have 64. The six decisions
    // of the flop have 14 actions.
    let per_flop = 4_704 * 14 + 96 * 6;
    assert_eq!(result["storage"]["blocks_per_flop"], json!(12));
    assert_eq!(result["storage"]["bytes_per_flop"], json!(per_flop));
    assert_eq!(result["storage"]["frequency_bits"], json!(16));
    assert_eq!(result["storage"]["value_bits"], json!(16));
    let manifest = number(&result, "/storage/manifest_bytes")?;
    assert!(manifest > 1_000.0 && manifest < 2_000.0, "{manifest}");
    let pack = number(&result, "/storage/pack_bytes")?;
    assert!((pack - (96.0 + 3.0 * f64::from(per_flop) + manifest)).abs() < 0.5);

    // Without calibration there is no time, and the output says so.
    assert_eq!(result["time"]["calibrated"], json!(false));
    assert_eq!(result["time"]["calibration_iterations"], json!(0));
    assert_eq!(result["time"]["threads"], json!(1));
    // The assumed range is capped at the limit of 200 iterations.
    assert_eq!(
        result["time"]["iterations"],
        json!({ "low": 190, "high": 200, "limit": 200 })
    );
    assert_eq!(result["time"]["seconds"], Value::Null);
    let method = text(&result, "/time/method")?;
    assert!(method.starts_with("No time was measured"), "{method}");
    assert!(method.contains("all 3 flops of the job"), "{method}");

    // Without the clock the same job gives the same bytes.
    let again = run(&job("small"), "--no-calibration")?;
    assert_eq!(again.stdout, first.stdout);
    Ok(())
}

#[test]
fn the_calibration_times_iterations_on_this_machine() -> TestResult {
    let result = estimate("small", "--calibration-iterations 3 --iterations 50,120")?;
    assert_eq!(result["time"]["calibrated"], json!(true));
    assert_eq!(result["time"]["calibration_iterations"], json!(3));
    assert_eq!(
        result["time"]["iterations"],
        json!({ "low": 50, "high": 120, "limit": 200 })
    );
    let mut per_flop = Vec::new();
    for measurement in list(&result, "/flops/measurements")? {
        let iteration = number(measurement, "/seconds_per_iteration")?;
        let check = number(measurement, "/seconds_per_check")?;
        assert!(iteration > 0.0 && iteration < 60.0, "{iteration}");
        assert!(check > 0.0 && check < 60.0, "{check}");
        per_flop.push((iteration, check));
    }

    // Each flop is its own type here, so the total is the sum over the
    // flops: the iterations, one check at the start and one after every
    // tenth iteration.
    let total = |iterations: f64, checks: f64| -> f64 {
        per_flop
            .iter()
            .map(|(iteration, check)| iterations * iteration + checks * check)
            .sum()
    };
    let close = |pointer: &str, expected: f64| -> TestResult {
        let found = number(&result, pointer)?;
        assert!(
            (found - expected).abs() <= 1e-9 * expected,
            "{pointer}: {found}"
        );
        Ok(())
    };
    close("/time/seconds/low", total(50.0, 6.0))?;
    close("/time/seconds/high", total(120.0, 13.0))?;
    close("/time/seconds/limit", total(200.0, 21.0))?;

    let method = text(&result, "/time/method")?;
    assert!(
        method.starts_with("Timed 3 iterations and one check"),
        "{method}"
    );
    assert!(
        method.contains("with 1 thread on all 3 flops of the job"),
        "{method}"
    );
    assert!(method.contains("need 50 to 120 iterations"), "{method}");
    assert!(
        method.contains("with a check at the start and after every 10 iterations;"),
        "{method}"
    );
    assert!(method.contains("limit of 200 iterations"), "{method}");

    // The memory and the storage do not depend on the calibration.
    let plain = estimate("small", "--no-calibration")?;
    assert_eq!(result["memory"], plain["memory"]);
    assert_eq!(result["storage"], plain["storage"]);
    assert_eq!(result["job"], plain["job"]);
    Ok(())
}

#[test]
fn a_large_job_is_measured_on_a_sample_of_every_flop_type() -> TestResult {
    let result = estimate("all-flops", "--no-calibration")?;
    assert_eq!(result["job"]["flops"], json!("all"));
    assert_eq!(result["flops"]["count"], json!(1_755));
    assert_eq!(result["flops"]["measured"], json!(10));
    assert_eq!(result["flops"]["seed"], json!(0));

    // 286 sets of three ranks come once in three suits, three times in two
    // suits and once in one suit. 156 pairs with a third rank come with
    // two suit patterns. There are 13 ranks of three of a kind.
    let types = list(&result, "/flops/types")?;
    let expected = [
        ("rainbow", 286),
        ("two_tone", 858),
        ("monotone", 286),
        ("paired", 312),
        ("trips", 13),
    ];
    assert_eq!(types.len(), expected.len());
    let mut largest = 0.0_f64;
    for (summary, (flop_type, count)) in types.iter().zip(expected) {
        assert_eq!(summary["type"], json!(flop_type));
        assert_eq!(summary["count"], json!(count));
        assert_eq!(summary["measured"], json!(2));
        // The mean of the two measured flops of the type.
        let measured: Vec<f64> = list(&result, "/flops/measurements")?
            .iter()
            .filter(|measurement| measurement["type"] == json!(flop_type))
            .map(|measurement| measurement["memory_bytes"].as_f64().unwrap_or(0.0))
            .collect();
        assert_eq!(measured.len(), 2);
        let mean = number(summary, "/memory_bytes")?;
        assert!((mean - f64::midpoint(measured[0], measured[1])).abs() <= 0.5);
        largest = largest.max(measured[0]).max(measured[1]);
    }
    assert_eq!(
        number(&result, "/memory/largest_measured_bytes")?.to_bits(),
        largest.to_bits()
    );
    assert!(number(&result, "/memory/upper_bound_bytes")? >= largest);
    // A flop of three ranks in three suits needs more than one in one suit.
    assert!(number(&types[0], "/memory_bytes")? > number(&types[2], "/memory_bytes")?);

    // Frequencies with 8 bits: 4 + 1,176 * a bytes, padded to 1,176 * a +
    // 8. Values with 16 bits: 2,352 * a + 24. With the index: 3,528 * a +
    // 96 for each of the six decisions, which have 14 actions.
    let per_flop = 3_528 * 14 + 96 * 6;
    assert_eq!(result["storage"]["bytes_per_flop"], json!(per_flop));
    assert_eq!(result["storage"]["frequency_bits"], json!(8));
    let manifest = number(&result, "/storage/manifest_bytes")?;
    let pack = number(&result, "/storage/pack_bytes")?;
    assert!((pack - (96.0 + 1_755.0 * f64::from(per_flop) + manifest)).abs() < 0.5);

    let method = text(&result, "/time/method")?;
    assert!(
        method.contains("10 of the 1755 flops of the job"),
        "{method}"
    );
    assert!(method.contains("up to 2 of each flop type"), "{method}");
    assert!(method.contains("picked with the seed 0"), "{method}");
    assert!(
        method.contains("extrapolated with the mean of their type"),
        "{method}"
    );

    // The sample depends only on the seed and on the number per type.
    let flops = |result: &Value| -> TestResult<Vec<Value>> {
        Ok(list(result, "/flops/measurements")?
            .iter()
            .map(|measurement| measurement["flop"].clone())
            .collect())
    };
    let again = estimate("all-flops", "--no-calibration --seed 0 --sample 2")?;
    assert_eq!(again, result);
    let other = estimate("all-flops", "--no-calibration --seed 1")?;
    assert_eq!(other["flops"]["seed"], json!(1));
    assert_ne!(flops(&other)?, flops(&result)?);
    let fewer = estimate("all-flops", "--no-calibration --sample 1")?;
    assert_eq!(fewer["flops"]["measured"], json!(5));
    assert_eq!(fewer["storage"], result["storage"]);
    Ok(())
}

#[test]
fn the_compact_storage_needs_less_memory() -> TestResult {
    let compact = SMALL.replace("\"max_iterations\": 200", "\"storage\": \"compact\"");
    let path = temporary("estimate-compact.json", compact.as_bytes())?;
    let result = run(&path.to_string_lossy(), "")?.json()?;
    assert_eq!(result["job"]["solve"]["storage"], json!("compact"));

    // 4 bytes for every action and 2 bytes for every hand of a decision,
    // in place of 8 bytes for every action: 22 hands with 6 decisions and
    // 14 actions on the flop, 11 and 21 on each of 49 turns, and 12 and 24
    // on each of 2,352 turns and rivers.
    let bound = 22 * ((4 * 14 + 2 * 6) + 49 * (4 * 21 + 2 * 11) + 2_352 * (4 * 24 + 2 * 12));
    assert_eq!(result["memory"]["upper_bound_bytes"], json!(bound));
    let full = estimate("small", "--no-calibration")?;
    let needed = number(&result, "/memory/largest_measured_bytes")?;
    let needed_in_full = number(&full, "/memory/largest_measured_bytes")?;
    assert!(needed > 0.5 * needed_in_full && needed < 0.65 * needed_in_full);

    // The calibration runs the solver with the storage of the job.
    assert!(number(&result, "/flops/measurements/0/seconds_per_iteration")? > 0.0);
    // The pack does not depend on how the solver stores its numbers.
    assert_eq!(
        result["storage"]["bytes_per_flop"],
        full["storage"]["bytes_per_flop"]
    );
    Ok(())
}

#[test]
fn the_threads_of_the_calibration_can_be_set() -> TestResult {
    let result = estimate("small", "--threads 3 --calibration-iterations 1")?;
    assert_eq!(result["time"]["threads"], json!(3));
    let method = text(&result, "/time/method")?;
    assert!(method.contains("with 3 threads on all 3 flops"), "{method}");
    // The job of the result holds no number of threads: it is a matter of
    // the machine, and only the flag says it.
    assert_eq!(result["job"]["solve"]["threads"], Value::Null);
    assert_eq!(result["job"]["solve"]["memory_limit"], json!(1_u64 << 30));

    // Without the flag all cores are used.
    let cores = std::thread::available_parallelism()?.get();
    let plain = reisko_args(&["estimate", &job("small"), "--no-calibration"])?;
    assert_eq!(plain.json()?["time"]["threads"], json!(cores));

    let failed = run(&job("small"), "--threads 0")?;
    assert_eq!(failed.status, Some(2));
    assert!(failed.stderr.contains("'--threads <COUNT>'"), "{failed:?}");
    Ok(())
}

#[test]
fn the_time_counts_the_checks_of_the_interval_of_the_job() -> TestResult {
    // The small job with a check every 25 iterations.
    let fixed = SMALL.replace(
        "\"max_iterations\": 200",
        "\"max_iterations\": 200, \"check_interval\": 25",
    );
    assert_ne!(fixed, SMALL);
    let path = temporary("estimate-interval.json", fixed.as_bytes())?;
    let result = run(&path.to_string_lossy(), "--iterations 50,120")?.json()?;
    assert_eq!(result["job"]["solve"]["check_interval"], json!(25));
    let mut per_flop = Vec::new();
    for measurement in list(&result, "/flops/measurements")? {
        let iteration = number(measurement, "/seconds_per_iteration")?;
        let check = number(measurement, "/seconds_per_check")?;
        per_flop.push((iteration, check));
    }
    // The iterations, one check at the start and one after every 25
    // iterations, the last one at the end: 3 checks for 50 iterations, 6
    // for 120 and 9 for 200.
    for (pointer, iterations, checks) in [
        ("/time/seconds/low", 50.0, 3.0),
        ("/time/seconds/high", 120.0, 6.0),
        ("/time/seconds/limit", 200.0, 9.0),
    ] {
        let expected: f64 = per_flop
            .iter()
            .map(|(iteration, check)| iterations * iteration + checks * check)
            .sum();
        let found = number(&result, pointer)?;
        assert!(
            (found - expected).abs() <= 1e-9 * expected,
            "{pointer}: {found} and {expected}"
        );
    }
    let method = text(&result, "/time/method")?;
    assert!(
        method.contains("with a check at the start and after every 25 iterations;"),
        "{method}"
    );

    // Nothing but the time and the manifest with its job depends on the
    // schedule, and the job of the small job does not name the field.
    let plain = estimate("small", "--no-calibration")?;
    assert_eq!(plain["job"]["solve"].get("check_interval"), None);
    assert_eq!(result["memory"], plain["memory"]);
    assert_eq!(result["tree"], plain["tree"]);
    assert_eq!(
        result["storage"]["bytes_per_flop"],
        plain["storage"]["bytes_per_flop"]
    );

    // An interval of 0 is refused before anything runs, with its field.
    let zero = SMALL.replace(
        "\"max_iterations\": 200",
        "\"max_iterations\": 200, \"check_interval\": 0",
    );
    let path = temporary("estimate-interval-zero.json", zero.as_bytes())?;
    let run = run(&path.to_string_lossy(), "--no-calibration")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .ends_with(": solve.check_interval: the interval is at least 1 iteration\n"),
        "{run:?}"
    );
    Ok(())
}

#[test]
fn the_job_of_the_result_is_a_job_file() -> TestResult {
    let result = estimate("small", "--no-calibration")?;
    let path = temporary(
        "estimate-full-job.json",
        result["job"].to_string().as_bytes(),
    )?;
    let again = run(&path.to_string_lossy(), "--no-calibration")?.json()?;
    assert_eq!(again["job"], result["job"]);
    assert_eq!(again["flops"], result["flops"]);
    assert_eq!(again["memory"], result["memory"]);
    // The manifest records the name of the job file, which differs.
    assert_eq!(
        again["storage"]["bytes_per_flop"],
        result["storage"]["bytes_per_flop"]
    );
    Ok(())
}

#[test]
fn the_shape_of_the_result_is_pinned() -> TestResult {
    let pretty = run(&job("small"), "--pretty")?;
    pretty.json()?;
    let expected = include_str!("data/estimate.json");
    assert_eq!(shape(&pretty.stdout), expected);

    // Without `--pretty` the result is written on one line.
    let compact = run(&job("small"), "--no-calibration")?;
    assert_eq!(compact.stdout.lines().count(), 1);
    Ok(())
}

#[test]
fn invalid_jobs_are_rejected_before_anything_runs() -> TestResult {
    let cases = [
        (
            "unknown-field",
            "the job file cannot be read: unknown field `time_limit`, expected one of",
        ),
        (
            "bad-range",
            "ranges.in_position: cannot parse range token \"AQx\"",
        ),
        (
            "low-memory",
            "solve.memory_limit: the flop 4c7dKh needs 9197776 bytes, above the limit of 9000000 \
             bytes",
        ),
        // The default tree of this job needs far more than the default
        // limit of 1 GiB.
        ("minimal", "solve.memory_limit: the flop "),
    ];
    for (name, message) in cases {
        let path = job(name);
        // The calibration would be slow if it ran. The job is rejected
        // before.
        let failed = run(&path, "")?;
        assert_eq!(failed.status, Some(1), "{name}: {failed:?}");
        assert_eq!(failed.stdout, "", "{name}");
        let start = format!("error: {path}: {message}");
        assert!(failed.stderr.starts_with(&start), "{name}: {failed:?}");
        assert_eq!(failed.stderr.lines().count(), 1, "{name}: {failed:?}");
    }
    Ok(())
}

#[test]
fn files_that_cannot_be_read_are_rejected() -> TestResult {
    // A file that does not exist and a directory.
    for path in [job("missing"), JOBS.to_owned()] {
        let failed = run(&path, "")?;
        assert_eq!(failed.status, Some(1), "{failed:?}");
        assert_eq!(failed.stdout, "");
        assert!(
            failed.stderr.starts_with(&format!("error: {path}: ")),
            "{failed:?}"
        );
        assert_eq!(failed.stderr.lines().count(), 1, "{failed:?}");
    }

    // A file that is not text, a file that is not JSON and a file above the
    // size limit.
    let cases: [(&str, Vec<u8>, &str); 3] = [
        (
            "estimate-binary.json",
            vec![0xFF, 0xFE, 0x00, 0x80],
            "UTF-8",
        ),
        (
            "estimate-words.json",
            b"solve everything".to_vec(),
            "the job file cannot be read",
        ),
        (
            "estimate-huge.json",
            vec![b' '; 3 << 20],
            "the job file is longer than 1048576 bytes",
        ),
    ];
    for (name, content, message) in cases {
        let path = temporary(name, &content)?;
        let failed = run(&path.to_string_lossy(), "")?;
        assert_eq!(failed.status, Some(1), "{name}: {failed:?}");
        assert_eq!(failed.stdout, "", "{name}");
        assert!(failed.stderr.contains(message), "{name}: {failed:?}");
        assert_eq!(failed.stderr.lines().count(), 1, "{name}: {failed:?}");
    }
    Ok(())
}

#[test]
fn invalid_command_lines_are_rejected() -> TestResult {
    let path = job("small");
    let cases = [
        (
            "--iterations 190",
            "expected two numbers of at least 1 as LOW,HIGH",
        ),
        ("--iterations 370,190", "'--iterations <LOW,HIGH>'"),
        ("--iterations 0,5", "'--iterations <LOW,HIGH>'"),
        ("--sample 0", "invalid value '0' for '--sample <COUNT>'"),
        (
            "--calibration-iterations 0",
            "invalid value '0' for '--calibration-iterations <COUNT>'",
        ),
        (
            "--no-calibration --calibration-iterations 3",
            "cannot be used with",
        ),
        ("--seed -1", "invalid value '-1' for '--seed <NUMBER>'"),
        (
            "--memory-limit 1GiB",
            "unexpected argument '--memory-limit'",
        ),
        // A second job file.
        ("other.json", "unexpected argument 'other.json'"),
    ];
    for (arguments, message) in cases {
        let failed = run(&path, arguments)?;
        assert_eq!(failed.status, Some(2), "{arguments}: {failed:?}");
        assert_eq!(failed.stdout, "", "{arguments}");
        assert!(
            failed.stderr.starts_with("error: "),
            "{arguments}: {failed:?}"
        );
        assert!(failed.stderr.contains(message), "{arguments}: {failed:?}");
    }

    // No job file.
    let failed = reisko("estimate")?;
    assert_eq!(failed.status, Some(2), "{failed:?}");
    assert!(failed.stderr.contains("<JOB>"), "{failed:?}");
    Ok(())
}
