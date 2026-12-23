//! Tests of `reisko bench`. They run the built command on the cases that
//! are fast: the river subgame and the lookups.

mod common;

use std::fs;
use std::process::Command;

use common::{REISKO, TestResult, directory, list, number, reisko, text};
use serde_json::{Value, json};

#[test]
fn the_river_and_the_lookups_are_measured() -> TestResult {
    let result = reisko("bench --quick --case river --case lookup --threads 1 --json")?.json()?;
    assert_eq!(result["schema"], json!(1));
    assert_eq!(result["kind"], json!("bench"));
    assert_eq!(result["version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(result["quick"], json!(true));
    assert_eq!(result["threads"], json!(1));
    assert_eq!(result["memory_limit"], json!(1_u64 << 30));

    // The machine: the cores are known everywhere, the processor and the
    // memory where the system says.
    let cores = std::thread::available_parallelism()?.get();
    assert_eq!(result["machine"]["cores"], json!(cores));
    if cfg!(target_os = "linux") {
        assert_ne!(text(&result, "/machine/processor")?, "");
        assert!(number(&result, "/machine/memory_bytes")? > 1e8);
    }

    // The river subgame of the benchmarks: the big blind against the
    // button on Ks 7d 4c 3h 2s with the default tree. It is solved to the
    // target also in a quick run.
    let subgames = list(&result, "/subgames")?;
    assert_eq!(subgames.len(), 1);
    let river = &subgames[0];
    assert_eq!(river["case"], json!("river"));
    assert_eq!(river["board"], json!("Ks7d4c3h2s"));
    assert_eq!(
        river["hands"],
        json!({ "out_of_position": 422, "in_position": 511 })
    );
    assert_eq!(river["nodes"], json!(207));
    assert_eq!(river["skipped"], Value::Null);
    assert_eq!(river["seconds_per_iteration"], Value::Null);
    assert_eq!(river["seconds_per_check"], Value::Null);
    let memory = number(river, "/memory_bytes")?;
    assert!(memory > 500_000.0 && memory < 2_000_000.0, "{memory}");
    assert_eq!(river["solve"]["target"], json!(0.003));
    assert_eq!(river["solve"]["converged"], json!(true));
    assert!(number(river, "/solve/exploitability_share")? <= 0.003);
    let iterations = river["solve"]["iterations"].as_u64().ok_or("iterations")?;
    assert!(
        (100..=1_000).contains(&iterations) && iterations.is_multiple_of(10),
        "{iterations}"
    );
    let seconds = number(river, "/solve/seconds")?;
    assert!(seconds > 0.0 && seconds < 120.0, "{seconds}");
    let per_iteration = number(river, "/solve/seconds_per_iteration")?;
    assert!((per_iteration * number(river, "/solve/iterations")? - seconds).abs() < 1e-9);
    if cfg!(target_os = "linux") {
        assert!(number(river, "/peak_memory_bytes")? > memory);
    }

    // The lookups in a pack that the command writes and removes.
    let lookup = &result["lookup"];
    assert_eq!(lookup["flops"], json!(60));
    assert_eq!(lookup["blocks"], json!(60 * 4 * 2));
    assert_eq!(lookup["lookups"], json!(2_000));
    assert!(number(lookup, "/pack_bytes")? > 3e6);
    for field in [
        "/open_microseconds",
        "/frequencies_microseconds",
        "/values_microseconds",
    ] {
        let microseconds = number(lookup, field)?;
        assert!(
            microseconds > 0.0 && microseconds < 1e6,
            "{field}: {microseconds}"
        );
    }
    Ok(())
}

#[test]
fn a_subgame_above_the_memory_limit_is_not_run() -> TestResult {
    let result = reisko("bench --quick --case turn --memory-limit 1MiB --threads 1 --json")?;
    let result = result.json()?;
    assert_eq!(result["memory_limit"], json!(1_u64 << 20));
    assert_eq!(result["lookup"], Value::Null);
    let subgames = list(&result, "/subgames")?;
    assert_eq!(subgames.len(), 1);
    let turn = &subgames[0];
    assert_eq!(turn["case"], json!("turn"));
    assert_eq!(turn["board"], json!("Ks7d4c3h"));
    assert_eq!(turn["nodes"], json!(1_716));
    let needed = turn["memory_bytes"].as_u64().ok_or("the memory")?;
    assert!(needed > 100 << 20, "{needed}");
    let reason = format!("the solve needs {needed} bytes, above the memory limit of 1048576 bytes");
    assert_eq!(turn["skipped"], json!(reason));
    assert_eq!(turn["solve"], Value::Null);
    assert_eq!(turn["seconds_per_iteration"], Value::Null);
    assert_eq!(turn["peak_memory_bytes"], Value::Null);

    // As text.
    let run = reisko("bench --quick --case turn --memory-limit 1MiB --threads 3")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(run.stderr, "");
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{}", run.stdout);
    assert!(lines[0].starts_with("machine: "), "{}", lines[0]);
    assert!(lines[0].contains(" cores, "), "{}", lines[0]);
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        lines[1],
        format!("reisko {version}, quick run, 3 threads, memory limit 1.0 MiB")
    );
    assert!(
        lines[2].starts_with("turn: board Ks7d4c3h, 429 and 518 hands, 1716 nodes, 2"),
        "{}",
        lines[2]
    );
    assert_eq!(lines[3], format!("  not run: {reason}"));
    Ok(())
}

#[test]
fn the_river_is_solved_as_text_and_the_pack_is_removed() -> TestResult {
    // The pack of the lookups goes to the temporary directory of the
    // system, which is a directory of this test here.
    let directory = directory("bench")?;
    let output = Command::new(REISKO)
        .args([
            "bench",
            "--quick",
            "--case",
            "river",
            "--case",
            "lookup",
            "--threads",
            "1",
        ])
        .env("TMPDIR", &directory)
        .output()?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stderr)?, "");
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines[2].starts_with("river: board Ks7d4c3h2s, 422 and 511 hands, 207 nodes, 0."));
    assert!(lines[2].ends_with(" MiB of stored values"), "{}", lines[2]);
    assert!(lines[3].starts_with("  solved to 0.2"), "{}", lines[3]);
    assert!(lines[3].contains(" percent of the pot in "), "{}", lines[3]);
    assert!(
        lines[3].ends_with(" s per iteration with its checks"),
        "{}",
        lines[3]
    );
    let lookup = lines
        .iter()
        .position(|line| line.starts_with("lookup: pack of "));
    let lookup = lookup.ok_or("the lookup case")?;
    assert!(lines[lookup].contains(" with 480 blocks of 60 flops, opened in "));
    assert!(lines[lookup + 1].contains(" microseconds per lookup of frequencies and "));
    assert!(lines[lookup + 1].ends_with(" of values, from 2000 lookups each"));
    assert_eq!(lines.len(), lookup + 2);
    assert_eq!(fs::read_dir(&directory)?.count(), 0);
    Ok(())
}

#[test]
fn invalid_command_lines_are_rejected() -> TestResult {
    let cases = [
        (
            "--case preflop",
            "invalid value 'preflop' for '--case <CASE>'",
        ),
        ("--threads 0", "invalid value '0' for '--threads <COUNT>'"),
        (
            "--memory-limit much",
            "expected a number of bytes with an optional unit",
        ),
        ("river", "unexpected argument 'river'"),
    ];
    for (arguments, message) in cases {
        let run = reisko(&format!("bench --quick {arguments}"))?;
        assert_eq!(run.status, Some(2), "{arguments}: {run:?}");
        assert_eq!(run.stdout, "", "{arguments}");
        assert!(run.stderr.contains(message), "{arguments}: {run:?}");
    }
    Ok(())
}
